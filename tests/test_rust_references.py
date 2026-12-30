"""Le moteur Rust donne toujours les mêmes résultats, sur chaque système.

`references.json` les garde pour des projets témoins (`witness.py`). Ils ont été enregistrés quand
le moteur s'accordait, sur ces mêmes cas, avec la première version d'AstroCraft, en Python (commit
3dda644 : `test_rust.py`, `test_rust_develop.py`, `test_rust_rig.py`).

Une image y est réduite à l'empreinte de ses pixels ; sa taille et la moyenne de ses couleurs
disent, si elle change, de combien.

Un résultat change exprès ? Augmenter la version du calcul (voir CLAUDE.md), puis enregistrer :

    ENREGISTRER=1 uv run pytest tests/test_rust_references.py
"""

import hashlib
import json
import os
import subprocess
from pathlib import Path

import cv2
import fakesky
import numpy as np
import pytest
import synth
import witness
from astropy.io import fits
from conftest import rust_example

FILE = Path(__file__).with_name("references.json")
KEPT = json.loads(FILE.read_text("utf-8")) if FILE.exists() else {}
RECORD = "ENREGISTRER" in os.environ


def picture(image) -> list:
    """Empreinte, taille et moyenne des couleurs. `image` : (h, w) ou (h, w, couleurs)."""
    a = np.asarray(image)
    a = a.astype(a.dtype.newbyteorder("<"))
    mean = a.reshape(a.shape[0] * a.shape[1], -1).mean(0, dtype=np.float64)
    return [hashlib.sha256(a.tobytes()).hexdigest()[:16], "x".join(map(str, a.shape)),
            *(float(f"{m:.5g}") for m in mean)]


