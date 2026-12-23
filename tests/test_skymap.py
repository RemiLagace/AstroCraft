"""Repérage dans le ciel, et retrait des étoiles d'après le catalogue."""

import cv2
import fakesky
import numpy as np
import pytest
import synth
from scipy.spatial import cKDTree

from astrocraft import skymap, stars

W, H, SCALE = 900, 700, 2.0
RA, DEC = 83.8, -5.4


def picture(known, noise=synth.NOISE, seed=5, extra=None):
    image = np.full((H, W), synth.SKY)
    synth.add_stars(image, known[:, :3])
    if extra is not None:
        image += extra
    image += np.random.default_rng(seed).normal(0, noise, image.shape)
    return np.minimum(image, 1).astype(np.float32)


@pytest.fixture(scope="module")
def sky(tmp_path_factory):
    some = fakesky.stars(RA, DEC, 1.6, 9000)
    return some, fakesky.catalogue(some, tmp_path_factory.mktemp("ciel") / "g18.zip")


# --------------------------------------------------------------- lecture

def test_bords_des_regions():
    """Valeurs de la documentation de HNSKY."""
    south = [-90, -85.23224404, -75.66348756, -65.99286637, -56.14497387, -46.03163067,
             -35.54307745, -24.53348115, -12.79440589, 0]
    assert np.allclose(skymap.EDGES, [*south, *(-v for v in south[-2::-1])], atol=1e-7)
    assert sum(skymap.RINGS) == 290


def test_exemple_de_la_documentation():
    """Sirius : C3 06 48 et D7 39 E8 (-16,7161401 degrés), dans un paquet de magnitude -1."""
    dec9 = 0xE8 - 256
    data = b" " * 109 + b"\5" + bytes([255, 255, 255, dec9 + 128, 6, 0xC3, 6, 0x48, 0xD7, 0x39])
    ra, dec, mag = skymap.decode(data)[0]
    assert (ra / 15, dec, mag) == pytest.approx((6.75247662, -16.7161401, -1.0), abs=1e-6)


@pytest.mark.parametrize("ra, dec", [(83.8, -5.4), (0.05, 40), (359.9, -30), (120, 89.6),
                                     (10, -89.9), (200, 12.8), (45, 0)])
def test_un_cercle_du_ciel_est_complet(tmp_path, ra, dec):
    """Même à cheval sur plusieurs régions, sur un pôle ou à l'heure zéro."""
    some = fakesky.stars(ra, dec, 6, 4000, seed=3)
    path = fakesky.catalogue(some, tmp_path / "g18.zip")
    found = skymap.around(path, ra, dec, 3)

    def vectors(s):
        a, d = np.radians(s[:, 0]), np.radians(s[:, 1])
        return np.column_stack([np.cos(d) * np.cos(a), np.cos(d) * np.sin(a), np.sin(d)])

    near = vectors(some) @ vectors(np.array([[ra, dec, 0]]))[0] > np.cos(np.radians(3))
    assert abs(len(found) - near.sum()) <= 1  # arrondi au bord du cercle
    gap = cKDTree(vectors(some)).query(vectors(found))[0]
    assert np.degrees(gap.max()) * 3600 < 0.1
    assert (np.diff(found[:, 2]) >= 0).all()


@pytest.mark.parametrize("header, wanted", [
    ({"RA": 57.35, "DEC": 68.18, "FOCALLEN": 250.0, "XPIXSZ": 2.9}, (57.35, 68.18, 2.393)),
    ({"OBJCTRA": "13 19 50.02", "OBJCTDEC": "-27 24 37.08"}, (199.9584, -27.4103, None)),
    ({"RA": "00:42:46.6972", "DEC": "-00:16:31.6", "PIXSCALE": 0.74}, (10.6946, -0.2754, 0.74)),
    ({"CTYPE1": "RA---TAN", "CRVAL1": 83.8, "CRVAL2": -5.4}, (83.8, -5.4, None)),
    ({"CTYPE1": "LINEAR", "CRVAL1": 83.8, "CRVAL2": -5.4}, None),
    ({"RA": "", "DEC": "", "OBJECT": "M 42"}, (83.82, -5.39, None)),
    ({"RA": 12.0, "DEC": 99.0}, None),
    ({}, None),
])
def test_ce_que_dit_l_en_tete(header, wanted):
    found = skymap.place(header)
    if wanted is None:
        assert found is None
        return
    assert (found["ra"], found["dec"]) == pytest.approx(wanted[:2], abs=0.02)
    assert found["scale"] == (pytest.approx(wanted[2], abs=0.001) if wanted[2] else None)


