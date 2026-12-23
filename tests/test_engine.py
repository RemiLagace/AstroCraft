"""Alignement, empilement et outils d'étoiles, comparés à la vérité connue."""

import time

import cv2
import numpy as np
import pytest
import synth
from conftest import job

from astrocraft import develop, library, quality, register, stacking, stars
from astrocraft.jobs import Cancelled

# --------------------------------------------------------------- alignement

GRID = np.array([[x, y] for x in (60, 320, 580) for y in (60, 250, 440)], float)


@pytest.mark.parametrize("matrix", [
    synth.transform(17.3, -9.6),
    synth.transform(3.4, 5.1, degrees=2.0),
    synth.transform(-4.2, 7.7, degrees=180.4),  # retournement au méridien
], ids=["decalage", "rotation", "meridien"])
def test_recalage(matrix):
    """La transformation retrouvée est juste à mieux que 0,3 px sur tout le champ."""
    sky = synth.field()
    reference = register.find_stars(synth.frame(sky, seed=1))
    moved = register.find_stars(synth.frame(sky, matrix, seed=2))
    found, _, error = register.match(moved, reference)
    difference = register.apply(found, GRID) - register.apply(matrix, GRID)
    assert np.linalg.norm(difference, axis=1).max() < 0.3
    assert error < 0.3


@pytest.mark.parametrize("seed", [2, 3, 4, 5])
def test_champs_sans_rapport(seed):
    """Deux champs différents ne s'alignent jamais."""
    a = register.find_stars(synth.frame(synth.field(1)))
    b = register.find_stars(synth.frame(synth.field(seed)))
    assert register.match(a, b) is None


# --------------------------------------------------------------- empilement

SPARSE = synth.field(seed=7, count=90, peaks=(0.03, 0.5))


def stack(paths, calibration=None, rejection="normal", a_job=None, reference=0, stuck=None):
    """Analyse et empile des fichiers ; la pose `reference` fixe le cadrage."""
    calibration = calibration or stacking.Calibration()
    frames = [stacking.Frame(library.read_info(synth.Path(p)), calibration, stuck=stuck)
              for p in paths]
    for f in frames:
        stacking.analyse(f)
    data, used, info = stacking.stack_filter(frames, frames[reference], rejection,
                                             a_job or job(), lambda p: None)
    return data, info, frames, used


def anchored(folder, others, count, sky=SPARSE, **common):
    """Référence sans décalage (repère de la vérité), suivie de poses décalées."""
    first = synth.write(folder / "ref.fits", synth.frame(sky, seed=999, **common),
                        IMAGETYP="Light", EXPTIME=120.0)
    return [first, *synth.lights(folder, sky, count - 1, **others, **common)]


def test_bruit_en_racine_de_n(tmp_path):
    """Quatre fois plus de poses : deux fois moins de bruit."""
    paths = anchored(tmp_path, {}, 16, noise=0.01)
    inner = np.s_[30:-30, 30:-30]
    mask = synth.empty_mask(SPARSE, (synth.H, synth.W), 9)[inner]
    noise = {n: np.std(stack(paths[:n])[0][0][inner][mask]) for n in (4, 16)}
    assert noise[4] < 0.01 / np.sqrt(4) * 1.2
    assert noise[16] < 0.01 / np.sqrt(16) * 1.2
    assert 0.42 < noise[16] / noise[4] < 0.62


def test_satellite_et_pixels_chauds(tmp_path):
    """Une traînée et des pixels chauds présents sur une seule pose disparaissent."""
    paths = anchored(tmp_path, {}, 8)
    bad = synth.frame(SPARSE, seed=55)
    rows = np.arange(40, 600)
    line = (60 + 0.55 * rows).astype(int)
    for k in range(3):
        bad[line[line + k < synth.H] + k, rows[line + k < synth.H]] = 0.9
    hot = np.random.default_rng(3).integers(40, 440, (30, 2))
    bad[hot[:, 0], hot[:, 1]] = 1.0
    paths.append(synth.write(tmp_path / "bad.fits", bad, IMAGETYP="Light"))
    clean = stack(paths[:-1])[0][0]
    dirty = stack(paths)[0][0]
    inner = np.s_[20:-20, 20:-20]
    assert np.abs(dirty - clean)[inner].max() < 0.01  # la traînée valait +0,85
    mask = synth.empty_mask(SPARSE, clean.shape)[inner]
    assert np.abs(dirty[inner][mask] - synth.SKY).max() < 0.012


