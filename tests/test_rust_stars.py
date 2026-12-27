"""Retrait et netteté des étoiles, et repérage dans le ciel, par le moteur Rust."""

import cv2
import fakesky
import numpy as np
import pytest
import synth
from scipy.spatial import cKDTree

CROWD = synth.field(seed=11, count=300, peaks=(0.02, 0.7), margin=20)
FEW = synth.field(seed=11, count=60, peaks=(0.02, 0.7), margin=20)


@pytest.fixture
def remove(tools):
    return lambda image, name="L/0": tools.image("remove_stars", image, name=name)


def scene(sky, neb, beta=None):
    """(image avec étoiles, fond vrai sans étoiles)."""
    truth = (synth.SKY + synth.nebula(peak=neb)).astype(np.float32)
    image = truth + synth.frame(sky, sky=0, noise=synth.NOISE, fwhm=4.0, beta=beta, seed=4)
    return image.astype(np.float32), truth


def star_flux(image, sky, catalogue=CROWD, minimum=0.03):
    return np.array([synth.aperture(image - sky, x, y)
                     for x, y, p in catalogue if p > minimum])


def smooth(image, sigma) -> np.ndarray:
    return cv2.GaussianBlur(image.astype(np.float32), (0, 0), sigma)


# --------------------------------------------------------------- retrait d'après la forme

@pytest.mark.parametrize(("sky", "neb", "beta"), [
    (CROWD, 0.0, None), (CROWD, 0.0, 3.0), (FEW, 0.05, None), (FEW, 0.05, 3.0),
    (CROWD, 0.15, None)],
    ids=["dense-gauss", "dense-moffat", "faible-gauss", "faible-moffat", "nebuleuse_brillante"])
def test_retrait_des_etoiles(remove, sky, neb, beta):
    """Plus de 95 % du flux des étoiles disparaît ; le fond reste."""
    image, truth = scene(sky, neb, beta)
    result = remove(image)
    before, after = star_flux(image, truth, sky), star_flux(result, truth, sky)
    assert np.abs(after).sum() / before.sum() < 0.05
    blocks = [np.median((result - truth)[y : y + 40, x : x + 40])
              for y in range(20, 460, 40) for x in range(20, 600, 40)]
    assert np.max(np.abs(blocks)) < 0.03 * max(neb, synth.SKY)  # 3 % de la nébuleuse
    core = np.s_[200:250, 320:390]
    assert result[core].mean() == pytest.approx(truth[core].mean(), rel=0.02)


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


def test_un_arrondi_ne_change_pas_le_grain(remove):
    """La mémoire et le processeur changent les derniers chiffres : l'image doit rester la même."""
    image, _ = soft_sky(1)
    nearly = image * np.float32(1 + np.finfo(np.float32).eps)
    assert np.any(nearly != image)
    one, two, other = remove(image, "Ha/0"), remove(nearly, "Ha/0"), remove(image, "OIII/0")
    assert np.percentile(np.abs(one - two), 99.9) < 0.01 * synth.NOISE
    assert np.percentile(np.abs(one - other), 99.9) > synth.NOISE  # chaque filtre a le sien


def grain(a, where) -> np.ndarray:
    """Force du grain pour des détails de 1 et 2 pixels."""
    out = []
    for step in (1, 2):
        kernel = np.zeros(4 * step + 1, np.float32)
        kernel[::step] = np.array([1, 4, 6, 4, 1]) / 16
        soft = cv2.sepFilter2D(a, -1, kernel, kernel)
        layer, a = (a - soft)[where], soft
        out.append(1.4826 * np.median(np.abs(layer - np.median(layer))))
    return np.array(out)


def test_grain_sous_une_etoile_eblouissante(remove):
    """Le ciel reconstruit a le grain du vrai, et chaque filtre a le sien."""
    first, r = soft_sky(1)
    second, _ = soft_sky(2)
    skies = [remove(first, "Ha/0"), remove(second, "OIII/0")]
    np.testing.assert_array_equal(skies[0], remove(first, "Ha/0"))  # reproductible
    under, around = r < 25, (r > 150) & (r < 300)
    for sky in skies:
        ratio = grain(sky, under) / grain(sky, around)
        assert ratio[0] == pytest.approx(1, abs=0.12)
        assert ratio[1] == pytest.approx(1, abs=0.2)
    detail = [(s - smooth(s, 3))[under] for s in skies]
    assert abs(np.corrcoef(*detail)[0, 1]) < 0.1


def test_voisines_d_une_etoile_geante(remove):
    """La lueur d'une géante saturée n'est pas prise pour le halo de ses petites voisines."""
    rng = np.random.default_rng(4)
    yy, xx = np.mgrid[:900, :900]
    r = np.hypot(xx - 450, yy - 450)
    glow = 0.25 * np.exp(-r / 45)
    giant = np.minimum(40 * np.exp(-r**2 / 90) + glow, 0.9)
    small = synth.field(3, 260, 900, 900, peaks=(0.05, 0.9))
    image = 0.05 + giant + rng.normal(0, 0.001, r.shape)
    sky = remove(synth.add_stars(image, small))
    assert sky[r < 20].max() < 0.3  # la géante est partie
    # Autour, aucun disque : le ciel garde la lueur, régulière d'un côté à l'autre
    ring = (r > 170) & (r < 230)  # au-delà de la zone remplie
    assert np.abs(smooth(sky - 0.05 - glow, 4)[ring]).max() < 0.008


