"""Le moteur Rust répond comme le serveur Python : mêmes routes, mêmes champs, mêmes images.

Une même série de photos passe par les deux. Ignoré sans `cargo`.
"""

import ctypes
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

import cv2
import fakesky
import numpy as np
import pytest
import synth
from fakesmb import FakeShare, telescope
from fastapi.testclient import TestClient

from astrocraft import APP, server, stars
from astrocraft.fitsio import FitsImage

RUST = Path(__file__).parents[1] / "rust"
LOCALES = APP / "locales"


class Answer(ctypes.Structure):
    _fields_ = [("status", ctypes.c_int32), ("type", ctypes.c_char_p),
                ("data", ctypes.POINTER(ctypes.c_uint8)), ("size", ctypes.c_size_t),
                ("headers", ctypes.c_char_p), ("own", ctypes.c_void_p)]


class Engine:
    """Le moteur, appelé comme le fait l'interface Qt."""

    def __init__(self, library: Path, home: Path):
        self.lib = ctypes.CDLL(str(library))
        self.lib.ac_request.restype = ctypes.POINTER(Answer)
        self.lib.ac_request.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_char_p,
                                        ctypes.c_size_t]
        self.lib.ac_start(str(home).encode(), str(LOCALES).encode())

    def ask(self, method, path, body=None):
        data = body if isinstance(body, bytes) else b"" if body is None else json.dumps(
            body).encode()
        raw = self.lib.ac_request(method.encode(), f"/api/{path}".encode(), data, len(data))
        a = raw.contents
        out = a.status, a.type.decode(), ctypes.string_at(a.data, a.size), json.loads(a.headers)
        self.lib.ac_free(raw)
        return out


class Server:
    """Le serveur Python, appelé comme le fait le navigateur."""

    def __init__(self):
        self.client = TestClient(server.app, base_url="http://127.0.0.1")

    def ask(self, method, path, body=None):
        kind = "application/octet-stream" if isinstance(body, bytes) else "application/json"
        data = body if isinstance(body, bytes) else json.dumps(body or {})
        r = self.client.request(method, f"/api/{path}", content=None if method == "GET" else data,
                                headers={"content-type": kind})
        return r.status_code, r.headers["content-type"], r.content, r.headers


def value(answer):
    assert answer[0] == 200, answer[2]
    return json.loads(answer[2])


def wait(side):
    for _ in range(1200):
        job = value(side.ask("GET", "job"))
        if job["state"] != "running":
            assert job["state"] == "done", job
            return job
        time.sleep(0.05)
    raise AssertionError("tâche sans fin")


def shape(v, path=""):
    """Champs et sortes de valeurs, sans les valeurs elles-mêmes."""
    if isinstance(v, dict):
        return {k: shape(x, f"{path}.{k}") for k, x in sorted(v.items())}
    if isinstance(v, list):
        return [shape(v[0], path)] if v else []
    return "nombre" if isinstance(v, (int, float)) and not isinstance(v, bool) else type(v).__name__


@pytest.fixture(scope="module")
def library():
    if not shutil.which("cargo"):
        pytest.skip("cargo absent")
    subprocess.run(["cargo", "build", "--quiet", "-p", "astrocraft-bridge"], cwd=RUST, check=True)
    name = {"win32": "astrocraft_engine.dll", "darwin": "libastrocraft_engine.dylib"}.get(
        sys.platform, "libastrocraft_engine.so")
    folder = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=RUST,
                            check=True, capture_output=True, text=True)
    return Path(json.loads(folder.stdout)["target_directory"]) / "debug" / name


