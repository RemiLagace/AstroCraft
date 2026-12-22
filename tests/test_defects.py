"""Défauts du capteur montrés à l'utilisateur, et corrections qu'il peut refuser."""

import cv2
import numpy as np
import pytest
import synth
import test_engine as engine

from astrocraft import defects, library, pipeline, stacking
from astrocraft.jobs import Job
from astrocraft.project import ProjectStore, write_json

COLUMN, HOT = 300, (200, 150)  # colonne morte ; pixel chaud (x, y)


@pytest.fixture
def project(tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "home"))
    folder = tmp_path / "photos"
    for i in range(6):
        a = synth.frame(engine.SPARSE, synth.transform(0.4 * i, 0.0), seed=i)
        a[100:140, COLUMN] = 0
        a[HOT[1], HOT[0]] += 0.3
        synth.write(folder / f"{i}.fits", a, IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0)
    p = ProjectStore().create("defauts")
    write_json(p.path / "photos.json", {**library.scan([str(folder)]), "measures": {}})
    return p


def test_defauts_decrits(project):
    found = defects.describe(project)
    assert found["dead"][0] == {"box": [COLUMN, 100, COLUMN, 139], "count": 40, "kind": "dead"}
    assert {"box": [*HOT, *HOT], "count": 1, "kind": "hot"} in found["isolated"]
    assert found["total"]["dead"] == 40
    assert found["choice"] == stacking.FIXES


def test_vues(project):
    assert cv2.imdecode(np.frombuffer(defects.photo(project), np.uint8), 0).shape == (500, 640)
    view = cv2.imdecode(np.frombuffer(defects.zoom(project, *HOT), np.uint8), 0)
    side = (view.shape[1] - 12) // 2
    middle = np.s_[152:158, 152:158]
    assert view[:, :side][middle].min() > 240  # tel quel : le point chaud
    assert view[:, side + 12 :][middle].max() < 150  # corrigé
    defects.zoom(project, 0, 0)
    defects.zoom(project, 10**6, 10**6)  # hors de l'image : ramené au bord


def value(project):
    built = pipeline.build(project, Job("build", project.id))["built"][0]
    with pipeline.FitsImage(project.dir("cache") / built["stack"]) as im:
        return im.read()[HOT[1], HOT[0] : HOT[0] + 3].max(), built["stack"]


def test_correction_refusee(project):
    """Refuser une correction laisse le pixel dans la pile ; accepter redonne la pile d'avant."""
    fixed, name = value(project)
    assert fixed < 0.15
    for choice in ({"keep": [[*HOT, *HOT]]}, {"isolated": False}):
        project.update(pixels=stacking.clean_fixes(choice))
        kept, other = value(project)
        assert kept > fixed + 0.02
        assert other != name
    project.update(pixels=stacking.clean_fixes(None))
    assert value(project) == (fixed, name)


@pytest.mark.parametrize("raw", [
    None, 5, {"keep": 3}, {"keep": [[1, 2]]}, {"keep": [["a", 0, 0, 0]]}, {"keep": [[-1, 0, 0, 0]]},
    {"keep": [[10**9, 0, 0, 0]]}])
def test_choix_absurde(raw):
    assert stacking.clean_fixes(raw) == stacking.FIXES


@pytest.fixture
def crossed(tmp_path, monkeypatch):
    """Cinq photos, une trace pâle (1,5 fois le bruit) dans la dernière."""
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "home"))
    folder = tmp_path / "photos"
    columns = np.arange(synth.W)
    for i in range(5):
        a = synth.frame(engine.SPARSE, synth.transform(3.0 * i, -2.0 * i), seed=i)
        if i == 4:
            for k in range(5):
                a[(60 + 0.55 * columns).astype(int) + k, columns] += 1.5 * synth.NOISE
        synth.write(folder / f"{i}.fits", a, IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0)
    p = ProjectStore().create("trace")
    write_json(p.path / "photos.json", {**library.scan([str(folder)]), "measures": {}})
    return p