def test_amas_serre_efface_avec_sa_lueur(remove):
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
    assert remove(image)[r < 60].max() < 0.065


def test_un_amas_d_etoiles_fondues_ensemble_part(remove):
    """Comme M4 : ses étoiles se touchent et sont détectées en gros objets, comme une galaxie."""
    rng = np.random.default_rng(3)
    far = np.hypot(np.arange(600) - 300, np.arange(600)[:, None] - 300) < 52
    cluster = np.column_stack([*rng.normal(300, 35, (2, 5000)), 0.01 / rng.uniform(0.02, 1, 5000)])
    image = 0.05 + np.random.default_rng(1).normal(0, 0.0005, (600, 600))
    image = synth.add_stars(image, synth.field(3, 200, 600, 600, peaks=(0.01, 0.5)), 2.1)
    image = synth.add_stars(image, cluster, 2.1)
    assert (remove(image)[far].max() - 0.05) < 0.1 * (image[far].max() - 0.05)


def test_des_etoiles_collees_en_rang_partent(remove):
    """Vues comme un seul objet, trop allongé pour une étoile."""
    stars = synth.field(3, 200, 600, 600, peaks=(0.01, 0.5))
    stars = stars[np.abs(stars[:, 1] - 300) > 40]
    row = np.array([[250 + 4 * i, 300, 0.3] for i in range(4)])
    noise = np.random.default_rng(1).normal(0, 0.0005, (600, 600))
    image = synth.add_stars(0.05 + noise, np.vstack([stars, row]), 3.0)
    assert np.abs(remove(image)[290:311, 240:275] - 0.05).max() < 0.006


@pytest.mark.parametrize(("gap", "angle", "ratio", "light", "fwhm"), [
    (14, 20, 0.6, 5, 4), (18, 45, 1, 5, 4), (22, 0, 1, 5, 5), (30, 0, 0.6, 40, 4)])
def test_deux_etoiles_saturees_qui_se_touchent_partent(remove, gap, angle, ratio, light, fwhm):
    """À elles deux, elles ne font pas un plateau rond."""
    yy, xx = np.mgrid[:500, :500] - 250.0
    stars = synth.field(3, 200, 500, 500, peaks=(0.01, 0.6))
    stars = stars[np.hypot(stars[:, 0] - 250, stars[:, 1] - 250) > 110]
    image = 0.05 + np.random.default_rng(1).normal(0, 0.0005, xx.shape)
    image = synth.add_stars(image, stars, 3.0)
    dx, dy = np.cos(np.radians(angle)) * gap / 2, np.sin(np.radians(angle)) * gap / 2
    for k, side in ((1, 1), (ratio, -1)):
        far = np.hypot(xx - side * dx, yy - side * dy)
        image += k * light * np.exp(-far / (fwhm / 1.2)) + 0.02 * k * np.exp(-far / 15)
    left = remove(np.minimum(image, 0.9))[np.hypot(xx, yy) < 30]
    assert np.percentile(left, 98) < 0.15


def test_le_trait_d_un_capteur_sature_n_est_pas_un_chapelet_d_etoiles(remove):
    """Comme dans NGC 7023 : chaque trou creusé dessus se remplissait de sa lumière."""
    yy, xx = np.mgrid[:500, :500] - 250.0
    stars = synth.field(3, 200, 500, 500, peaks=(0.01, 0.6))
    stars = stars[np.abs(stars[:, 0] - 250) > 60]
    image = 0.05 + np.random.default_rng(1).normal(0, 0.0005, xx.shape)
    image = synth.add_stars(image, stars, 3.0)
    ripple = 1 + 0.2 * np.sin(np.arange(500)[:, None] / 5)
    image += 0.7 * ripple * np.exp(-((xx / 1.3) ** 2)) * (np.abs(yy) < 150)
    beside = (np.abs(xx) > 2) & (np.abs(xx) < 6) & (np.abs(yy) < 140)
    result = remove(image)
    assert np.mean(result[beside] != image[beside].astype(np.float32)) < 0.2


def test_une_geante_d_un_seul_filtre_ne_creuse_pas_la_nebuleuse(tools):
    """Comme dans M8 : son grand trou allait aussi dans les filtres où elle est une étoile."""
    yy, xx = np.mgrid[:700, :700] - 350.0
    cloth = cv2.GaussianBlur(np.random.default_rng(8).normal(0, 1, xx.shape), (0, 0), 2)
    far = np.hypot(xx, yy)
    cloud = 0.1 + (0.1 + 0.012 * cloth / cloth.std()) * np.exp(-((far / 170) ** 4))
    stars = synth.field(3, 200, 700, 700, peaks=(0.01, 0.6))
    stars = stars[np.hypot(stars[:, 0] - 350, stars[:, 1] - 350) > 160]
    images = []
    for n, light in enumerate((3000, 3, 3)):
        image = cloud + np.random.default_rng(n).normal(0, 0.0005, xx.shape)
        image = synth.add_stars(image, stars, 3.0) + light * np.exp(-far / 3)
        images.append(np.minimum(image, 0.9).astype(np.float32))
    after = [a[0] for a in tools.run("remove_stars", *images, name="L/0")[1]]
    ring = (far > 70) & (far < 100)
    # Quelques nœuds du nuage partent aussi, d'après leur forme
    assert np.mean(after[1][ring] != images[1][ring]) < 0.75


