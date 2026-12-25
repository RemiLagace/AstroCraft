"""« Embellir » en Rust (rust/develop) doit rendre la même image que develop.py.

Construire d'abord le programme d'essai, dans rust/ :
    cargo build --release -p astrocraft-develop --example render
"""

import io
import json
import os
import shutil
import subprocess
from pathlib import Path

import cv2
import numpy as np
import pytest
import synth
import tifffile
from conftest import job, software

from astrocraft import develop, recipefile
from astrocraft.errors import UserError
from astrocraft.project import ProjectStore

TARGET = os.environ.get("CARGO_TARGET_DIR", Path(__file__).parents[1] / "rust/target")
PROGRAM = Path(TARGET) / "release/examples" / ("render.exe" if os.name == "nt" else "render")
pytestmark = pytest.mark.skipif(not PROGRAM.is_file(), reason="programme Rust pas construit")

W, H = 1800, 1240  # assez grand pour un aperçu réduit de moitié


def stack(folder, name, channels, width, height) -> dict:
    """Une pile : pente du ciel, bord sombre, nébuleuse, étoiles et bruit, avec et sans étoiles."""
    rng = np.random.default_rng(len(name) * 100 + ord(name[-1]))
    planes = {"stack": [], "full": [], "starless": []}
    count = width * height // 6000
    stars = synth.field(seed=5, count=count, width=width, height=height, peaks=(0.004, 0.9))
    yy, xx = np.mgrid[0:height, 0:width]
    for c in range(channels):
        k = rng.uniform(0.4, 1.0)
        sky = 0.01 + 0.004 * k * xx / width + 0.002 * yy / height
        sky += k * synth.nebula(width, height, 0.05) + 0.01 * k * np.exp(
            -((xx - width * (0.2 + 0.2 * c)) ** 2 + (yy - height * 0.7) ** 2) / (0.1 * width) ** 2)
        sky[:, : width // 50] *= 0.6
        sky = sky + rng.normal(0, 0.0012, sky.shape)
        mine = stars.copy()
        mine[:, 2] *= rng.uniform(0.3, 1.0, len(stars))
        full = synth.add_stars(sky.copy(), mine, 3.2, beta=3)
        planes["starless"].append(sky)
        planes["full"].append(full)
        planes["stack"].append(cv2.GaussianBlur(full, (0, 0), 1.0) + rng.normal(0, 5e-4, sky.shape))
    out = {"filter": name, "count": 10, "exposure": 600.0, "margin": 7}
    for kind, images in planes.items():
        out[kind] = f"{kind}-{name}.fits"
        data = np.float32(images if channels == 3 else images[0])
        synth.write(folder / out[kind], data, roworder="BOTTOM-UP", floating=True)
    return out


SETS = {"gaz": ["SII", "Ha", "OIII"], "large": ["L", "R", "G", "B", "Ha"], "couleur": ["RGB"]}


@pytest.fixture(scope="module")
def projects(tmp_path_factory):
    """Projets déjà empilés : (piles, dossier, Developer en Python)."""
    out = {}
    for label, filters in SETS.items():
        folder = tmp_path_factory.mktemp(label)
        built = [stack(folder, f, 3 if f == "RGB" else 1, W, H) for f in filters]
        out[label] = built, folder, develop.Developer(built, folder)
    folder = tmp_path_factory.mktemp("petit")  # aperçu à l'échelle 1:1
    built = [stack(folder, f, 1, 700, 500) for f in ("Ha", "OIII")]
    out["petit"] = built, folder, develop.Developer(built, folder)
    return out


def ask(tmp_path, tasks, built=(), folder="", **more) -> list:
    """Réponses du programme Rust."""
    request = {"built": built, "folder": str(folder), "out": str(tmp_path), "tasks": tasks, **more}
    done = subprocess.run([PROGRAM], input=json.dumps(request), capture_output=True, text=True)
    assert done.returncode == 0, done.stderr[-2000:]
    return [a["result"] for a in json.loads(done.stdout)]


def pixels(path, answer, kind=np.uint8) -> np.ndarray:
    assert "error" not in answer, answer
    return np.fromfile(path, kind).reshape(answer["height"], answer["width"], 3)


def same(a, b, mean=0.01, rare=1e-4, unit=1.0) -> None:
    """Écarts en niveaux de 8 bits : presque aucun pixel ne diffère de plus d'un niveau.

    « Presque » : la réduction du bruit a un seuil net ; un pixel qui tombe pile dessus peut passer
    de l'autre côté pour un arrondi.
    """
    assert a.shape == b.shape
    gap = np.abs(a.astype(np.float32) - b.astype(np.float32)) / unit
    assert gap.mean() < mean, gap.mean()
    assert (gap > 1.01).mean() < rare, (gap.max(), (gap > 1.01).mean())


def to8(image) -> np.ndarray:
    return (image * 255 + 0.5).astype(np.uint8)


MIX = {"palette": "CUSTOM", "vivid": {"red": 60, "blue": -50, "cyan": 30}}
RECIPES = {
    "defaut": {},
    "sur_mesure": {"gradient": 4, "zones": [[0.55, 0.45, 0.15]]},
    "tout_protege": {"gradient": 4, "zones": [[0.5, 0.5, 1.0]]},
    "gradient_3": {"gradient": 3},
    "auto": {"gradient": 5},
    "sans_recadrage": {"autocrop": 0},
    "curseurs": {"brightness": 72, "denoise": 100, "detail": 90, "saturation": 90, "degreen": 15,
                 "red": 25, "green": -10, "blue": 5, "contrast": 85, "stars": 100,
                 "starcolour": 90},
    "zero": dict.fromkeys(
        ("brightness", "denoise", "detail", "saturation", "contrast", "stars"), 0),
    "sauts": {"off": ["gradient", "denoise", "detail", "colour", "tone", "stars"]},
    "cadre": {"mirror": 1, "angle": 90, "crop_left": 12, "crop_top": 5},
    "demi_tour": {"angle": 180, "crop_right": 30},
}


@pytest.mark.parametrize("label", [*SETS, "petit"])
def test_apercu_identique(projects, tmp_path, label):
    """Toutes les palettes, toutes les étapes, tous les réglages : même image, même cadre."""
    built, folder, dev = projects[label]
    palettes = develop.available_palettes(dev.filters)
    first = next(iter(dev.images))
    cases = [({"palette": p}, None) for p in palettes] + [(r, None) for r in RECIPES.values()]
    cases += [({}, view) for view in (*develop.HEAVY, *develop.STEPS)]
    cases += [({"palette": p}, develop.GLOW) for p in palettes]
    cases += [(RECIPES[k], develop.GLOW) for k in ("sur_mesure", "auto", "sauts", "cadre")]
    cases += [(MIX, None), ({**MIX, "mix": {n: [0.5, -0.2, 0.7] for n in dev.images}}, None)]
    cases += [({**MIX, "base": p, "mix": {first: [0.6, 0.4, 0.1]}}, None) for p in palettes]
    tasks = [{"kind": "preview", "name": str(i), "recipe": r, "view": v}
             for i, (r, v) in enumerate(cases)]
    for i, answer in enumerate(ask(tmp_path, tasks, built, folder)):
        image, info = dev.preview(*cases[i])
        same(to8(image), pixels(tmp_path / str(i), answer))
        assert answer["size"] == list(info["size"])
        assert answer["auto"] == info["auto"]
        np.testing.assert_allclose(answer["place"], info["place"], atol=2e-7)


def test_apercu_tourne(projects, tmp_path):
    """OpenCV arrondit la rotation au 1/32 de pixel dans ce cas : écart un peu plus grand."""
    built, folder, dev = projects["gaz"]
    recipe = {"angle": -17.5, "mirror": 1, "crop_bottom": 10}
    [answer] = ask(tmp_path, [{"kind": "preview", "name": "a", "recipe": recipe}], built, folder)
    same(to8(dev.preview(recipe)[0]), pixels(tmp_path / "a", answer), mean=0.3, rare=0.02)


def test_seul_le_necessaire_est_recalcule(projects, tmp_path):
    """Un réglage ne recalcule que son étape et les suivantes ; le cadre, rien."""
    built, folder, _ = projects["large"]
    recipes = [{}, {}, {"contrast": 60}, {"stars": 20}, {"angle": 12}, {"brightness": 60},
               {"zones": [[0.5, 0.5, 0.1]]}, {"mix": {"Ha": [1, 1, 1]}, "vivid": {"red": 20}}, {}]
    tasks = [{"kind": "preview", "name": "a", "recipe": r} for r in recipes]
    dev = develop.Developer(built, folder)
    found = [a["computed"] for a in ask(tmp_path, tasks, built, folder)]
    assert found == [dev.preview(r)[1]["computed"] for r in recipes]
    assert found[2] == ["tone", "stars"] and found[4] == [] and found[6] == []


@pytest.mark.parametrize("label", [*SETS, "petit"])
def test_loupe_identique(projects, tmp_path, label):
    """Zone 1:1, au centre, dans un coin, tournée, et à chaque étape."""
    built, folder, dev = projects[label]
    cases = [({}, 0.5, 0.45, None), ({}, 0, 1, None), ({"angle": 33, "mirror": 1}, 0.4, 0.6, None),
             ({"angle": -90}, 0.9, 0.1, None), (RECIPES["curseurs"], 0.5, 0.5, None),
             (RECIPES["sauts"], 0.5, 0.5, None)]
    cases += [({}, 0.5, 0.5, view) for view in (*develop.HEAVY, *develop.STEPS, develop.GLOW)]
    cases += [({**RECIPES["sur_mesure"], "angle": 33}, 0.4, 0.6, develop.GLOW)]
    tasks = [{"kind": "loupe", "name": str(i), "recipe": r, "x": x, "y": y, "view": v,
              "width": 400, "height": 300} for i, (r, x, y, v) in enumerate(cases)]
    for i, answer in enumerate(ask(tmp_path, tasks, built, folder)):
        r, x, y, view = cases[i]
        image = dev.loupe(r, x, y, 400, 300, view)
        same(to8(image), pixels(tmp_path / str(i), answer), rare=2e-4)


@pytest.mark.parametrize("label", [*SETS, "petit"])
def test_export_identique(projects, tmp_path, label):
    """Image finale en 16 bits, droite et tournée."""
    built, folder, dev = projects[label]
    recipes = [{}, {"angle": 11, "crop_left": 8}, {**RECIPES["curseurs"], "angle": 90, "mirror": 1}]
    tasks = [{"kind": "full", "name": str(i), "recipe": r} for i, r in enumerate(recipes)]
    for i, answer in enumerate(ask(tmp_path, tasks, built, folder)):
        image = dev.full(recipes[i], lambda p: None)
        same(image, pixels(tmp_path / str(i), answer, np.uint16), unit=257)


def test_apercu_et_export_ont_les_memes_couleurs(projects, tmp_path):
    """L'export réduit doit ressembler à l'aperçu, ciel et étoiles compris."""
    built, folder, dev = projects["large"]
    tasks = [{"kind": k, "name": k, "recipe": {}} for k in ("preview", "full")]
    small, full = ask(tmp_path, tasks, built, folder)
    small = pixels(tmp_path / "preview", small).astype(float)
    full = pixels(tmp_path / "full", full, np.uint16).astype(np.float32) / 257
    shrunk = cv2.resize(full, small.shape[1::-1], interpolation=cv2.INTER_AREA)
    assert np.abs((shrunk - small).mean(axis=(0, 1))).max() < 1


def decoded(data) -> np.ndarray:
    return cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)