def test_carte_des_poses_utilisees(tmp_path):
    """La traînée ne retire qu'une pose, et seulement là où elle passe."""
    paths = anchored(tmp_path, {}, 8)
    ninth = synth.frame(SPARSE, seed=55)
    trail = np.zeros(ninth.shape, bool)
    columns = np.arange(40, 600)
    for k in range(3):
        trail[(60 + 0.55 * columns).astype(int) + k, columns] = True
    good = synth.write(tmp_path / "good.fits", ninth, IMAGETYP="Light")
    bad = synth.write(tmp_path / "bad.fits", np.where(trail, 0.9, ninth), IMAGETYP="Light")
    data, _, _, used = stack([*paths, bad])
    ref_data, _, _, ref_used = stack([*paths, good])
    without = stack(paths)[0]
    # Le couloir retiré est plus large que la trace : ses bords pâles partent aussi
    near = cv2.dilate(trail.astype(np.uint8), np.ones((45, 45))).astype(bool)
    far = np.zeros_like(trail)
    far[20:-20, 20:-20] = True
    far &= ~near
    on = trail & (cv2.erode(trail.astype(np.uint8), np.ones((3, 1))) > 0)
    assert used.shape == data.shape[1:]
    assert used[on].max() <= 8
    assert np.median(used[on]) == 8
    assert np.median(used[far]) == 9
    assert (used[far] == ref_used[far]).mean() > 0.999  # le reste de la pose sert toujours
    assert np.abs(data - ref_data)[0][far].max() < 0.002
    difference = (data - without)[0][on]  # sous la traînée : moyenne des huit autres
    assert np.abs(difference).mean() < 0.0005
    assert np.abs(difference).max() < 0.005


def test_trace_pale_avec_trois_poses(tmp_path):
    """Trop peu de poses et trace sous le bruit : seule la détection explicite l'enlève."""
    paths = anchored(tmp_path, {}, 2)
    third = synth.frame(SPARSE, seed=55)
    trail = np.zeros(third.shape, bool)
    columns = np.arange(0, 640)
    for k in range(5):
        trail[(60 + 0.55 * columns).astype(int) + k, columns] = True
    bad = synth.write(tmp_path / "bad.fits", third + trail * 1.5 * synth.NOISE,
                      IMAGETYP="Light")
    good = synth.write(tmp_path / "good.fits", third, IMAGETYP="Light")
    data, _, _, used = stack([*paths, bad])
    reference = stack([*paths, good])[0]
    inner = np.zeros_like(trail)
    inner[20:-20, 20:-20] = True
    assert np.median(used[trail & inner]) == 2
    left = (data - reference)[0][trail & inner].mean()
    assert abs(left) < 0.1 * synth.NOISE  # sans détection : 0,5 fois le bruit


def test_aigrette_n_est_pas_un_satellite():
    """Une droite revue au même endroit du ciel est gardée, un vrai passage est masqué."""
    spike, pass_ = [100.0, 0, 110, 400, 12], [0.0, 50, 600, 300, 12]
    group = []
    for shift in (0.0, 30.0, 60.0):
        moved = np.array([spike]) - [shift, 0, shift, 0, 0]
        group.append(stacking.Frame({}, None, matrix=np.array(
            [[1, 0, shift], [0, 1, 0], [0, 0, 1]], float), trails=moved))
    group[1].trails = np.vstack([group[1].trails, pass_])
    stacking.keep_moving_trails(group)
    assert [len(f.trails) for f in group] == [0, 1, 0]
    assert group[1].trails[0].tolist() == pass_