def planetary(radius, ring=False, size=500):
    """Disque ou anneau d'une nébuleuse planétaire, au milieu."""
    far = np.hypot(*(np.mgrid[:size, :size] - size / 2))
    light = 0.3 * (far < radius) - (0.18 * (far < 0.55 * radius) if ring else 0)
    return far, cv2.GaussianBlur(light, (0, 0), 1.3)


def crowd(clear, size=500):
    """Champ d'étoiles, sauf à moins de `clear` pixels du milieu."""
    stars = synth.field(3, 200, size, size, peaks=(0.01, 0.6))
    return stars[np.hypot(stars[:, 0] - size / 2, stars[:, 1] - size / 2) > clear]


@pytest.mark.parametrize("listed", [False, True])
def test_un_trou_n_est_jamais_plus_clair_que_la_photo(tools, sky, listed):
    """Une étoile ne fait qu'ajouter de la lumière : derrière elle, il n'y en a jamais plus.

    Au bord d'un objet vif, le trou se remplissait de sa lumière (M45, NGC 7023).
    """
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    yy, xx = np.mgrid[:H, :W]
    bright = 0.3 * (np.sin(xx / 25) > 0.3)
    image = picture(known, 0.0005, 5, cv2.GaussianBlur(bright, (0, 0), 1.5))
    given = {"known": known[:, [0, 1, 3]]} if listed else {}
    result = tools.image("remove_stars", image, name="L/0", **given)
    assert (result != image).mean() > 0.02
    more = cv2.GaussianBlur(result, (0, 0), 1.5) - cv2.GaussianBlur(image, (0, 0), 1.5)
    assert more.max() < 0.02


@pytest.mark.parametrize(("radius", "ring"), [(15, 0), (30, 0), (60, 0), (15, 1), (30, 1)])
def test_une_nebuleuse_planetaire_n_est_pas_une_etoile_saturee(remove, radius, ring):
    """Plate et ronde comme elle, mais sans lueur autour."""
    far, light = planetary(radius, ring)
    noise = np.random.default_rng(1).normal(0, 0.0006, far.shape)
    image = synth.add_stars(0.05 + light + noise, crowd(radius + 40), 3.0)
    near = far < radius
    assert np.abs(remove(image) - image)[near].sum() < 0.05 * light[near].sum()


@pytest.mark.parametrize("listed", [False, True])
@pytest.mark.parametrize(("radius", "disc", "star"), [
    (12, 0.06, 0.6), (14, 0.1, 0.4), (7, 0.15, 0)])
def test_une_petite_nebuleuse_vive_reste(tools, sky, listed, radius, disc, star):
    """Comme NGC 6543 ou NGC 7009 : une étoile au milieu d'un disque, plus large qu'une étoile.

    Le catalogue compte le tout pour une étoile brillante.
    """
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    known = known[np.hypot(known[:, 0] - 450, known[:, 1] - 350) > 45]
    known[known[:, 2].argsort()[-6:], 2] = 0.8  # de vraies étoiles vives, qui partent
    far = np.hypot(np.arange(W) - 450, np.arange(H)[:, None] - 350)
    light = cv2.GaussianBlur(disc * (far < radius).astype(float), (0, 0), 1.5)
    light = synth.add_stars(light, np.array([[450, 350, star]]), 2.6)
    image = picture(known, 0.0004, 5, light)
    flux = light.sum() / known[:, 2].max()
    mag = known[known[:, 2].argmax(), 3] - 2.5 * np.log10(flux / 14)
    given = {"known": np.vstack([known[:, [0, 1, 3]], [450, 350, mag]])} if listed else {}
    result = tools.image("remove_stars", image, name="L/0", **given)
    near = far < radius
    assert np.abs(result - image)[near].sum() < 0.1 * light[near].sum()


