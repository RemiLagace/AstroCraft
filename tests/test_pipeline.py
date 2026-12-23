"""Graphe de calcul en cache et étape « Embellir »."""

import shutil

import cv2
import numpy as np
import pytest
import synth
from astropy.io import fits
from conftest import job, make_project

from astrocraft import develop, glow, pipeline
from astrocraft.jobs import Cancelled, Job
from astrocraft.project import Project

SKY = synth.field(seed=21, count=200, width=560, height=420, peaks=(0.02, 0.6))
SIZE = {"width": 560, "height": 420}


@pytest.fixture(scope="module")
def stacked(tmp_path_factory):
    """Projet Ha + OIII empilé une fois ; chaque test en reçoit une copie."""
    root = tmp_path_factory.mktemp("pipeline")
    with pytest.MonkeyPatch.context() as patch:
        patch.setenv("ASTROCRAFT_HOME", str(root / "home"))
        synth.lights(root / "raw", SKY, 4, "Ha", **SIZE)
        synth.lights(root / "raw", SKY, 4, "OIII", start=10, **SIZE)
        project = make_project(root / "raw")
        pipeline.build(project, job())
    return project.path


@pytest.fixture
def project(stacked, astrocraft_home):
    copy = astrocraft_home / "projets" / "p"
    shutil.copytree(stacked, copy)
    return Project(copy)


@pytest.fixture
def written(monkeypatch):
    """Noms des fichiers de résultats réellement recalculés."""
    names = []
    original = pipeline.write_fits

    def spy(path, data, **keys):
        names.append(path.name)
        original(path, data, **keys)

    monkeypatch.setattr(pipeline, "write_fits", spy)
    return names


def nodes(project):
    return pipeline.Plan(project, pipeline.graded(project)).nodes


def files(project, name):
    return {nodes(project)[name][k].name for k in ("stack", "optics", "starless")}


def oiii_id(project):
    return next(f["id"] for f in pipeline.graded(project) if f["filter"] == "OIII")


def test_deuxieme_passage_sans_calcul(project, written):
    """Rien n'a changé : aucun fichier réécrit, aucune pose réanalysée."""
    poses = {p.name: p.stat().st_mtime_ns for p in (project.path / "cache/poses").iterdir()}
    result = pipeline.build(project, job())
    assert written == []
    assert sorted(result["reused"]) == ["Ha", "OIII"]
    assert {p.name: p.stat().st_mtime_ns
            for p in (project.path / "cache/poses").iterdir()} == poses


def test_ecarter_puis_reprendre_une_pose(project, written):
    """Seul OIII est recalculé ; annuler le choix retrouve l'ancien résultat."""
    before = project.data["built"]
    project.update(overrides={oiii_id(project): False})
    result = pipeline.build(project, job())
    assert set(written) == files(project, "OIII")
    assert [b["count"] for b in result["built"]] == [4, 3]
    written.clear()
    project.update(overrides={})
    assert pipeline.build(project, job())["built"] == before
    assert written == []


def test_nettete_garde_les_piles(project, written):
    """Changer « optics » ne réempile rien."""
    project.update(recipe={"optics": 80})
    pipeline.build(project, job())
    assert written and not [n for n in written if n.startswith("stack-")]
    assert len([n for n in written if n.startswith("starless-")]) == 2
    written.clear()
    project.update(recipe={})
    pipeline.build(project, job())
    assert written == []


def test_sans_nettete(project):
    """À zéro, l'étape réutilise directement la pile."""
    project.update(recipe={"optics": 0})
    result = pipeline.build(project, job())
    assert all(b["full"].startswith("stack-") for b in result["built"])


class CancelAt(Job):
    """Annule dès que l'étape demandée est annoncée."""

    def __init__(self, code):
        super().__init__("stack", "p")
        self.code = code

    def report(self, progress, code, **params):
        if code == self.code:
            self.cancel()
        super().report(progress, code, **params)


@pytest.mark.parametrize("step", ["stack.stack", "stars.remove"])
def test_interruption(project, step):
    """Un calcul annulé laisse le résultat précédent utilisable."""
    before = project.data["built"]
    project.update(rejection="strong")
    with pytest.raises(Cancelled):
        pipeline.build(project, CancelAt(step))
    assert Project(project.path).data["built"] == before
    image, _ = develop.developer(project).preview({})
    assert np.isfinite(image).all()
    assert pipeline.build(project, job())["built"] != before


# --------------------------------------------------------------- embellir

FILTERS = ["Ha", "OIII", "SII", "L", "R", "G", "B", "RGB"]
W, H = 900, 700


