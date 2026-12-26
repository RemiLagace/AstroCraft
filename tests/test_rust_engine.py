"""Alignement et empilement par le moteur Rust, comparés à la vérité connue."""

import cv2
import numpy as np
import pytest
import synth
from rusttools import ToolError

SPARSE = synth.field(seed=7, count=90, peaks=(0.03, 0.5))
CROWD = synth.field(seed=7, count=200, peaks=(0.05, 0.5))
INNER = np.s_[20:-20, 20:-20]

# --------------------------------------------------------------- alignement

GRID = np.array([[x, y] for x in (60, 320, 580) for y in (60, 250, 440)], float)


@pytest.mark.parametrize("matrix", [
    synth.transform(17.3, -9.6),
    synth.transform(3.4, 5.1, degrees=2.0),
    synth.transform(-4.2, 7.7, degrees=180.4),  # retournement au méridien
], ids=["decalage", "rotation", "meridien"])
def test_recalage(tools, matrix):
    """La transformation retrouvée est juste à mieux que 0,3 px sur tout le champ."""
    sky = synth.field()
    reference = tools.value("find_stars", synth.frame(sky, seed=1))
    moved = tools.value("find_stars", synth.frame(sky, matrix, seed=2))
    found = tools.value("match", stars=moved, reference=reference)
    gap = synth.apply(np.reshape(found["matrix"], (3, 3)), GRID) - synth.apply(matrix, GRID)
    assert np.linalg.norm(gap, axis=1).max() < 0.3
    assert found["error"] < 0.3


@pytest.mark.parametrize("seed", [2, 3, 4, 5])
def test_champs_sans_rapport(tools, seed):
    """Deux champs différents ne s'alignent jamais."""
    a, b = (tools.value("find_stars", synth.frame(synth.field(s))) for s in (1, seed))
    assert min(len(a), len(b)) > 50  # de quoi se tromper
    assert tools.value("match", stars=a, reference=b) is None


# --------------------------------------------------------------- empilement

def anchored(folder, count, sky=SPARSE, **common) -> list[str]:
    """Référence sans décalage (repère de la vérité), suivie de poses décalées."""
    first = synth.write(folder / "ref.fits", synth.frame(sky, seed=999, **common),
                        IMAGETYP="Light", FILTER="Ha", EXPTIME=120.0)
    return [first, *synth.lights(folder, sky, count - 1, **common)]


def light(path, image, **header) -> str:
    return synth.write(path, image, IMAGETYP="Light", FILTER="Ha", EXPTIME=60.0, **header)


def test_bruit_en_racine_de_n(tools, tmp_path):
    """Quatre fois plus de poses : deux fois moins de bruit."""
    paths = anchored(tmp_path, 16, noise=0.01)
    inner = np.s_[30:-30, 30:-30]
    mask = synth.empty_mask(SPARSE, (synth.H, synth.W), 9)[inner]
    noise = {n: np.std(tools.stack(paths[:n])[0][0][inner][mask]) for n in (4, 16)}
    assert noise[4] < 0.01 / np.sqrt(4) * 1.2
    assert noise[16] < 0.01 / np.sqrt(16) * 1.2
    assert 0.42 < noise[16] / noise[4] < 0.62


def trace(columns=(40, 600), width=3) -> np.ndarray:
    """Pixels d'une traînée droite."""
    trail, along = np.zeros((synth.H, synth.W), bool), np.arange(*columns)
    for k in range(width):
        trail[(60 + 0.55 * along).astype(int) + k, along] = True
    return trail


def test_satellite_et_pixels_chauds(tools, tmp_path):
    """Une traînée et des pixels chauds présents sur une seule pose disparaissent."""
    paths = anchored(tmp_path, 8)
    bad = np.where(trace(), 0.9, synth.frame(SPARSE, seed=55))
    hot = np.random.default_rng(3).integers(40, 440, (30, 2))
    bad[hot[:, 0], hot[:, 1]] = 1.0
    clean = tools.stack(paths)[0][0]
    dirty = tools.stack([*paths, light(tmp_path / "bad.fits", bad)])[0][0]
    assert np.abs(dirty - clean)[INNER].max() < 0.01  # la traînée valait +0,85
    mask = synth.empty_mask(SPARSE, clean.shape)[INNER]
    assert np.abs(dirty[INNER][mask] - synth.SKY).max() < 0.012