def test_vignettes(projects, tmp_path):
    """Une image par palette et par étape, dans le même ordre."""
    built, folder, dev = projects["gaz"]
    tasks = [{"kind": k, "name": k, "recipe": {}, "width": 180} for k in ("samples", "steps")]
    for task, names in zip(tasks, ask(tmp_path, tasks, built, folder), strict=True):
        expected = getattr(dev, task["kind"])({}, 180)
        assert names == [name for name, _ in expected]
        for name, data in expected:
            mine = decoded((tmp_path / f"{task['kind']}.{name}.jpg").read_bytes())
            assert np.abs(mine.astype(float) - decoded(data)).mean() < 0.5, name


@pytest.fixture
def exported(projects, tmp_path):
    """Le même export, en Python et en Rust."""
    built, folder, _ = projects["gaz"]
    project = ProjectStore().create("Nébuleuse é")
    for b in built:
        for kind in ("full", "starless", "stack"):
            # Pas de lien symbolique : Windows les réserve aux administrateurs
            shutil.copy(folder / b[kind], project.dir("cache") / b[kind])
    project.update(built=built, recipe={"palette": "GOLD", "contrast": 50})
    screen = {"width": 1320, "height": 2868, "x": 0.4, "y": 0.5, "zoom": 1.5}
    formats = list(develop.FORMATS)
    theirs = develop.export(project, project.data["recipe"], formats, "image", job(), screen)
    task = {"kind": "export", "name": "sortie", "recipe": project.data["recipe"],
            "formats": formats, "screen": screen, "project": project.data}
    mine, again = ask(tmp_path, [task, task], built, folder)
    assert [f["name"] for f in again] == [f["name"].replace("-1", "-2", 1) for f in mine]
    return theirs, mine