@pytest.fixture(scope="module")
def built(tmp_path_factory):
    """Piles synthétiques de tous les filtres, sans passer par l'empilement."""
    folder = tmp_path_factory.mktemp("piles")
    sky = synth.field(seed=31, count=250, width=W, height=H)
    cloud = synth.nebula(W, H, 0.12)
    out = []
    for i, name in enumerate(FILTERS):
        planes = 3 if name == "RGB" else 1
        yy, xx = np.mgrid[0:H, 0:W]
        base = (0.03 + 0.01 * xx / W + cloud * (0.4 + 0.1 * i)
                + np.random.default_rng(i).normal(0, synth.NOISE, (planes, H, W)))
        full = base + synth.add_stars(np.zeros((H, W)), sky)
        for kind, data in (("starless", base), ("full", full), ("stack", full)):
            pipeline.write_fits(folder / f"{kind}-{name}.fit", data.astype(np.float32))
        out.append({"filter": name, "count": 4, "exposure": 480, "margin": 8,
                    "full": f"full-{name}.fit", "starless": f"starless-{name}.fit",
                    "stack": f"stack-{name}.fit"})
    return out, folder


def developer(built, *filters):
    entries, folder = built
    return develop.Developer([b for b in entries if b["filter"] in filters], folder)


def test_cache_d_apercu(built):
    """Changer le contraste ne recalcule que le contraste et les étoiles."""
    dev = developer(built, "Ha", "OIII")
    _, info = dev.preview({})
    assert info["computed"] == develop.STEPS
    _, info = dev.preview({"contrast": 80})
    assert info["computed"] == ["tone", "stars"]
    _, info = dev.preview({"contrast": 80})
    assert info["computed"] == []
    _, info = dev.preview({})
    assert info["computed"] == []


@pytest.fixture
def scaled(built, monkeypatch):
    """Aperçu à demi-résolution."""
    monkeypatch.setattr(develop, "PREVIEW", 450)
    dev = developer(built, "Ha", "OIII")
    assert dev.scale == 2
    return dev


def test_apercu_fidele_a_l_export(scaled):
    """L'aperçu ressemble à l'export réduit à la même échelle."""
    preview, _ = scaled.preview({})
    full = scaled.full({}, lambda p: None).astype(np.float32) / 65535
    small = cv2.resize(full, preview.shape[1::-1], interpolation=cv2.INTER_AREA)
    difference = np.abs(small - preview)
    assert difference.mean() < 0.02
    assert np.percentile(difference, 99) < 0.10
    assert np.abs(small.mean(axis=(0, 1)) - preview.mean(axis=(0, 1))).max() < 0.01


def test_petites_etoiles_pas_plus_blanches_dans_l_apercu(built, monkeypatch):
    """Une étoile plus petite qu'un pixel d'aperçu doit y garder l'éclat qu'elle a à l'export."""
    monkeypatch.setattr(develop, "PREVIEW", 150)
    dev = developer(built, "Ha", "OIII")
    assert dev.scale >= 5
    preview, _ = dev.preview({})
    full = dev.full({}, lambda p: None).astype(np.float32) / 65535
    small = cv2.resize(full, preview.shape[1::-1], interpolation=cv2.INTER_AREA)
    # Les pixels à étoiles : ceux que l'image sans étoiles n'éclaire pas autant
    sky, _ = dev.preview({"stars": 0})
    where = (small - sky).mean(axis=2) > 0.05
    assert where.sum() > 100
    extra = (preview - small)[where]
    assert abs(extra.mean()) < 0.02
    assert np.abs(extra).mean() < 0.04


@pytest.mark.parametrize("palette", ["HOO", "MONO"])
@pytest.mark.parametrize("view", ["stack", "optics"])
def test_etapes_lourdes_fideles_a_la_loupe(built, monkeypatch, view, palette):
    """Pile brute et netteté optique : pas d'étoiles plus blanches que dans la loupe 1:1."""
    monkeypatch.setattr(develop, "PREVIEW", 150)
    dev = developer(built, "Ha", "OIII")
    recipe = {"palette": palette}
    preview = np.clip(dev.preview(recipe, view)[0], 0, 1)
    full = np.clip(dev.loupe(recipe, 0.5, 0.5, 10**6, 10**6, view), 0, 1).astype(np.float32)
    small = cv2.resize(full, preview.shape[1::-1], interpolation=cv2.INTER_AREA)
    y = small.mean(axis=2)
    where = y > np.median(y) + 0.1
    assert where.sum() > 100
    extra = np.abs(preview - small)
    assert extra[where].mean() < 0.005
    assert np.percentile(extra[where], 95) < 0.03


@pytest.mark.parametrize("view", ["stack", "optics", "starless"])
def test_etapes_lourdes_sans_valeur_negative(built, view):
    """Un négatif deviendrait une couleur vive dans le JPEG."""
    dev = developer(built, "Ha", "OIII")
    for image in (dev.preview({}, view)[0], dev.loupe({}, 0.5, 0.5, 10**6, 10**6, view)):
        assert image.min() >= 0 and image.max() <= 1