def test_carte_des_poses_utilisees(tools, tmp_path):
    """La traînée ne retire qu'une pose, et seulement là où elle passe."""
    paths = anchored(tmp_path, 8)
    ninth, trail = synth.frame(SPARSE, seed=55), trace()
    data, about, used = tools.stack(
        [*paths, light(tmp_path / "bad.fits", np.where(trail, 0.9, ninth))])
    ref_data, _, ref_used = tools.stack([*paths, light(tmp_path / "good.fits", ninth)])
    without = tools.stack(paths)[0]
    # Le couloir retiré est plus large que la trace : ses bords pâles partent aussi
    near = cv2.dilate(trail.astype(np.uint8), np.ones((45, 45))).astype(bool)
    far = np.zeros_like(trail)
    far[INNER] = True
    far &= ~near
    on = trail & (cv2.erode(trail.astype(np.uint8), np.ones((3, 1))) > 0)
    assert about["trails"] == 1
    assert used.shape == data.shape[1:]
    assert used[on].max() <= 8
    assert np.median(used[on]) == 8
    assert np.median(used[far]) == 9
    assert (used[far] == ref_used[far]).mean() > 0.999  # le reste de la pose sert toujours
    assert np.abs(data - ref_data)[0][far].max() < 0.002
    difference = (data - without)[0][on]  # sous la traînée : moyenne des huit autres
    assert np.abs(difference).mean() < 0.0005
    assert np.abs(difference).max() < 0.005


def test_trace_pale_avec_trois_poses(tools, tmp_path):
    """Trop peu de poses et trace sous le bruit : seule la détection explicite l'enlève."""
    paths = anchored(tmp_path, 2)
    third, trail = synth.frame(SPARSE, seed=55), trace((0, 640), 5)
    bad = light(tmp_path / "bad.fits", third + trail * 1.5 * synth.NOISE)
    data, _, used = tools.stack([*paths, bad])
    reference = tools.stack([*paths, light(tmp_path / "good.fits", third)])[0]
    inner = np.zeros_like(trail)
    inner[INNER] = True
    assert np.median(used[trail & inner]) == 2
    left = (data - reference)[0][trail & inner].mean()
    assert abs(left) < 0.1 * synth.NOISE  # sans détection : 0,5 fois le bruit


def test_trace_courte_eblouissante(tools, tmp_path):
    """Elle peut échapper à la recherche des traces : le rejet l'enlève quand même."""
    paths = anchored(tmp_path, 8)
    yy, xx = np.mgrid[0 : synth.H, 0 : synth.W]
    across, along = (yy - 0.55 * xx - 60) / np.hypot(1, 0.55), (xx > 200) & (xx < 450)
    streak = 400 * synth.NOISE * np.exp(-4 * np.log(2) * (across / 5) ** 2) * along
    bad = np.clip(synth.frame(SPARSE, seed=55) + streak, 0, 1)
    dirty = tools.stack([*paths, light(tmp_path / "bad.fits", bad)])[0][0]
    left = (dirty - tools.stack(paths)[0][0])[streak > synth.NOISE / 2]
    assert np.abs(left).max() < 0.01  # elle valait +0,95


