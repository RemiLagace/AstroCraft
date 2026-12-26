"""Recettes, par le moteur Rust : rien de privé dedans, et la même image quand on les suit."""

import io
import json
import shutil

import cv2
import numpy as np
import pytest
import synth
import tifffile
from astropy.io import fits

SIZE = {"width": 560, "height": 420}
SITE = {"SITELAT": 46.81234, "SITELONG": -71.20987, "OBSGEO": "46.81234 -71.20987"}
SECRETS = ("secret-dossier", "46.81234", "71.20987", "SITELAT", "OBSGEO")


def note(**change) -> bytes:
    """Une recette telle qu'on peut la recevoir de n'importe qui."""
    return json.dumps({
        "format": "astrocraft-recipe", "format_version": 1, "name": "Nébuleuse é",
        "stack": {"rejection": "strong", "reference": "abc"}, "develop": {"contrast": 60},
        "inputs": [{"id": f"{i:020d}", "name": f"pose {i}.fits", "used": i % 2 == 0}
                   for i in range(10)], **change}).encode()


def software(data: bytes) -> str:
    """Champ standard « Software », celui que montrent les autres logiciels."""
    if data[:4] == b"\x89PNG":
        at = data.index(b"tEXtSoftware\0")
        return data[at + 13 : at + 4 + int.from_bytes(data[at - 4 : at], "big")].decode()
    if data[:2] == b"\xff\xd8":  # l'EXIF d'un JPEG est un petit TIFF sans image
        data = data[data.index(b"Exif\0\0") + 6 :]
    with tifffile.TiffFile(io.BytesIO(data)) as t:
        return t.pages[0].tags[305].value


@pytest.fixture(scope="module")
def stacked(shared_engine, tmp_path_factory):
    """Un projet empilé, avec des photos qui disent où elles ont été prises."""
    raw = tmp_path_factory.mktemp("recette") / "secret-dossier"
    sky = synth.field(seed=41, count=200, **SIZE)
    synth.lights(raw, sky, 4, "Ha", **SIZE)
    synth.lights(raw, sky, 4, "OIII", start=10, **SIZE)
    synth.lights(raw, sky, 1, "Ha", prefix="rejet", start=20, **SIZE)
    for path in raw.iterdir():
        with fits.open(path, mode="update") as hdus:
            hdus[0].header.update(SITE)
    project = shared_engine.project("Recette", raw)
    bad = next(f["id"] for f in shared_engine.get(f"projects/{project}/frames")
               if f["name"].startswith("rejet"))
    shared_engine.post(f"projects/{project}/frames", {"ids": [bad], "keep": False})
    recipe = {"contrast": 62, "optics": 70, "palette": "HOO", "red": 8, "angle": 12.5,
              "crop_top": 6}
    shared_engine.call("PATCH", f"projects/{project}", {"rejection": "strong", "recipe": recipe})
    shared_engine.run(f"projects/{project}/build")
    return project, raw


@pytest.mark.parametrize("data", [
    b"", b"n'importe quoi", b"{", b"[1, 2]", b"null", b'{"format": "autre"}', note()[:-1],
    b"\xff\xd8\xff", b"\xff\xd8\xff\xd9", b"\x89PNG\r\n\x1a\n", b"II*\0rien",
    note(inputs=5), cv2.imencode(".jpg", np.zeros((40, 60, 3), np.uint8))[1].tobytes(),
    cv2.imencode(".png", np.zeros((40, 60, 3), np.uint8))[1].tobytes()])
def test_fichier_illisible(rust, data):
    before = len(rust.get("projects"))
    assert rust.refused("POST", "recipes/open", data) == "not_a_recipe"
    assert len(rust.get("projects")) == before  # aucun projet vide laissé derrière


def test_recette_trop_recente(rust):
    assert rust.refused("POST", "recipes/open", note(format_version=99)) == "recipe_too_new"


@pytest.mark.parametrize("change", [
    {"stack": 3}, {"develop": "x"}, {"inputs": [1, None, {}]}, {"name": ["x"] * 100},
    {"stack": {"rejection": ["strong"]}}, {"develop": {"contrast": "NaN", "optics": 1e300}},
    {"name": "../../dehors"}, {"stack": {"pixels": 3, "trails": [], "clouds": "x"}}])
def test_champs_absurdes(rust, change):
    """Remplacés par des valeurs sûres : le projet s'ouvre, et reste à sa place."""
    project = rust.post("recipes/open", note(**change))["project"]
    assert len(project["name"]) <= 80
    assert (rust.home / "projets" / project["id"]).parent == rust.home / "projets"
    assert (rust.home / "projets" / project["id"] / "project.json").is_file()
    again = rust.get(f"projects/{project['id']}")
    assert again["rejection"] in ("soft", "normal", "strong")
    assert all(0 <= again["recipe"][k] <= 100 for k in ("contrast", "optics"))