def test_trace_montree_puis_refusee(crossed):
    first = pipeline.build(crossed, Job("build", crossed.id))["built"][0]
    found = defects.describe_trails(crossed)
    assert len(found["trails"]) == 1
    trail = found["trails"][0]
    assert found["photos"][trail["photo"]]["name"] == "4.fits"
    x0, y0, x1, y1 = trail["line"]
    assert (y1 - y0) / (x1 - x0) == pytest.approx(0.55, abs=0.02)
    assert defects.trail_photo(crossed, trail["photo"])[:2] == b"\xff\xd8"

    def seen():
        view = cv2.imdecode(np.frombuffer(
            defects.trail_zoom(crossed, trail["photo"], trail["line"]), np.uint8), 0)
        return [float(v[40:50].mean() - v[:25].mean()) for v in (view[:90], view[98:])]

    photo, stacked = seen()
    assert photo > 20  # la trace ressort sur la photo
    assert abs(stacked) < photo / 6  # et a disparu de la pile
    for choice in ({"keep": [[trail["photo"], *trail["line"]]]}, {"mask": False}):
        crossed.update(trails=stacking.clean_trails(choice))
        again = pipeline.build(crossed, Job("build", crossed.id))["built"][0]
        assert again["stack"] != first["stack"]
        assert seen()[1] > photo / 12
        assert len(defects.describe_trails(crossed)["trails"]) == 1  # toujours proposée
    crossed.update(trails=stacking.clean_trails({}))
    assert pipeline.build(crossed, Job("build", crossed.id))["built"][0] == first


@pytest.mark.parametrize("raw", [
    None, [], {"keep": [["a", 1, 2, 3]]}, {"keep": [[1, 1, 2, 3, 4]]},
    {"keep": [["a", 1, 2, 3, 10**9]]}, {"keep": [["a", 1, 2, 3, None]]}])
def test_choix_de_traces_absurde(raw):
    assert stacking.clean_trails(raw) == stacking.TRAILS


def test_garder_une_trace_ne_touche_que_son_filtre(tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "home"))
    folder = tmp_path / "photos"
    for i, name in enumerate(["Ha"] * 3 + ["OIII"] * 3):
        a = synth.frame(engine.SPARSE, synth.transform(float(i), 0.0), seed=i)
        synth.write(folder / f"{i}.fits", a, IMAGETYP="Light", FILTER=name, EXPTIME=60.0)
    p = ProjectStore().create("filtres")
    write_json(p.path / "photos.json", {**library.scan([str(folder)]), "measures": {}})

    def stacks():
        frames = pipeline.graded(p)
        return frames, {k: n["stack"] for k, n in pipeline.Plan(p, frames).nodes.items()}

    frames, before = stacks()
    photo = next(f["id"] for f in frames if f["filter"] == "Ha")
    p.update(trails={"mask": True, "keep": [[photo, 0, 0, 9, 9]]})
    after = stacks()[1]
    assert after["Ha"] != before["Ha"]
    assert after["OIII"] == before["OIII"]


CROWD = synth.field(seed=7, count=200, peaks=(0.05, 0.5))


def veil(i, thickness=0.6, glow=0.02):
    """Pose dont le tiers gauche passe sous un nuage : étoiles affaiblies, ciel plus clair."""
    x = np.arange(synth.W, dtype=np.float32)
    part = np.clip((230 - x) / 40, 0, 1)
    rng = np.random.default_rng(50 + i)
    clear = synth.frame(CROWD, synth.transform(3.0 * i, -2.0 * i), noise=0) - synth.SKY
    return (synth.SKY + clear * (1 - thickness * part) + glow * part
            + rng.normal(0, synth.NOISE, clear.shape)).astype(np.float32)