def test_aigrette_n_est_pas_un_satellite(tools, tmp_path):
    """Une droite revue au même endroit du ciel est gardée, un vrai passage est masqué."""
    spike = np.zeros((synth.H, synth.W))
    spike[:, 318:323] = 4 * synth.NOISE  # aigrette d'une étoile hors du champ
    paths = []
    for i in range(6):
        move = 5 * i
        a = synth.frame(SPARSE, synth.transform(dx=move), seed=i) + np.roll(spike, -move, 1)
        if i == 3:
            a += trace((0, 640), 5) * 4 * synth.NOISE
        paths.append(light(tmp_path / f"{i}.fits", a))
    alone = [len(tools.value("find_trails", synth.frame(SPARSE, seed=i) + spike))
             for i in range(2)]
    assert alone == [1, 1]  # vue seule, elle ressemble à une trace
    data, about, _ = tools.stack(paths)
    assert [len(s["trails"]) for s in about["streaks"]] == [1]
    x0, y0, x1, y1, _ = about["streaks"][0]["trails"][0]
    assert (y1 - y0) / (x1 - x0) == pytest.approx(0.55, abs=0.02)
    mask = synth.empty_mask(SPARSE, spike.shape)[40:-40]
    on, beside = (np.median(data[0][40:-40, x][mask[:, x]])
                  for x in (np.s_[319:322], np.s_[340:360]))
    assert on - beside == pytest.approx(4 * synth.NOISE, rel=0.1)


def test_moyenne_des_poses_restantes(tools):
    """Le pixel rejeté est exclu : moyenne exacte des autres, compte exact."""
    cube = np.random.default_rng(0).normal(0.1, 0.001, (9, 5, 7)).astype(np.float32)
    cube[4, 2, 3] = 0.9
    out, used = (a[0] for a in tools.run("clipped_mean", *cube, floor=0.001)[1])
    assert used[2, 3] == 8
    assert out[2, 3] == pytest.approx(np.delete(cube[:, 2, 3], 4).mean(), abs=1e-7)
    assert used.sum() >= 9 * used.size - 3


def flux(image, x, y) -> float:
    return synth.aperture(image - synth.SKY, x, y)


def test_flux_des_etoiles_conserve(tools, tmp_path):
    """La photométrie de la pile correspond à celle du ciel d'origine."""
    data = tools.stack(anchored(tmp_path, 8))[0][0]
    truth = synth.frame(SPARSE, noise=0)
    bright = SPARSE[SPARSE[:, 2] > 0.1]
    assert len(bright) > 20
    for x, y, peak in bright:
        assert flux(data, x, y) == pytest.approx(flux(truth, x, y), rel=0.04), (x, y, peak)


def test_transparence_et_gradient_normalises(tools, tmp_path):
    """Une pose voilée, au fond différent, est ramenée au niveau des autres."""
    paths = anchored(tmp_path, 5)
    veiled = synth.frame(SPARSE, transparency=0.6, sky=0.11, slope=(0.04, -0.02), seed=77)
    paths.append(light(tmp_path / "voile.fits", veiled))
    data, about, used = tools.stack(paths)
    assert about["count"] == 6
    # Mal ramenée, elle s'écarterait des autres et serait rejetée presque partout
    assert np.median(used[INNER]) == 6 and about["coverage"] > 0.98
    mask = synth.empty_mask(SPARSE, data[0].shape)[INNER]
    assert np.abs(data[0][INNER][mask] - synth.SKY).mean() < 0.002
    truth = synth.frame(SPARSE, noise=0)
    ratios = [flux(data[0], x, y) / flux(truth, x, y) for x, y, peak in SPARSE if peak > 0.1]
    assert np.median(ratios) == pytest.approx(1, abs=0.03)
    # Deux poses seulement, la voilée comprise : aucun rejet ne peut plus cacher une erreur
    two = tools.stack([paths[0], paths[-1]])[0][0]
    ratios = [flux(two, x, y) / flux(truth, x, y) for x, y, peak in SPARSE if peak > 0.1]
    assert np.median(ratios) == pytest.approx(1, abs=0.03)
    assert abs(np.median(two[INNER][mask]) - synth.SKY) < 0.001


def test_deux_poses(tools, tmp_path):
    """Le minimum de deux poses donne leur moyenne."""
    data, about, _ = tools.stack(anchored(tmp_path, 2))
    assert about["count"] == 2
    assert np.isfinite(data).all()
    assert np.median(data) == pytest.approx(synth.SKY, abs=0.001)


def test_annulation(tools, tmp_path):
    """L'annulation interrompt l'empilement sans finir les bandes restantes."""
    paths = anchored(tmp_path, 6)

    def reports(cancel):
        return tools.run("stack", lights=tools.photos(*paths), files=[], rejection="normal",
                         reference=0, stuck=[], cancel=cancel)[0]

    whole = reports(10**6)
    assert not whole["cancelled"]
    stopped = reports(1)
    assert stopped["cancelled"] and stopped["reports"] <= whole["reports"]