@pytest.fixture(scope="module")
def photos(tmp_path_factory):
    """Deux filtres, une trace, un nuage, une pose floue, un pixel mort, darks et flats."""
    folder = tmp_path_factory.mktemp("photos")
    sky = synth.field(count=200)
    rng = np.random.default_rng(5)
    x, y = np.meshgrid(np.arange(synth.W), np.arange(synth.H))
    flat = np.float32(1 - 0.3 * np.hypot(x / synth.W - 0.5, y / synth.H - 0.5))
    dark = np.float32(0.01 + 0.004 * (x > 400))
    for i in range(4):
        noise = rng.normal(0, 0.002, (2, *flat.shape))
        synth.write(folder / f"dark_{i}.fit", dark + noise[0], EXPTIME=60.0, IMAGETYP="Dark")
        synth.write(folder / f"bias_{i}.fit", 0.004 + noise[1], EXPTIME=0.0, IMAGETYP="Bias")
        for name in ("Ha", "OIII"):
            synth.write(folder / f"flat_{name}_{i}.fit", 0.5 * flat * (1 + 0.05 * i) + noise[1],
                        EXPTIME=1.0, IMAGETYP="Flat", FILTER=name)
    for name, seed in (("Ha", 0), ("OIII", 50)):
        for i in range(7):
            matrix = synth.transform(dx=3.2 * i, dy=-2.1 * i, degrees=0.3 * i)
            fwhm = 7.0 if name == "Ha" and i == 6 else 3.5
            a = synth.frame(sky, matrix, seed=seed + i, fwhm=fwhm) + synth.nebula(peak=0.03)
            if name == "Ha" and i == 2:
                along = np.arange(60, 560)
                for k in range(-1, 2):
                    a[np.int32(80 + 0.6 * along) + k, along] += 0.02
            if name == "OIII" and i == 5:  # le tiers gauche passe sous un nuage
                part = np.clip((230 - x) / 40, 0, 1)
                a = synth.SKY + (a - synth.SKY) * (1 - 0.6 * part) + 0.02 * part
            a = a * flat + dark
            a[200, 300] = 0.9
            a[int(rng.integers(50, 450)), int(rng.integers(50, 590))] += 0.5
            synth.write(folder / f"{name}_{i}.fit", a, FILTER=name, EXPTIME=60.0, IMAGETYP="Light",
                        **{"DATE-OBS": f"2026-01-01T0{i}:00:00"})
    return folder


@pytest.fixture(scope="module")
def pair(library, photos, tmp_path_factory):
    """Le même projet, empilé des deux côtés."""
    patch = pytest.MonkeyPatch()
    root = tmp_path_factory.mktemp("cotes")
    patch.setenv("ASTROCRAFT_HOME", str(root / "python"))
    old, server.store = server.store, server.ProjectStore()
    sides = [Server(), Engine(library, root / "rust")]
    for side in sides:
        made = value(side.ask("POST", "projects", {"name": "Été 1"}))
        assert made["id"] == "Ete-1"
        value(side.ask("POST", "projects/Ete-1/folders", {"path": str(photos)}))
        wait(side)
        value(side.ask("POST", "projects/Ete-1/build"))
        wait(side)
    yield sides, root
    sides[1].lib.ac_stop()
    server.store = old
    patch.undo()


@pytest.fixture(autouse=True)
def same_home(request, monkeypatch):
    """`conftest` change de dossier à chaque test : ici, le projet est gardé d'un test à l'autre."""
    _, root = request.getfixturevalue("pair")
    monkeypatch.setenv("ASTROCRAFT_HOME", str(root / "python"))


ROUTES = [
    "info", "settings", "projects", "projects/Ete-1", "projects/Ete-1/frames",
    "projects/Ete-1/pixels", "projects/Ete-1/trails", "projects/Ete-1/clouds",
    "projects/Ete-1/exports", "projects/Ete-1/recipe", "archives/sources", "rig", "targets", "job",
    "catalogue",
]


@pytest.mark.parametrize("route", ROUTES)
def test_memes_champs(pair, route):
    python, rust = (value(side.ask("GET", route)) for side in pair[0])
    assert shape(rust) == shape(python)


def test_meme_projet(pair):
    python, rust = (value(side.ask("GET", "projects/Ete-1")) for side in pair[0])
    for key in ("name", "folders", "picky", "rejection", "pixels", "trails", "clouds", "recipe",
                "ignored", "counts", "filters", "palettes", "mix", "mixes", "steps", "styles"):
        assert rust[key] == python[key], key
    assert rust["heavy"]["ready"] and python["heavy"]["ready"]
    for a, b in zip(rust["built"], python["built"], strict=True):
        assert (a["filter"], a["count"], a["trails"]) == (b["filter"], b["count"], b["trails"])
        assert a["coverage"] == pytest.approx(b["coverage"], abs=0.01)


def test_memes_photos(pair):
    python, rust = (value(side.ask("GET", "projects/Ete-1/frames")) for side in pair[0])
    assert [(f["id"], f["keep"], f["problems"]) for f in rust] == [
        (f["id"], f["keep"], f["problems"]) for f in python]


