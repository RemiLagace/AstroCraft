"""Téléchargement du catalogue d'étoiles, et sa place dans le calcul d'un projet."""

import hashlib
import io
import shutil
import time

import fakesky
import numpy as np
import pytest
import synth
from astropy.io import fits
from conftest import job, make_project
from fastapi.testclient import TestClient

from astrocraft import archives, catalogue, pipeline, recipefile, server, skymap
from astrocraft.errors import UserError
from astrocraft.jobs import Cancelled, Job
from astrocraft.project import Project

RA, DEC, SCALE = 40.0, 61.0, 3.0
W, H = 700, 520


# --------------------------------------------------------------- téléchargement

class Mirror:
    """Serveur qui coupe la connexion après `cut` octets, comme SourceForge."""

    def __init__(self, data: bytes, cut: int, resume=True):
        self.data, self.cut, self.resume, self.asked = data, cut, resume, []

    def __call__(self, url, data=None, span=None, timeout=30):
        assert archives.allowed(url)
        self.asked.append(span[0])
        start = span[0] if self.resume else 0
        answer = io.BytesIO(self.data[start : start + self.cut])
        answer.status = 206 if self.resume else 200
        return answer


@pytest.fixture
def mirror(monkeypatch):
    def install(cut=400_000, resume=True, sha=None):
        data = np.random.default_rng(1).bytes(1_000_000)
        monkeypatch.setattr(catalogue, "SIZE", len(data))
        monkeypatch.setattr(catalogue, "SHA256", sha or hashlib.sha256(data).hexdigest())
        monkeypatch.setattr(catalogue, "_wait", lambda job, seconds: job.check())
        made = Mirror(data, cut, resume)
        monkeypatch.setattr(archives, "connect", made)
        return made
    return install


def test_une_connexion_coupee_reprend(mirror):
    server_ = mirror()
    assert catalogue.status() == {"ready": False, "bytes": 1_000_000, "received": 0,
                                  "method": "shape"}
    assert catalogue.download(job())["ready"]
    assert server_.asked == [0, 400_000, 800_000]
    assert skymap.path().read_bytes() == server_.data


def test_annule_puis_repris(mirror):
    server_ = mirror()
    stopped = Job("catalogue", "")
    first = stopped.report

    def report(progress, code, **params):
        first(progress, code, **params)
        if params.get("size", 0) >= 0.5:
            stopped.cancel()

    stopped.report = report
    with pytest.raises(Cancelled):
        catalogue.download(stopped)
    received = catalogue.status()["received"]
    assert 0 < received < 1_000_000 and not catalogue.ready()
    server_.asked.clear()
    catalogue.download(job())
    assert server_.asked[0] == received
    assert skymap.path().read_bytes() == server_.data


def test_serveur_qui_ne_sait_pas_reprendre(mirror):
    server_ = mirror(cut=2_000_000, resume=False)
    part = skymap.path().with_suffix(".part")
    part.parent.mkdir(parents=True)
    part.write_bytes(b"x" * 300_000)
    catalogue.download(job())
    assert skymap.path().read_bytes() == server_.data


def test_fichier_abime_ou_serveur_muet(mirror):
    mirror(sha="0" * 64)
    with pytest.raises(UserError, match="catalogue_damaged"):
        catalogue.download(job())
    assert catalogue.status()["received"] == 0
    mirror(cut=0)
    with pytest.raises(UserError, match="archive_unreachable"):
        catalogue.download(job())


def test_miroirs_permis():
    assert archives.allowed(catalogue.URL)
    assert archives.allowed("https://master.dl.sourceforge.net/project/x.zip?viasf=1")
    for url in ("http://master.dl.sourceforge.net/x", "https://dl.sourceforge.net.pirate.example/x",
                "https://pirate-dl.sourceforge.net/x", "https://sourceforge.net/x"):
        assert not archives.allowed(url)


# --------------------------------------------------------------- dans un projet

def shoot(folder, known, **header):
    for path in synth.lights(folder, known[:, :3], 4, "Ha", width=W, height=H):
        with fits.open(path, mode="update") as hdus:
            hdus[0].header.update(header)