def test_moyenne_des_poses_restantes():
    """Le pixel rejeté est exclu : moyenne exacte des autres, compte exact."""
    cube = np.random.default_rng(0).normal(0.1, 0.001, (9, 5, 7)).astype(np.float32)
    cube[4, 2, 3] = 0.9
    used = np.zeros((5, 7), np.uint16)
    out = stacking.clipped_mean(cube, np.ones(9), 0.001, used=used)
    assert used[2, 3] == 8
    assert out[2, 3] == pytest.approx(np.delete(cube[:, 2, 3], 4).mean(), abs=1e-7)
    assert used.sum() >= 9 * used.size - 3


def test_flux_des_etoiles_conserve(tmp_path):
    """La photométrie de la pile correspond à celle du ciel d'origine."""
    data = stack(anchored(tmp_path, {}, 8))[0][0]
    truth = synth.frame(SPARSE, noise=0) - synth.SKY
    for x, y, peak in SPARSE:
        if peak > 0.1:
            ratio = synth.aperture(data - synth.SKY, x, y) / synth.aperture(truth, x, y)
            assert ratio == pytest.approx(1, abs=0.04), (x, y, peak)


def test_transparence_et_gradient_normalises(tmp_path):
    """Une pose voilée, au fond différent, est ramenée au niveau des autres."""
    paths = anchored(tmp_path, {}, 5)
    veiled = synth.frame(SPARSE, transparency=0.6, sky=0.11, slope=(0.04, -0.02), seed=77)
    paths.append(synth.write(tmp_path / "voile.fits", veiled, IMAGETYP="Light"))
    data, info, frames, _ = stack(paths)
    assert info["count"] == 6
    assert frames[-1].gain == pytest.approx(1 / 0.6, rel=0.04)
    one = stacking.Frame(frames[-1].info, stacking.Calibration(), matrix=frames[-1].matrix,
                         sky=frames[-1].sky, gain=frames[-1].gain, offset=frames[-1].offset)
    one.open()
    aligned = stacking.warp_strip(one, 0, synth.H, synth.W, 0.003)[0][0]
    one.close()
    mask = synth.empty_mask(SPARSE, aligned.shape) & np.isfinite(aligned)
    mask[:20], mask[-20:], mask[:, :20], mask[:, -20:] = False, False, False, False
    assert np.percentile(np.abs(aligned[mask] - synth.SKY), 99) < 0.02
    assert abs(np.median(aligned[mask]) - synth.SKY) < 0.001
    assert np.abs(data[0][mask] - synth.SKY).mean() < 0.002
    truth = synth.frame(SPARSE, noise=0) - synth.SKY
    bright = SPARSE[SPARSE[:, 2] > 0.1]
    ratios = [synth.aperture(data[0] - synth.SKY, x, y) / synth.aperture(truth, x, y)
              for x, y, _ in bright]
    assert np.median(ratios) == pytest.approx(1, abs=0.03)


def calibration_set(folder, flat_levels=(0.4, 0.5, 0.45), pedestal=0.0):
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
        light = synth.frame(SPARSE, synth.transform(i * 2.3, -i * 1.7), sky=0.2, seed=i)
        synth.write(folder / f"l{i}.fits", light * vignette + thermal, IMAGETYP="Light",
                    FILTER="Ha", EXPTIME=120.0)
        synth.write(folder / f"d{i}.fits", noisy(thermal), IMAGETYP="Dark", EXPTIME=120.0)
    for i, level in enumerate(flat_levels):
        synth.write(folder / f"f{i}.fits", noisy(vignette * level + pedestal), IMAGETYP="Flat",
                    FILTER="Ha", EXPTIME=1.0)
    if pedestal:
        for i in range(3):
            synth.write(folder / f"b{i}.fits", noisy(np.full_like(vignette, pedestal)),
                        IMAGETYP="Bias", EXPTIME=0.0)
    return library.scan([str(folder)])["frames"], vignette