def test_memes_piles(pair):
    """L'écart entre les deux moteurs reste bien plus petit que le bruit."""
    root = pair[1]
    built = [json.loads((root / side / "projets/Ete-1/project.json").read_text("utf-8"))["built"]
             for side in ("python", "rust")]

    def read(side, name):
        with FitsImage(root / side / "projets/Ete-1/cache" / name) as im:
            return im.read()

    for a, b in zip(*built, strict=True):
        inside = np.s_[30:-30, 30:-30]
        full = read("rust", b["full"])
        noise = stars.pixel_noise(full)
        for kind in ("stack", "full"):
            gap = (read("python", a[kind]) - read("rust", b[kind]))[inside]
            assert np.median(np.abs(gap)) < 0.1 * noise, (a["filter"], kind)
        # Étoiles retirées de la même image : même niveau, une fois le grain lissé, et même grain
        # si Python se sert du moteur natif
        gap = (stars.remove_stars(full, f"{a['filter']}/0") - read("rust", b["starless"]))[inside]
        if stars.native:
            assert np.percentile(np.abs(gap), 90) < 0.1 * noise, a["filter"]
        gap = np.abs(cv2.GaussianBlur(gap, (0, 0), 6))
        assert np.median(gap) < 0.1 * noise and np.percentile(gap, 99) < noise, a["filter"]


def test_meme_image_avec_peu_de_memoire(pair, photos, monkeypatch):
    """La mémoire libre change d'un moment à l'autre sur un téléphone : l'image, jamais."""
    (_, engine), root = pair
    images = []
    for mega in ("4000", "1"):
        monkeypatch.setenv("ASTROCRAFT_MEMORY_MB", mega)
        name = value(engine.ask("POST", "projects", {"name": f"memoire {mega}"}))["id"]
        value(engine.ask("POST", f"projects/{name}/folders", {"path": str(photos)}))
        wait(engine)
        value(engine.ask("POST", f"projects/{name}/build"))
        wait(engine)
        folder = root / "rust/projets" / name
        built = json.loads((folder / "project.json").read_text("utf-8"))["built"]
        images.append({(b["filter"], kind): (folder / "cache" / b[kind]).read_bytes()
                       for b in built for kind in ("stack", "full", "starless")})
    assert images[0].keys() == images[1].keys() and len(images[0]) == 6
    assert [k for k in images[0] if images[0][k] != images[1][k]] == []


def test_pixels_morts_et_autres_filtres(pair, tmp_path):
    """Ils se cherchent dans tous les filtres : une pile n'est refaite que s'ils ont changé."""
    sky = synth.field(count=60)
    for name, seed in (("Ha", 0), ("OIII", 20), ("SII", 40)):
        for i in range(6):
            a = synth.frame(sky, synth.transform(dx=1.5 * i), seed=seed + i)
            a[120, 200] = 0.25  # mort partout
            if name == "Ha":
                a[300, 400] = 0.25  # semble mort tant qu'il n'y a que ces photos
            synth.write(tmp_path / name / f"{i}.fit", a, FILTER=name, EXPTIME=60.0,
                        IMAGETYP="Light")
    for side in pair[0]:
        def ask(method, path, body=None, side=side):
            return value(side.ask(method, path, body))

        name, seen = ask("POST", "projects", {"name": "morts"})["id"], []
        for folder in ("Ha", "OIII", "SII"):
            ask("POST", f"projects/{name}/folders", {"path": str(tmp_path / folder)})
            wait(side)
            assert not ask("GET", f"projects/{name}")["heavy"]["ready"]
            ask("POST", f"projects/{name}/build")
            reused = wait(side)["result"]["reused"]
            now = ask("GET", f"projects/{name}")
            assert now["heavy"]["ready"]
            seen.append((ask("GET", f"projects/{name}/pixels")["total"]["dead"], reused))
        assert seen == [(2, []), (1, []), (1, ["Ha", "OIII"])]


