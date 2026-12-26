"""Traînées synthétiques de géométrie connue, retrouvées par le moteur Rust."""

import cv2
import numpy as np
import pytest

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


@pytest.fixture
def find(tools):
    return lambda a: np.reshape(tools.value("find_trails", a), (-1, 5))


@pytest.fixture
def mask_of(tools):
    def mask(trails, y0, y1, x0, x1):
        """Couloirs masqués dans cette zone, ou None s'ils n'y passent pas."""
        touched, [[image]] = tools.run("trail_mask", trails=trails, y0=y0, y1=y1, x0=x0, x1=x1)
        assert touched == image.any()
        return image > 0
    return mask


@pytest.fixture
def covers(mask_of):
    def share(trails, x0, y0, x1, y1, margin=2.0) -> float:
        """Part du trait vrai, élargi de `margin`, que les couloirs trouvés recouvrent."""
        mask = mask_of(trails, 0, H, 0, W)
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
    return share


@pytest.mark.parametrize("sigmas", [0.7, 2, 6, 40, 400])
@pytest.mark.parametrize("line", [(420, 0, 250, 999), (0, 700, 1499, 330)])
def test_trace_entiere(find, covers, sigmas, line):
    a = field()
    add_trail(a, *line, sigmas)
    trails = find(a)
    # Une trace éblouissante peut en faire voir une deuxième, mince, au bord de sa lueur
    assert len(trails) == 1 or sigmas == 400 and len(trails) == 2
    assert covers(trails[:1], *line) > 0.98
    assert 3 <= trails[0, 4] <= 25


SHORT = [(300, 250, 800, 700), (700, 350, 760, 660)]


@pytest.mark.parametrize("sigmas", [1, 3, 10])
@pytest.mark.parametrize("line", SHORT)
def test_trace_partielle(find, covers, line, sigmas):
    a = field(1)
    add_trail(a, *line, sigmas)
    trails = find(a)
    assert len(trails) == 1
    assert covers(trails, *line) > 0.97
    # Le couloir ne doit pas filer jusqu'aux bords de l'image
    length = np.hypot(line[2] - line[0], line[3] - line[1])
    assert np.hypot(*(trails[0, 2:4] - trails[0, :2])) < length + 200


def test_traces_courtes_et_tres_vives(find, covers):
    """Limite connue : aussi épaisse qu'une étoile saturée, une trace courte peut passer pour elle.

    L'empilement la rejette alors pixel par pixel : voir `test_trace_courte_eblouissante`.
    """
    lost, cases = [], [(line, sigmas, seed) for line in SHORT for sigmas in (20, 40, 100)
                       for seed in (0, 1, 2)]
    for line, sigmas, seed in cases:
        a = field(seed)
        add_trail(a, *line, sigmas)
        if covers(find(a), *line) < 0.97:
            lost.append((line, sigmas, seed))
    assert len(lost) <= len(cases) // 9, lost


def test_deux_traces_croisees(find, covers):
    a = field(2)
    lines = (200, 0, 900, 999), (0, 600, 1499, 420)
    add_trail(a, *lines[0], 10)
    add_trail(a, *lines[1], 1.5)
    trails = find(a)
    assert len(trails) == 2
    assert all(covers(trails, *line) > 0.97 for line in lines)


@pytest.mark.parametrize("seed", [3, 4, 5, 6])
def test_avion_qui_clignote(find, covers, seed):
    """Deux feux parallèles, dont un qui clignote."""
    a = field(seed)
    lines = (100, 0, 700, 999), (125, 0, 725, 999)
    add_trail(a, *lines[0], 8, gate=lambda t: t % 120 < 40)
    add_trail(a, *lines[1], 4)
    trails = find(a)
    assert all(covers(trails, *line) > 0.97 for line in lines)


def test_trace_courte_sur_une_etoile_vive(find, covers):
    """Une étoile saturée sur le chemin ne fait pas passer la traînée pour une aigrette."""
    a = field(6)
    yy, xx = np.mgrid[:H, :W].astype(np.float32)
    a += np.minimum(3.0 / (1 + (np.hypot(xx - 700, yy - 500) / 4) ** 3), 1)
    line = (500, 400, 900, 600)
    add_trail(a, *line, 4)
    assert covers(find(a), *line) > 0.97


def test_aucune_trace(find):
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
    assert len(find(a)) == 0


def test_couloir_masque(mask_of):
    assert not mask_of([], 0, 10, 0, 10).any()
    trails = [[10, 50, 90, 50, 3.0]]
    full = mask_of(trails, 0, 100, 0, 100)
    assert full[47:54, 10:91].all()
    assert not full[:47].any() and not full[54:].any() and not full[:, :7].any()
    assert (mask_of(trails, 40, 60, 5, 30) == full[40:60, 5:30]).all()
    assert not mask_of(trails, 0, 20, 0, 100).any()
