"""Archives publiques, sans réseau : réponses enregistrées et petits fichiers fabriqués."""

import io
import json
import re
import time
import urllib.parse
from pathlib import Path

import numpy as np
import pytest
from astropy.io import fits
from astropy.wcs import WCS
from fastapi.testclient import TestClient

from astrocraft import archives, library, server
from astrocraft.errors import UserError
from astrocraft.jobs import Cancelled, Job

DATA = Path(__file__).parent / "data"
M16 = {"name": "M16", "ra": 274.7, "dec": -13.807, "size": 0.58}


class Answer:
    def __init__(self, body: bytes, span=None):
        self.status, self.headers = 200, {}
        if span:
            self.headers["Content-Range"] = f"bytes {span[0]}-{span[1] - 1}/{len(body)}"
            body, self.status = body[span[0]:span[1]], 206
        self.headers["Content-Length"] = str(len(body))
        self.read = io.BytesIO(body).read

    def __enter__(self):
        return self

    def __exit__(self, *_):
        pass


def sky_header(size=64, scale=1.0):
    w = WCS(naxis=2)
    w.wcs.ctype, w.wcs.crval = ["RA---TAN", "DEC--TAN"], [202.47, 47.2]
    w.wcs.crpix, w.wcs.cdelt = [size / 2, size / 2], [-scale / 3600, scale / 3600]
    return w.to_header()


def exposure(seed: int) -> bytes:
    """Pose LCO : image compressée dans une extension, avec son masque."""
    a = np.random.default_rng(seed).normal(100, 5, (64, 64)).astype(np.float32)
    header = fits.Header({"FILTER": "rp", "EXPTIME": 60.0, "DATE-OBS": f"2026-01-0{seed % 9 + 1}",
                          "OBJECT": "../../M51", "GAIN": 1.0, "TELESCOP": "0m4-36"})
    out = io.BytesIO()
    fits.HDUList([fits.PrimaryHDU(), fits.CompImageHDU(a, header, name="SCI"),
                  fits.CompImageHDU(np.zeros((64, 64), np.uint8), name="BPM")]).writeto(out)
    return out.getvalue()


def mosaic() -> bytes:
    """Mosaïque spatiale : image en deuxième position, bords vides, puis erreurs et poids."""
    a = np.zeros((80, 90), np.float32)
    a[10:70, 5:85] = np.random.default_rng(1).normal(3, 0.1, (60, 80))
    a[20, 30] = np.nan
    primary = fits.PrimaryHDU(header=fits.Header({"TELESCOP": "JWST", "INSTRUME": "NIRCAM"}))
    science = fits.ImageHDU(a, sky_header(80), name="SCI")
    science.header["BUNIT"] = "MJy/sr"
    for i in range(80):  # en-tête de plusieurs blocs
        science.header[f"KEY{i}"] = i
    out = io.BytesIO()
    fits.HDUList([primary, science, *(fits.ImageHDU(a, name=n) for n in ("ERR", "WHT"))]
                 ).writeto(out)
    return out.getvalue()


@pytest.fixture
def network(monkeypatch):
    """Remplace Internet ; `network` note chaque demande."""
    asked = []

    def connect(url, data=None, span=None, timeout=30):
        assert archives.allowed(url)
        asked.append((url, data, span))
        query = urllib.parse.parse_qs(urllib.parse.urlsplit(url).query)
        if url == archives.MAST:
            request = json.loads(urllib.parse.parse_qs(data.decode())["request"][0])
            if request["service"] == "Mast.Name.Lookup":
                known = request["params"]["input"].lower() == "whirlpool"
                body = ((DATA / "mast-nom-m51.json").read_bytes() if known
                        else b'{"resolvedCoordinate":[],"status":""}')
            else:
                name = request["params"]["filters"][0]["values"][0].lower()
                body = (DATA / f"mast-{name}-m16.json").read_bytes()
        elif url.startswith(archives.MAST_FILE):
            body = mosaic()
        elif re.match(re.escape(archives.LCO) + r"\d+/", url):
            number = int(url.rstrip("/").split("/")[-1])
            body = json.dumps({"url": f"https://archive-lco-global.s3.us-west-2.amazonaws.com/"
                                      f"{number}.fits.fz"}).encode()
        elif url.startswith(archives.LCO):
            first = query["offset"] == ["0"] and "primary_optical_element" not in query
            body = (DATA / "lco-m51.json").read_bytes() if first else b'{"results":[]}'
        elif "archive-lco-global" in url:
            body = exposure(len(asked))
        else:
            out = io.BytesIO()
            header = sky_header()
            fits.PrimaryHDU(np.random.default_rng(3).integers(1000, 9000, (64, 64)).astype("i2"),
                            header).writeto(out)
            body = out.getvalue()
        return Answer(body, span)

    monkeypatch.setattr(archives, "connect", connect)
    for memory in (archives._sets, archives._answers, archives._previews):
        memory.clear()
    archives._resolve_online.cache_clear()
    return asked


