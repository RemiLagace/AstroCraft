"""Particularités des télescopes réels, relevées sur des fichiers publics."""

import numpy as np
import pytest
from astropy.io import fits

from astrocraft import develop, fitsio, library, register, stacking


@pytest.mark.parametrize(("header", "flipped"), [
    ({}, True), ({"ROWORDER": "TOP-DOWN"}, False), ({"CREATOR": "ZWO Seestar S50"}, False),
    ({"CREATOR": "ZWO ASIAIR Plus"}, False), ({"ORIGIN": "DWARFLAB"}, False),
    ({"INSTRUME": "stellina-7ba7ce"}, True), ({"OBSERVER": "Jean Vivant"}, True),
    ({"OBSERVER": "Telescope Live"}, False), ({"OBSERVER": "TelescopeLive"}, False),
    ({"CREATOR": "ZWO Seestar S50", "ROWORDER": "BOTTOM-UP"}, True)])
def test_sens_des_lignes(header, flipped):
    assert fitsio.bottom_up(header) is flipped


def test_fichiers_dwarf_sans_en_tete(tmp_path):
    path = tmp_path / "dark_exp_30.000000_gain_60_bin_1_30C_stack_20.fits"
    fits.PrimaryHDU(np.ones((8, 8), np.uint16), fits.Header({"BAYERPAT": "RGGB"})).writeto(path)
    info = library.read_info(path)
    assert (info["kind"], info["exposure"], info["gain"], info["temperature"]) == (
        "dark", 30, 60, 30)


@pytest.mark.parametrize(("header", "name", "folder", "kind"), [
    ({}, "raw_10s_0_1.fits", "raw_darks_x", "dark"),
    ({"NAXIS": 3, "BAYERPAT": "RGGB"}, "a.fits", "", "stacked"),
    ({}, "stacked-16_NGC 869.fits", "", "stacked"),
    ({"IMAGETYP": "Light"}, "a.fits", "darks", "light"),
    ({"IMAGETYP": "Dark Flat"}, "a.fits", "", "dark"), ({}, "M31.fits", "nuit", "light")])
def test_classement(header, name, folder, kind):
    assert library.classify(header, name, folder) == kind


def test_duree_stellina_en_millisecondes():
    assert library.exposure_of({"EXPOSURE": 10000, "INSTRUME": "stellina-1"}, "a.fits") == 10


def test_un_seul_filtre_reste_en_noir_et_blanc():
    assert develop.available_palettes({"R"})[0] == "MONO"
    assert develop.available_palettes({"RGB.r", "RGB.g", "RGB.b"})[0] != "MONO"


@pytest.mark.parametrize("colours", [False, True])
def test_points_chauds_sans_toucher_aux_etoiles(colours):
    r = np.random.default_rng(3)
    y, x = np.mgrid[:300, :300]
    a = r.normal(0.1, 0.001, (300, 300)).astype(np.float32)
    for cx, cy in r.uniform(10, 290, (40, 2)):
        a += np.float32(0.3 * np.exp(-((x - cx) ** 2 + (y - cy) ** 2) / 2 / 0.9**2))
    clean = a.copy()
    spots = r.choice(np.flatnonzero(np.abs(clean - 0.1).ravel() < 0.005), 200, replace=False)
    a.ravel()[spots] += 0.2
    where, values = register.odd_pixels(a, colours)
    assert np.isin(spots, where).mean() > 0.95
    a.ravel()[where] = values
    # Un point chaud collé à une étoile peut rester ; aucune étoile ne doit être entamée
    missed = np.setdiff1d(spots, where)
    a.ravel()[missed] = clean.ravel()[missed]
    assert np.abs(a - clean).max() < 0.02


def test_hydrogene_sans_rougir_etoiles_ni_noyau():
    """Le continuum est soustrait : seule la nébuleuse gagne du rouge."""
    r = np.random.default_rng(0)
    y, x = np.mgrid[:400, :600].astype(np.float32)

    def spot(cx, cy, s, height):
        return height * np.exp(-((x - cx) ** 2 + (y - cy) ** 2) / 2 / s**2)

    core, cloud = spot(150, 200, 30, 0.03), spot(430, 200, 40, 1.0)
    stars = sum(spot(*r.uniform(20, (580, 380)), 1.5, r.uniform(0.05, 0.6)) for _ in range(120))
    sky = {"R": core * 1.2 + cloud * 0.0036, "G": core, "B": core * 0.7,
           "Ha": core * 1.2 * 0.06 + cloud * 0.004}
    x_ = {}
    for n, a in sky.items():
        a = (a + r.normal(0, 2e-4, a.shape)).astype(np.float32)
        x_[n] = a, a + stars * (0.06 if n == "Ha" else 1)
    out = {}
    for palette in ("RGB3", "HARGB"):
        recipe = {"palette": palette}
        out[palette] = develop.Palette.apply(
            x_, recipe, develop.Palette.measure(x_, recipe, None), None)
    plain, rich = out["RGB3"]["R"], out["HARGB"]["R"]
    assert rich[0][cloud > 0.6].mean() > 4 * plain[0][cloud > 0.6].mean()
    assert rich[0][core > 0.02].mean() == pytest.approx(plain[0][core > 0.02].mean(), rel=0.02)
    light = [(p[1] - p[0])[stars > 0.05].mean() for p in (plain, rich)]
    assert light[1] == pytest.approx(light[0], rel=0.01)


def test_rognage_bord_sombre_seulement():
    n = np.random.default_rng(1).normal(0, 0.0005, 300)
    smooth = 0.1 + 0.03 * np.sin(np.linspace(0, 3, 300)) + n
    assert develop.dark_border(smooth, 0.1) == (0, 0)
    dark = 0.1 + n
    dark[:20] *= np.linspace(0.4, 0.8, 20)
    low, high = develop.dark_border(dark, 0.1)
    assert 18 <= low <= 24
    assert high == 0


@pytest.mark.parametrize("bayer", [None, "RGGB"])
def test_pixels_morts_retrouves_et_laisses_aux_autres_poses(tmp_path, bayer):
    """Pixel bloqué à la valeur du ciel, amas et colonne morte : invisibles dans le résultat."""
    import synth
    import test_engine as engine

    dead = np.zeros((synth.H, synth.W), bool)
    dead[:, 300] = True  # colonne morte
    dead[100:104, 100:104] = True  # amas
    dead[np.random.default_rng(5).integers(20, 480, 60),
         np.random.default_rng(6).integers(20, 620, 60)] = True  # bloqués près du ciel
    paths = {}
    for broken in (False, True):
        folder = tmp_path / str(broken)
        folder.mkdir()
        paths[broken] = []
        for i in range(8):
            a = synth.frame(engine.SPARSE, synth.transform(5.3 * i, -4.1 * i), seed=i)
            if broken:
                a[dead] = synth.SKY + 0.004
                a[:, 300] = 0
            keys = {"BAYERPAT": bayer} if bayer else {}
            paths[broken].append(synth.write(folder / f"{i}.fits", a, IMAGETYP="Light", **keys))
    frames = [library.read_info(synth.Path(p)) for p in paths[True]]
    stuck = stacking.find_stuck(frames)
    assert np.array_equal(stuck, np.flatnonzero(dead))
    good = engine.stack(paths[False])[0]
    repaired = engine.stack(paths[True], stuck=stuck)[0]
    inner = np.s_[:, 60:-60, 60:-60]
    assert np.abs(repaired - good)[inner].max() < 0.02
    assert abs((repaired - good)[inner].mean()) < 1e-4