def test_export_sans_etoiles_ni_reglages_sans_pixel_blanc(built):
    """Toutes les étapes du ciel sautées et les étoiles à zéro : le noir reste noir."""
    dev = developer(built, "Ha", "OIII")
    recipe = {"stars": 0, "off": ["denoise", "detail", "colour", "tone"]}
    # Il faut des négatifs avant la dernière étape, sinon le test ne prouve rien
    dark = dev._preview_state("light", dev.recipe(recipe))["sky"] < -0.001
    assert dark.sum() > 20
    preview, _ = dev.preview(recipe)
    assert preview.min() >= 0 and preview.max() <= 1
    full = dev.full(recipe, lambda p: None)
    assert dev.scale == 1 and full.shape == dark.shape
    assert full[dark].max() == 0


@pytest.mark.parametrize("view", ["stack", "optics"])
def test_etapes_lourdes_sans_etoile_trouee(tmp_path, view):
    """Une étoile bien plus vive que la nébuleuse reste pleine : ni centre ni anneau noir."""
    sky = 0.03 + synth.nebula(400, 300, 0.05) + np.random.default_rng(1).normal(
        0, synth.NOISE, (300, 400)).astype(np.float32)
    full = synth.add_stars(sky.copy(), np.array([[200.0, 150.0, 8.0]]), fwhm=6)
    for kind, data in (("starless", sky), ("full", full), ("stack", full)):
        synth.write(tmp_path / f"{kind}.fit", data, floating=True)
    dev = develop.Developer([{"filter": "Ha", "margin": 4, "starless": "starless.fit",
                              "full": "full.fit", "stack": "stack.fit"}], tmp_path)
    recipe = {"palette": "MONO", "autocrop": 0}
    y0, _, x0, _ = dev.box(dev.recipe(recipe))
    for image in (dev.preview(recipe, view)[0], dev.loupe(recipe, 0.5, 0.5, 10**6, 10**6, view)):
        y = np.clip(image, 0, 1).mean(axis=2)
        profile = y[150 - y0, 200 - x0 : 200 - x0 + 14]
        assert profile[0] > 0.95
        assert np.diff(profile).max() < 0.05  # l'éclat ne remonte jamais en s'éloignant


@pytest.mark.parametrize("step", [2, 3, 6])
def test_les_paquets_gardent_toute_la_lumiere(step):
    light = np.random.default_rng(1).random((step * 7 + 1, step * 9 + 1)).astype(np.float32)
    parts, sizes = develop.packets(light, step), develop.shares(step)
    assert sum(sizes) == step**2 and min(sizes) > 0 and len(parts) == len(sizes)
    mean = sum(n * a for n, a in zip(sizes, parts, strict=True)) / step**2
    np.testing.assert_allclose(mean, cv2.resize(light[: step * 7, : step * 9], (9, 7),
                                                interpolation=cv2.INTER_AREA), rtol=1e-5)
    assert (parts[0] >= parts[-1]).all()


def test_loupe_egale_export(scaled):
    """La loupe 1:1 montre exactement la zone correspondante de l'export."""
    full = scaled.full({}, lambda p: None).astype(np.float32) / 65535
    loupe = scaled.loupe({}, 0.5, 0.5, width=300, height=200)
    y0, y1, x0, x1 = scaled.box(scaled.recipe({}))
    y, x = int((y1 - y0) / 2 - 100), int((x1 - x0) / 2 - 150)
    difference = np.abs(full[y : y + 200, x : x + 300] - loupe)
    assert difference.max() < 0.01
    assert difference.mean() < 0.001


# --------------------------------------------------------------- cadrage et rotation

def export(dev, **recipe):
    return dev.full(recipe, lambda p: None).astype(np.float32) / 65535


def test_tourner_ou_recadrer_ne_recalcule_rien(built):
    """L'angle et le cadre n'agissent qu'à la sortie."""
    dev = developer(built, "Ha", "OIII")
    dev.preview({})
    for change in ({"angle": 13}, {"angle": 90}, {"crop_left": 10, "crop_bottom": 20}):
        _, info = dev.preview(change)
        assert info["computed"] == [], change


@pytest.mark.parametrize("angle", [90, 180, -180, -90, 270])
def test_quarts_de_tour_exacts(built, angle):
    """Un quart de tour ne rééchantillonne aucun pixel (270 équivaut à -90)."""
    dev = developer(built, "Ha", "OIII")
    straight = dev.full({}, lambda p: None)
    turns = -round(angle / 90)
    np.testing.assert_array_equal(dev.full({"angle": angle}, lambda p: None),
                                  np.rot90(straight, turns))