def test_pas_assez_de_poses(tools, tmp_path):
    """Une seule pose par filtre ne suffit pas."""
    lone = tools.photos(light(tmp_path / "a.fits", synth.frame(SPARSE)))
    with pytest.raises(ToolError) as error:
        tools.value("group_lights", photos=lone)
    assert error.value.code == "not_enough_frames"


# --------------------------------------------------------------- darks, flats et bias

def calibration_set(tools, folder, flat_levels=(0.4, 0.5, 0.45), pedestal=0.0):
    """Poses vignettées avec courant d'obscurité, flats, darks et éventuellement bias."""
    yy, xx = np.mgrid[0 : synth.H, 0 : synth.W]
    r2 = ((xx - synth.W / 2) ** 2 + (yy - synth.H / 2) ** 2) / (synth.W**2 + synth.H**2) * 4
    vignette = (1 - 0.45 * r2).astype(np.float32)
    thermal = (0.02 + 0.03 * np.exp(-((xx - synth.W) ** 2 + yy**2) / 150**2)).astype(np.float32)
    thermal += pedestal
    rng = np.random.default_rng(8)

    def noisy(a):
        return a + rng.normal(0, 0.001, a.shape).astype(np.float32)

    for i in range(5):
        sky = synth.frame(SPARSE, synth.transform(i * 2.3, -i * 1.7), sky=0.2, seed=i)
        synth.write(folder / f"l{i}.fits", sky * vignette + thermal, IMAGETYP="Light",
                    FILTER="Ha", EXPTIME=120.0)
        synth.write(folder / f"d{i}.fits", noisy(thermal), IMAGETYP="Dark", EXPTIME=120.0)
    for i, level in enumerate(flat_levels):
        synth.write(folder / f"f{i}.fits", noisy(vignette * level + pedestal), IMAGETYP="Flat",
                    FILTER="Ha", EXPTIME=1.0)
    if pedestal:
        for i in range(3):
            synth.write(folder / f"b{i}.fits", noisy(np.full_like(vignette, pedestal)),
                        IMAGETYP="Bias", EXPTIME=0.0)
    files = tools.value("scan", folders=[str(folder)])["frames"]
    return files, sorted((f for f in files if f["kind"] == "light"), key=lambda f: f["name"])


def test_dark_et_flat(tools, tmp_path):
    """Après calibration, le champ vignetté redevient plat à 1 % près."""
    files, lights = calibration_set(tools, tmp_path)
    chosen = tools.value("calibrate", files=files, light=lights[:1])
    assert [len(chosen[k]) for k in ("dark", "flat", "bias")] == [5, 3, 0]
    data = tools.stack([f["path"] for f in lights], files)[0][0]
    mask = synth.empty_mask(SPARSE, data.shape, 12)
    blocks = [np.median(data[y : y + 60, x : x + 60][mask[y : y + 60, x : x + 60]])
              for y in range(20, 420, 60) for x in range(20, 560, 60)]
    assert (max(blocks) - min(blocks)) / np.median(blocks) < 0.01