def run(client, project, **body):
    answer = client.post(f"/api/projects/{project}/archives", json=body)
    assert answer.status_code == 200, answer.text
    for _ in range(600):
        job = client.get("/api/job").json()
        if job["state"] != "running":
            return job
        time.sleep(0.02)
    raise AssertionError("tâche sans fin")


@pytest.fixture
def client():
    return TestClient(server.app, base_url="http://127.0.0.1")


# --------------------------------------------------------------- position

def test_declinaison_sans_signe():
    """« 47:11:43 » sans signe donnait 7 degrés : son premier chiffre passait pour un signe."""
    assert archives.resolve("13:29:52 47:11:43")["dec"] == pytest.approx(47.1953, abs=1e-3)
    assert archives.resolve("05:35:17 -05:23:28")["dec"] == pytest.approx(-5.3911, abs=1e-3)
    assert archives.resolve("05:35:17 −05:23:28")["dec"] == pytest.approx(-5.3911, abs=1e-3)


def test_nom_ou_coordonnees(network):
    assert archives.resolve("m 51")["name"] == "M51"
    assert archives.resolve("Nébuleuse de l’Aigle")["name"] == "M16"
    assert not network  # les cibles connues ne demandent rien à personne
    assert archives.resolve("202.47 -47.2")["dec"] == -47.2
    place = archives.resolve("13:29:52.7 +47:11:43")
    assert place["ra"] == pytest.approx(202.4696, abs=1e-3)
    assert place["dec"] == pytest.approx(47.1953, abs=1e-3)
    assert archives.resolve("Whirlpool")["ra"] == pytest.approx(202.4696, abs=1e-3)
    with pytest.raises(UserError, match="archive_not_found"):
        archives.resolve("zzqqxx")
    with pytest.raises(UserError, match="invalid_coordinates"):
        archives.resolve("400 95")


# --------------------------------------------------------------- recherche

def test_ensembles_lco(network):
    sets = archives.search(archives.resolve("M51"), "lco")
    assert sets and {s["kind"] for s in sets} == {"exposures"}
    names = {tuple(f["name"] for f in s["filters"]) for s in sets}
    assert ("R", "G", "B") in names
    sloan = next(s for s in sets if "LCOEPO2024B-009" in s["credit"])
    assert {f["name"]: f["original"] for f in sloan["filters"]} == {
        "R": "ip", "G": "rp", "B": "gp"}
    for s in sets:
        assert s["credit"].endswith("CC BY-NC 4.0")
        assert all(f["count"] >= archives.MIN_COUNT for f in s["filters"])
        assert s["bytes"] == sum(f["count"] * f["bytes"] for f in s["filters"])
    before = len(network)
    archives.search(archives.resolve("M51"), "lco")
    assert len(network) == before  # gardé en mémoire


def test_meme_programme_autre_objet():
    """Deux objets d'un même programme ne doivent jamais partager un numéro."""
    frames = json.loads((DATA / "lco-m51.json").read_text())["results"]
    here = {"name": "A", "ra": 202.47, "dec": 47.195, "size": None}
    keys = [{g["key"] for g in archives.group_lco(t, frames)}
            for t in (here, {**here, "ra": 204.25})]
    assert keys[0] and not keys[0] & keys[1]


def test_noms_des_filtres():
    assert archives.lco_names({"rp", "V", "B", "H-Alpha", "ip"}) == {
        "rp": "R", "V": "G", "B": "B", "H-Alpha": "Ha", "ip": "ip"}
    assert archives.lco_names({"gp", "rp"}) == {"gp": "G", "rp": "R"}
    assert archives.space_filter("F444W;F470N", True) == ("F470N", 4700)
    assert archives.space_filter("detection", False) is None


@pytest.mark.parametrize(("source", "wanted"), [
    ("jwst", {"F090W", "F187N", "F444W"}), ("hst", {"Ha", "OIII", "SII"})])
def test_ensembles_spatiaux(network, source, wanted):
    sets = archives.search(M16, source)
    assert {s["kind"] for s in sets} == {"finished"}
    assert any(wanted <= {f["name"] for f in s["filters"]} for s in sets)
    # Seule l'image compte dans la taille, pas l'erreur ni le poids
    size = sets[0]["filters"][0]["bytes"]
    assert 80 * 90 * 4 < size < len(mosaic()) / 2


def test_aucune_adresse_vers_l_interface(network, client):
    for source in ("lco", "jwst", "hst", "sky"):
        answer = client.get("/api/archives/search", params={"q": "M16", "source": source})
        assert answer.status_code == 200
        assert "http" not in answer.text and "mast:" not in answer.text


# --------------------------------------------------------------- téléchargement