@pytest.mark.parametrize("angle", [-137, -90, -45, -3.5, 0.2, 17, 45, 89, 91, 179])
def test_angle_libre_sans_coin_vide(built, angle):
    """Le cadre tourné reste entièrement dans la zone utile."""
    dev = developer(built, "Ha", "OIII")
    recipe = dev.recipe({"angle": angle})
    y0, y1, x0, x1 = box = dev.box(recipe)
    view = develop.View.build(recipe, box)
    corners = np.array([[x, y, 1] for x in (0, view.width) for y in (0, view.height)], float)
    source = corners @ view.matrix().T
    assert source[:, 0].min() >= x0 - 0.01 and source[:, 0].max() <= x1 + 0.01
    assert source[:, 1].min() >= y0 - 0.01 and source[:, 1].max() <= y1 + 0.01
    assert view.width * view.height > 0.3 * (x1 - x0) * (y1 - y0)


def test_recadrage_manuel(built):
    """Recadrer retire les pourcentages demandés, sans décaler le reste."""
    dev = developer(built, "Ha", "OIII")
    whole = export(dev)
    part = export(dev, crop_left=10, crop_right=20, crop_top=5)
    h, w = whole.shape[:2]
    left, right, top = round(w * 0.10), round(w * 0.20), round(h * 0.05)
    assert part.shape == (h - top, w - left - right, 3)
    assert np.abs(part - whole[top:, left : w - right]).max() < 0.005


@pytest.mark.parametrize("recipe", [
    {"angle": 17, "crop_left": 10, "crop_top": 5}, {"angle": 90, "crop_right": 15},
    {"angle": -101.5}], ids=["libre", "quart", "grand_angle"])
def test_loupe_tournee_egale_export(scaled, recipe):
    """Tournée et recadrée, la loupe reste la même zone que l'export."""
    full = export(scaled, **recipe)
    loupe = scaled.loupe(recipe, 0.4, 0.6, width=240, height=160)
    h, w = full.shape[:2]
    x, y = int(np.clip(0.4 * w - 120, 0, w - 240)), int(np.clip(0.6 * h - 80, 0, h - 160))
    difference = np.abs(full[y : y + 160, x : x + 240] - loupe)
    assert difference.max() < 0.01
    assert difference.mean() < 0.001


@pytest.mark.parametrize("angle", [17, -90])
def test_apercu_tourne_fidele(scaled, angle):
    """L'aperçu tourné montre le même cadrage que l'export."""
    preview, _ = scaled.preview({"angle": angle})
    full = export(scaled, angle=angle)
    assert preview.shape[0] == pytest.approx(full.shape[0] / 2, abs=1)
    assert preview.shape[1] == pytest.approx(full.shape[1] / 2, abs=1)
    small = cv2.resize(full, preview.shape[1::-1], interpolation=cv2.INTER_AREA)
    assert np.abs(small - preview).mean() < 0.02


@pytest.mark.parametrize("palette", [*develop.PALETTES, "MONO"])
def test_palettes(built, palette):
    """Chaque palette rend une image finie dans [0, 1]."""
    dev = developer(built, *FILTERS[:-1] if palette not in ("RGB", "DUO") else ["RGB"])
    assert palette in develop.available_palettes(dev.filters)
    image, _ = dev.preview({"palette": palette})
    assert image.shape[2] == 3 and np.isfinite(image).all()
    assert 0 <= image.min() and image.max() <= 1 and image.std() > 0.01


@pytest.mark.parametrize("style", develop.STYLES)
def test_styles(built, style):
    """Chaque style se rend sans NaN ; chaque étape peut aussi être sautée."""
    dev = developer(built, "Ha", "OIII")
    for extra in ({}, {"off": sorted(develop.CAN_SKIP)}):
        image, _ = dev.preview({**develop.STYLES[style], **extra})
        assert np.isfinite(image).all() and image.max() <= 1


GARBAGE = [
    {}, {"palette": {"a": 1}, "off": "gradient"}, {"off": [None, 3, "crop", "tone"]},
    {k: "abc" for p in develop.PARAMS.values() for k in p},
    {k: float("nan") for p in develop.PARAMS.values() for k in p if k != "palette"},
    {k: -1e30 for p in develop.PARAMS.values() for k in p if k != "palette"},
    {k: float("inf") for p in develop.PARAMS.values() for k in p if k != "palette"},
    {k: [1] for p in develop.PARAMS.values() for k in p if k != "palette"},
    {"optics": "x", "inconnu": object()},
]


def assert_valid(clean):
    for params in develop.PARAMS.values():
        for key, limits in params.items():
            if limits:
                assert limits[0] <= clean[key] <= limits[1], key
    assert 0 <= clean["optics"] <= 100
    assert set(clean["off"]) <= develop.CAN_SKIP
    assert clean["palette"] is None or len(clean["palette"]) <= 12


