"""Le moteur compilé (native/) doit rendre la même image que le calcul en Python."""

import numpy as np
import pytest

from astrocraft import stacking

native = pytest.importorskip("astrocraft_native")


def both(monkeypatch, run):
    out = []
    for engine in (None, native):
        monkeypatch.setattr(stacking, "native", engine)
        out.append(run())
    return out


@pytest.mark.parametrize("n", [2, 3, 5, 12, 33])
def test_rejet_identique(monkeypatch, n):
    """Satellites, trous et pixels sans aucune donnée : mêmes valeurs, mêmes poses gardées."""
    rng = np.random.default_rng(n)
    cube = rng.normal(0.1, 0.01, (n, 20, 333)).astype(np.float32)
    cube[rng.random(cube.shape) < 0.02] = 5
    cube[rng.random(cube.shape) < 0.05] = np.nan
    cube[:, 0, :40] = np.nan
    weights = rng.uniform(0.4, 1, n)

    def run():
        used = np.zeros(cube.shape[1:], np.uint16)
        return stacking.clipped_mean(cube, weights, 0.008, used=used), used

    (a, kept_a), (b, kept_b) = both(monkeypatch, run)
    np.testing.assert_allclose(a, b, rtol=1e-6)
    np.testing.assert_array_equal(kept_a, kept_b)


def test_alignement_equivalent(monkeypatch):
    """Même image, même bord sans donnée et même correction du fond, à une bande quelconque."""
    height, width = 300, 400
    yy, xx = np.mgrid[0:height, 0:width]
    image = np.full((height, width), 0.1, np.float32)
    for x, y in np.random.default_rng(2).uniform(20, 280, (40, 2)):
        image += 0.5 * np.exp(-((xx - x) ** 2 + (yy - y) ** 2) / 8).astype(np.float32)

    class Image:
        pass

    im = Image()
    im.height, im.width = height, width
    frame = stacking.Frame({}, stacking.Calibration())
    frame.image, frame.gain = im, 1.2
    frame.sky = np.zeros((1, 2, 2))
    frame.offset = np.array([[0.01, 0.02, -0.01, 0.003, 0.004, 0.005]])
    turn = np.deg2rad(1)
    frame.matrix = np.array([[np.cos(turn), -np.sin(turn), 9.3],
                             [np.sin(turn), np.cos(turn), -6.7], [0, 0, 1]])
    frame.read = lambda y0, y1, x0, x1: image[None, y0:y1, x0:x1].copy()
    a, b = both(monkeypatch, lambda: stacking.warp_strip(frame, 40, 290, width, 0.003)[0][0])
    # Bord : l'arrondi au pixel peut différer sur quelques points
    assert (np.isnan(a) != np.isnan(b)).mean() < 0.001
    assert np.isnan(a).any()
    gap = np.abs(a - b)[np.isfinite(a) & np.isfinite(b)]
    assert np.percentile(gap, 99) < 0.004  # étoiles à 0,6 : OpenCV arrondit au 1/32 de pixel
    assert np.median(gap) < 1e-4