@pytest.fixture(scope="module")
def built(tmp_path_factory):
    """Projet empilé avec le catalogue ; chaque test en reçoit une copie."""
    root = tmp_path_factory.mktemp("catalogue")
    with pytest.MonkeyPatch.context() as patch:
        patch.setenv("ASTROCRAFT_HOME", str(root / "home"))
        some = fakesky.stars(RA, DEC, 1.2, 5000)
        fakesky.catalogue(some)
        shoot(root / "raw", fakesky.seen(some, RA, DEC, W, H, SCALE, 33), RA=RA, DEC=DEC)
        project = make_project(root / "raw")
        pipeline.build(project, job())
    skymap.forget()
    return root / "home"


@pytest.fixture
def project(built, astrocraft_home):
    shutil.copytree(built, astrocraft_home)
    skymap.forget()
    return Project(astrocraft_home / "projets" / "p")


def test_le_catalogue_sert_d_emblee(project):
    assert project.data["built"][0]["stars"] == "catalogue"
    state = server.describe(project)
    assert state["built"][0]["stars"] == "catalogue" and state["heavy"]["ready"]
    assert catalogue.status()["method"] == "catalogue"


def test_changer_de_methode_ne_refait_que_le_retrait(project, monkeypatch):
    names, original = [], pipeline.write_fits

    def spy(path, data, **keys):
        names.append(path.name)
        original(path, data, **keys)

    monkeypatch.setattr(pipeline, "write_fits", spy)
    server.change_settings(star_method="shape")
    assert not server.describe(project)["heavy"]["ready"]
    assert pipeline.build(project, job())["built"][0]["stars"] == "shape"
    assert len(names) == 1 and names[0].startswith("starless-")
    server.change_settings(star_method="catalogue")  # revenir retrouve l'ancien résultat
    assert pipeline.build(project, job())["built"][0]["stars"] == "catalogue"
    assert len(names) == 1


def test_sans_catalogue_ou_sans_position(project, tmp_path):
    catalogue.remove()
    server.change_settings(star_method="catalogue")  # voulu, mais pas là : ancienne méthode
    assert catalogue.status()["method"] == "shape"
    assert pipeline.build(project, job())["built"][0]["stars"] == "shape"
    some = fakesky.stars(RA, DEC, 1.2, 5000)
    fakesky.catalogue(some)
    shoot(tmp_path / "raw", fakesky.seen(some, RA, DEC, W, H, SCALE), OBJECT="inconnu")
    lost = make_project(tmp_path / "raw", "q")
    assert pipeline.build(lost, job())["built"][0]["stars"] == "unsolved"
    assert pipeline.build(lost, job())["built"][0]["stars"] == "unsolved"  # relu dans le cache


def test_la_recette_dit_si_l_image_sera_la_meme(project):
    """Une recette faite avec le catalogue donne une autre image sans lui, et inversement."""
    with_it = recipefile.dumps(recipefile.build(project))
    server.change_settings(star_method="shape")
    without = recipefile.dumps(recipefile.build(project))
    assert recipefile.load(without)["same_algorithms"]
    assert not recipefile.load(with_it)["same_algorithms"]
    server.change_settings(star_method="catalogue")
    assert recipefile.load(with_it)["same_algorithms"]
    assert not recipefile.load(without)["same_algorithms"]


def wait(client):
    for _ in range(200):
        found = client.get("/api/job").json()
        if found["state"] != "running":
            return found
        time.sleep(0.02)
    raise AssertionError("tâche sans fin")


def test_routes(mirror):
    """Télécharger le catalogue choisit la nouvelle méthode ; l'effacer revient à l'ancienne."""
    mirror()
    with TestClient(server.app, base_url="http://127.0.0.1") as client:
        put = {"star_method": "shape"}
        assert client.put("/api/settings", json=put).json()["star_method"] == "shape"
        before = client.get("/api/catalogue").json()
        assert before == {"ready": False, "bytes": 1_000_000, "received": 0, "method": "shape"}
        assert client.post("/api/catalogue", json={}).json()["kind"] == "catalogue"
        assert wait(client)["state"] == "done"
        after = client.get("/api/catalogue").json()
        assert after["ready"] and after["method"] == "catalogue"
        assert client.get("/api/settings").json()["star_method"] == "catalogue"
        assert client.request("DELETE", "/api/catalogue", json={}).json()["method"] == "shape"
        assert client.put("/api/settings", json={"star_method": "x"}).status_code == 422
