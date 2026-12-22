"""Images déjà empilées : Hubble, Webb, pile d'un télescope intelligent."""

import numpy as np
import pytest
import synth
from astropy.io import fits
from astropy.wcs import WCS

from astrocraft import develop, library, stacking


def mosaic(path, name, scale, angle, shape, stars):
    """Mosaïque avec coordonnées célestes, dans l'unité et l'échelle d'un autre observatoire."""
    w = WCS(naxis=2)
    w.wcs.ctype, w.wcs.crval = ["RA---TAN", "DEC--TAN"], [202.47, 47.2]
    w.wcs.crpix, w.wcs.cdelt = [shape[1] / 2, shape[0] / 2], [-scale / 3600, scale / 3600]
    c, s = np.cos(np.radians(angle)), np.sin(np.radians(angle))
    w.wcs.pc = [[c, -s], [s, c]]
    y, x = np.mgrid[: shape[0], : shape[1]]
    a = np.random.default_rng(1).normal(3, 0.05, shape)
    for (px, py), flux in zip(np.array(w.all_world2pix(stars[:, :2], 0)), stars[:, 2],
                              strict=True):
        a += flux * np.exp(-((x - px) ** 2 + (y - py) ** 2) / 2 / 1.5**2)
    header = w.to_header()
    header["FILTER"], header["STACKCNT"], header["EXPTIME"] = name, 1, 500.0
    fits.PrimaryHDU(a.astype(np.float32), header).writeto(path)


def test_filtres_alignes_par_les_coordonnees(tmp_path):
    """Échelle, angle et taille différents : les étoiles se superposent à moins de 0,2 pixel."""
    r = np.random.default_rng(2)
    stars = np.column_stack([202.47 + r.uniform(-0.006, 0.006, 25),
                             47.2 + r.uniform(-0.004, 0.004, 25), r.uniform(20, 90, 25)])
    mosaic(tmp_path / "a.fits", "F182M", 0.08, 0, (600, 640), stars)
    mosaic(tmp_path / "b.fits", "F444W", 0.13, 35, (420, 400), stars)
    frames = library.scan([str(tmp_path)])["frames"]
    assert {(f["kind"], f["finished"]) for f in frames} == {("light", True)}
    groups, _ = stacking.group_lights([{**f, "keep": True} for f in frames])
    reference = stacking.choose_reference(groups)
    assert reference["filter"] == "F182M"
    images = {n: stacking.adopt(g[0], reference)[0][0] for n, g in groups.items()}
    first, second = (images[n] for n in ("F182M", "F444W"))
    assert first.shape == second.shape
    found = [stacking.register.find_stars(a) for a in (first, second)]
    matrix, pairs, error = stacking.register.match(found[1], found[0])
    assert error < 0.2
    assert np.abs(matrix[:2, 2]).max() < 0.5


def test_piles_ignorees_s_il_y_a_des_photos(tmp_path):
    synth.write(tmp_path / "a.fits", synth.frame(np.empty((0, 3)), seed=1), IMAGETYP="Light")
    synth.write(tmp_path / "b.fits", synth.frame(np.empty((0, 3)), seed=2), STACKCNT=9)
    kinds = [f["kind"] for f in library.scan([str(tmp_path)])["frames"]]
    assert sorted(kinds) == ["light", "stacked"]


@pytest.mark.parametrize(("names", "red", "blue"), [
    (["F435W", "F160W", "F814W"], "F160W", "F435W"),
    (["F770W", "F1280W", "F182M", "F444W"], "F1280W", "F182M"),
    (["B", "L", "G", "R"], "R", "B"), (["Ha", "OIII"], "Ha", "OIII")])
def test_melange_de_depart(names, red, blue):
    mix = develop.start_mix(names)
    assert mix[red][0] == max(v[0] for v in mix.values())
    assert mix[blue][2] == max(v[2] for v in mix.values())
    assert np.allclose(np.sum(list(mix.values()), axis=0), 1, atol=0.02)