def steady(value):
    """Valeurs à comparer : les nombres à six chiffres, le reste tel quel."""
    if isinstance(value, dict):
        return {k: steady(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [steady(v) for v in value]
    return float(f"{value:.6g}") if isinstance(value, float) else value


def shape(value):
    """Champs et sortes de valeurs, sans les valeurs elles-mêmes."""
    if isinstance(value, dict):
        return {k: shape(v) for k, v in sorted(value.items())}
    if isinstance(value, list):
        return [shape(value[0])] if value else []
    return "nombre" if isinstance(value, (int, float)) and not isinstance(value, bool) else (
        type(value).__name__)


def write() -> None:
    """Un résultat par ligne : git montre alors lesquels ont changé."""
    def text(value) -> str:
        return json.dumps(value, ensure_ascii=False)

    parts = []
    for name, group in sorted(KEPT.items()):
        lines = ",\n".join(f"  {text(k)}: {text(v)}" for k, v in group["results"].items())
        parts.append(f' {text(name)}: {{"version": {text(group["version"])}, "results": {{\n'
                     f"{lines}\n }}}}")
    FILE.write_text("{\n" + ",\n".join(parts) + "\n}\n", "utf-8", newline="\n")


def same(name: str, found: dict, version=None) -> None:
    """Compare à ce qui est gardé, ou l'enregistre. `version` : celle du calcul."""
    found = json.loads(json.dumps(steady(found)))
    kept = KEPT.get(name, {})
    if RECORD:
        # Un nouveau cas s'ajoute librement ; un ancien ne change qu'avec la version
        old = kept["results"] if kept and kept["version"] == version else {}
        changed = [k for k, v in old.items() if found.get(k) != v]
        assert version is None or not changed, f"{name} : augmenter d'abord la version du calcul"
        KEPT[name] = {"version": version, "results": found}
        write()
        return
    assert kept, f"{name} n'est pas encore enregistré"
    old = kept["results"]
    gaps = {k: (old.get(k), found.get(k)) for k in {**old, **found} if old.get(k) != found.get(k)}
    assert not gaps, f"{len(gaps)} écarts sur {len(found)}"


# --------------------------------------------------------------- piles

@pytest.fixture(scope="module")
def photos(tmp_path_factory):
    return witness.photos(tmp_path_factory.mktemp("photos"))


@pytest.fixture(scope="module")
def project(shared_engine, photos):
    """Le projet témoin, empilé."""
    name = shared_engine.project("Témoin", photos)
    shared_engine.run(f"projects/{name}/build")
    return name


def test_photos_temoins(tools, photos):
    """Si ceci échoue, les photos fabriquées ont changé, pas le moteur."""
    same("photos", {p.name: picture(tools.image("read_fits", path=str(p)))
                    for p in sorted(photos.iterdir())})


@pytest.fixture
def versions(rust, project) -> dict:
    return rust.get(f"projects/{project}/recipe")["algorithms"]


@pytest.mark.parametrize(("kind", "steps"), [
    ("stack", ["stack"]), ("full", ["stack", "optics"]),
    ("starless", ["stack", "optics", "starless"])])
def test_piles(rust, tools, project, versions, kind, steps):
    same(f"piles, {kind}", {b["filter"]: picture(tools.image("read_fits", path=str(b[kind])))
                            for b in rust.built(project)}, [versions[s] for s in steps])


def test_ce_que_dit_le_projet(rust, project):
    """Qualité des photos, pixels, traces et nuages signalés, palettes proposées."""
    about = rust.get(f"projects/{project}")
    found = {k: about[k] for k in ("counts", "filters", "palettes", "mixes", "mix", "steps",
                                   "styles", "ignored", "recipe", "pixels", "trails", "clouds")}
    found["heavy"] = [{k: f[k] for k in ("filter", "calibration")}
                      for f in about["heavy"]["filters"]]
    found["built"] = [{k: b[k] for k in ("filter", "count", "exposure", "margin", "coverage",
                                         "trails", "stars")} for b in about["built"]]
    found["frames"] = {f["name"]: [f["id"], f["kind"], f["filter"], f["keep"], f["problems"],
                                   f["measure"]] for f in rust.get(f"projects/{project}/frames")}
    names = {f["id"]: f["name"] for f in rust.get(f"projects/{project}/frames")}
    trails = rust.get(f"projects/{project}/trails")
    found["trails seen"] = [[names[t["photo"]], t["line"], t["half"]] for t in trails["trails"]]
    found["clouds seen"] = [{k: v for k, v in c.items() if k != "photo"}
                            for c in rust.get(f"projects/{project}/clouds")["clouds"]]
    pixels = rust.get(f"projects/{project}/pixels")
    found["pixels seen"] = [pixels["photo"], pixels["total"], pixels["dead"],
                            pixels["isolated"]]
    same("projet", found)


def test_images_montrees(rust, project):
    """Tout ce que l'interface affiche : photos, défauts, aperçu, loupe."""
    route = f"projects/{project}"
    frame = rust.get(f"{route}/frames")[0]["id"]
    [streak] = rust.get(f"{route}/trails")["trails"]
    line = "&".join(f"{k}={v}" for k, v in zip(("x0", "y0", "x1", "y1"), streak["line"],
                                              strict=True))
    [cloud] = rust.get(f"{route}/clouds")["clouds"]
    asked = {
        "photo": f"frames/{frame}/image?width=300", "carte": "coverage/Ha",
        "calibration": "calibration/Ha", "nuage": f"clouds/{cloud['photo']}/zoom",
        "capteur": "pixels/photo", "pixel": "pixels/zoom?x=300&y=200",
        "photo d'une trace": f"trails/{streak['photo']}/photo",
        "trace": f"trails/{streak['photo']}/zoom?{line}"}
    shown = {name: rust.ask("GET", f"{route}/{path}") for name, path in asked.items()}
    for name, path, body in (
            ("aperçu", "preview", {}), ("aperçu HOO", "preview", {"recipe": {"palette": "HOO"}}),
            ("loupe", "loupe", {"view": "optics", "x": 0.4, "y": 0.6, "width": 300,
                                "height": 200})):
        shown[name] = rust.ask("POST", f"{route}/{path}", {"recipe": {}, **body})
    assert {name: s[0] for name, s in shown.items()} == dict.fromkeys(shown, 200)
    same("images montrées", {name: hashlib.sha256(s[1]).hexdigest()[:16] + f" {len(s[1])} octets"
                             for name, s in shown.items()})


def test_fichiers_exportes(rust, project):
    """Les pixels seulement : la recette jointe porte la date du jour."""
    out = rust.export(project, "share", "png", "tiff", "jpeg")
    same("export", {k: picture(cv2.imread(str(p), cv2.IMREAD_UNCHANGED))
                    for k, p in out.items() if k != "recipe"})


ROUTES = ["info", "settings", "projects", "projects/{}", "projects/{}/frames",
          "projects/{}/pixels", "projects/{}/trails", "projects/{}/clouds", "projects/{}/exports",
          "projects/{}/recipe", "archives/sources", "rig", "targets", "job", "catalogue"]


def test_champs_des_reponses(rust, project):
    """Ce que l'interface attend de chaque route (`docs/API.md`)."""
    rust.export(project, "share")
    found = {route: shape(rust.get(route.format(project))) for route in ROUTES}
    found["info"]["commit"] = found["projects"][0]["stacked"] = "selon le cas"
    same("champs", found)


# --------------------------------------------------------------- étoiles du catalogue

def test_etoiles_retirees_d_apres_le_catalogue(rust, tools, tmp_path):
    some = fakesky.stars(40.0, 61.0, 1.2, 5000)
    fakesky.catalogue(some, rust.home / "catalogue" / "g18.zip")
    seen = fakesky.seen(some, 40.0, 61.0, 700, 520, 3.0, 33)
    yy, xx = np.mgrid[0:520, 0:700]
    galaxy = 0.03 * np.exp(-np.hypot((xx - 350) / 5, (yy - 260) / 3))
    for i in range(4):
        image = synth.frame(seen, synth.transform(dx=2.0 * i), width=700, height=520, seed=i)
        synth.write(tmp_path / f"Ha_{i}.fit", image + np.roll(galaxy, -2 * i, 1), FILTER="Ha",
                    EXPTIME=60.0, IMAGETYP="Light", RA=40.02, DEC=61.01, FOCALLEN=200.0,
                    XPIXSZ=2.9)
    name = rust.project("Ciel", tmp_path)
    rust.run(f"projects/{name}/build")
    [built] = rust.built(name)
    assert built["stars"] == "catalogue"
    note = json.loads(built["starless"].with_suffix(".json").read_text("utf-8"))
    full, bare = (tools.image("read_fits", path=str(built[k])) for k in ("full", "starless"))
    assert np.abs((full - bare)[256:265, 346:355]).max() == 0  # la galaxie reste
    versions = rust.get(f"projects/{name}/recipe")["algorithms"]
    same("catalogue", {"ciel": note, "sans étoiles": picture(bare)},
         [versions[k] for k in ("stack", "optics", "sky")])


# --------------------------------------------------------------- embellir

@pytest.mark.parametrize("label", [*witness.SETS, "petit"])
def test_embellir(tools, versions, tmp_path, label):
    """Toutes les palettes, toutes les étapes, tous les réglages : aperçu, loupe et export."""
    built = witness.stacks(tmp_path, label)
    dev = tools.value("open", built=built, folder=str(tmp_path))["id"]
    filters = [b["filter"] for b in built]
    names = ["RGB.r", "RGB.g", "RGB.b"] if filters == ["RGB"] else filters
    found = {"piles": [picture(tools.run("read_fits", path=str(tmp_path / b[k]))[1][0].transpose(
        1, 2, 0)) for b in built for k in ("stack", "full", "starless")]}

    def seen(what, **more):
        about, [image] = tools.run(what, id=dev, **more)
        whole = 65535 if what == "full" else 255
        return about, picture(np.rint(image.transpose(1, 2, 0) * whole).astype("<u2"))

    for recipe, view in witness.previews(tools.value("available_palettes", filters=filters), names):
        about, image = seen("preview", recipe=recipe, view=view)
        found[f"aperçu {json.dumps(recipe)} {view}"] = [
            image, about["size"], about["place"], about["auto"]]
    for recipe, x, y, view in witness.loupes():
        found[f"loupe {json.dumps(recipe)} {x} {y} {view}"] = seen(
            "loupe", recipe=recipe, x=x, y=y, view=view, width=400, height=300)[1]
    for recipe in witness.EXPORTS:
        found[f"export {json.dumps(recipe)}"] = seen("full", recipe=recipe)[1]
    tools.run("close", id=dev)
    same(f"embellir, {label}", found, versions["develop"])


def test_proteger_le_coeur(tools, versions, tmp_path):
    """Un objet très vif, protégé ou non : aperçu, loupe et export."""
    built = [witness.stack(tmp_path, "RGB", 3, core=1.2)]
    dev, found = tools.value("open", built=built, folder=str(tmp_path))["id"], {}
    for recipe in ({}, {"core": 0}, {"core": 100, "contrast": 70}, {"core": 100, "palette": "DUO"}):
        ways = {"preview": {}, "full": {},
                "loupe": {"x": 0.5, "y": 0.5, "width": 400, "height": 300}}
        for what, more in ways.items():
            [image] = tools.run(what, id=dev, recipe=recipe, **more)[1]
            whole = 65535 if what == "full" else 255
            found[f"{what} {json.dumps(recipe)}"] = picture(
                np.rint(image.transpose(1, 2, 0) * whole).astype("<u2"))
    assert found["full {}"] != found['full {"core": 0}']
    tools.run("close", id=dev)
    same("embellir, cœur vif", found, versions["develop"])


def test_reglages(tools):
    """Recettes nettoyées, palettes et mélanges."""
    messy = [{}, *witness.RECIPES.values(), witness.MIX,
             {"angle": 270.5, "optics": "12", "stars": None},
             {"angle": -725, "gradient": 2.9, "mirror": True, "palette": "BEAUCOUP_TROP_LONG"},
             {"off": ["tone", "light", "stars", 3],
              "zones": [[0.123456, 1, 5], [2, 0, 1], "x", [0, 0]]},
             {"mix": {"Ha": [9, "-1.5", None], "OIII": [1, 2], "un nom bien trop long": [0, 0, 1]},
              "base": "SHO", "vivid": {"red": 500, "x": 3, "blue": 0}, "contrast": "nan"},
             {"base": "MONO", "vivid": [], "mix": [], "off": "tone", "zones": {"a": 1},
              "stars": "inf"}]
    found = {json.dumps(r): tools.value("sanitize", recipe=r) for r in messy}
    for filters in (["Ha"], ["Ha", "OIII"], ["SII", "Ha", "OIII"], ["L", "R", "G", "B", "Ha"],
                    ["RGB"], ["RGB", "Ha"], ["F814W", "F606W"],
                    ["F160W", "F814W", "F435W", "F110W"], ["X"], []):
        palettes = tools.value("available_palettes", filters=filters)
        found[f"filtres {filters}"] = {
            p: tools.value("palette_mix", palette=p, names=filters) if filters else None
            for p in palettes}
    same("réglages", found)


# --------------------------------------------------------------- télescope

@pytest.fixture(scope="module")
def rig():
    """Petit programme d'essai : `rust/rig/examples/check.rs`."""
    program = rust_example("astrocraft-rig", "check")

    def run(*args, given=None):
        return subprocess.run([program, *map(str, args)], input=given, capture_output=True,
                              check=True, timeout=100).stdout
    return run


def test_position_des_astres(rig):
    rng = np.random.default_rng(5)
    rows = np.stack([rng.uniform(0, 360, 40), rng.uniform(-85, 85, 40),
                     rng.uniform(1.75e9, 2e9, 40), rng.uniform(-85, 85, 40),
                     rng.uniform(-180, 180, 40)], 1).round(3).tolist()
    out = json.loads(rig("sky", given=json.dumps(rows).encode()))
    same("astres", {str(row): o for row, o in zip(rows, out, strict=True)})
    places = ((45.5, -73.6, 1.79e9), (-33.9, 151.2, 1.8e9), (65.0, 25.0, 1.782e9))
    # Sans l'heure de passage, qui dépend du fuseau de l'ordinateur
    same("cibles", {f"{place} {c['id']}": [c["altitude"], c["best_altitude"], c["visible"]]
                    for place in places for c in json.loads(rig("targets", *place))})


def test_pose_simulee(rig, tools):
    """Une pose du télescope simulé : son ciel, son bruit et ses étoiles."""
    found = {}
    for args in ((10.685, 41.269, 0, 30, 0, 0), (324.867, 50.703, 1, 300, 7, 0),
                 (83.82, -5.39, 2, 60, 25, 2.5)):
        a = np.frombuffer(rig("render", *args), "<u2").astype(np.float32) / 65535
        stars = tools.value("find_stars", a.reshape(1064, 1600))
        found[str(args)] = [len(stars), *(float(f"{v:.3g}") for v in (a.mean(), a.std()))]
    same("simulateur", found)


def test_etats_d_une_seance(rig, tmp_path):
    """Ce que reçoit l'interface à chaque étape, et ce qu'écrit la séance."""
    states = [json.loads(line) for line in rig("session", tmp_path).splitlines()]
    found = {s["step"]: shape(s["state"]) for s in states}
    photos = sorted((tmp_path / "captures").rglob("*.fits"))
    # Ni lieu, ni observateur : la liste des mots-clés le garantit
    found["photos"] = [[p.parent.name, list(fits.getheader(p))] for p in photos]
    same("séance", found)