def test_poses_dans_un_projet(network, client):
    project = client.post("/api/projects", json={"name": "Secret"}).json()["id"]
    found = client.get("/api/archives/search", params={"q": "M51", "source": "lco"}).json()
    chosen = next(s for s in found["sets"] if len(s["filters"]) >= 3)
    job = run(client, project, set=chosen["id"], per_filter=2)
    assert job["state"] == "done", job
    state = client.get(f"/api/projects/{project}").json()
    used = [f for f in chosen["filters"] if f["chosen"]]
    assert state["counts"]["light"] == 2 * len(chosen["filters"])
    assert {f["filter"] for f in state["filters"]} >= {f["name"] for f in used}
    assert state["credits"] == [chosen["credit"]]
    folder = Path(state["folders"][0])
    assert folder.parent.parent == Path(state["path"])
    for path in folder.iterdir():
        assert re.fullmatch(r"[A-Za-z0-9_-]+\.fits", path.name)
        with fits.open(path) as hdus:
            header = hdus[0].header
            assert len(hdus) == 1 and hdus[0].data.shape == (64, 64)
        assert header["CALSTAT"] and header["GAIN"] == 1.0 and header["TELESCOP"] == "0m4-36"
        assert header["CREDIT"] and header["EXPTIME"] == 60.0 and header["ORIGFILT"]
        assert library.read_info(path)["calibrated"]
    # Rien de personnel n'est parti, pas même le nom du projet
    assert "secret" not in str(network).lower()
    # Refaire la même demande ne retélécharge rien
    before = len(network)
    assert run(client, project, set=chosen["id"], per_filter=2)["result"]["files"] == 0
    assert len(network) == before


@pytest.mark.parametrize("source", ["jwst", "sky"])
def test_image_finie(network, tmp_path, source):
    s = archives.search(M16, source)[0]
    archives.download(s, None, 1, tmp_path / "x", Job("t", "t"))
    paths = sorted((tmp_path / "x").iterdir())
    assert len(paths) == len(s["filters"])
    header = fits.getheader(paths[0])
    assert library.classify(header, paths[0].name) == "stacked"
    assert WCS(header).has_celestial
    if source == "jwst":
        a = fits.getdata(paths[0])
        assert a.shape == (60, 80)  # bords vides retirés
        assert np.isfinite(a).all()
        sky = WCS(header).wcs_world2pix([[202.47, 47.2]], 1)[0]
        assert sky == pytest.approx([40 - 5, 40 - 10], abs=1e-3)
        assert all(span for url, _, span in network if url.startswith(archives.MAST_FILE))


def test_annuler_ne_laisse_rien(network, tmp_path):
    s = next(s for s in archives.search(archives.resolve("M51"), "lco") if s["files"] >= 9)
    job = Job("t", "t")
    report = job.report

    def stop(progress, code, **params):
        if params.get("done", 0) >= 3:
            job.cancel()
        report(progress, code, **params)

    job.report = stop
    with pytest.raises(Cancelled):
        archives.download(s, None, 12, tmp_path / "x", job)
    assert not (tmp_path / "x").exists()


def test_limites(network, tmp_path, monkeypatch):
    s = archives.search(archives.resolve("M51"), "lco")[0]
    monkeypatch.setattr(archives, "MAX_TOTAL", 10)
    with pytest.raises(UserError, match="archive_too_big"):
        archives.download(s, None, 12, tmp_path / "x", Job("t", "t"))
    monkeypatch.undo()
    with pytest.raises(UserError, match="invalid"):
        archives.plan(s, ["inconnu"], 5)
    monkeypatch.setattr(archives.shutil, "disk_usage",
                        lambda p: type("Disk", (), {"free": 1000})())
    with pytest.raises(UserError, match="disk_full"):
        archives.check_disk(tmp_path, 10)


def test_fichier_hostile(network, tmp_path):
    with pytest.raises(ValueError):
        archives.check_image({"NAXIS1": 10**6, "NAXIS2": 10**6})
    assert archives.file_name("../../x", "/etc/passwd\0") == "x_etc-passwd.fits"
    with pytest.raises(ValueError):
        archives.shrink(b"GIF89a")


# --------------------------------------------------------------- sécurité

@pytest.mark.parametrize("url", [
    "http://mast.stsci.edu/x", "https://mast.stsci.edu.pirate.example/x", "https://127.0.0.1/x",
    "https://moi@mast.stsci.edu/x", "https://mast.stsci.edu:8080/x", "file:///etc/passwd", "",
    "https://autre.s3.us-west-2.amazonaws.com/x"])
def test_adresses_refusees(url):
    assert not archives.allowed(url)
    with pytest.raises(UserError, match="archive_unreachable"):
        archives.connect(url)


def test_redirection_verifiee():
    import urllib.request

    handler = archives._Redirects()
    request = urllib.request.Request("https://mast.stsci.edu/x")
    with pytest.raises(UserError):
        handler.redirect_request(request, None, 302, "", {}, "http://127.0.0.1/admin")
    assert handler.redirect_request(request, None, 302, "", {}, "https://mast.stsci.edu/y")


def test_apercu_seulement_par_numero(network, client):
    for number in ("inconnu", "https:%2F%2Fmast.stsci.edu%2Fx"):
        assert client.get(f"/api/archives/preview/{number}").status_code in (400, 404)
    assert not network


def test_suggestions_connues():
    assert len(archives.suggestions()) == len(archives.SUGGESTIONS)