def test_un_noeud_d_une_seule_couleur_n_est_pas_une_etoile(tools):
    """Vif en hydrogène, absent en oxygène : une étoile brille dans tous les filtres.

    Un rayon cosmique n'est, lui aussi, que dans un filtre ; plus fin qu'une étoile, il part.
    """
    rng = np.random.default_rng(6)
    stars = synth.field(3, 400, 900, 700, peaks=(0.02, 0.6))
    tries = rng.uniform((60, 60), (840, 640), (500, 2))
    tries = tries[cKDTree(stars[:, :2]).query(tries)[0] > 25]
    spots = np.array([p for i, p in enumerate(tries)
                      if np.hypot(*(tries[:i] - p).T).min(initial=99) > 40][:20])
    knots, rays = spots[:12], np.rint(spots[12:20]).astype(int)
    assert len(rays) >= 5
    images = []
    for n, (part, faint) in enumerate(((1, 1), (0.6, 0.03), (0.8, 0.08))):
        mine = stars.copy()
        mine[:, 2] *= part * rng.uniform(0.7, 1.4, len(stars))
        image = synth.add_stars(np.full((700, 900), 0.05), mine, 2.8)
        image += np.random.default_rng(n).normal(0, 0.0005, image.shape)
        image = synth.add_stars(image, np.column_stack([knots, np.full(len(knots), 0.05 * faint)]),
                                5.0)
        if n == 0:
            image[rays[:, 1], rays[:, 0]] += 0.1
        images.append(image.astype(np.float32))
    after = [a[0] for a in tools.run("remove_stars", *images, name="Ha/0")[1]]
    x, y = np.rint(knots).astype(int).T
    left = (after[0][y, x] - 0.05) / (images[0][y, x] - 0.05)
    assert np.mean(left > 0.9) > 0.8
    assert np.abs(after[0][rays[:, 1], rays[:, 0]] - 0.05).max() < 0.01
    x, y = np.rint(stars[stars[:, 2] > 0.05][:, :2]).astype(int).T
    inside = (x > 5) & (y > 5) & (x < 895) & (y < 695)
    assert np.abs(after[0][y[inside], x[inside]] - 0.05).max() < 0.01


def test_une_etoile_saturee_n_a_pas_de_couleur(tools):
    """Coupée au plafond de chaque filtre, une étoile vive semblait n'exister que dans un seul."""
    stars = synth.field(3, 400, 900, 700, peaks=(0.005, 0.1))
    giants = np.array([[200.0, 200, 8], [650, 250, 12], [430, 520, 6]])
    near = cKDTree(giants[:, :2]).query(stars[:, :2])[0] < 40
    images = []
    for n, top in enumerate((1.0, 0.1)):
        image = synth.add_stars(np.zeros((700, 900)), np.vstack([stars[~near], giants]), 2.8)
        image = np.minimum(image, top) + 0.05
        image += np.random.default_rng(n).normal(0, 0.0005, image.shape)
        images.append(image.astype(np.float32))
    after = [a[0] for a in tools.run("remove_stars", *images, name="Ha/0")[1]]
    x, y = giants[:, :2].astype(int).T
    for image in after:
        assert np.abs(image[y, x] - 0.05).max() < 0.01


def test_un_point_aberrant_ne_cache_pas_les_etoiles_saturees(remove):
    """Bien plus vif qu'elles, il les faisait passer pour trop faibles pour être saturées."""
    stars = crowd(200)
    giants = np.array([[x, y, 60.0] for x in (120.0, 250.0, 380.0) for y in (150.0, 350.0)])
    stars = stars[cKDTree(giants[:, :2]).query(stars[:, :2])[0] > 45]
    image = np.minimum(synth.add_stars(np.zeros((500, 500)), np.vstack([stars, giants]), 3.0, 2.5),
                       0.9)
    image += 0.05 + np.random.default_rng(1).normal(0, 0.0005, image.shape)
    x, y = giants[:, :2].astype(int).T
    assert np.abs(remove(image.astype(np.float32))[y, x] - 0.05).max() < 0.02
    image[30:33, 30:33] = 5.0
    assert np.abs(remove(image.astype(np.float32))[y, x] - 0.05).max() < 0.02


def test_un_ciel_clair_ne_change_rien(remove):
    """Sous un ciel de ville, un cœur de galaxie pâle paraissait plat, comme une étoile saturée."""
    far = np.hypot(*(np.mgrid[:500, :500] - 250.0))
    light = 0.03 * np.exp(-far / 9) + 0.01 * np.exp(-far / 40)
    noise = np.random.default_rng(1).normal(0, 0.0004, far.shape)
    stars = crowd(60)
    stars[:, 2] *= 0.1
    image = synth.add_stars(light + noise, stars, 3.0)
    lost = [np.abs(remove(image + sky) - image - sky)[far < 25].sum() for sky in (0.05, 0.6)]
    assert max(lost) < 0.05 * light[far < 25].sum()


def test_le_filtre_le_plus_net_decide_pour_un_noyau_de_galaxie(tools):
    """Comme NGC 4565 : à peine visible en bleu, son noyau y passait pour une étoile, à quelques
    pixels du centre vu en rouge."""
    yy, xx = np.mgrid[:500, :500] - 250.0
    core = 0.03 * np.exp(-np.hypot(xx, yy) / 4)
    disc = 0.02 * np.exp(-np.hypot((xx - 6) / 5, (yy - 4) / 2) / 6)
    stars = crowd(60)
    images = []
    for n, (part, wide) in enumerate(((0.12, 0.25), (1, 1))):
        noise = np.random.default_rng(n).normal(0, 0.0003, xx.shape)
        image = synth.add_stars(0.05 + part * (core + wide * disc) + noise, stars, 2.6)
        images.append(image.astype(np.float32))
    after = [a[0] for a in tools.run("remove_stars", *images, name="B/0")[1]]
    near = np.hypot(xx, yy) < 5
    for image, result in zip(images, after, strict=True):
        assert np.mean(result[near] != image[near]) < 0.05


