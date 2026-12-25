"""Le moteur compilé (native/) doit rendre la même image que le calcul en Python."""

import sys

import numpy as np
import pytest
from astropy.io import fits

from astrocraft import fitsio, register, stacking, stars, trails

native = pytest.importorskip("astrocraft_native")


def both(monkeypatch, run):
    """Résultat de `run` avec le calcul en Python, puis avec le moteur compilé."""
    out = []
    for engine in (None, native):
        for module in (fitsio, register, stacking, stars, trails):
            monkeypatch.setattr(module, "native", engine)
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


NOISE = 0.002


def field(height=700, width=901, count=400):
    """Ciel en pente, avec du bruit et des étoiles de tous les éclats."""
    rng = np.random.default_rng(4)
    yy, xx = np.mgrid[0:height, 0:width].astype(np.float32)
    a = 0.1 + 0.02 * xx / width + rng.normal(0, NOISE, (height, width)).astype(np.float32)
    for x, y, peak in np.column_stack([rng.uniform(0, width, count), rng.uniform(0, height, count),
                                       10 ** rng.uniform(-2, 0, count)]):
        box = np.s_[max(0, int(y) - 15) : int(y) + 16, max(0, int(x) - 15) : int(x) + 16]
        a[box] += peak * np.exp(-((xx[box] - x) ** 2 + (yy[box] - y) ** 2) / 5)
    return a.astype(np.float32)


@pytest.mark.parametrize("shape", [(700, 901), (640, 640), (65, 300), (40, 50)])
def test_fond_de_ciel_equivalent(monkeypatch, shape):
    """Bords compris, et quand la dernière case est entamée ou unique."""
    a = field(*shape, count=60)
    slow, fast = both(monkeypatch, lambda: stars.background(a, 64))
    assert np.abs(slow - fast).max() < 0.05 * NOISE


def same_stars(slow, fast, tolerance):
    """Mêmes étoiles (une par ligne, x et y d'abord), dans le même ordre."""
    if sys.platform not in ("win32", "darwin"):
        np.testing.assert_allclose(slow, fast, rtol=tolerance, atol=tolerance)
        return
    # Le SEP de Python partage au hasard les pixels des étoiles qui se touchent, avec le tirage du
    # système. Notre moteur a partout celui de Linux : sous Windows et macOS, quelques étoiles
    # bougent donc un peu, et deux éclats voisins peuvent s'échanger. Sous Windows, cela change
    # même à chaque appel
    assert len(slow) == len(fast)
    near = np.hypot(*(slow[:, None, :2] - fast[None, :, :2]).transpose(2, 0, 1)).argmin(1)
    assert len(set(near)) == len(near)
    fast = fast[near]
    np.testing.assert_allclose(slow, fast, rtol=0.05, atol=0.25)
    assert np.isclose(slow, fast, rtol=tolerance, atol=tolerance).all(1).mean() > 0.95


def test_memes_etoiles(monkeypatch):
    a = field(1500, 800)  # deux bandes
    slow, fast = both(monkeypatch, lambda: stars.catalogue(a, 5.0)[0])
    assert len(slow) > 200
    same_stars(slow, fast, 0.01)


@pytest.mark.parametrize("shape", [(700, 901), (512, 512), (333, 202)])
def test_remplissage_identique(shape):
    """Gros trou, petits trous et trou dans un coin."""
    a = field(*shape, count=60)
    hole = (np.random.default_rng(1).random(shape) < 0.02).astype(np.uint8)
    hole[100:180, 60:150] = hole[:30, :30] = 1
    np.testing.assert_allclose(stars.fill(a, hole > 0), native.fill(a, hole), atol=1e-6)


def test_memes_halos():
    a = field()
    yy, xx = np.mgrid[0:700, 0:901]
    a += (0.01 * np.exp(-np.hypot(xx - 400, yy - 300) / 30)).astype(np.float32)
    sky = np.full_like(a, 0.1)
    places = [[400.2, 300.4, 1.0], [5.0, 6.0, 0.9], [890.0, 690.0, 0.5], [400.0, 300.0, 0.05]]
    slow = [stars.halo_radius(a, sky, *p, NOISE) for p in places]
    assert slow == native.halo_radii(a, sky, places, NOISE)
    assert slow[0] > 0


def test_etoiles_retirees_pareil(monkeypatch):
    """Seul le grain ajouté diffère : même force, même finesse, et rien d'autre ne change."""
    a = field()
    slow, fast = both(monkeypatch, lambda: stars.remove_stars(a, "L/0"))
    assert np.percentile(np.abs(fast - fast.mean()), 99.9) < 0.05  # étoiles jusqu'à 1
    smooth = [stars.cv2.GaussianBlur(v, (0, 0), 8) for v in (slow, fast)]
    assert np.abs(smooth[0] - smooth[1])[20:-20, 20:-20].max() < NOISE
    ratio = stars.grain_sizes(slow) / stars.grain_sizes(fast)
    assert np.all(np.abs(ratio - 1) < 0.1)


def test_grain_toujours_le_meme():
    """Une recette redonne la même image ; une autre graine donne un autre grain."""
    layers = [(0.0, 0.5), (0.7, 0.4), (1.5, 0.3)]
    a, b, c = (native.grain(300, 200, seed, layers) for seed in (1, 1, 2))
    np.testing.assert_array_equal(a, b)
    assert abs(np.corrcoef(a.ravel(), c.ravel())[0, 1]) < 0.03


