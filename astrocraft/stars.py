"""Outils d'étoiles, calculés sur les piles linéaires en pleine résolution.

- `sharpen_optics` : déconvolution. Mesure la vraie forme des étoiles dans chaque région
  de l'image, puis annule ce flou (turbulence, mise au point, coins étirés).
- `remove_stars` : retire les étoiles et reconstruit ce qu'il y a derrière.

Ce sont des algorithmes classiques, sans réseau de neurones : rien à télécharger, un
résultat explicable, et aucun détail inventé.
"""

import os
from concurrent.futures import ThreadPoolExecutor

import cv2
import numpy as np
import sep
from scipy.optimize import nnls

from .engine import native

PSF = 31  # côté du carré où la forme des étoiles est mesurée, halo compris
TILE, PAD = 768, 48


def mad(a) -> float:
    return 1.4826 * float(np.median(np.abs(a - np.median(a)))) or 1e-9


def pixel_noise(a: np.ndarray) -> float:
    s = a[::5]
    return mad(s[:, 2::3] - s[:, :-2:3][:, : s[:, 2::3].shape[1]]) / np.sqrt(2)


def grain_sizes(a: np.ndarray, sel=None) -> np.ndarray:
    """Force du grain (variance) pour des détails de 1, 2 et 4 pixels."""
    out = []
    for step in (1, 2, 4):
        kernel = np.zeros(4 * step + 1, np.float32)
        kernel[::step] = np.float32([1, 4, 6, 4, 1]) / 16
        smooth = cv2.sepFilter2D(a, -1, kernel, kernel, borderType=cv2.BORDER_REFLECT_101)
        layer = a - smooth
        out.append(mad(layer if sel is None else layer[sel]) ** 2)
        a = smooth
    return np.array(out)


class Draws:
    """Tirages du grain (SplitMix64), à partir du seul nom de l'image : son filtre et sa couleur.

    Chaque filtre a son hasard : le même grain dans tous s'additionnerait en points visibles au lieu
    de s'atténuer. Il ne vient pas des pixels : un arrondi différent, d'un appareil à l'autre,
    changerait alors tout le grain. Mêmes nombres que `stars.rs`.
    """

    def __init__(self, name: str):
        self.state = 0xCBF29CE484222325
        for byte in name.encode():
            self.state = (self.state ^ byte) * 0x100000001B3 % 2**64

    def __call__(self) -> int:
        self.state = (self.state + 0x9E3779B97F4A7C15) % 2**64
        z = (self.state ^ self.state >> 30) * 0xBF58476D1CE4E5B9 % 2**64
        z = (z ^ z >> 27) * 0x94D049BB133111EB % 2**64
        return z ^ z >> 31


def grain_layer(shape, sigma: float, draw: Draws) -> np.ndarray:
    if native:
        return native.grain(*shape, draw(), [(sigma, 1.0)])
    g = np.random.default_rng(draw()).standard_normal(shape, np.float32)
    return cv2.GaussianBlur(g, (0, 0), sigma) if sigma else g