def test_rien_de_prive_dans_ce_qui_se_partage(rust, stacked):
    """Ni dossier, ni nom d'utilisateur, ni position : dans aucun format."""
    project, raw = stacked
    phone = {"width": 132, "height": 287}
    files = rust.export(project, "share", "screen", "jpeg", "png", "tiff", screen=phone)
    assert set(files) == {"share", "screen", "jpeg", "png", "tiff", "recipe"}
    shared = {kind: path.read_bytes() for kind, path in files.items()}
    shared["route"] = rust.ask("GET", f"projects/{project}/recipe")[1]
    for kind, data in shared.items():
        for secret in (*SECRETS, str(raw.parent), str(rust.home)):
            assert secret.encode() not in data, (kind, secret)
        opened = rust.post("recipes/open", data)
        assert opened["same_algorithms"] and not opened["fast"], kind
        copy = opened["project"]
        assert copy["rejection"] == "strong" and copy["recipe"]["palette"] == "HOO", kind
        assert copy["wanted"]["total"] == 8, kind  # les photos gardées, pas celle écartée
        version = json.loads(shared["recipe"])["software"]
        assert version.startswith("AstroCraft ") and version.encode() in data, kind
        if kind not in ("recipe", "route"):
            assert software(data) == version, kind


def test_images_exportees_lisibles(rust, stacked):
    """La recette ne gêne pas les autres logiciels : mêmes pixels dans chaque format."""
    files = rust.export(stacked[0], "jpeg", "png", "tiff")
    png = cv2.cvtColor(cv2.imread(str(files["png"]), cv2.IMREAD_UNCHANGED), cv2.COLOR_BGR2RGB)
    tiff, jpeg = tifffile.imread(files["tiff"]), cv2.imread(str(files["jpeg"]))[..., ::-1]
    assert tiff.dtype == np.uint16 and tiff.shape == png.shape == jpeg.shape
    scale = 257 if png.dtype == np.uint8 else 1
    assert np.abs(tiff.astype(int) - png.astype(int) * scale).max() <= scale
    assert np.abs(tiff / 257 - jpeg).mean() < 3


def test_reproduction_a_l_identique(rust, stacked, tmp_path):
    """Recette d'une image, et photos brutes renommées et déplacées : même image finale."""
    project, raw = stacked
    first = rust.export(project, "jpeg", "tiff")
    for i, path in enumerate(sorted(raw.iterdir(), reverse=True)):
        shutil.copy(path, tmp_path / f"z{i:02d}.fits")
    opened = rust.post("recipes/open", first["jpeg"].read_bytes())["project"]
    assert opened["wanted"]["found"] == 0 and len(opened["wanted"]["missing"]) == 8
    rust.run(f"projects/{opened['id']}/folders", {"path": str(tmp_path)})
    assert rust.get(f"projects/{opened['id']}")["wanted"]["found"] == 8
    rust.run(f"projects/{opened['id']}/build")
    again = rust.export(opened["id"], "tiff")
    np.testing.assert_array_equal(tifffile.imread(again["tiff"]), tifffile.imread(first["tiff"]))


@pytest.mark.parametrize("screen", [
    {"width": 132, "height": 287, "x": 0.9, "y": 0.5, "zoom": 1},
    {"width": 384, "height": 216, "x": 0, "y": 1, "zoom": 1},
    {"width": 108, "height": 108, "x": 1, "y": 0, "zoom": 3}])
def test_fond_d_ecran(rust, stacked, screen):
    """Taille exacte, et la bonne partie de l'image, sans en sortir ni la déformer."""
    files = rust.export(stacked[0], "screen", "png", screen=screen)
    size = screen["width"], screen["height"]
    assert files["screen"].name.endswith(f"-{size[0]}x{size[1]}.jpg")
    got, full = (cv2.imread(str(files[k])).astype(np.float32) for k in ("screen", "png"))
    assert got.shape == (size[1], size[0], 3)
    h, w = full.shape[:2]
    k = min(w / size[0], h / size[1]) / screen["zoom"]
    part = round(size[0] * k), round(size[1] * k)
    x0, y0 = (int(np.clip(round(at * whole - side / 2), 0, whole - side))
              for at, whole, side in ((screen["x"], w, part[0]), (screen["y"], h, part[1])))
    wanted = cv2.resize(full[y0 : y0 + part[1], x0 : x0 + part[0]], size,
                        interpolation=cv2.INTER_AREA if k >= 1 else cv2.INTER_CUBIC)
    assert np.abs(got - wanted).mean() < 4


def test_un_export_ne_remplace_jamais_le_precedent(rust, stacked):
    first, second = (rust.export(stacked[0], "share")["share"] for _ in range(2))
    assert first != second and first.is_file() and second.is_file()
    listed = {f["name"] for f in rust.get(f"projects/{stacked[0]}/exports")}
    assert {first.name, second.name} <= listed