def test_fichiers_exportes(exported):
    """Mêmes fichiers, mêmes pixels, et la recette dans chacun."""
    theirs, mine = exported
    assert [(f["kind"], f["name"]) for f in mine] == [(f["kind"], f["name"]) for f in theirs]
    notes = []
    for a, b in zip(theirs, mine, strict=True):
        a, b = Path(a["path"]).read_bytes(), Path(b["path"]).read_bytes()
        old, new = recipefile.load(a), recipefile.load(b)
        notes.append(new)
        assert new == old
        if a[:1] != b"{":
            assert (software(a), software(b)) == (recipefile.SOFTWARE, "AstroCraft essai")
    assert all(n == notes[0] for n in notes)
    raw = [json.loads(Path(files[-1]["path"]).read_text(encoding="utf-8")) for files in exported]
    assert {**raw[0], "saved": 0, "software": 0} == {**raw[1], "saved": 0, "software": 0}

    def read(files, kind):
        path = next(f["path"] for f in files if f["kind"] == kind)
        return tifffile.imread(path) if kind == "tiff" else cv2.imread(path)

    same(read(theirs, "tiff"), read(mine, "tiff"), unit=257)
    same(read(theirs, "png"), read(mine, "png"))
    for kind in ("share", "screen", "jpeg"):
        same(read(theirs, kind), read(mine, kind), mean=0.3, rare=0.005)