# --------------------------------------------------------------- repérage

@pytest.mark.parametrize("angle, mirror, scale, off", [
    (0, False, SCALE, 0), (131, True, SCALE * 1.08, 0.1), (-75, False, None, 0),
    (200, True, SCALE, 0.4),
])
def test_ciel_reconnu(sky, angle, mirror, scale, off):
    """Tourné, en miroir, échelle inconnue, ou télescope qui vise à côté."""
    some, path = sky
    known = fakesky.seen(some, RA, DEC, W, H, SCALE, angle, mirror)
    found = skymap.locate(picture(known), {"ra": RA, "dec": DEC + off, "scale": scale}, path)
    assert found and found["error"] < 0.3 and found["scale"] == pytest.approx(SCALE, rel=0.01)
    bright = known[(known[:, 3] < 16) & (known[:, 0] > 0) & (known[:, 1] > 0)
                   & (known[:, 0] < W) & (known[:, 1] < H)]
    gap = cKDTree(found["stars"][:, :2]).query(bright[:, :2])[0]
    assert np.percentile(gap, 95) < 0.3 and gap.max() < 1  # coins compris


def test_un_autre_ciel_n_est_pas_reconnu(sky):
    """Mieux vaut l'ancienne méthode que des étoiles inventées."""
    other = fakesky.seen(fakesky.stars(RA, DEC, 1.6, 9000, seed=77), RA, DEC, W, H, SCALE)
    hint = {"ra": RA, "dec": DEC, "scale": SCALE}
    assert skymap.locate(picture(other), hint, sky[1]) is None
    assert skymap.locate(picture(other[:4]), hint, sky[1]) is None
    assert skymap.locate(picture(other), None, sky[1]) is None


# --------------------------------------------------------------- retrait

def nebula():
    """Matière fine et petits nœuds, à peine plus larges que des étoiles."""
    rng = np.random.default_rng(8)
    spots = np.column_stack([rng.uniform(250, 650, 30), rng.uniform(200, 500, 30),
                             rng.uniform(0.1, 0.3, 30)])
    cloth = cv2.GaussianBlur(rng.standard_normal((H, W)), (0, 0), 2)
    cloth *= 0.02 / cloth.std()
    cloth[:, :200] = cloth[:, 700:] = cloth[:150] = cloth[550:] = 0
    return spots, cloth, synth.add_stars(cloth.copy(), spots, fwhm=5.5)


def kept(image, result, spots, known):
    """Part de l'éclat encore là, loin des vraies étoiles."""
    apart = cKDTree(known[:, :2]).query(spots[:, :2])[0] > 14
    x, y = np.rint(spots[apart, :2]).astype(int).T
    return np.median((result[y, x] - synth.SKY) / (image[y, x] - synth.SKY))


def test_les_noeuds_de_nebuleuse_restent(sky):
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    spots, cloth, extra = nebula()
    image = picture(known, extra=extra)
    old = stars.remove_stars(image, "Ha/0")
    result = stars.remove_known_stars(image, "Ha/0", known[:, [0, 1, 3]])
    assert kept(image, old, spots, known) < 0.3  # l'ancienne méthode les efface
    assert kept(image, result, spots, known) > 0.95
    inside = known[(known[:, 0] > 5) & (known[:, 1] > 5) & (known[:, 0] < W - 5)
                   & (known[:, 1] < H - 5) & (known[:, 2] > 0.05)]
    x, y = np.rint(inside[:, :2]).astype(int).T
    calm = cloth[y, x] == 0
    left = np.abs(result[y[calm], x[calm]] - synth.SKY)  # les étoiles, elles, partent
    assert calm.sum() >= 10 and left.max() < 6 * synth.NOISE