@pytest.mark.parametrize("sky", [0.02, 0.1])
@pytest.mark.parametrize("fwhm", [3.0, 5.0])
@pytest.mark.parametrize("core", [
    lambda r: np.exp(-r / 4), lambda r: np.exp(-(r**2) / 128),
    lambda r: (1 + (r / 6) ** 2) ** -1.5], ids=["en pointe", "large", "plat"])
def test_un_coeur_large_n_est_pas_une_etoile_saturee(remove, core, fwhm, sky):
    """Seul un plateau aux bords raides en est une, quels que soient le ciel et la netteté."""
    far = np.hypot(np.arange(500) - 250, np.arange(500)[:, None] - 250)
    light = 0.3 * (0.6 * core(far) + 0.4 * np.exp(-far / 25))
    light = cv2.GaussianBlur(light, (0, 0), fwhm / 2.355)
    stars = synth.field(3, 200, 500, 500, peaks=(0.01, 0.6))
    stars = stars[np.hypot(stars[:, 0] - 250, stars[:, 1] - 250) > 45]
    noise = np.random.default_rng(1).normal(0, 0.0008, far.shape)
    image = synth.add_stars(sky + light + noise, stars, fwhm)
    near = far < 12
    assert np.abs(remove(image) - image)[near].sum() < 0.05 * light[near].sum()


@pytest.mark.parametrize(("size", "place", "width"), [(10, 14, 5), (10, 18, 3), (14, 14, 3)])
def test_une_galaxie_par_la_tranche_reste(remove, size, place, width):
    """Comme NGC 5078 : contre sa bande de poussière, la lumière ne tombe que d'un côté."""
    yy, xx = np.mgrid[:500, :500] - 250.0
    along, across = 0.5 * xx + 0.866 * yy, 0.866 * xx - 0.5 * yy
    light = (0.4 * np.exp(-np.hypot(along / 3, across) / size)
             + 0.1 * np.exp(-np.hypot(xx, yy) / 60))
    clumps = cv2.GaussianBlur(np.random.default_rng(7).normal(0, 1, xx.shape), (0, 0), 2)
    dust = np.exp(-(((across + place) / width) ** 2))
    dust *= np.clip(0.75 + 0.25 * clumps / clumps.std(), 0, 1)
    light = cv2.GaussianBlur(light * (1 - dust), (0, 0), 1.1)
    stars = synth.field(3, 200, 500, 500, peaks=(0.01, 0.6))
    stars = stars[np.hypot(stars[:, 0] - 250, stars[:, 1] - 250) > 90]
    noise = np.random.default_rng(1).normal(0, 0.0004, xx.shape)
    image = synth.add_stars(0.05 + light + noise, stars, 2.6)
    near = np.hypot(xx, yy) < 45
    assert np.abs(remove(image) - image)[near].max() < 0.02


@pytest.mark.parametrize("y", [250, 12], ids=["au milieu", "contre le bord"])
def test_une_etoile_saturee_part_en_entier(remove, y):
    """Bien plus large que les autres. Contre la marge de la pile, elle se confond avec elle."""
    image = 0.05 + np.random.default_rng(1).normal(0, 0.0005, (500, 500))
    image = synth.add_stars(image, synth.field(3, 200, 500, 500, peaks=(0.01, 0.5)), 2.3)
    far = np.hypot(np.arange(500) - 250, np.arange(500)[:, None] - y)
    image = np.minimum(image + 20 * np.exp(-far / 3), 0.9)
    image[:4] = 0.2  # la marge, où il manque des poses
    left = remove(image)[6:][far[6:] < 60]
    assert np.percentile(left, 99) < 0.1


# --------------------------------------------------------------- netteté

@pytest.mark.parametrize("beta", [None, 3.0], ids=["gauss", "moffat"])
@pytest.mark.parametrize("amount", [50, 100])
def test_nettete(tools, beta, amount):
    """Étoiles plus fines, sans anneaux noirs ni NaN, et de même éclat."""
    image, truth = scene(CROWD, 0.15, beta)
    result = tools.image("sharpen_optics", image, amount=amount)
    bright = CROWD[CROWD[:, 2] > 0.1]
    # Part de la lumière dans un petit disque : plus grande si l'étoile est plus fine
    inside = [np.median([synth.aperture(a - truth, x, y, 2) / synth.aperture(a - truth, x, y)
                         for x, y, _ in bright]) for a in (image, result)]
    assert inside[1] > 1.1 * inside[0]
    assert np.isfinite(result).all()
    assert (result - truth).min() > -6 * synth.NOISE
    ratio = (star_flux(result, truth, minimum=0.08).sum()
             / star_flux(image, truth, minimum=0.08).sum())
    assert ratio == pytest.approx(1, abs=0.05)


def test_nettete_nulle(tools):
    """À zéro, l'image est intacte."""
    done, made = tools.run("sharpen_optics", scene(CROWD, 0.0)[0], amount=0)
    assert not done and not made


# --------------------------------------------------------------- lecture du catalogue

W, H, SCALE = 900, 700, 2.0
RA, DEC = 83.8, -5.4


@pytest.fixture(scope="module")
def sky(tmp_path_factory):
    some = fakesky.stars(RA, DEC, 1.6, 9000)
    return some, fakesky.catalogue(some, tmp_path_factory.mktemp("ciel") / "g18.zip")


