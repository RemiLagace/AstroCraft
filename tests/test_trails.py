"""Traînées synthétiques de géométrie connue, dans un champ d'étoiles bruité."""

import cv2
import numpy as np
import pytest

from astrocraft.trails import find_trails, trail_mask

H, W = 1000, 1500
SKY, NOISE = 6e-4, 1.8e-4


def field(seed=0, stars=600) -> np.ndarray:
    rng = np.random.default_rng(seed)
    a = np.zeros((H, W), np.float32)
    ys, xs = rng.integers(0, H, stars), rng.integers(0, W, stars)
    a[ys, xs] = NOISE * 20 * rng.pareto(1.5, stars).clip(0.05, 500)
    a = cv2.GaussianBlur(a, (0, 0), 1.6)
    return a + SKY + rng.normal(0, NOISE, a.shape).astype(np.float32)


def add_trail(a, x0, y0, x1, y1, sigmas, fwhm=5.0, gate=None):
    """Ajoute un trait de profil gaussien, `sigmas` fois le bruit au centre."""
    yy, xx = np.mgrid[:H, :W].astype(np.float32)
    length = np.hypot(x1 - x0, y1 - y0)
    ux, uy = (x1 - x0) / length, (y1 - y0) / length
    across = (xx - x0) * uy - (yy - y0) * ux
    along = (xx - x0) * ux + (yy - y0) * uy
    light = np.exp(-4 * np.log(2) * (across / fwhm) ** 2) * ((along >= 0) & (along <= length))
    if gate is not None:
        light = light * gate(along)
    a += (sigmas * NOISE * light).astype(np.float32)


def covers(trails, x0, y0, x1, y1, margin=2.0) -> float:
    """Part du trait vrai, élargi de `margin`, que les couloirs trouvés recouvrent."""
    mask = trail_mask(trails, 0, H, 0, W)
    if mask is None:
        return 0.0
    length = np.hypot(x1 - x0, y1 - y0)
    t = np.linspace(0, 1, 500)
    nx, ny = -(y1 - y0) / length, (x1 - x0) / length
    ok = np.ones(500, bool)
    for side in (-margin, 0, margin):
        x = np.round(x0 + t * (x1 - x0) + side * nx).astype(int)
        y = np.round(y0 + t * (y1 - y0) + side * ny).astype(int)
        inside = (x >= 0) & (x < W) & (y >= 0) & (y < H)
        ok &= ~inside | mask[y.clip(0, H - 1), x.clip(0, W - 1)]
    return float(ok.mean())


@pytest.mark.parametrize("sigmas", [0.7, 2, 6, 40, 400])
@pytest.mark.parametrize("line", [(420, 0, 250, 999), (0, 700, 1499, 330)])
def test_whole_trail(sigmas, line):
    a = field()
    add_trail(a, *line, sigmas)
    trails = find_trails(a)
    assert len(trails) == 1
    assert covers(trails, *line) > 0.98
    assert 3 <= trails[0, 4] <= 25


@pytest.mark.parametrize("sigmas", [1, 3, 40])
@pytest.mark.parametrize("line", [(300, 250, 800, 700), (700, 350, 760, 660)])
def test_partial_trail(line, sigmas):
    a = field(1)
    add_trail(a, *line, sigmas)
    trails = find_trails(a)
    assert len(trails) == 1
    assert covers(trails, *line) > 0.97
    # Le couloir ne doit pas filer jusqu'aux bords de l'image.
    length = np.hypot(line[2] - line[0], line[3] - line[1])
    assert np.hypot(*(trails[0, 2:4] - trails[0, :2])) < length + 200


def test_two_crossing_trails():
    a = field(2)
    lines = (200, 0, 900, 999), (0, 600, 1499, 420)
    add_trail(a, *lines[0], 10)
    add_trail(a, *lines[1], 1.5)
    trails = find_trails(a)
    assert len(trails) == 2
    assert all(covers(trails, *line) > 0.97 for line in lines)


@pytest.mark.parametrize("seed", [3, 4, 5, 6])
def test_aircraft_parallel_and_flashing(seed):
    a = field(seed)
    lines = (100, 0, 700, 999), (125, 0, 725, 999)
    add_trail(a, *lines[0], 8, gate=lambda t: t % 120 < 40)
    add_trail(a, *lines[1], 4)
    trails = find_trails(a)
    assert all(covers(trails, *line) > 0.97 for line in lines)


def test_short_trail_over_bright_star():
    """Une étoile saturée sur le chemin ne fait pas passer la traînée pour une aigrette."""
    a = field(6)
    yy, xx = np.mgrid[:H, :W].astype(np.float32)
    a += np.minimum(3.0 / (1 + (np.hypot(xx - 700, yy - 500) / 4) ** 3), 1)
    line = (500, 400, 900, 600)
    add_trail(a, *line, 4)
    assert covers(find_trails(a), *line) > 0.97


def test_no_trail():
    """Bord de nébuleuse, étoile saturée à aigrettes, coins sombres, lignes du capteur."""
    a = field(4)
    yy, xx = np.mgrid[:H, :W].astype(np.float32)
    a += 6 * NOISE / (1 + np.exp(-(xx - 0.3 * yy - 900).clip(-400, 400) / 6))
    r = np.hypot(xx - 400, yy - 500)
    a += np.minimum(3.0 / (1 + (r / 4) ** 3), 1)
    for d in (np.abs(xx - 400), np.abs(yy - 500)):
        a += 30 * NOISE * np.exp(-((d / 1.5) ** 2) - r / 60)
    a *= 1 - 0.3 * (np.hypot(xx - W / 2, yy - H / 2) / 900) ** 2
    a += np.random.default_rng(5).normal(0, 0.15 * NOISE, (H, 1)).astype(np.float32)
    assert find_trails(a).shape == (0, 5)


def test_trail_mask():
    assert trail_mask(np.zeros((0, 5)), 0, 10, 0, 10) is None
    trails = np.array([[10, 50, 90, 50, 3.0]])
    full = trail_mask(trails, 0, 100, 0, 100)
    assert full[47:54, 10:91].all()
    assert not full[:47].any() and not full[54:].any() and not full[:, :7].any()
    assert (trail_mask(trails, 40, 60, 5, 30) == full[40:60, 5:30]).all()
    assert not trail_mask(trails, 0, 20, 0, 100).any()