def test_un_morceau_etale_contenant_une_etoile_reste(sky):
    """Dans la Voie lactée, il y a toujours une étoile connue dans un morceau de nébuleuse."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    near = np.hypot(known[:, 0] - 450, known[:, 1] - 350) < 150
    faint = known[near & (known[:, 3] > 14) & (known[:, 3] < 15.5)][0]
    yy, xx = np.mgrid[0:H, 0:W]
    far = np.hypot(xx - faint[0] - 1, yy - faint[1])
    extra = 0.1 * np.exp(-0.5 * (far / 9) ** 2)
    image = picture(known, extra=extra)
    result = stars.remove_known_stars(image, "Ha/0", known[:, [0, 1, 3]])
    ring = (far > 6) & (far < 9)
    for x, y, *_ in known[known[:, 2] > 0.003]:
        ring &= np.hypot(xx - x, yy - y) > 6
    assert ring.sum() > 20
    assert np.median((result - synth.SKY)[ring] / extra[ring]) > 0.9
    x, y = np.rint(faint[:2]).astype(int)  # l'étoile, elle, est partie
    assert result[y, x] - synth.SKY - extra[y, x] < 0.3 * faint[2]


def test_petites_galaxies_intactes(sky):
    """Plus étalées qu'une étoile et absentes du catalogue : même leur cœur reste intact."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    far = cKDTree(known[:, :2])
    rng = np.random.default_rng(2)
    tries = rng.uniform((60, 60), (W - 60, H - 60), (400, 2))
    places = tries[far.query(tries)[0] > 16][:6]
    yy, xx = np.mgrid[0:H, 0:W]
    extra = np.zeros((H, W))
    for x, y in places:
        extra += 0.024 * np.exp(-np.hypot((xx - x) / 5, (yy - y) / 3))
    image = picture(known, 0.0005, extra=extra)
    spots = np.column_stack([places, np.full(len(places), 0.024)])
    assert len(places) == 6
    result = stars.remove_known_stars(image, "Ha/0", known[:, [0, 1, 3]])
    assert kept(image, result, spots, known) == pytest.approx(1, abs=0.05)
    assert kept(image, stars.remove_stars(image, "Ha/0"), spots, known) < 0.5


def test_etoile_vive_oubliee_par_le_catalogue(sky):
    """Il en manque quelques-unes, même brillantes : sur le ciel calme, la forme suffit."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE)
    inside = np.flatnonzero((known[:, 0] > 40) & (known[:, 1] > 40) & (known[:, 0] < W - 40)
                            & (known[:, 1] < H - 40) & (known[:, 2] > 0.1))
    lost = inside[::3]
    listed = np.delete(known, lost, axis=0)[:, [0, 1, 3]]
    result = stars.remove_known_stars(picture(known), "Ha/0", listed)
    x, y = np.rint(known[lost, :2]).astype(int).T
    assert len(lost) > 3 and np.abs(result[y, x] - synth.SKY).max() < 6 * synth.NOISE


def test_etoiles_plus_faibles_que_le_catalogue():
    """Absentes du catalogue parce que trop faibles, elles partent aussi."""
    known = synth.field(seed=4, count=150, width=W, height=H, peaks=(0.03, 0.6))
    mag = stars.DEPTH - 2.5 * np.log10(known[:, 2] / 0.1)
    listed, beyond = mag < stars.DEPTH, mag > stars.DEPTH
    assert min(listed.sum(), beyond.sum()) > 40
    result = stars.remove_known_stars(picture(known), "Ha/0",
                                      np.column_stack([known[listed, :2], mag[listed]]))
    x, y = np.rint(known[beyond, :2]).astype(int).T
    assert np.abs(result[y, x] - synth.SKY).max() < 6 * synth.NOISE


def test_chaque_filtre_a_son_grain(sky):
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE)
    image, listed = picture(known), known[:, [0, 1, 3]]
    one, again, other = (stars.remove_known_stars(image, name, listed)
                         for name in ("Ha/0", "Ha/0", "OIII/0"))
    assert np.array_equal(one, again) and np.abs(one - other).max() > synth.NOISE