@pytest.fixture
def cloudy(tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "home"))
    folder = tmp_path / "photos"
    for i in range(6):
        a = veil(i) if i == 5 else synth.frame(
            CROWD, synth.transform(3.0 * i, -2.0 * i), seed=i)
        synth.write(folder / f"{i}.fits", a, IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0)
    p = ProjectStore().create("nuage")
    photos = library.scan([str(folder)])
    write_json(p.path / "photos.json", {**photos, "measures": {}})
    # Pose sans décalage : la pile est alors dans le repère de CROWD
    p.update(reference=next(f["id"] for f in photos["frames"] if f["name"] == "0.fits"))
    return p


def test_nuage_montre_puis_garde(cloudy):
    def build():
        b = pipeline.build(cloudy, Job("build", cloudy.id))["built"][0]
        with pipeline.FitsImage(cloudy.dir("cache") / b["stack"]) as im:
            return b, im.read()

    first, clean = build()
    found = defects.describe_clouds(cloudy)["clouds"]
    assert [c["name"] for c in found] == ["5.fits"]
    zones = np.array([[int(c) for c in row] for row in found[0]["zones"]])
    assert zones[:, :7].mean() > 0.9  # nuage : 8 colonnes sur 24
    assert zones[:, 13:].sum() == 0
    assert found[0]["veil"] == pytest.approx(0.4, abs=0.1)
    view = cv2.imdecode(np.frombuffer(defects.cloud_zoom(cloudy, found[0]["photo"]), np.uint8), 0)
    assert view.shape == (300, 612)

    # Sans couture : le fond est le même de part et d'autre du bord, et loin de lui
    mask = synth.empty_mask(CROWD, clean.shape, 9)
    columns = [np.median(clean[40:-40, x : x + 30][mask[40:-40, x : x + 30]])
               for x in range(40, 580, 30)]
    assert np.ptp(columns) < 0.5 * synth.NOISE

    def flux(image, left, right):
        inside = [s for s in CROWD if left < s[0] < right and 50 < s[1] < 450 and s[2] > 0.1]
        return np.median([synth.aperture(image - columns[5], x, y, 5) / peak
                          for x, y, peak in inside])

    assert flux(clean, 50, 170) == pytest.approx(flux(clean, 300, 600), rel=0.03)
    for choice in ({"keep": [found[0]["photo"]]}, {"mask": False}):
        cloudy.update(clouds=stacking.clean_clouds(choice))
        again, dirty = build()
        assert again["stack"] != first["stack"]
        assert not np.array_equal(dirty, clean)
        assert len(defects.describe_clouds(cloudy)["clouds"]) == 1  # toujours proposé
    cloudy.update(clouds=stacking.clean_clouds(None))
    assert build()[0] == first


def test_nuage_sur_toutes_les_poses_ne_troue_rien(tmp_path):
    """Une zone qu'aucune pose n'a en clair reste remplie."""
    paths = [synth.write(tmp_path / f"{i}.fits", veil(i, thickness=0.2 + 0.12 * i),
                         IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0) for i in range(5)]
    data, info, _, used = engine.stack(paths)
    assert info["clouds"]
    edge = info["margin"]
    assert np.isfinite(data).all()
    assert used[edge:-edge, edge:-edge].min() >= 1


def test_voile_uniforme_et_ciel_clair(tmp_path):
    """Un voile sur toute la photo se corrige par le gain : rien à retirer."""
    paths = [synth.write(tmp_path / f"{i}.fits", synth.frame(
        CROWD, synth.transform(3.0 * i, 0), seed=i, transparency=0.5 if i == 3 else 1.0),
        IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0) for i in range(5)]
    assert engine.stack(paths)[1]["clouds"] == []


@pytest.mark.parametrize("raw", [None, 3, {"keep": "a"}, {"keep": [1, None, ["a"]]}])
def test_choix_de_nuages_absurde(raw):
    assert stacking.clean_clouds(raw) == stacking.CLOUDS
