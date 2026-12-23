"""Recette : aller-retour dans les images et reproduction à l'identique."""

import json
import shutil

import cv2
import numpy as np
import pytest
import synth
import tifffile
from conftest import job, make_project, software

from astrocraft import develop, pipeline, recipefile
from astrocraft.errors import UserError

SIZE = {"width": 560, "height": 420}
SITE = {"SITELAT": 46.81234, "SITELONG": -71.20987, "OBSGEO": "46.81234 -71.20987"}


def recipe_of(size=10) -> dict:
    return {"format": recipefile.FORMAT, "format_version": 1, "name": "Nébuleuse é",
            "stack": {"rejection": "strong", "reference": "abc"}, "develop": {"contrast": 60},
            "inputs": [{"id": f"{i:020d}", "name": f"pose {i}.fits", "used": i % 2 == 0}
                       for i in range(size)]}


def picture() -> np.ndarray:
    return np.random.default_rng(0).integers(0, 255, (40, 60, 3), np.uint8)


def embed(kind, note, tmp_path) -> bytes:
    data = recipefile.dumps(note)
    if kind == "tiff":
        path = tmp_path / "a.tif"
        tifffile.imwrite(path, picture(), photometric="rgb", description=data.decode("ascii"),
                         metadata=None)
        return path.read_bytes()
    encoded = cv2.imencode(f".{kind}", picture())[1].tobytes()
    return (recipefile.embed_jpeg if kind == "jpg" else recipefile.embed_png)(encoded, data)


@pytest.mark.parametrize("size", [10, 2000], ids=["petite", "plus_de_64_ko"])
@pytest.mark.parametrize("kind", ["jpg", "png", "tiff"])
def test_aller_retour(tmp_path, kind, size):
    """La recette se relit et l'image reste décodable, pixels intacts."""
    note = recipe_of(size)
    data = embed(kind, note, tmp_path)
    assert recipefile.load(data) == recipefile.check(note)
    if kind == "tiff":
        (tmp_path / "b.tif").write_bytes(data)
        np.testing.assert_array_equal(tifffile.imread(tmp_path / "b.tif"), picture())
    else:
        plain = cv2.imdecode(cv2.imencode(f".{kind}", picture())[1], cv2.IMREAD_COLOR)
        decoded = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
        np.testing.assert_array_equal(decoded, plain)
    if size == 2000:
        assert len(recipefile.dumps(note)) > 2 * 65535
        if kind == "jpg":
            assert data.count(b"\xff\xfe") >= 3


@pytest.mark.parametrize("data", [
    b"", b"n'importe quoi", b"{", b"[1, 2]", b"null", b'{"format": "autre"}',
    b"\xff\xd8\xff", b"\xff\xd8\xff\xd9", b"\x89PNG\r\n\x1a\n", b"II*\0rien",
    json.dumps({"format": recipefile.FORMAT}).replace("}", "").encode(),
    cv2.imencode(".jpg", picture())[1].tobytes(), cv2.imencode(".png", picture())[1].tobytes(),
])
def test_fichier_illisible(data):
    """Tout ce qui n'est pas une recette donne « not_a_recipe »."""
    with pytest.raises(UserError) as error:
        recipefile.load(data)
    assert error.value.code == "not_a_recipe"


def test_recette_trop_recente():
    """Une version future est signalée comme telle."""
    note = {**recipe_of(), "format_version": 99}
    with pytest.raises(UserError) as error:
        recipefile.load(json.dumps(note).encode())
    assert error.value.code == "recipe_too_new"


@pytest.mark.parametrize("change", [{"stack": 3}, {"develop": "x"}, {"inputs": [1, None, {}]},
                                    {"name": ["x"] * 100}])
def test_champs_de_mauvais_type_tolérés(change):
    """Les champs inattendus sont remplacés par des valeurs sûres."""
    clean = recipefile.load(json.dumps({**recipe_of(), **change}).encode())
    assert len(clean["name"]) <= 80 and isinstance(clean["develop"], dict)


@pytest.mark.parametrize("change", [{"inputs": 5}, {"stack": {"rejection": ["strong"]}}],
                         ids=["inputs", "rejection"])
def test_champs_malformes(change):
    """Un fichier mal formé ne provoque jamais une erreur interne."""
    try:
        recipefile.load(json.dumps({**recipe_of(), **change}).encode())
    except UserError as error:
        assert error.code == "not_a_recipe"