def picture(known, noise=synth.NOISE, seed=5, extra=0.0):
    image = np.full((H, W), synth.SKY)
    synth.add_stars(image, known[:, :3])
    image += extra + np.random.default_rng(seed).normal(0, noise, image.shape)
    return np.minimum(image, 1).astype(np.float32)


@pytest.mark.parametrize(("ra", "dec"), [(83.8, -5.4), (0.05, 40), (359.9, -30), (120, 89.6),
                                         (10, -89.9), (200, 12.8), (45, 0)])
def test_un_cercle_du_ciel_est_complet(tools, tmp_path, ra, dec):
    """Même à cheval sur plusieurs régions, sur un pôle ou à l'heure zéro."""
    some = fakesky.stars(ra, dec, 6, 4000, seed=3)
    path = fakesky.catalogue(some, tmp_path / "g18.zip")
    found = np.array(tools.value("around", path=str(path), ra=ra, dec=dec, radius=3))

    def vectors(s):
        a, d = np.radians(s[:, 0]), np.radians(s[:, 1])
        return np.column_stack([np.cos(d) * np.cos(a), np.cos(d) * np.sin(a), np.sin(d)])

    near = vectors(some) @ vectors(np.array([[ra, dec, 0]]))[0] > np.cos(np.radians(3))
    assert near.sum() > 500
    assert abs(len(found) - near.sum()) <= 1  # arrondi au bord du cercle
    gap = cKDTree(vectors(some)).query(vectors(found))[0]
    assert np.degrees(gap.max()) * 3600 < 0.1
    assert (np.diff(found[:, 2]) >= 0).all()


@pytest.mark.parametrize(("header", "wanted"), [
    ({"RA": 57.35, "DEC": 68.18, "FOCALLEN": 250.0, "XPIXSZ": 2.9}, (57.35, 68.18, 2.393)),
    ({"OBJCTRA": "13 19 50.02", "OBJCTDEC": "-27 24 37.08"}, (199.9584, -27.4103, None)),
    ({"RA": "00:42:46.6972", "DEC": "-00:16:31.6", "PIXSCALE": 0.74}, (10.6946, -0.2754, 0.74)),
    ({"CTYPE1": "RA---TAN", "CRVAL1": 83.8, "CRVAL2": -5.4}, (83.8, -5.4, None)),
    ({"CTYPE1": "LINEAR", "CRVAL1": 83.8, "CRVAL2": -5.4}, None),
    ({"RA": "", "DEC": "", "OBJECT": "M 42"}, (83.82, -5.39, None)),
    ({"RA": 12.0, "DEC": 99.0}, None),
    ({}, None),
])
def test_ce_que_dit_l_en_tete(tools, header, wanted):
    found = tools.value("place", header=header)
    if wanted is None:
        assert found is None
        return
    assert (found["ra"], found["dec"]) == pytest.approx(wanted[:2], abs=0.02)
    assert found["scale"] == (pytest.approx(wanted[2], abs=0.001) if wanted[2] else None)


# --------------------------------------------------------------- repérage

@pytest.mark.parametrize(("angle", "mirror", "scale", "off"), [
    (0, False, SCALE, 0), (131, True, SCALE * 1.08, 0.1), (-75, False, None, 0),
    (200, True, SCALE, 0.4),
])
def test_ciel_reconnu(tools, sky, angle, mirror, scale, off):
    """Tourné, en miroir, échelle inconnue, ou télescope qui vise à côté."""
    some, path = sky
    known = fakesky.seen(some, RA, DEC, W, H, SCALE, angle, mirror)
    found = tools.value("locate", picture(known), path=str(path), ra=RA, dec=DEC + off,
                        scale=scale)
    assert found and found["error"] < 0.3 and found["scale"] == pytest.approx(SCALE, rel=0.01)
    bright = known[(known[:, 3] < 16) & (known[:, 0] > 0) & (known[:, 1] > 0)
                   & (known[:, 0] < W) & (known[:, 1] < H)]
    gap = cKDTree(np.array(found["stars"])[:, :2]).query(bright[:, :2])[0]
    assert np.percentile(gap, 95) < 0.3 and gap.max() < 1  # coins compris


def test_un_autre_ciel_n_est_pas_reconnu(tools, sky):
    """Mieux vaut l'ancienne méthode que des étoiles inventées."""
    other = fakesky.seen(fakesky.stars(RA, DEC, 1.6, 9000, seed=77), RA, DEC, W, H, SCALE)
    for seen in (other, other[:4]):
        assert tools.value("locate", picture(seen), path=str(sky[1]), ra=RA, dec=DEC,
                           scale=SCALE) is None


# --------------------------------------------------------------- retrait d'après le catalogue

@pytest.fixture
def remove_known(tools):
    return lambda image, known, name="Ha/0": tools.image(
        "remove_stars", image, name=name, known=np.asarray(known))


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