def test_flats_de_niveaux_differents_avec_bias(tools, tmp_path):
    """Le flat maître reste proportionnel au vignettage même si la lampe varie."""
    files, lights = calibration_set(tools, tmp_path, (0.25, 0.5, 0.6), pedestal=0.05)
    _, (_, flat) = tools.run("calibrate", files=files, light=lights[:1], build=True)
    yy, xx = np.mgrid[0 : synth.H, 0 : synth.W]
    r2 = ((xx - synth.W / 2) ** 2 + (yy - synth.H / 2) ** 2) / (synth.W**2 + synth.H**2) * 4
    vignette = 1 - 0.45 * r2
    error = flat[0] / (vignette / np.median(vignette)) - 1
    # Moyenne par blocs : on cherche une erreur systématique, pas le grain des 3 flats
    h, w = (n // 20 * 20 for n in error.shape)
    blocks = error[:h, :w].reshape(h // 20, 20, w // 20, 20).mean(axis=(1, 3))
    assert np.abs(blocks).max() < 0.003


def info(kind, **keys) -> dict:
    """Une photo telle que l'inventaire la décrit."""
    return {"id": "", "path": f"{kind}{sorted(keys.items())}", "name": "", "kind": kind,
            "filter": "Ha", "bayer": False, "exposure": 120.0, "gain": None, "offset": None,
            "temperature": None, "date": "", "object": "", "width": 4, "height": 4,
            "calibrated": False, "size": 0, "mtime": 0.0, **keys}


@pytest.mark.parametrize(("dark", "note"), [
    ({"exposure": 60.0}, "dark_exposure"), ({"gain": 200.0}, "dark_gain"),
    ({"temperature": 12.0}, "dark_temperature"), ({"width": 8}, "dark_size")])
def test_dark_incompatible_ecarte_et_explique(tools, dark, note):
    one = info("light", gain=100.0, temperature=-10.0)
    other = info("dark", **{"gain": 100.0, "temperature": -10.0, **dark})
    chosen = tools.value("calibrate", files=[one, other], light=[one])
    assert chosen["dark"] == []
    assert chosen["about"] == {"state": "none", "dark": 0, "flat": 0, "bias": 0, "notes": [note]}


def test_reglage_inconnu_ne_bloque_pas(tools):
    one = info("light")
    about = tools.value("calibrate", files=[one, info("dark", gain=100.0)], light=[one])["about"]
    assert (about["state"], about["dark"], about["notes"]) == ("auto", 1, [])


def test_dark_de_flat(tools):
    """Les darks à la durée des flats corrigent les flats, pas les photos."""
    one, short, flat = info("light"), info("dark", exposure=2.0), info("flat", exposure=2.0)
    chosen = tools.value("calibrate", files=[one, short, flat], light=[one])
    assert [chosen[k] for k in ("dark", "flat", "bias", "flatdark")] == [
        [], [flat["path"]], [], [short["path"]]]


def test_calibration_deja_faite(tools):
    """Des poses déjà calibrées ne reçoivent ni dark ni flat."""
    one = info("light", calibrated=True)
    chosen = tools.value("calibrate", files=[one, info("dark"), info("flat")], light=[one])
    assert chosen["about"]["state"] == "done"
    assert not any(chosen[k] for k in ("dark", "flat", "bias", "flatdark"))


# --------------------------------------------------------------- capteur

@pytest.mark.parametrize("pattern", ["RGGB", "GRBG"])
@pytest.mark.parametrize(("roworder", "height"), [
    ("TOP-DOWN", 500), ("BOTTOM-UP", 500), ("BOTTOM-UP", 501)])
def test_bayer(tools, tmp_path, pattern, roworder, height):
    """Chaque couleur ressort dans le bon canal, quel que soit le sens de lecture."""
    levels = {"R": 0.3, "G": 0.15, "B": 0.06}
    paths = []
    for i in range(3):
        base = synth.frame(SPARSE, synth.transform(2.3 * i, -1.9 * i), height=height, sky=0.0,
                           noise=0, seed=i)
        stored = (base if roworder == "TOP-DOWN" else base[::-1]).copy()
        for k, colour in enumerate(pattern):  # BAYERPAT suit l'ordre de stockage
            stored[k // 2 :: 2, k % 2 :: 2] += levels[colour]
        stored += np.random.default_rng(i).normal(0, synth.NOISE, stored.shape)
        shown = stored if roworder == "TOP-DOWN" else stored[::-1]
        paths.append(synth.write(tmp_path / f"{i}.fits", shown, roworder, BAYERPAT=pattern,
                                 IMAGETYP="Light"))
    data = tools.stack(paths)[0]
    assert data.shape == (3, height, synth.W)
    mask = synth.empty_mask(SPARSE, data.shape[1:])
    for c, colour in enumerate("RGB"):
        assert np.median(data[c][mask]) == pytest.approx(levels[colour], abs=0.003), colour


@pytest.mark.parametrize("colours", [False, True])
def test_points_chauds_sans_toucher_aux_etoiles(tools, colours):
    r = np.random.default_rng(3)
    y, x = np.mgrid[:300, :300]
    a = r.normal(0.1, 0.001, (300, 300)).astype(np.float32)
    for cx, cy in r.uniform(10, 290, (40, 2)):
        a += np.float32(0.3 * np.exp(-((x - cx) ** 2 + (y - cy) ** 2) / 2 / 0.9**2))
    clean = a.copy()
    spots = r.choice(np.flatnonzero(np.abs(clean - 0.1).ravel() < 0.005), 200, replace=False)
    a.ravel()[spots] += 0.2
    where, values = tools.value("odd_pixels", a, colours=colours)
    assert np.isin(spots, where).mean() > 0.95
    a.ravel()[where] = values
    # Un point chaud collé à une étoile peut rester ; aucune étoile ne doit être entamée
    missed = np.setdiff1d(spots, where)
    a.ravel()[missed] = clean.ravel()[missed]
    assert np.abs(a - clean).max() < 0.02


@pytest.mark.parametrize("bayer", [None, "RGGB"])
def test_pixels_morts_retrouves_et_laisses_aux_autres_poses(tools, tmp_path, bayer):
    """Pixel bloqué à la valeur du ciel, amas et colonne morte : invisibles dans le résultat."""
    dead = np.zeros((synth.H, synth.W), bool)
    dead[:, 300] = True  # colonne morte
    dead[100:104, 100:104] = True  # amas
    dead[np.random.default_rng(5).integers(20, 480, 60),
         np.random.default_rng(6).integers(20, 620, 60)] = True  # bloqués près du ciel
    keys = {"BAYERPAT": bayer} if bayer else {}
    paths = {False: [], True: []}
    for i in range(8):
        a = synth.frame(SPARSE, synth.transform(5.3 * i, -4.1 * i), seed=i)
        paths[False].append(light(tmp_path / f"bon{i}.fits", a, **keys))
        a[dead] = synth.SKY + 0.004
        a[:, 300] = 0
        paths[True].append(light(tmp_path / f"mort{i}.fits", a, **keys))
    stuck = tools.value("find_stuck", photos=tools.photos(*paths[True]))
    assert np.array_equal(stuck, np.flatnonzero(dead))
    good = tools.stack(paths[False])[0]
    repaired = tools.stack(paths[True], stuck=stuck)[0]
    inner = np.s_[:, 60:-60, 60:-60]
    assert np.abs(repaired - good)[inner].max() < 0.02
    assert abs((repaired - good)[inner].mean()) < 1e-4


# --------------------------------------------------------------- nuages

def veil(i, thickness=0.6, glow=0.02) -> np.ndarray:
    """Pose dont le tiers gauche passe sous un nuage : étoiles affaiblies, ciel plus clair."""
    part = np.clip((230 - np.arange(synth.W, dtype=np.float32)) / 40, 0, 1)
    clear = synth.frame(CROWD, synth.transform(3.0 * i, -2.0 * i), noise=0) - synth.SKY
    noise = np.random.default_rng(50 + i).normal(0, synth.NOISE, clear.shape)
    return synth.SKY + clear * (1 - thickness * part) + glow * part + noise


def test_nuage_sur_toutes_les_poses_ne_troue_rien(tools, tmp_path):
    """Une zone qu'aucune pose n'a en clair reste remplie."""
    data, about, used = tools.stack([
        light(tmp_path / f"{i}.fits", veil(i, thickness=0.2 + 0.12 * i)) for i in range(5)])
    assert about["clouds"]
    edge = about["margin"]
    assert np.isfinite(data).all()
    assert used[edge:-edge, edge:-edge].min() >= 1


def test_voile_uniforme_et_ciel_clair(tools, tmp_path):
    """Un voile sur toute la photo se corrige par le gain : rien à retirer."""
    paths = [light(tmp_path / f"{i}.fits", synth.frame(
        CROWD, synth.transform(3.0 * i, 0), seed=i, transparency=0.5 if i == 3 else 1.0))
        for i in range(5)]
    assert tools.stack(paths)[1]["clouds"] == []