@pytest.mark.parametrize("kind", ["u1", "i2", "u2", "i4", "f4", "f8"])
@pytest.mark.parametrize("order", ["TOP-DOWN", "BOTTOM-UP"])
def test_lecture_identique(monkeypatch, tmp_path, kind, order):
    """Tous les formats de pixels, dans les deux sens, en entier ou par morceau."""
    rng = np.random.default_rng(5)
    data = rng.uniform(0, 1 if kind[0] == "f" else 250, (60, 71)).astype(kind)
    if kind[0] == "f":
        data[3, 4], data[5, 6], data[7, 8] = np.nan, np.inf, -np.inf
    path = tmp_path / "a.fits"
    fits.PrimaryHDU(data, fits.Header({"ROWORDER": order})).writeto(path)

    def run():
        with fitsio.FitsImage(path) as im:
            return im.read(), im.read(0, 7, 31, 5, 64)

    for slow, fast in zip(*both(monkeypatch, run), strict=True):
        np.testing.assert_array_equal(slow, fast)


@pytest.mark.parametrize("colours", [False, True])
@pytest.mark.parametrize("shape", [(200, 301), (133, 90)])
def test_memes_pixels_defectueux(monkeypatch, colours, shape):
    """Points chauds et froids, bords, coins et paires voisines compris."""
    a = field(*shape, count=30)
    rng = np.random.default_rng(6)
    y, x = rng.integers(0, shape[0], 80), rng.integers(0, shape[1], 80)
    a[y, x] += rng.choice([-0.09, 0.05, 0.4], 80).astype(np.float32)
    for at in ((0, 0), (0, -1), (-1, 0), (-1, -1), (1, 40), (50, 1), (50, 2)):
        a[at] += 0.3
    slow, fast = both(monkeypatch, lambda: register.odd_pixels(a, colours))
    assert len(slow[0]) > 40
    np.testing.assert_array_equal(slow[0], fast[0])
    np.testing.assert_array_equal(slow[1], fast[1])


def test_memes_etoiles_pour_aligner(monkeypatch):
    a = field(900, 1000)
    slow, fast = both(monkeypatch, lambda: register.find_stars(a))
    assert len(slow) > 100
    same_stars(slow, fast, 1e-3)


def test_memes_etoiles_a_chaque_fois(monkeypatch):
    """Séparer des étoiles qui se touchent demande un tirage : il doit toujours être le même."""
    monkeypatch.setattr(register, "native", native)
    a = field(900, 1000)
    first = register.find_stars(a)
    for _ in range(4):
        np.testing.assert_array_equal(first, register.find_stars(a))


@pytest.mark.parametrize("line", [None, (0, 100, 900, 620), (700, 0, 300, 699), (200, 50, 520, 90),
                                  (850, 650, 60, 80)])
def test_memes_trainees(monkeypatch, line):
    """Une traînée dans chacune des quatre orientations, entière ou courte, et aucune."""
    a = field()
    if line:
        mark = np.zeros(a.shape, np.float32)
        trails.cv2.line(mark, line[:2], line[2:], 1.0, 3)
        a += 2.5 * NOISE * mark
    slow, fast = both(monkeypatch, lambda: trails.find_trails(a))
    assert len(slow) == (line is not None)
    np.testing.assert_allclose(slow, fast, atol=0.01)


def test_photo_corrigee_sans_relecture(monkeypatch, tmp_path):
    """`find_defects` rend la même image que la relecture du fichier avec ses corrections."""
    a = field(200, 300, count=30)
    a[40, 50] = a[41, 120] = 0.9
    for bayer in (None, "RGGB"):
        header = fits.Header({"ROWORDER": "TOP-DOWN"})
        if bayer:
            header["BAYERPAT"] = bayer
        path = tmp_path / f"{bayer}.fits"
        fits.PrimaryHDU(a, header).writeto(path)
        frame = stacking.Frame({"path": str(path)}, stacking.Calibration(), stuck=np.array([700]))
        frame.open()
        whole = stacking.find_defects(frame)
        assert len(whole) == (3 if bayer else 1)
        np.testing.assert_array_equal(whole, frame.read(0, 200, 0, 300))
        frame.close()


@pytest.mark.parametrize("shape", [(900, 1100), (760, 815), (700, 640)])
@pytest.mark.parametrize("amount", [30, 100])
def test_nettete_identique(monkeypatch, shape, amount):
    """Tuiles entières ou entamées, étoile saturée et bords compris."""
    a = field(*shape, count=700)
    yy, xx = np.mgrid[0 : shape[0], 0 : shape[1]]
    a += (4 * np.exp(-((xx - 300) ** 2 + (yy - 200) ** 2) / 60)).astype(np.float32)
    a = np.minimum(a, 1.2)
    slow, fast = both(monkeypatch, lambda: stars.sharpen_optics(a, amount))
    assert np.abs(slow - a).max() > 0.05  # la netteté a bien agi
    assert np.abs(slow - fast).max() < 0.05 * NOISE


def test_nettete_annulable(monkeypatch):
    """L'avancement est annoncé en route, et une annulation arrête le calcul."""
    monkeypatch.setattr(stars, "native", native)
    seen = []

    def report(p):
        seen.append(p)
        raise KeyboardInterrupt

    with pytest.raises(KeyboardInterrupt):
        stars.sharpen_optics(field(900, 1100, count=700), 50, report)
    assert len(seen) == 1 and 0 < seen[0] <= 1