def test_les_noeuds_de_nebuleuse_restent(remove, remove_known, sky):
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    spots, cloth, extra = nebula()
    image = picture(known, extra=extra)
    old, result = remove(image, "Ha/0"), remove_known(image, known[:, [0, 1, 3]])
    assert kept(image, old, spots, known) < 0.3  # d'après leur forme, ils partiraient
    assert kept(image, result, spots, known) > 0.95
    inside = known[(known[:, 0] > 5) & (known[:, 1] > 5) & (known[:, 0] < W - 5)
                   & (known[:, 1] < H - 5) & (known[:, 2] > 0.05)]
    x, y = np.rint(inside[:, :2]).astype(int).T
    calm = cloth[y, x] == 0
    left = np.abs(result[y[calm], x[calm]] - synth.SKY)  # les étoiles, elles, partent
    assert calm.sum() >= 10 and left.max() < 6 * synth.NOISE


def test_un_morceau_etale_contenant_une_etoile_reste(remove_known, sky):
    """Dans la Voie lactée, il y a toujours une étoile connue dans un morceau de nébuleuse."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    near = np.hypot(known[:, 0] - 450, known[:, 1] - 350) < 150
    faint = known[near & (known[:, 3] > 14) & (known[:, 3] < 15.5)][0]
    yy, xx = np.mgrid[0:H, 0:W]
    far = np.hypot(xx - faint[0] - 1, yy - faint[1])
    extra = 0.1 * np.exp(-0.5 * (far / 9) ** 2)
    result = remove_known(picture(known, extra=extra), known[:, [0, 1, 3]])
    ring = (far > 6) & (far < 9)
    for x, y, *_ in known[known[:, 2] > 0.003]:
        ring &= np.hypot(xx - x, yy - y) > 6
    assert ring.sum() > 20
    assert np.median((result - synth.SKY)[ring] / extra[ring]) > 0.9
    x, y = np.rint(faint[:2]).astype(int)  # l'étoile, elle, est partie
    assert result[y, x] - synth.SKY - extra[y, x] < 0.3 * faint[2]


def test_petites_galaxies_intactes(remove, remove_known, sky):
    """Plus étalées qu'une étoile et absentes du catalogue : même leur cœur reste intact."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    tries = np.random.default_rng(2).uniform((60, 60), (W - 60, H - 60), (400, 2))
    places = tries[cKDTree(known[:, :2]).query(tries)[0] > 16][:6]
    assert len(places) == 6
    yy, xx = np.mgrid[0:H, 0:W]
    extra = sum(0.024 * np.exp(-np.hypot((xx - x) / 5, (yy - y) / 3)) for x, y in places)
    image = picture(known, 0.0005, extra=extra)
    result = remove_known(image, known[:, [0, 1, 3]])
    assert kept(image, result, places, known) == pytest.approx(1, abs=0.05)
    assert kept(image, remove(image, "Ha/0"), places, known) < 0.5


@pytest.mark.parametrize("noise", [0.0008, 0.0011])
def test_un_objet_part_de_tous_les_filtres_ou_d_aucun(tools, sky, noise):
    """Net dans un filtre, à peine visible dans l'autre : le plus clair décide pour les deux.

    Retirée d'un seul filtre, une petite galaxie changerait de couleur.
    """
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    listed = known[:, [0, 1, 3]]
    tries = np.random.default_rng(4).uniform((60, 60), (W - 60, H - 60), (600, 2))
    tries = tries[cKDTree(known[:, :2]).query(tries)[0] > 18]
    places = [p for i, p in enumerate(tries) if np.hypot(*(tries[:i] - p).T).min(initial=99) > 40]
    galaxies, stars = np.array(places[:12]), np.array(places[12:30])
    assert len(stars) >= 10
    yy, xx = np.mgrid[0:H, 0:W]
    clouds = sum(0.024 * np.exp(-np.hypot((xx - x) / 5, (yy - y) / 3)) for x, y in galaxies)
    faint = synth.add_stars(np.zeros((H, W)), np.column_stack([stars, np.full(len(stars), 0.02)]))
    images = [picture(known, 0.0005, 5, clouds + faint),
              picture(known, noise, 6, 0.3 * clouds + 0.35 * faint)]
    alone = tools.image("remove_stars", images[1], name="B/0", known=listed)
    both = [a[0] for a in tools.run("remove_stars", *images, name="L/0", known=listed)[1]]

    def left(result, image, spots):
        x, y = np.rint(spots).astype(int).T
        now, before = (cv2.blur(a, (3, 3))[y, x] - synth.SKY for a in (result, image))
        return now / before

    # Seul, le filtre faible se trompe : il prend des galaxies, ou laisse des étoiles
    assert left(alone, images[1], galaxies).min() < 0.5 or left(alone, images[1], stars).max() > 0.9
    for result, image in zip(both, images, strict=True):
        assert left(result, image, galaxies).min() > 0.8
        assert left(result, image, stars).max() < 0.5