@pytest.mark.parametrize("recipe", GARBAGE)
def test_recette_absurde(built, recipe):
    """N'importe quelle entrée devient un réglage valide et rendable."""
    assert_valid(develop.sanitize(recipe))
    image, _ = developer(built, "Ha", "OIII").preview(recipe)
    assert np.isfinite(image).all()


def test_nettete_nan():
    """Une netteté NaN revient à une valeur valide."""
    assert_valid(develop.sanitize({"optics": float("nan")}))


def test_entier_geant():
    """Un entier démesuré venu d'un JSON ne fait pas planter."""
    assert_valid(develop.sanitize({"contrast": 10**400}))


# --------------------------------------------------------------- fond du ciel sur mesure

def uneven(h=400, w=600):
    y, x = np.mgrid[0:h, 0:w]
    x, y = 2 * (x + 0.5) / w - 1, 2 * (y + 0.5) / h - 1
    light = (0.03 * np.exp(-((x - 0.9) ** 2 + (y + 0.8) ** 2) / 0.5)
             + 0.02 * np.exp(-((x + 0.8) ** 2 + (y - 0.6) ** 2) / 0.4) + 0.006 * x)
    nebula = 0.03 * np.exp(-((x - 0.1) ** 2 * (w / h) ** 2 + (y + 0.1) ** 2) / 0.12)
    grain = np.random.default_rng(1).normal(0, 0.003, (h, w))
    return x[0], y[:, 0], light, nebula, (0.05 + light + nebula + grain).astype(np.float32)


@pytest.mark.parametrize("turned", [False, True], ids=["large", "haute"])
def test_lueur_irreguliere(turned):
    """Le cercle garde l'essentiel de la nébuleuse, et la lueur s'efface même dessous."""
    u, v, light, nebula, image = uneven()
    zone = [0.55, 0.45, 0.26]
    if turned:
        u, v, light, nebula, image = v, u, light.T, nebula.T, image.T
        zone = [0.45, 0.55, 0.26 * 1.5]
    def result(sky):
        left = image - sky
        error = cv2.GaussianBlur((left - nebula).astype(np.float32), (0, 0), 8)
        level = np.median(left[nebula < 1e-4])
        return np.std(error) / np.std(light), np.sum((left - level) * nebula) / np.sum(nebula**2)

    rest, kept = result(glow.fit(image, u, v, [zone])(u, v))
    assert rest < 0.25
    assert 0.85 < kept < 1.05
    # Mieux que « Forte », sur les deux plans
    old_rest, old_kept = result(develop.surface(
        develop.fit_background(image, u, v, 3), 3, u, v))
    assert rest < 0.75 * old_rest
    assert kept > old_kept + 0.08


@pytest.mark.parametrize("zones", [[], [[0.5, 0.5, 1.0]], [[0.0, 0.0, 0.5], [1.0, 1.0, 0.7]]])
def test_cercles_extremes(zones):
    u, v, _, _, image = uneven(200, 300)
    sky = glow.fit(image, u, v, zones)(u, v)
    assert np.isfinite(sky).all()
    assert 0 < sky.min() and sky.max() < 0.15


def test_cercles_dans_la_recette(built):
    assert develop.sanitize({"zones": [[0.5, 0.4, 0.2], [2, 0, 1], "a", [0.1, None, 1]]})[
        "zones"] == [[0.5, 0.4, 0.2]]
    dev = developer(built, "Ha")
    first, info = dev.preview({"gradient": 4, "zones": [[0.5, 0.5, 0.2]]})
    _, moved = dev.preview({"gradient": 4, "zones": [[0.4, 0.5, 0.2]]})
    assert moved["computed"][0] == "gradient"
    dev.preview({"gradient": 1})
    _, unused = dev.preview({"gradient": 1, "zones": [[0.4, 0.5, 0.2]]})
    assert unused["computed"] == []  # sans effet hors du mode sur mesure
    # Le milieu de l'aperçu est le milieu de la zone utile, même tourné
    for angle in (0, 90, 30):
        _, info = dev.preview({"angle": angle, "autocrop": 0})
        a, b, c, d, e, f, wide = info["place"]
        assert (a + b) / 2 + c == pytest.approx(0.5, abs=0.01)
        assert (d + e) / 2 + f == pytest.approx(0.5, abs=0.01)
        assert wide >= 1