def test_vitesse_d_abord(pair):
    """Éteinte au départ. Allumée, seule la netteté est à refaire, et la recette le dit."""
    for side in pair[0]:
        def ask(method, path, body=None, side=side):
            return value(side.ask(method, path, body))

        assert ask("GET", "settings")["fast"] is False
        note = json.dumps(ask("GET", "projects/Ete-1/recipe")).encode()
        assert "fast" not in json.loads(note)["algorithms"]
        assert ask("PUT", "settings", {"fast": True})["fast"] is True
        assert side.ask("PUT", "settings", {"fast": "x"})[0] >= 400
        try:
            assert not ask("GET", "projects/Ete-1")["heavy"]["ready"]
            ask("POST", "projects/Ete-1/build")
            wait(side)
            assert ask("GET", "projects/Ete-1")["heavy"]["ready"]
            marked = json.dumps(ask("GET", "projects/Ete-1/recipe")).encode()
            assert json.loads(marked)["algorithms"]["fast"] is True
            for recipe in (note, marked):  # ici, rien ne se refait à l'identique
                opened = ask("POST", "recipes/open", recipe)
                assert opened["fast"] and not opened["same_algorithms"]
        finally:
            ask("PUT", "settings", {"fast": False})
        assert ask("GET", "projects/Ete-1")["heavy"]["ready"]  # l'ancien résultat est encore là
        ask("POST", "projects/Ete-1/build")
        wait(side)
        opened = ask("POST", "recipes/open", note)
        assert opened["same_algorithms"] and not opened["fast"]
        opened = ask("POST", "recipes/open", marked)
        assert opened["fast"] and not opened["same_algorithms"]


@pytest.fixture
def sky(pair, tmp_path):
    """Un projet dont le ciel est connu, avec le catalogue des deux côtés, le temps d'un test."""
    sides, root = pair
    some = fakesky.stars(40.0, 61.0, 1.2, 5000)
    for home in ("python", "rust"):
        fakesky.catalogue(some, root / home / "catalogue" / "g18.zip")
    seen = fakesky.seen(some, 40.0, 61.0, 700, 520, 3.0, 33)
    yy, xx = np.mgrid[0:520, 0:700]
    galaxy = 0.03 * np.exp(-np.hypot((xx - 350) / 5, (yy - 260) / 3))
    for i in range(4):
        image = synth.frame(seen, synth.transform(dx=2.0 * i), width=700, height=520, seed=i)
        synth.write(tmp_path / f"Ha_{i}.fit", image + np.roll(galaxy, -2 * i, 1), FILTER="Ha",
                    EXPTIME=60.0, IMAGETYP="Light", RA=40.02, DEC=61.01, FOCALLEN=200.0,
                    XPIXSZ=2.9)
    yield tmp_path, some
    for side in sides:
        assert not value(side.ask("DELETE", "catalogue"))["ready"]
        value(side.ask("PUT", "settings", {"star_method": None}))


def test_meme_ciel(pair, sky):
    """Mêmes étoiles reconnues, mêmes étoiles retirées, et la galaxie reste."""
    sides, root = pair
    notes, images = [], []
    for side, home in zip(sides, ("python", "rust"), strict=True):
        value(side.ask("POST", "projects", {"name": "ciel"}))
        assert value(side.ask("GET", "catalogue"))["method"] == "catalogue"
        value(side.ask("POST", "projects/ciel/folders", {"path": str(sky[0])}))
        wait(side)
        value(side.ask("POST", "projects/ciel/build"))
        assert wait(side)["result"]["built"][0]["stars"] == "catalogue"
        folder = root / home / "projets/ciel"
        built = json.loads((folder / "project.json").read_text("utf-8"))["built"][0]
        starless = folder / "cache" / built["starless"]
        notes.append(json.loads(starless.with_suffix(".json").read_text("utf-8")))
        with FitsImage(folder / "cache" / built["full"]) as full, FitsImage(starless) as bare:
            images.append((full.read(), bare.read()))
        assert "sky" in value(side.ask("GET", "projects/ciel/recipe"))["algorithms"]
        value(side.ask("PUT", "settings", {"star_method": "shape"}))
        assert value(side.ask("GET", "catalogue"))["method"] == "shape"
        assert side.ask("PUT", "settings", {"star_method": "x"})[0] >= 400
        assert "sky" not in value(side.ask("GET", "projects/ciel/recipe"))["algorithms"]
        old = value(side.ask("GET", "projects/ciel"))
        assert [f["starless"] for f in old["heavy"]["filters"]] == [False]
        assert [f["optics"] for f in old["heavy"]["filters"]] == [True]
    a, b = notes
    assert abs(a["pairs"] - b["pairs"]) <= 0.02 * a["pairs"]
    assert [a[k] for k in ("error", "ra", "dec", "scale")] == pytest.approx(
        [b[k] for k in ("error", "ra", "dec", "scale")], rel=1e-3, abs=2e-3)
    noise = stars.pixel_noise(images[0][0])
    python, rust = images[0][1], images[1][1]
    gap = np.abs(cv2.GaussianBlur(python - rust, (0, 0), 6))[30:-30, 30:-30]
    assert np.median(gap) < 0.1 * noise and np.percentile(gap, 99) < noise
    for full, bare in images:
        assert np.abs((full - bare)[256:265, 346:355]).max() == 0