def test_recettes_relues(tmp_path, projects):
    """Rust relit les recettes écrites par Python, et refuse les mêmes fichiers."""
    note = {"format": recipefile.FORMAT, "format_version": 1, "name": "Nébuleuse 🔭" * 12,
            "stack": {"rejection": "strong", "reference": "abc",
                      "trails": {"keep": [["a", 1, 2, 3, 4]]},
                      "pixels": {"dead": False, "keep": [[3, 2, 1, 1], [1, 2, 3, 4], [1, 2]]},
                      "clouds": {"mask": False, "keep": ["b", "a", 3]}},
            "develop": {"contrast": 60}, "algorithms": recipefile.algorithms(),
            "inputs": [{"id": f"{i:020d}", "name": f"é {i}", "used": i % 2} for i in range(2500)]}
    data = recipefile.dumps(note)
    picture = np.random.default_rng(0).integers(0, 255, (40, 60, 3), np.uint8)
    tiff = io.BytesIO()
    tifffile.imwrite(tiff, picture, photometric="rgb", description=data.decode(), metadata=None)
    big = io.BytesIO()
    tifffile.imwrite(big, picture, photometric="rgb", description=data.decode(), metadata=None,
                     bigtiff=True, byteorder=">")
    jpeg, png = (cv2.imencode(k, picture)[1].tobytes() for k in (".jpg", ".png"))
    files = [data, recipefile.embed_jpeg(jpeg, data), recipefile.embed_png(png, data),
             tiff.getvalue(), big.getvalue(), json.dumps({**note, "algorithms": {}}).encode(),
             json.dumps({**note, "inputs": None, "stack": 3, "develop": [], "name": None}).encode(),
             b"", b"n'importe quoi", b"[1]", b"null", jpeg, png, b"II*\0rien", b"\xff\xd8\xff",
             json.dumps({**note, "format_version": 2}).encode(),
             json.dumps({**note, "inputs": 3}).encode()]
    tasks = []
    for i, content in enumerate(files):
        (tmp_path / f"r{i}").write_bytes(content)
        tasks.append({"kind": "load", "path": str(tmp_path / f"r{i}")})
    for content, answer in zip(files, ask(tmp_path, tasks), strict=True):
        try:
            expected = recipefile.load(content)
        except UserError as e:
            expected = {"error": {"code": e.code, "params": {}}}
        assert answer == expected