def cloudy(cover, h=480, w=720):
    """Ciel, lueur connue, et nébuleuse pleine de filaments qui couvre `cover` de l'image."""
    rng = np.random.default_rng(3)
    y, x = np.mgrid[0:h, 0:w]
    u, v = 2 * (x + 0.5) / w - 1, 2 * (y + 0.5) / h - 1
    light = 0.01 * (u - v + 0.8 * u**2 - 0.6 * u * v + 0.7 * u**3)  # à la portée d'une surface
    threads = sum(cv2.GaussianBlur(rng.normal(0, s, (h, w)), (0, 0), s) for s in (6, 12, 40))
    shape = 1 / (1 + (np.hypot(u + 0.3, (v - 0.2) * h / w) / cover) ** 6)
    nebula = 0.02 * shape * np.clip(1 + 1.5 * threads, 0, None)
    image = 0.05 + light + nebula + rng.normal(0, 0.002, (h, w))
    return u[0], v[:, 0], light, image.astype(np.float32)


def test_fond_auto():
    """« Auto » suit la vraie lueur mieux que toutes les forces, et trouve l'objet."""
    u, v, light, image = cloudy(0.3)
    error = {n: np.std(develop.surface(develop.fit_background(image, u, v, n), n, u, v) - light)
             for n in (1, 2, 3)}
    found = develop.fit_auto(image, u, v)
    assert np.std(develop.surface(found.k, 3, u, v) - light) < 0.8 * min(error.values())
    assert found.doubt < glow.DOUBT
    x, y, r = glow.suggest([found.details], u, v)
    assert np.hypot(x - 0.35, (y - 0.6) * 480 / 720) < 0.08
    assert 0.1 < r < 0.25


def test_fond_auto_doute():
    """Une nébuleuse partout : plus de ciel calme auquel se fier."""
    u, v, _, image = cloudy(3)
    assert develop.fit_auto(image, u, v).doubt > glow.DOUBT


def test_fond_auto_image_unie():
    u, v, _, image = cloudy(0.45, 60, 90)
    for flat in (np.zeros_like(image), np.full_like(image, 0.2)):
        found = develop.fit_auto(flat, u, v)
        assert np.isfinite(found.k).all() and found.doubt < glow.DOUBT
        assert np.isfinite(glow.suggest([found.details], u, v)).all()


def test_auto_dans_la_recette(built):
    dev = developer(built, "Ha", "OIII")
    _, info = dev.preview({"gradient": 5})
    doubt, x, y, r = info["auto"]
    assert doubt in (0, 1) and develop.clean_zones([[x, y, r]]) == [[x, y, r]]
    for other in ({"gradient": 1}, {"gradient": 5, "off": ["gradient"]}):
        assert dev.preview(other)[1]["auto"] is None
    dev.preview({"gradient": 5})
    assert dev.preview({"gradient": 5, "zones": [[0.1, 0.1, 0.1]]})[1]["computed"] == []