def test_memes_defauts(pair):
    """Mêmes pixels, même trace et même nuage signalés à l'utilisateur."""
    for what in ("pixels", "trails", "clouds"):
        a, b = (value(side.ask("GET", f"projects/Ete-1/{what}")) for side in pair[0])
        assert a["choice"] == b["choice"]
        if what == "pixels":
            assert (a["total"], a["dead"]) == (b["total"], b["dead"])
            assert a["isolated"] == b["isolated"]
        elif what == "trails":
            assert len(a["trails"]) == len(b["trails"]) >= 1
            gap = np.subtract(a["trails"][0]["line"], b["trails"][0]["line"])
            assert a["photos"] == b["photos"] and np.abs(gap).max() <= 2
        else:
            assert [c["name"] for c in b["clouds"]] == ["OIII_5.fit"]
            for x, y in zip(a["clouds"], b["clouds"], strict=True):
                cells = [np.array([list(row) for row in c["zones"]]) for c in (x, y)]
                assert np.mean(cells[0] != cells[1]) < 0.02
                assert x["veil"] == pytest.approx(y["veil"], abs=0.02)


def images(pair):
    streak = value(pair[0][0].ask("GET", "projects/Ete-1/trails"))["trails"][0]
    line = "&".join(f"{k}={v}" for k, v in zip(("x0", "y0", "x1", "y1"), streak["line"],
                                              strict=True))
    frame = value(pair[0][0].ask("GET", "projects/Ete-1/frames"))[0]["id"]
    cloud = value(pair[0][0].ask("GET", "projects/Ete-1/clouds"))["clouds"][0]["photo"]
    return [
        ("GET", f"frames/{frame}/image?width=300", None),
        ("GET", "coverage/Ha", None),
        ("GET", "calibration/Ha", None),
        ("GET", f"clouds/{cloud}/zoom", None),
        ("GET", "pixels/photo", None),
        ("GET", "pixels/zoom?x=300&y=200", None),
        ("GET", f"trails/{streak['photo']}/photo", None),
        ("GET", f"trails/{streak['photo']}/zoom?{line}", None),
        ("POST", "preview", {"recipe": {}}),
        ("POST", "preview", {"recipe": {"palette": "HOO"}, "view": "light"}),
        ("POST", "preview", {"recipe": {"gradient": 5}, "view": "glow"}),
        ("POST", "loupe", {"recipe": {}, "view": "optics", "x": 0.4, "y": 0.6,
                           "width": 300, "height": 200}),
    ]


def test_memes_images(pair):
    for method, path, body in images(pair):
        shown = []
        for side in pair[0]:
            status, kind, data, headers = side.ask(method, f"projects/Ete-1/{path}", body)
            assert status == 200, (path, data)
            image = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
            # Le grain ajouté sous les étoiles est tiré au hasard : on compare sans lui
            shown.append((kind, image.shape, cv2.GaussianBlur(np.float32(image), (0, 0), 3),
                          [float(v) for k in ("X-Size", "X-Place", "X-Auto") if k in headers
                           for v in headers[k].split(",")]))
        a, b = shown
        assert a[:2] == b[:2] and a[3] == pytest.approx(b[3], abs=1e-5), path
        assert np.abs(a[2] - b[2]).mean() < 2.5, path