def test_dark_et_flat(tmp_path):
    """Après calibration, le champ vignetté redevient plat à 1 % près."""
    frames, _ = calibration_set(tmp_path)
    light = sorted((f for f in frames if f["kind"] == "light"), key=lambda f: f["name"])
    chosen = stacking.pick_calibration(frames, light)
    assert (len(chosen["dark"]), len(chosen["flat"]), len(chosen["bias"])) == (5, 3, 0)
    calibration = stacking.build_calibration(chosen, None, job())
    data = stack([f["path"] for f in light], calibration)[0][0]
    mask = synth.empty_mask(SPARSE, data.shape, 12)
    blocks = [np.median(data[y : y + 60, x : x + 60][mask[y : y + 60, x : x + 60]])
              for y in range(20, 420, 60) for x in range(20, 560, 60)]
    assert (max(blocks) - min(blocks)) / np.median(blocks) < 0.01


def test_flats_de_niveaux_differents_avec_bias(tmp_path):
    """Le flat maître reste proportionnel au vignettage même si la lampe varie."""
    frames, vignette = calibration_set(tmp_path, flat_levels=(0.25, 0.5, 0.6), pedestal=0.05)
    light = [f for f in frames if f["kind"] == "light"]
    calibration = stacking.build_calibration(
        stacking.pick_calibration(frames, light), None, job())
    error = calibration.flat / (vignette / np.median(vignette)) - 1
    # Moyenne par blocs : on cherche une erreur systématique, pas le grain des 3 flats
    h, w = (n // 20 * 20 for n in error.shape)
    blocks = error[:h, :w].reshape(h // 20, 20, w // 20, 20).mean(axis=(1, 3))

    assert np.abs(blocks).max() < 0.003


def frame_info(kind, **keys):
    return {"path": f"{kind}{sorted(keys.items())}", "kind": kind, "filter": "Ha", "width": 4,
            "height": 4, "exposure": 120.0, "calibrated": False, **keys}


@pytest.mark.parametrize(("dark", "note"), [
    ({"exposure": 60.0}, "dark_exposure"), ({"gain": 200.0}, "dark_gain"),
    ({"temperature": 12.0}, "dark_temperature"), ({"width": 8}, "dark_size")])
def test_dark_incompatible_ecarte_et_explique(dark, note):
    light = frame_info("light", gain=100.0, temperature=-10.0)
    frames = [light, frame_info("dark", **{"gain": 100.0, "temperature": -10.0, **dark})]
    assert stacking.pick_calibration(frames, [light])["dark"] == []
    assert stacking.describe_calibration(frames, [light]) == {
        "state": "none", "dark": 0, "flat": 0, "bias": 0, "notes": [note]}


def test_reglage_inconnu_ne_bloque_pas():
    light = frame_info("light")
    info = stacking.describe_calibration([light, frame_info("dark", gain=100.0)], [light])
    assert (info["state"], info["dark"], info["notes"]) == ("auto", 1, [])


def test_dark_de_flat():
    """Les darks à la durée des flats corrigent les flats, pas les photos."""
    light = frame_info("light")
    short, flat = frame_info("dark", exposure=2.0), frame_info("flat", exposure=2.0)
    chosen = stacking.pick_calibration([light, short, flat], [light])
    assert chosen == {"dark": [], "flat": [flat["path"]], "bias": [],
                      "flatdark": [short["path"]]}


def test_calibration_deja_faite():
    """Des poses déjà calibrées ne reçoivent ni dark ni flat."""
    lights = [{"calibrated": True, "width": 4, "height": 4}]
    assert not any(stacking.pick_calibration([], lights).values())


@pytest.mark.parametrize("pattern", ["RGGB", "GRBG"])
@pytest.mark.parametrize(("roworder", "height"), [
    ("TOP-DOWN", 500), ("BOTTOM-UP", 500), ("BOTTOM-UP", 501)])
def test_bayer(tmp_path, pattern, roworder, height):
    """Chaque couleur ressort dans le bon canal, quel que soit le sens de lecture."""
    levels = {"R": 0.3, "G": 0.15, "B": 0.06}
    paths = []
    for i in range(3):
        base = synth.frame(SPARSE, synth.transform(2.3 * i, -1.9 * i), height=height, sky=0.0,
                           noise=0, seed=i)
        stored = base if roworder == "TOP-DOWN" else base[::-1]
        stored = stored.copy()
        for k, colour in enumerate(pattern):  # BAYERPAT suit l'ordre de stockage
            stored[k // 2 :: 2, k % 2 :: 2] += levels[colour]
        stored += np.random.default_rng(i).normal(0, synth.NOISE, stored.shape)
        shown = stored if roworder == "TOP-DOWN" else stored[::-1]
        paths.append(synth.write(tmp_path / f"{i}.fits", shown, roworder, BAYERPAT=pattern,
                                 IMAGETYP="Light"))
    data = stack(paths)[0]
    assert data.shape == (3, height, synth.W)
    mask = synth.empty_mask(SPARSE, data.shape[1:])
    for c, colour in enumerate("RGB"):
        assert np.median(data[c][mask]) == pytest.approx(levels[colour], abs=0.003), colour


def test_deux_poses(tmp_path):
    """Le minimum de deux poses donne leur moyenne."""
    data, info, _, _ = stack(anchored(tmp_path, {}, 2))
    assert info["count"] == 2
    assert np.isfinite(data).all()
    assert np.median(data) == pytest.approx(synth.SKY, abs=0.001)


def test_annulation(tmp_path, monkeypatch):
    """L'annulation interrompt l'empilement sans finir les bandes restantes."""
    paths = anchored(tmp_path, {}, 6)
    a_job, calls = job(), []
    original = stacking.warp_strip

    def spy(*args):
        calls.append(1)
        a_job.cancel()
        return original(*args)

    monkeypatch.setattr(stacking, "warp_strip", spy)
    started = time.monotonic()
    with pytest.raises(Cancelled):
        stack(paths, a_job=a_job)
    assert time.monotonic() - started < 5
    assert len(calls) <= 2  # au plus la pose en cours dans chacune des deux bandes


def test_pas_assez_de_poses():
    """Une seule pose par filtre ne suffit pas."""
    lone = [{"kind": "light", "keep": True, "filter": "Ha", "width": 1, "height": 1}]
    with pytest.raises(stacking.UserError) as error:
        stacking.group_lights(lone)
    assert error.value.code == "not_enough_frames"


# --------------------------------------------------------------- outils d'étoiles

CROWD = synth.field(seed=11, count=300, peaks=(0.02, 0.7), margin=20)
FEW = synth.field(seed=11, count=60, peaks=(0.02, 0.7), margin=20)


def scene(sky, neb, beta=None):
    """(image avec étoiles, fond vrai sans étoiles)."""
    truth = (synth.SKY + synth.nebula(peak=neb)).astype(np.float32)
    image = truth + synth.frame(sky, sky=0, noise=synth.NOISE, fwhm=4.0, beta=beta, seed=4)
    return image.astype(np.float32), truth


def star_flux(image, sky, catalogue=CROWD, minimum=0.03):
    return np.array([synth.aperture(image - sky, x, y)
                     for x, y, p in catalogue if p > minimum])


def check_removal(sky, neb, beta):
    image, truth = scene(sky, neb, beta)
    result = stars.remove_stars(image, "L/0")
    before, after = star_flux(image, truth, sky), star_flux(result, truth, sky)
    assert np.abs(after).sum() / before.sum() < 0.05
    blocks = [np.median((result - truth)[y : y + 40, x : x + 40])
              for y in range(20, 460, 40) for x in range(20, 600, 40)]
    assert np.max(np.abs(blocks)) < 0.03 * max(neb, synth.SKY)  # 3 % de la nébuleuse
    core = np.s_[200:250, 320:390]
    assert result[core].mean() == pytest.approx(truth[core].mean(), rel=0.02)


@pytest.mark.parametrize("beta", [None, 3.0], ids=["gauss", "moffat"])
@pytest.mark.parametrize(("sky", "neb"), [(CROWD, 0.0), (FEW, 0.05)],
                         ids=["champ_dense", "nebuleuse_faible"])
def test_retrait_des_etoiles(sky, neb, beta):
    """Plus de 95 % du flux des étoiles disparaît ; le fond reste."""
    check_removal(sky, neb, beta)


def test_retrait_etoiles_sur_nebuleuse_brillante():
    """Un champ riche sur une nébuleuse brillante garde sa nébuleuse."""
    check_removal(CROWD, 0.15, None)


@pytest.fixture(scope="module", params=[None, 3.0], ids=["gauss", "moffat"])
def starry(request):
    return scene(CROWD, 0.15, request.param)


@pytest.mark.parametrize("amount", [50, 100])
def test_nettete(starry, amount):
    """Étoiles plus fines, sans anneaux noirs ni NaN."""
    image, truth = starry
    result = stars.sharpen_optics(image, amount)
    before, after = quality.measure_array(image - truth), quality.measure_array(result - truth)
    assert after["hfd"] < 0.92 * before["hfd"]
    assert np.isfinite(result).all()
    assert (result - truth).min() > -6 * synth.NOISE




@pytest.mark.parametrize(("beta", "amount"), [
    (None, 50), (None, 100), (3.0, 50), (3.0, 100)])
def test_nettete_conserve_le_flux(beta, amount):
    """La photométrie des étoiles est conservée à 5 % près."""
    image, truth = scene(CROWD, 0.15, beta)
    result = stars.sharpen_optics(image, amount)
    ratio = (star_flux(result, truth, minimum=0.08).sum()
             / star_flux(image, truth, minimum=0.08).sum())
    assert ratio == pytest.approx(1, abs=0.05)


def test_nettete_nulle():
    """À zéro, l'image est intacte."""
    image, _ = scene(CROWD, 0.0)
    assert stars.sharpen_optics(image, 0) is image


def soft_sky(seed):
    """Ciel au grain légèrement flou, comme après l'alignement, avec une étoile éblouissante."""
    a = np.random.default_rng(seed).normal(0, 1, (700, 700)).astype(np.float32)
    a = cv2.GaussianBlur(a, (0, 0), 0.7)
    a = 0.05 + a * synth.NOISE / a.std()
    yy, xx = np.mgrid[:700, :700]
    r = np.hypot(xx - 350, yy - 350)
    star = 3.0 * np.exp(-r**2 / 60) + 0.06 * np.exp(-r / 14)
    small = synth.add_stars(np.zeros((700, 700)), synth.field(3, 150, 700, 700))
    return (a + star + small).astype(np.float32), r


def test_un_arrondi_ne_change_pas_le_grain():
    """La mémoire et le processeur changent les derniers chiffres : l'image doit rester la même."""
    image, _ = soft_sky(1)
    nearly = image * np.float32(1 + np.finfo(np.float32).eps)
    assert np.any(nearly != image)
    one, two, other = (stars.remove_stars(a, name) for a, name in (
        (image, "Ha/0"), (nearly, "Ha/0"), (image, "OIII/0")))
    assert np.percentile(np.abs(one - two), 99.9) < 0.01 * synth.NOISE
    assert np.percentile(np.abs(one - other), 99.9) > synth.NOISE  # chaque filtre a le sien


def test_grain_sous_une_etoile_eblouissante():
    """Le ciel reconstruit a le grain du vrai, et chaque filtre a le sien."""
    first, r = soft_sky(1)
    second, _ = soft_sky(2)
    skies = [stars.remove_stars(a, name) for a, name in ((first, "Ha/0"), (second, "OIII/0"))]
    np.testing.assert_array_equal(skies[0], stars.remove_stars(first, "Ha/0"))  # reproductible
    under, around = r < 25, (r > 150) & (r < 300)
    for sky in skies:
        ratio = np.sqrt(stars.grain_sizes(sky, under) / stars.grain_sizes(sky, around))
        assert ratio[0] == pytest.approx(1, abs=0.12)
        assert ratio[1] == pytest.approx(1, abs=0.2)
    detail = [(s - cv2.GaussianBlur(s, (0, 0), 3))[under] for s in skies]
    assert abs(np.corrcoef(*detail)[0, 1]) < 0.1


def test_halo_sans_grain():
    """La couche d'étoiles garde l'éclat du halo, pas son grain, et ne déborde pas."""
    image, r = soft_sky(1)
    sky = stars.remove_stars(image, "L/0")
    light = develop.only_stars(sky, image, synth.NOISE) - sky
    halo = (r > 28) & (r < 45)
    truth = 0.06 * np.exp(-r / 14)
    grain = stars.mad((light - cv2.GaussianBlur(light, (0, 0), 2))[halo])
    assert grain < 0.25 * synth.NOISE
    assert np.median((light - truth)[halo]) == pytest.approx(0, abs=0.6 * synth.NOISE)


def test_voisines_d_une_etoile_geante():
    """La lueur d'une géante saturée n'est pas prise pour le halo de ses petites voisines."""
    rng = np.random.default_rng(4)
    yy, xx = np.mgrid[:900, :900]
    r = np.hypot(xx - 450, yy - 450)
    glow = 0.25 * np.exp(-r / 45)
    giant = np.minimum(40 * np.exp(-r**2 / 90) + glow, 0.9)
    small = synth.field(3, 260, 900, 900, peaks=(0.05, 0.9))
    image = 0.05 + giant + rng.normal(0, 0.001, r.shape)
    image = synth.add_stars(image, small).astype(np.float32)
    found, _ = stars.catalogue(image, 5.0)
    assert [(round(x), round(y)) for x, y, _ in stars.giants(image, found)] == [(450, 450)]
    sky = stars.remove_stars(image, "L/0")
    assert sky[r < 20].max() < 0.3  # la géante est partie
    # Autour, aucun disque : le ciel garde la lueur, régulière d'un côté à l'autre
    ring = (r > 170) & (r < 230)  # au-delà de la zone remplie
    rest = cv2.GaussianBlur(sky - 0.05 - glow.astype(np.float32), (0, 0), 4)[ring]
    assert np.abs(rest).max() < 0.008


def test_un_noyau_de_galaxie_n_est_pas_une_geante():
    yy, xx = np.mgrid[:600, :600]
    core = 0.8 * np.exp(-np.hypot(xx - 300, yy - 300) / 14)
    image = synth.add_stars(0.05 + core, synth.field(3, 120, 600, 600, peaks=(0.05, 0.9)))
    image = (image + np.random.default_rng(1).normal(0, 0.001, image.shape)).astype(np.float32)
    found, _ = stars.catalogue(image, 5.0)
    assert stars.giants(image, found) == []


def test_amas_serre_efface_avec_sa_lueur():
    """Un amas globulaire part en entier : pas de tache de lueur à sa place."""
    rng = np.random.default_rng(8)
    yy, xx = np.mgrid[:800, :800]
    r = np.hypot(xx - 400, yy - 400)
    image = 0.05 + 0.15 * np.exp(-r / 25) + rng.normal(0, 0.0005, r.shape)
    away = np.abs(rng.normal(0, 50, 300))
    turn = rng.uniform(0, 2 * np.pi, 300)
    cluster = np.column_stack([400 + away * np.cos(turn), 400 + away * np.sin(turn),
                               0.05 / rng.uniform(0.03, 1, 300)])
    image = synth.add_stars(image, cluster)
    image = synth.add_stars(image, synth.field(3, 200, 800, 800, peaks=(0.05, 2.0)))
    sky = stars.remove_stars(image.astype(np.float32), "L/0")
    assert sky[r < 60].max() < 0.065