@pytest.mark.parametrize("level", [1, 4, 5])
def test_lueur_enlevee(built, level):
    """La vue montre la lueur seule, sans nébuleuse ni grain, avec l'éclat du ciel comme repère."""
    dev = developer(built, "Ha", "OIII")
    recipe = {"gradient": level, "zones": [[0.5, 0.5, 0.25]]}
    dev.preview(recipe)
    image, info = dev.preview(recipe, "glow")
    assert info["computed"] == []  # rien de ce qui est déjà fait n'est refait
    target = develop.sky_target(dev.recipe(recipe))
    assert image.min() == pytest.approx(target, abs=0.02)
    across = image.mean(axis=(0, 2))  # la lueur de ces piles monte vers la droite
    assert across[-1] > across[0] + 0.02
    assert np.abs(np.diff(image, axis=1)).max() < 0.01
    # À la loupe, le même endroit a la même couleur
    zoom = dev.loupe(recipe, 1, 0.5, 100, 80, "glow").mean(axis=(0, 1))
    near = image[image.shape[0] // 2, -50 // dev.scale]
    np.testing.assert_allclose(zoom, near, atol=0.01)


@pytest.mark.parametrize("recipe", [{"gradient": 0}, {"gradient": 3, "off": ["gradient"]}])
def test_aucune_lueur_enlevee(built, recipe):
    image, _ = developer(built, "Ha", "OIII").preview(recipe, "glow")
    assert np.ptp(image) < 1e-3


def test_sur_mesure_apercu_et_loupe(built):
    """La surface est la même en réduit et en taille réelle."""
    dev = developer(built, "Ha")
    r = dev.recipe({"gradient": 4, "zones": [[0.5, 0.5, 0.2]], "autocrop": 0})
    area = dev._area(r)
    sky = dev._stats("gradient", r, 1)["Ha"](*area.uv())
    y0, y1, x0, x1 = dev.box(r)
    full = dev._stats("gradient", r, 1)["Ha"](*dev._area(r, (y0, y1, x0, x1)).uv())
    s = dev.scale
    assert np.abs(sky - full[s // 2 :: s, s // 2 :: s][: sky.shape[0], : sky.shape[1]]).max() < 2e-4


@pytest.mark.parametrize("recipe", [
    {}, {"angle": 90}, {"angle": 12.3, "crop_left": 10, "crop_top": 7.35},
    {"crop_right": 33.33, "crop_bottom": 45, "autocrop": 0}])
def test_taille_annoncee(built, recipe):
    """La taille annoncée est celle du fichier exporté."""
    dev = developer(built, "Ha", "OIII")
    width, height = dev.preview(recipe)[1]["size"]
    assert dev.full(recipe, lambda p: None).shape[:2] == (height, width)


@pytest.mark.parametrize("angle", [0, 90, 180])
def test_miroir_exact(built, angle):
    """Le miroir inverse la gauche et la droite avant la rotation, sans toucher aux pixels."""
    dev = developer(built, "Ha", "OIII")
    straight = dev.full({}, lambda p: None)
    np.testing.assert_array_equal(dev.full({"mirror": 1, "angle": angle}, lambda p: None),
                                  np.rot90(straight[:, ::-1], -(angle // 90)))
    assert dev.preview({"mirror": 1})[1]["computed"] == [] or angle == 0


def test_miroir_incline_apercu_loupe_export(scaled):
    recipe = {"mirror": 1, "angle": 17, "crop_left": 10}
    full = export(scaled, **recipe)
    preview, _ = scaled.preview(recipe)
    small = cv2.resize(full, preview.shape[1::-1], interpolation=cv2.INTER_AREA)
    assert np.abs(small - preview).mean() < 0.02
    loupe = scaled.loupe(recipe, 0.4, 0.6, width=240, height=160)
    h, w = full.shape[:2]
    x, y = int(np.clip(0.4 * w - 120, 0, w - 240)), int(np.clip(0.6 * h - 80, 0, h - 160))
    assert np.abs(full[y : y + 160, x : x + 240] - loupe).max() < 0.01
    # Retourner l'image telle qu'on la voit : angle opposé, marges échangées
    plain = export(scaled, angle=-17, crop_right=10)
    assert np.abs(plain[:, ::-1] - full).mean() < 0.005


def test_bleu_et_orange():
    """Ha égal partout : le soufre donne l'orangé, l'oxygène le bleu, et le ciel reste neutre."""
    r = develop.sanitize({"palette": "BLUEGOLD"})
    sky = develop.sky_target(r)
    p = {"SII": np.float32([[sky, sky + 0.25, sky + 0.1]]),
         "Ha": np.float32([[sky, sky + 0.3, sky + 0.3]]),
         "OIII": np.float32([[sky, sky + 0.1, sky + 0.3]])}
    rgb, _ = develop.Light.compose(p, r)
    neutral, edge, core = rgb[0]
    assert np.ptp(neutral) < 1e-6
    assert edge[0] > edge[1] > edge[2]
    assert core[2] > core[1] > core[0]


def test_part_negative_retire():
    r = develop.sanitize({"palette": "CUSTOM",
                          "mix": {"Ha": [1, 0, -9], "OIII": [-0.5, 0, 1]}})
    assert r["mix"]["Ha"] == [1, 0, -4]
    p = {"Ha": np.full((2, 2), 0.6, np.float32), "OIII": np.full((2, 2), 0.4, np.float32)}
    rgb, _ = develop.Light.compose(p, r)
    np.testing.assert_allclose(np.maximum(rgb[0, 0], 0), [0.4, 0, 0], atol=1e-6)


def test_saturation_par_couleur(built):
    """Chaque curseur n'agit que sur sa couleur ; sans curseur, rien ne change."""
    orange, blue = [0.6, 0.45, 0.3], [0.2, 0.3, 0.7]
    x = {"sky": np.array([[orange, blue]], np.float32)}
    base = develop.sanitize({"palette": "CUSTOM", "degreen": 0})

    def spread(**vivid):
        r = {**base, "vivid": develop.clean_vivid(vivid)}
        return np.ptp(develop.Colour.apply(x, r, None, None)["sky"][0], axis=1)

    plain = spread()
    assert spread(blue=0, orange=0) == pytest.approx(plain)
    less = spread(orange=-100)
    assert less[0] < 0.02 and less[1] == pytest.approx(plain[1])
    more = spread(blue=30, cyan=30)
    assert more[1] > 1.1 * plain[1] and more[0] == pytest.approx(plain[0])
    assert develop.clean_vivid({"blue": 500, "red": "x", "pink": 5}) == {"blue": 100.0}
    # Sans effet hors de « Mon mélange », et seules les étapes d'après sont refaites
    dev = developer(built, "Ha", "OIII")
    assert dev.recipe({"palette": "HOO", "vivid": {"red": 50}})["vivid"] == {}
    dev.preview({"palette": "CUSTOM"})
    done = dev.preview({"palette": "CUSTOM", "vivid": {"red": 50}})[1]["computed"]
    assert done == ["colour", "tone", "stars"]


def test_teintes_sans_marche():
    """D'une teinte à la suivante, même autour du rouge, la saturation varie en douceur."""
    turn = np.radians(np.arange(0, 360, 1.0))
    rgb = np.stack([0.5 + 0.2 * np.cos(turn - k * 2 * np.pi / 3) for k in range(3)], -1)[None]
    gain = develop.Colour.by_hue(rgb.astype(np.float32), {"red": 100, "magenta": -100})[0, :, 0]
    assert gain[0] == pytest.approx(2.5, abs=0.01) and gain[300] == pytest.approx(0, abs=0.01)
    assert np.abs(np.diff(gain, append=gain[:1])).max() < 0.06


@pytest.mark.parametrize("palette", [*develop.PALETTES, "MONO"])
def test_melange_part_de_la_palette(built, palette):
    """« Mon mélange » commence par la même image, au pixel près ; un petit écart la change peu."""
    dev = developer(built, *FILTERS[:-1] if palette not in ("RGB", "DUO") else ["RGB"])
    names = list(dev.images)
    mix = develop.palette_mix(palette, names)
    assert set(mix) == set(names)
    base = {"base": palette if palette != "MONO" else None}
    named, _ = dev.preview({"palette": palette})
    same, _ = dev.preview({"palette": "CUSTOM", "mix": mix, **base})
    np.testing.assert_allclose(same, named, atol=1e-6)
    first = develop.Palette.names({"palette": palette}, names)[0]
    moved = {**mix, first: [mix[first][0] - 0.1, *mix[first][1:]]}
    near, _ = dev.preview({"palette": "CUSTOM", "mix": moved, **base})
    difference = np.abs(near - same)
    assert difference.max() > 0.002 and difference.mean() < 0.06


def test_base_absente_du_projet(built):
    dev = developer(built, "Ha", "OIII")
    absent = dev.recipe({"palette": "CUSTOM", "base": "SHO", "mix": {"Ha": [1, 0, 0]}})
    assert absent["base"] is None
    kept = dev.recipe({"palette": "CUSTOM", "base": "HOO", "mix": {"Ha": [0.9, 0.2, 0]}})
    assert kept["mix"] == {"Ha": [0.9, 0.2, 0], "OIII": [0, 0.8, 1]}
    assert dev.recipe({"palette": "HOO", "base": "HOO"})["base"] is None
    assert develop.sanitize({"base": ["x"]})["base"] is None


@pytest.mark.parametrize("palette", [p for p, need in develop.PALETTES.items()
                                     if set(need) <= {"SII", "Ha", "OIII"}])
def test_le_grain_ne_teinte_pas_le_ciel(palette):
    """Bruité ou non, un ciel garde la même couleur moyenne : l'export ressemble à l'aperçu."""
    rng = np.random.default_rng(2)
    area = develop.Area(0, 300, 0, 300, 1, 300, 300)
    r = {**develop.sanitize({"palette": palette}), "mix": None}
    clean = {n: np.full((300, 300), 0.02, np.float32) for n in develop.SHO3}
    noisy = {n: a + rng.normal(0, 0.06, a.shape).astype(np.float32) for n, a in clean.items()}
    stats = {n: (-0.1, 2.5, 0.2) for n in clean}

    def colour(planes):
        x = {n: (a, a) for n, a in planes.items()}
        return develop.Light.apply(x, r, stats, area)["sky"]

    grain = colour(noisy)
    assert np.abs(grain.mean((0, 1)) - colour(clean).mean((0, 1))).max() < 0.012


@pytest.mark.parametrize("shape", [(1, 37, 53), (3, 300, 41), (1, 720, 1)])
def test_fits_ecrit_comme_astropy(tmp_path, shape):
    """Même fichier, octet pour octet, que celui de la bibliothèque astropy."""
    data = np.random.default_rng(1).normal(0, 1, shape).astype(np.float32)
    pipeline.write_fits(tmp_path / "a.fit", data, FILTER="Ha", LIVETIME=12.5)
    with fits.open(tmp_path / "a.fit") as hdus:
        hdus.verify("exception")
        header = hdus[0].header
        flipped = data[:, ::-1]
        np.testing.assert_array_equal(hdus[0].data, flipped[0] if len(data) == 1 else flipped)
        fits.PrimaryHDU(hdus[0].data, header).writeto(tmp_path / "b.fit")
    assert (tmp_path / "a.fit").read_bytes() == (tmp_path / "b.fit").read_bytes()
    assert not list(tmp_path.glob("*.tmp"))