def test_export_et_recette(pair):
    for side in pair[0]:
        value(side.ask("POST", "projects/Ete-1/export", {"formats": ["share", "png", "tiff"]}))
        kinds = [f["kind"] for f in wait(side)["result"]]
        assert kinds == ["share", "png", "tiff", "recipe"]
    notes = [value(side.ask("GET", "projects/Ete-1/exports/Ete-1-1.json")) for side in pair[0]]
    assert notes[0]["develop"] == notes[1]["develop"] and notes[0]["inputs"] == notes[1]["inputs"]
    # Une image exportée par l'un s'ouvre dans l'autre
    for source, other in (pair[0], pair[0][::-1]):
        data = source.ask("GET", "projects/Ete-1/exports/Ete-1-1.png")[2]
        opened = value(other.ask("POST", "recipes/open", data))
        assert opened["same_algorithms"] and opened["project"]["wanted"]["total"] == 29


def test_memes_photos_du_telescope(pair, tmp_path):
    """Lues puis copiées par les deux moteurs, d'un même faux télescope."""
    scope = FakeShare(telescope(tmp_path / "modele"))
    sent = [f"MyWorks\\M 31_sub\\Light_M 31_10.0s_IRCUT_2026122{i}.fit" for i in range(3)]
    scope.denied.add(sent[1])
    copies, answers = [], []
    try:
        for side in pair[0]:
            found = value(side.ask("POST", "gallery", {"host": f"http://{scope.host}/"}))
            m31 = next(s for s in found["sets"] if s["name"] == "M 31")
            image = side.ask("GET", f"gallery/preview/{m31['id']}")
            assert image[1:3] == ("image/jpeg", b"\xff\xd8\xff petite pile")
            project = value(side.ask("POST", "projects", {"name": "M 31"}))
            scope.cut_after = 2  # le Wi-Fi flanche une fois
            value(side.ask("POST", f"projects/{project['id']}/gallery", {"set": m31["id"]}))
            result = wait(side)["result"]
            folder = Path(result.pop("folder"))
            assert value(side.ask("GET", f"projects/{project['id']}"))["folders"] == [str(folder)]
            copies.append({str(p.relative_to(folder)): (p.read_bytes(), round(p.stat().st_mtime))
                           for p in folder.rglob("*") if p.is_file()})
            refused = [side.ask("POST", *a) for a in (
                ("gallery", {"host": "127.0.0.1:1"}), ("gallery", {"host": "a b"}),
                (f"projects/{project['id']}/gallery", {"set": "rien"}),
                (f"projects/{project['id']}/gallery", {"set": m31["id"], "kinds": []}))]
            for s in found["sets"]:
                assert len(s.pop("id")) == 16
            answers.append((found, result, [(r[0], json.loads(r[2])) for r in refused]))
    finally:
        scope.close()
    assert answers[0] == answers[1] and copies[0] == copies[1]
    assert answers[0][1] == {"files": 4, "failed": 1, "frames": 3} and len(copies[0]) == 4
    assert not scope.writes


def test_memes_refus(pair):
    asked = [
        ("GET", "projects/rien", None), ("GET", "projects/Ete-1/frames/rien/image", None),
        ("GET", "projects/Ete-1/coverage/rien", None), ("GET", "browse?path=/dossier/absent", None),
        ("GET", "projects/Ete-1/exports/..%2Fproject.json", None),
        ("PATCH", "projects/Ete-1", {"picky": "rien"}),
        ("POST", "projects/Ete-1/folders", {"path": "relatif"}),
        ("POST", "projects/Ete-1/export", {"formats": []}),
        ("POST", "recipes/open", b"rien"), ("POST", "rig/goto", {"target": "M42"}),
        ("POST", "rig/session", {"project": "rien", "target": "M42", "plan": [{}]}),
    ]
    for method, path, body in asked:
        python, rust = (side.ask(method, path, body) for side in pair[0])
        assert (rust[0], json.loads(rust[2])) == (python[0], json.loads(python[2])), path


def test_un_reglage_ne_recalcule_que_la_suite(pair):
    rust = pair[0][1]
    value(rust.ask("PATCH", "projects/Ete-1", {"recipe": {"optics": 20}}))
    heavy = value(rust.ask("GET", "projects/Ete-1"))["heavy"]
    assert [(f["stack"], f["optics"]) for f in heavy["filters"]] == [(True, False)] * 2
    value(rust.ask("PATCH", "projects/Ete-1", {"recipe": {}}))
    assert value(rust.ask("GET", "projects/Ete-1"))["heavy"]["ready"]