def test_reproduction_a_l_identique(tmp_path, monkeypatch):
    """Recette importée + photos brutes renommées et déplacées = même image finale."""
    sky = synth.field(seed=41, count=200, peaks=(0.02, 0.6), **SIZE)
    raw = tmp_path / "secret-dossier"
    synth.lights(raw, sky, 4, "Ha", **SIZE)
    synth.lights(raw, sky, 4, "OIII", start=10, **SIZE)
    bad = synth.lights(raw, sky, 1, "Ha", prefix="rejet", start=20, **SIZE)[0]
    from astropy.io import fits

    for path in raw.iterdir():
        with fits.open(path, mode="update") as hdus:
            hdus[0].header.update(SITE)
    project = make_project(raw)
    rejected = next(f["id"] for f in pipeline.graded(project) if f["path"] == bad)
    settings = {"contrast": 62, "optics": 70, "palette": "HOO", "red": 8,
                "angle": 12.5, "crop_top": 6}
    project.update(rejection="strong", overrides={rejected: False}, recipe=settings)
    pipeline.build(project, job())
    exported = develop.export(project, settings, ["share", "jpeg", "png", "tiff"], "n", job())
    paths = {e["kind"]: synth.Path(e["path"]) for e in exported}

    # Ni dossier ni position dans ce qui sera partagé
    for path in paths.values():
        note = recipefile.load(path.read_bytes())
        assert note["rejection"] == "strong" and note["same_algorithms"]
    text = paths["recipe"].read_text(encoding="utf-8")
    for secret in ("secret-dossier", str(tmp_path), "46.81234", "71.20987", "SITELAT"):
        for path in paths.values():
            assert secret.encode() not in path.read_bytes(), (secret, path.name)
        assert secret not in text

    moved = tmp_path / "ailleurs"
    moved.mkdir()
    for i, path in enumerate(sorted(raw.iterdir(), reverse=True)):
        shutil.move(path, moved / f"z{i:02d}.fits")
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "autre-ordinateur"))
    develop._open.clear()
    other = make_project(moved)
    note = recipefile.load(paths["jpeg"].read_bytes())
    recipefile.apply(other, note)
    pipeline.build(other, job())
    again = develop.export(other, other.data["recipe"], ["tiff"], "n", job())
    np.testing.assert_array_equal(tifffile.imread(again[0]["path"]),
                                  tifffile.imread(paths["tiff"]))


def test_version_et_commit_dans_chaque_image(tmp_path, monkeypatch):
    """Dans la recette, et dans le champ « Software » que lisent les autres logiciels."""
    monkeypatch.setattr(recipefile, "SOFTWARE", "AstroCraft 1.2.0 (11451cb)")
    synth.lights(tmp_path / "brutes", synth.field(seed=5, count=150, **SIZE), 4, "Ha", **SIZE)
    project = make_project(tmp_path / "brutes")
    pipeline.build(project, job())
    phone = {"width": 132, "height": 287, "x": 0.5, "y": 0.5, "zoom": 1}
    for file in develop.export(project, {}, list(develop.FORMATS), "n", job(), phone):
        data = synth.Path(file["path"]).read_bytes()
        assert b"AstroCraft 1.2.0 (11451cb)" in data
        if file["kind"] == "recipe":
            assert json.loads(data)["software"] == "AstroCraft 1.2.0 (11451cb)"
        else:
            assert software(data) == "AstroCraft 1.2.0 (11451cb)", file["kind"]


def test_fond_d_ecran(tmp_path):
    """Taille exacte, bonne partie de l'image, recette incluse, et nom reconnu ensuite."""
    synth.lights(tmp_path / "brutes", synth.field(seed=5, count=150, **SIZE), 4, "Ha", **SIZE)
    project = make_project(tmp_path / "brutes")
    pipeline.build(project, job())
    phone = {"width": 132, "height": 287, "x": 0.9, "y": 0.5, "zoom": 1}
    out = develop.export(project, {}, ["screen", "png"], "n-1920x1080", job(), phone)
    paths = {e["kind"]: synth.Path(e["path"]) for e in out}
    assert paths["screen"].name == "n-1920x1080-1-132x287.jpg"
    assert {k: develop.export_kind(p.name) for k, p in paths.items()} == {k: k for k in paths}
    assert recipefile.load(paths["screen"].read_bytes())
    got, full = (cv2.imread(str(paths[k])) for k in ("screen", "png"))
    assert got.shape == (287, 132, 3)
    h, w = full.shape[:2]
    y0, y1, x0, x1 = develop.screen_box(w, h, phone)
    part = cv2.resize(full[y0:y1, x0:x1], (132, 287), interpolation=cv2.INTER_AREA)
    assert np.abs(got.astype(float) - part).mean() < 4
    again = develop.export(project, {}, ["screen"], "n-1920x1080", job(), phone)
    assert "-2-132x287" in again[0]["name"]


@pytest.mark.parametrize(("size", "zoom"),
                         [((1320, 2868), 1), ((3840, 2160), 1), ((1080, 1080), 3)])
@pytest.mark.parametrize("centre", [(0.5, 0.5), (0, 1), (1, 0)])
def test_cadre_du_fond_d_ecran(size, zoom, centre):
    """Le cadre reste dans l'image et garde la forme de l'écran."""
    y0, y1, x0, x1 = develop.screen_box(6000, 4000, {
        "width": size[0], "height": size[1], "x": centre[0], "y": centre[1], "zoom": zoom})
    assert 0 <= x0 < x1 <= 6000 and 0 <= y0 < y1 <= 4000
    assert (x1 - x0) / (y1 - y0) == pytest.approx(size[0] / size[1], rel=0.002)
    if zoom == 1:
        assert x1 - x0 == 6000 or y1 - y0 == 4000