def test_reglages_identiques(tmp_path):
    """Recettes nettoyées, palettes et mélanges : mêmes réponses."""
    messy = [{}, *RECIPES.values(), MIX, {"angle": 270.5, "optics": "12", "stars": None},
             {"angle": -725, "gradient": 2.9, "mirror": True, "palette": "BEAUCOUP_TROP_LONG"},
             {"off": ["tone", "light", "stars", 3],
              "zones": [[0.123456, 1, 5], [2, 0, 1], "x", [0, 0]]},
             {"mix": {"Ha": [9, "-1.5", None], "OIII": [1, 2], "un nom bien trop long": [0, 0, 1]},
              "base": "SHO", "vivid": {"red": 500, "x": 3, "blue": 0}, "contrast": "nan"},
             {"base": "MONO", "vivid": [], "mix": [], "off": "tone", "zones": {"a": 1},
              "stars": "inf"}]
    filters = [["Ha"], ["Ha", "OIII"], ["SII", "Ha", "OIII"], ["L", "R", "G", "B", "Ha"], ["RGB"],
               ["RGB", "Ha"], ["F814W", "F606W"], ["F160W", "F814W", "F435W", "F110W"], ["X"], []]
    tasks = [{"kind": "sanitize", "recipe": r} for r in messy] + [{"kind": "describe"}]
    tasks += [{"kind": "palettes", "filters": f} for f in filters]
    answers = ask(tmp_path, tasks)
    for recipe, answer in zip(messy, answers, strict=False):
        expected = develop.sanitize(json.loads(json.dumps(recipe)))
        assert answer == expected and list(answer) == list(expected)
    assert answers[len(messy)] == {
        "steps": [{"id": s, "can_skip": s in develop.CAN_SKIP,
                   "params": {k: list(v) for k, v in p.items() if v}}
                  for s, p in develop.PARAMS.items()],
        "styles": develop.STYLES}
    for names, answer in zip(filters, answers[len(messy) + 1 :], strict=True):
        stacks = sorted(develop.stack_names(names))
        palettes = develop.available_palettes(set(names))
        assert answer["palettes"] == palettes
        assert answer["mix"] == develop.start_mix(stacks)
        mixes = {p: develop.palette_mix(p, stacks) for p in palettes if p != "CUSTOM" and names}
        assert answer["mixes"] == mixes