def grain_recipe(a: np.ndarray, hole: np.ndarray, draw: Draws) -> list[tuple[float, float]]:
    """Couches (flou, force) d'un grain de même force et de même finesse que celui du ciel.

    L'alignement des poses lie chaque pixel à ses voisins. Un grain sans ce lien paraît plus dur,
    et la réduction du bruit, réglée sur le vrai, le laisserait en petits points.
    """
    h, w = a.shape
    box = np.s_[h // 4 : h // 4 + 2048, w // 4 : w // 4 + 2048]
    clear = ~hole[box]
    if clear.sum() < 10000:
        clear = None
    wanted = grain_sizes(a[box], clear)
    # Mélange de grains fin, moyen et gros qui redonne les trois mesures
    blurs = (0.0, 0.7, 1.5)
    parts = np.column_stack([grain_sizes(grain_layer((512, 512), s, draw)) for s in blurs])
    share, _ = nnls(parts / wanted[:, None], np.ones(3))
    return [(sigma, float(np.sqrt(part))) for sigma, part in zip(blurs, share, strict=True)
            if part > 0]


def patch(image: np.ndarray, hole: np.ndarray, draw: Draws) -> np.ndarray:
    """Remplace les trous (`hole` = 1) par leur entourage, avec le même grain et un bord doux."""
    filled = native.fill(image, hole) if native else fill(image, hole > 0)
    layers = grain_recipe(filled, hole > 0, draw)
    if native:  # tout se fait sur place, bande par bande
        native.patch(image, hole, draw(), layers, filled)
        return filled
    # Grain identique autour et dedans, sinon chaque étoile laisse une tache lisse
    for sigma, force in layers:
        filled += np.float32(force) * grain_layer(image.shape, sigma, draw)
    soft = cv2.GaussianBlur(hole.astype(np.float32), (0, 0), 0.8)
    soft[hole > 0] = 1
    return image + soft * (filled - image)


def background(a: np.ndarray, box: int) -> np.ndarray:
    if native:
        return native.background(np.ascontiguousarray(a, np.float32), box)[0]
    return sep.Background(a, bw=box, bh=box, fw=3, fh=3).back(dtype=np.float32)


def catalogue(a: np.ndarray, threshold: float):
    """Étoiles de toute l'image, détectées par bandes en parallèle."""
    h, w = a.shape
    a = np.ascontiguousarray(a)
    noise = pixel_noise(a)
    band, over = 1024, 64
    if native:
        return native.catalogue(a, threshold, noise, band, over)[:, :6], noise

    def work(y):
        y0, y1 = max(0, y - over), min(h, y + band + over)
        part = np.ascontiguousarray(a[y0:y1])
        clean = part - background(part, 32)
        for factor in (1, 4, 16):
            try:
                f = sep.extract(clean, threshold * factor, err=noise, minarea=4,
                                deblend_cont=0.005)
                break
            except Exception:  # champ trop dense à ce seuil
                f = None
        if f is None:
            return np.empty((0, 6))
        f = f[(f["y"] + y0 >= y) & (f["y"] + y0 < y + band)]
        return np.column_stack([f["x"], f["y"] + y0, f["peak"], f["a"], f["b"], f["flux"]])

    with ThreadPoolExecutor(min(8, os.cpu_count() or 2)) as pool:
        found = np.concatenate(list(pool.map(work, range(0, h, band))))
    return found, noise


def is_star(found: np.ndarray) -> np.ndarray:
    """Écarte les nœuds de nébuleuse : trop étalés ou trop allongés pour leur éclat."""
    a, b = found[:, 3], np.maximum(found[:, 4], 0.3)
    if not len(a):
        return np.zeros(0, bool)
    order = np.argsort(-found[:, 2])
    usual = float(np.median(a[order[: max(20, len(a) // 5)]]))
    limit = np.maximum(3.0 * usual, 4.0) * (1 + np.log10(1 + found[:, 2]
                                                        / np.median(found[:, 2])))
    return (a < limit) & (a / b < 3.0)


# --------------------------------------------------------------- déconvolution

def local_psf(a: np.ndarray, stars: np.ndarray, cx: float, cy: float) -> np.ndarray | None:
    """Forme moyenne des 60 étoiles utilisables les plus proches."""
    near = stars[np.argsort((stars[:, 0] - cx) ** 2 + (stars[:, 1] - cy) ** 2)[:60]]
    r = PSF // 2
    cuts = []
    for x, y in near[:, :2]:
        cut = cv2.getRectSubPix(a, (PSF + 6, PSF + 6), (float(x), float(y)))
        edge = np.concatenate([cut[0], cut[-1], cut[:, 0], cut[:, -1]])
        cut = cut[3:-3, 3:-3] - np.median(edge)
        total = cut.sum()
        if total > 0:
            cuts.append(cut / total)
    if len(cuts) < 12:
        return None
    psf = np.median(cuts, axis=0)
    yy, xx = np.mgrid[-r : r + 1, -r : r + 1]
    distance = np.hypot(xx, yy)
    # Le halo est trop faible pour être lu pixel par pixel : son bruit ajouterait de la lumière
    # aux étoiles. On prend la médiane de chaque anneau, moins le niveau du bord.
    rings = np.round(distance).astype(int)
    halo = np.array([np.median(psf[rings == k]) for k in range(r + 1)])
    halo = np.minimum.accumulate(np.maximum(halo - halo[-3:].mean(), 0))
    outer = distance > 5
    psf[outer] = np.interp(distance[outer], np.arange(r + 1), halo, right=0)
    psf = np.maximum(psf, 0)
    return (psf / psf.sum()).astype(np.float32)


def richardson_lucy(a, psf, rounds: int, noise: float) -> np.ndarray:
    """`a` doit être positif. L'amortissement empêche d'amplifier le bruit du ciel."""
    mirror = psf[::-1, ::-1]
    estimate = a.copy()
    for _ in range(rounds):
        blurred = cv2.filter2D(estimate, -1, mirror, borderType=cv2.BORDER_REFLECT_101)
        np.maximum(blurred, 1e-7, out=blurred)
        excess = a - blurred
        damp = excess * excess
        damp /= damp + (2 * noise) ** 2
        ratio = 1 + damp * excess / blurred
        estimate *= cv2.filter2D(ratio, -1, psf, borderType=cv2.BORDER_REFLECT_101)
    return estimate


def sharpen_optics(a: np.ndarray, amount: float, report=lambda p: None) -> np.ndarray:
    """amount de 0 à 100."""
    if amount <= 0:
        return a
    found, noise = catalogue(a, 25.0)
    # Pour mesurer la forme : étoiles nettes, isolées, ni saturées ni trop faibles
    good = found[is_star(found)]
    if len(good) < 40:
        return a
    top = np.percentile(a[::9, ::9], 99.99)
    ceiling = min(0.6 * float(found[:, 2].max()), max(float(top), 200 * noise))
    good = good[(good[:, 2] < ceiling) & (good[:, 2] > 40 * noise)]
    if len(good) < 40:
        return a
    h, w = a.shape
    sky = background(a, 64)
    level = 12 * noise  # socle positif exigé par Richardson-Lucy
    rounds = int(round(4 + 14 * amount / 100))
    mix = min(1.0, 0.35 + 0.65 * amount / 100)
    out = np.zeros_like(a)
    step = TILE - 2 * PAD
    tiles = [(y, x) for y in range(-PAD, h - PAD, step) for x in range(-PAD, w - PAD, step)]
    ramp = np.minimum(np.arange(TILE) + 0.5, TILE - np.arange(TILE) - 0.5)
    ramp = np.clip((ramp - PAD / 4) / PAD, 1e-3, 1).astype(np.float32)
    saturated = float(a.max()) * 0.85
    if native:
        a = np.ascontiguousarray(a)
        for n in range(0, len(tiles), 48):  # par lots : l'avancement et l'annulation suivent
            native.sharpen(a, sky, good[:, :2].tolist(), tiles[n : n + 48], ramp, rounds, noise,
                           level, mix, saturated, out)
            report(min(1.0, (n + 48) / len(tiles)))
        down, across = np.zeros(h, np.float32), np.zeros(w, np.float32)
        for total, size in ((down, h), (across, w)):
            for at in range(-PAD, size - PAD, step):
                part = total[max(at, 0) : at + TILE]
                part += ramp[max(-at, 0) :][: len(part)]
        out /= down[:, None]
        out /= across
        return out
    weight = np.zeros_like(a)

    def work(tile):
        y, x = tile
        y0, x0, y1, x1 = max(y, 0), max(x, 0), min(y + TILE, h), min(x + TILE, w)
        psf = local_psf(a, good, (x0 + x1) / 2, (y0 + y1) / 2)
        block = a[y0:y1, x0:x1]
        if psf is None:
            sharp = block
        else:
            base = sky[y0:y1, x0:x1] - level
            sharp = richardson_lucy(np.maximum(block - base, 1e-7), psf, rounds, noise) + base
            # Pas d'anneau noir autour des étoiles : jamais plus sombre que le voisinage
            lowest = cv2.erode(cv2.GaussianBlur(block, (0, 0), 1.0), np.ones((7, 7)))
            sharp = np.maximum(sharp, np.minimum(block, lowest - 0.5 * noise))
            # Affiner n'est pas éclaircir : la lumière gagnée en trop dans un voisinage est
            # reprise là où elle a été ajoutée, au cœur des étoiles
            gained = np.maximum(sharp - block, 0)
            surplus = np.maximum(cv2.GaussianBlur(sharp - block, (0, 0), 14.0), 0)
            source = cv2.GaussianBlur(gained, (0, 0), 14.0)
            sharp = sharp - gained * np.minimum(surplus / np.maximum(source, 1e-12), 1)
            burnt = cv2.dilate((block > saturated).astype(np.float32), np.ones((9, 9)))
            burnt = cv2.GaussianBlur(burnt, (0, 0), 2)  # cœur saturé : forme inconnue
            keep = mix * (1 - burnt)
            sharp = block + keep * (sharp - block)
        wy, wx = ramp[y0 - y : y1 - y], ramp[x0 - x : x1 - x]
        return y0, y1, x0, x1, sharp, wy[:, None] * wx[None]

    with ThreadPoolExecutor(min(8, os.cpu_count() or 2)) as pool:
        for n, (y0, y1, x0, x1, sharp, k) in enumerate(pool.map(work, tiles), 1):
            out[y0:y1, x0:x1] += sharp * k  # les régions voisines se fondent l'une dans l'autre
            weight[y0:y1, x0:x1] += k
            report(n / len(tiles))
    out /= weight
    return out


# --------------------------------------------------------------- retrait des étoiles

def profile(a: np.ndarray, sky: np.ndarray, stars: np.ndarray, noise: float) -> np.ndarray:
    """Éclat relatif d'une étoile selon la distance à son centre (px), 0..79."""
    order = stars[np.argsort(-stars[:, 2])]
    out = np.zeros(80)
    yy, xx = np.mgrid[-79:80, -79:80]
    r = np.hypot(xx, yy).astype(int)
    rings = [np.flatnonzero(r.ravel() == k) for k in range(80)]
    curves = []
    h, w = a.shape
    for x, y, peak in order[:40, :3]:
        x, y = int(round(x)), int(round(y))
        if not (80 <= x < w - 80 and 80 <= y < h - 80) or peak < 100 * noise:
            continue
        cut = (a[y - 79 : y + 80, x - 79 : x + 80] - sky[y - 79 : y + 80, x - 79 : x + 80]).ravel()
        # 40e centile par anneau : ignore les étoiles voisines
        curves.append([np.percentile(cut[ring], 40) / peak for ring in rings])
    if len(curves) >= 3:
        out = np.median(curves, axis=0)
        # Au loin il ne reste que le voisinage (autres étoiles, nébuleuse), pas l'étoile.
        # Sans ce retrait, chaque étoile brillante creuserait un trou de 80 px.
        out = out - np.median(out[50:])
    else:
        out = np.exp(-0.5 * (np.arange(80) / 1.6) ** 2)
    out = np.minimum.accumulate(np.maximum(out, 0))
    out[0] = 1
    return out


def halo_radius(a, sky, x: float, y: float, peak: float, noise: float, reach=180) -> int:
    """Distance où le halo d'une étoile très brillante se fond dans son entourage."""
    h, w = a.shape
    xi, yi = int(round(x)), int(round(y))
    y0, y1, x0, x1 = max(0, yi - reach), min(h, yi + reach), max(0, xi - reach), min(w, xi + reach)
    # Moins le fond local : la pente d'une nébuleuse n'est pas un halo
    cut = a[y0:y1:2, x0:x1:2] - sky[y0:y1:2, x0:x1:2]
    yy, xx = np.mgrid[y0:y1:2, x0:x1:2]
    ring = (np.hypot(xx - x, yy - y) / 6).astype(int)
    curve = np.array([np.percentile(cut[ring == k], 40) if (ring == k).any() else np.nan
                      for k in range(reach // 6)])
    # Un halo reste très faible devant son étoile. Plus fort, c'est une nébuleuse derrière elle :
    # on n'y touche pas (mieux vaut un reste de halo qu'une nébuleuse effacée).
    if not np.nanmax(curve[3:]) - np.nanmin(curve) < 0.02 * peak:
        return 0
    # Le halo est fini quand s'éloigner de 18 px ne fait plus baisser l'éclat
    drop = curve[:-3] - curve[3:]
    flat = np.flatnonzero(drop < 0.5 * noise)
    return int(6 * (flat[0] + 2)) if len(flat) else reach


def halo_beside_giant(a, sky, x: float, y: float, peak: float, noise: float, reach=180) -> int:
    """Comme `halo_radius`, pour la voisine d'une étoile géante : mesuré de chaque côté."""
    h, w = a.shape
    xi, yi = int(round(x)), int(round(y))
    y0, y1, x0, x1 = max(0, yi - reach), min(h, yi + reach), max(0, xi - reach), min(w, xi + reach)
    # Moins le fond local : la pente d'une nébuleuse n'est pas un halo
    cut = a[y0:y1:2, x0:x1:2] - sky[y0:y1:2, x0:x1:2]
    yy, xx = np.mgrid[y0:y1:2, x0:x1:2]
    ring = (np.hypot(xx - x, yy - y) / 6).astype(int)
    count = reach // 6
    side = ((np.arctan2(yy - y, xx - x) + np.pi) * 2 / np.pi).astype(int) % 4
    curves = np.full((4, count), np.nan)
    for q in range(4):
        for k in range(count):
            values = cut[(ring == k) & (side == q)]
            if len(values) > 5:
                curves[q, k] = np.percentile(values, 40)
    known = np.isfinite(curves)
    if not known.any(axis=0).all():
        return 0
    curve = np.nanmedian(curves, axis=0)
    # Un halo reste très faible devant son étoile. Plus fort, c'est une nébuleuse derrière elle :
    # on n'y touche pas (mieux vaut un reste de halo qu'une nébuleuse effacée).
    if not np.max(curve[3:]) - np.min(curve) < 0.02 * peak:
        return 0
    # Le halo est fini quand s'éloigner de 18 px ne fait plus baisser l'éclat, d'un côté au moins :
    # la lueur d'une grosse voisine monte vers elle, et ne doit pas passer pour un halo d'ici
    drop = np.nanmin(np.where(known[:, :-3] & known[:, 3:], curves[:, :-3] - curves[:, 3:], np.nan),
                     axis=0)
    flat = np.flatnonzero(~(drop >= 0.25 * noise))
    return int(6 * (flat[0] + 2)) if len(flat) else reach


def giants(a: np.ndarray, found: np.ndarray) -> list[tuple]:
    """Étoiles saturées énormes (x, y, taille), que `is_star` écarte : trop étalées.

    La saturation leur fait un plateau parfaitement plat ; le cœur d'une galaxie ou d'une
    nébuleuse, lui, est en pointe.
    """
    if len(found) < 20:
        return []
    top = float(np.median(np.sort(found[:, 2])[-20:]))
    out = []
    for x, y, peak, size, across in found[~is_star(found)][:, :5]:
        xi, yi = int(round(x)), int(round(y))
        core = a[max(0, yi - 3) : yi + 4, max(0, xi - 3) : xi + 4]
        if peak > 0.2 * top and size < 2 * across and core.min() > 0.93 * core.max():
            out.append((float(x), float(y), float(size)))
    return out


def giant_reach(a: np.ndarray, x: float, y: float, size: float) -> int:
    """Rayon à remplir autour d'une étoile géante : là où son éclat ne chute plus vite."""
    reach = int(min(12 * size, 300))
    h, w = a.shape
    y0, y1, x0, x1 = (int(v) for v in (max(0, y - reach), min(h, y + reach),
                                       max(0, x - reach), min(w, x + reach)))
    yy, xx = np.mgrid[y0:y1:2, x0:x1:2]
    ring = (np.hypot(xx - x, yy - y) / 6).astype(int)
    cut = a[y0:y1:2, x0:x1:2]
    curve = np.array([np.percentile(cut[ring == k], 40) for k in range(reach // 6)])
    far = curve[-1]
    # Au-delà, ce qui reste est doux et se confond avec la nébuleuse : on le laisse
    near = np.flatnonzero(curve - far < 0.35 * max(far, 1e-9))
    radius = max(2 * size, 6 * (near[0] + 1) if len(near) else reach)
    # Par grands pas : des rayons différents d'un filtre à l'autre feraient des anneaux colorés
    # La marge couvre le bord du reflet rond que l'optique ajoute autour de ces étoiles
    return int(1.25 * np.ceil(radius / 60) * 60)


def fill(a: np.ndarray, hole: np.ndarray) -> np.ndarray:
    """Remplit les trous à partir du voisinage, du plus fin au plus grossier."""
    values, weights = [np.where(hole, 0, a).astype(np.float32)], [(~hole).astype(np.float32)]
    while min(values[-1].shape) > 8 and (weights[-1] < 0.05).any():
        v = cv2.pyrDown(values[-1])
        k = cv2.pyrDown(weights[-1])
        values.append(v)
        weights.append(k)
    current = values[-1] / np.maximum(weights[-1], 1e-6)
    for v, k in zip(values[-2::-1], weights[-2::-1], strict=True):
        up = cv2.pyrUp(current, dstsize=(v.shape[1], v.shape[0]))
        # Là où le niveau fin a peu de données, on fait confiance au niveau grossier
        trust = np.clip(k / 0.5, 0, 1)
        current = trust * (v / np.maximum(k, 1e-6)) + (1 - trust) * up
    return current


def remove_stars(a: np.ndarray, name: str, report=lambda p: None) -> np.ndarray:
    """`name` choisit le grain (`Draws`) : un nom par filtre et par couleur."""
    a = np.ascontiguousarray(a, dtype=np.float32)
    h, w = a.shape
    result = a
    noise0 = pixel_noise(a)
    draw = Draws(name)
    shape = None
    # Deuxième passe : attrape les étoiles faibles que cachaient les grosses
    for turn, threshold in enumerate((5.0, 5.0)):
        found, noise = catalogue(result, threshold)
        every, found = found, found[is_star(found)]
        report(0.25 + 0.5 * turn)
        if not len(found):
            break
        sky = background(result, 64)
        if shape is None:
            shape = profile(result, sky, found, noise0)
        # Rayon où l'étoile disparaît sous le bruit
        need = 0.35 * noise0 / np.maximum(found[:, 2], 1e-9)
        radius = np.searchsorted(-shape, -need) + 1
        radius = np.clip(np.maximum(radius, np.ceil(2.2 * found[:, 3])), 2, 80).astype(int)
        giant = giants(a, every) if turn == 0 else []
        huge = [(x, y, giant_reach(a, x, y, size)) for x, y, size in giant]
        if turn == 0:
            brightest = np.argsort(-found[:, 2])[:400]
            brightest = brightest[found[brightest, 2] > 150 * noise0]
            plain = None
            if native and len(brightest):
                plain = native.halo_radii(result, sky, found[brightest, :3].tolist(), noise0)
            for n, i in enumerate(brightest):
                x, y = found[i, :2]
                # Dans un amas, au contraire, les étoiles serrées s'effacent avec leur lueur commune
                beside = any(np.hypot(x - gx, y - gy) < 3 * r for gx, gy, r in huge)
                if plain and not beside:
                    halo = plain[n]
                else:
                    measure = halo_beside_giant if beside else halo_radius
                    halo = measure(result, sky, *found[i, :3], noise0)
                radius[i] = max(radius[i], halo)
        del sky
        hole = np.zeros((h, w), np.uint8)
        for x, y, r in huge:
            cv2.circle(hole, (int(round(x)), int(round(y))), r, 1, -1)
        for (x, y), r in zip(found[:, :2], radius, strict=True):
            cv2.circle(hole, (int(round(x)), int(round(y))), int(r), 1, -1)
        if turn == 1:  # points isolés (résidus d'étoiles, pixels défectueux), clairs ou sombres
            gap = cv2.absdiff(result, cv2.medianBlur(result, 5))
            odd = cv2.compare(gap, 4.5 * noise0, cv2.CMP_GT) & 1
            del gap
            hole |= cv2.dilate(odd, np.ones((3, 3), np.uint8))
        result = patch(result, hole, draw)
        report(0.5 + 0.5 * turn)
    return result