def test_le_meme_trou_dans_tous_les_filtres(tools, sky):
    """Un objet au bord d'un trou plus petit dans un filtre n'y resterait que dans celui-là."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    inside = known[(np.abs(known[:, 0] - W / 2) < W / 2 - 100)
                   & (np.abs(known[:, 1] - H / 2) < H / 2 - 100)]
    x, y, *_ = inside[inside[:, 2].argmax()]
    yy, xx = np.mgrid[0:H, 0:W]
    far = np.hypot(xx - x, yy - y)
    halo = 0.03 * np.exp(-far / 15)
    images = [picture(known, 0.0005, 5, halo), picture(known, 0.0005, 6, 0.15 * halo)]
    both = [a[0] for a in tools.run("remove_stars", *images, name="L/0",
                                    known=known[:, [0, 1, 3]])[1]]
    holes = [cv2.blur((a != b).astype(np.float32), (3, 3)) > 0.5
             for a, b in zip(both, images, strict=True)]
    reach = [far[~hole].min() for hole in holes]
    assert min(reach) > 25 and max(reach) - min(reach) < 2


def test_une_etoile_a_peine_visible_dans_un_filtre_en_part_aussi(tools, sky):
    """Sa trace, seule à rester, ferait un point coloré."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    tries = np.random.default_rng(4).uniform((60, 60), (W - 60, H - 60), (600, 2))
    tries = tries[cKDTree(known[:, :2]).query(tries)[0] > 18]
    places = np.array([p for i, p in enumerate(tries)
                       if np.hypot(*(tries[:i] - p).T).min(initial=99) > 25])
    assert len(places) >= 25
    faint = synth.add_stars(np.zeros((H, W)), np.column_stack([places, np.full(len(places), 0.02)]))
    images = [picture(known, 0.0005, 5, faint), picture(known, 0.0011, 6, 0.17 * faint)]
    both = [a[0] for a in tools.run("remove_stars", *images, name="L/0",
                                    known=known[:, [0, 1, 3]])[1]]
    x, y = np.rint(places).astype(int).T
    gone = [(a != b)[y, x] for a, b in zip(both, images, strict=True)]
    assert gone[0].all() and gone[1].mean() > 0.9


def galaxy(x, y, peak=0.3):
    """Un noyau en pointe, puis une lueur qui s'étale."""
    far = np.hypot(np.arange(W) - x, (np.arange(H)[:, None] - y) / 0.7)
    return peak * (0.6 * np.exp(-far / 4) + 0.4 * np.exp(-far / 25))


@pytest.mark.parametrize("listed", [False, True])
def test_le_coeur_d_une_galaxie_reste(tools, sky, listed):
    """Sans catalogue, il passait pour une étoile une fois les vraies parties.

    Avec, son noyau y figure parfois comme une étoile.
    """
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE, 20)
    known = known[np.hypot(known[:, 0] - 450, known[:, 1] - 350) > 25]
    light = galaxy(450, 350)
    images = [picture(known, 0.0005, 5, light), picture(known, 0.0008, 6, 0.4 * light)]
    given = {"known": np.vstack([known[:, [0, 1, 3]], [450, 350, 17]])} if listed else {}
    after = [a[0] for a in tools.run("remove_stars", *images, name="L/0", **given)[1]]
    near = np.hypot(np.arange(W) - 450, np.arange(H)[:, None] - 350) < 12
    for image, result, part in zip(images, after, (1, 0.4), strict=True):
        assert np.abs(result - image)[near].max() < 0.02 * part * light.max()
        # Les étoiles, elles, partent
        x, y = np.rint(known[known[:, 2] > 0.05][:, :2]).astype(int).T
        inside = (x > 5) & (y > 5) & (x < W - 5) & (y < H - 5)
        inside &= np.hypot(x - 450, y - 350) > 120
        assert np.abs(result[y[inside], x[inside]] - synth.SKY).max() < 0.02


def test_etoile_vive_oubliee_par_le_catalogue(remove_known, sky):
    """Il en manque quelques-unes, même brillantes : sur le ciel calme, la forme suffit."""
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE)
    inside = np.flatnonzero((known[:, 0] > 40) & (known[:, 1] > 40) & (known[:, 0] < W - 40)
                            & (known[:, 1] < H - 40) & (known[:, 2] > 0.1))
    lost = inside[::3]
    result = remove_known(picture(known), np.delete(known, lost, axis=0)[:, [0, 1, 3]])
    x, y = np.rint(known[lost, :2]).astype(int).T
    assert len(lost) > 3 and np.abs(result[y, x] - synth.SKY).max() < 6 * synth.NOISE


def test_etoiles_plus_faibles_que_le_catalogue(remove_known):
    """Absentes du catalogue parce que trop faibles, elles partent aussi."""
    depth = 18.0  # le catalogue est complet jusqu'à cette magnitude
    known = synth.field(seed=4, count=150, width=W, height=H, peaks=(0.03, 0.6))
    mag = depth - 2.5 * np.log10(known[:, 2] / 0.1)
    listed, beyond = mag < depth, mag > depth
    assert min(listed.sum(), beyond.sum()) > 40
    result = remove_known(picture(known), np.column_stack([known[listed, :2], mag[listed]]))
    x, y = np.rint(known[beyond, :2]).astype(int).T
    assert np.abs(result[y, x] - synth.SKY).max() < 6 * synth.NOISE


def test_chaque_filtre_a_son_grain(remove_known, sky):
    known = fakesky.seen(sky[0], RA, DEC, W, H, SCALE)
    image, listed = picture(known), known[:, [0, 1, 3]]
    one, again, other = (remove_known(image, listed, name) for name in ("Ha/0", "Ha/0", "OIII/0"))
    assert np.array_equal(one, again) and np.abs(one - other).max() > synth.NOISE
