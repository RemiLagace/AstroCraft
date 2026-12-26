"""Alignement : trouve les étoiles de chaque pose et la transformation vers la référence.

1. détection des étoiles (sep) ;
2. appariement par triangles : les rapports de longueur des côtés ne changent ni avec la
   rotation (retournement au méridien compris), ni avec le décalage, ni avec l'échelle ;
3. affinage par homographie sur toutes les étoiles communes.
"""

from itertools import combinations

import cv2
import numpy as np
import sep
from scipy.spatial import cKDTree

from .engine import native
from .exact import hypot

MAX_STARS = 600
MIN_MATCHES = 8


def odd_pixels(a: np.ndarray, colours: bool):
    """Pixels défectueux d'une image brute : (positions à plat, valeurs de remplacement).

    Un point chaud est seul ; une étoile éclaire toujours ses voisins, même très fine. Sans ce
    tri, les points chauds, fixes sur le capteur, serviraient à l'alignement à la place du ciel.
    """
    if native and min(a.shape) >= 8:
        return native.odd_pixels(np.ascontiguousarray(a, np.float32), bool(colours))
    local = np.empty_like(a)
    if colours:  # chaque pixel se compare à ceux de sa couleur
        for y in (0, 1):
            for x in (0, 1):
                local[y::2, x::2] = cv2.medianBlur(np.ascontiguousarray(a[y::2, x::2]), 3)
    else:
        local = cv2.medianBlur(np.ascontiguousarray(a), 5)
    excess = a - local
    noise = 1.4826 * float(np.median(np.abs(excess[::5, ::5]))) or 1e-9
    ring = np.ones((3, 3), np.uint8)
    ring[1, 1] = 0
    hot = excess > 8 * noise
    hot &= cv2.dilate(excess, ring) < 0.25 * excess
    cold = excess < -8 * noise
    cold &= cv2.erode(excess, ring) > 0.25 * excess
    where = np.flatnonzero(hot | cold)
    return where, local.ravel()[where]


def stuck_pixels(images: list) -> np.ndarray:
    """Pixels qui donnent exactement la même valeur sur toutes les poses (positions à plat).

    Le bruit fait toujours varier un pixel vivant. Celui-ci ne mesure plus rien, même si sa valeur
    ressemble au ciel et ne se remarque pas sur une seule photo ; idem pour une colonne morte.
    """
    first = images[0]
    height, width = first.height, first.width
    found = []
    for y in range(0, height, 512):
        rows = [np.asarray((im._data[0][::-1] if im._flip else im._data[0])[y : y + 512])
                for im in images]
        same = rows[1] == rows[0]
        for other in rows[2:]:
            same &= other == rows[0]
        found.append(np.flatnonzero(same) + y * width)
    where = np.concatenate(found)
    # Trop nombreux : ce sont des bords remplis ou une image sans bruit, pas des défauts
    return where if len(where) < 0.01 * height * width else np.empty(0, np.int64)


def fill(a: np.ndarray, where: np.ndarray, colours: bool) -> np.ndarray:
    """Valeurs plausibles pour des pixels morts : moyenne de voisins vivants de même couleur."""
    step = 2 if colours else 1
    height, width = a.shape
    dead = np.zeros(a.shape, bool)
    dead.ravel()[where] = True
    y, x = np.divmod(where, width)
    total, count = np.zeros(len(where)), np.zeros(len(where))
    for reach in (1, 2, 4):  # plus loin seulement pour les amas
        todo = count == 0
        if not todo.any():
            break
        for dy in range(-reach, reach + 1):
            for dx in range(-reach, reach + 1):
                v = np.clip(y[todo] + dy * step, 0, height - 1)
                u = np.clip(x[todo] + dx * step, 0, width - 1)
                alive = ~dead[v, u] & ((v - y[todo]) % step == 0) & ((u - x[todo]) % step == 0)
                total[todo] += np.where(alive, a[v, u], 0)
                count[todo] += alive
    middle = float(np.median(a[::7, ::7]))
    return np.where(count > 0, total / np.maximum(count, 1), middle).astype(np.float32)


FOUND = np.dtype([(k, np.float64) for k in ("x", "y", "peak", "a", "b", "flux", "flag")])


def detect(a: np.ndarray, tries: list[tuple[float, int]]):
    """Étoiles d'une image : (image sans fond, étoiles ou None, niveau du fond, bruit).

    `tries` : seuils (en sigmas) et surfaces minimales à essayer l'un après l'autre ; dans un champ
    trop dense, SEP abandonne et il faut être plus sévère. None si aucun ne convient.
    """
    a = np.ascontiguousarray(a, np.float32)
    if native:
        back, level, noise = native.background(a, 64)
        clean = np.subtract(a, back, out=back)
        found = native.extract(clean, tries, noise) if noise > 0 else None
        return clean, None if found is None else found.view(FOUND)[:, 0], level, noise
    background = sep.Background(a, bw=64, bh=64)
    level, noise = float(background.globalback), float(background.globalrms)
    clean = a - background.back()
    if noise > 0:
        for threshold, area in tries:
            try:
                return clean, sep.extract(clean, threshold, err=noise, minarea=area), level, noise
            except Exception:  # champ trop dense pour ce seuil
                continue
    return clean, None, level, noise


def find_stars(a: np.ndarray) -> np.ndarray:
    """Étoiles triées par éclat : colonnes x, y, flux (coordonnées de l'image reçue)."""
    a = np.ascontiguousarray(a, dtype=np.float32)
    binning = 2 if a.shape[0] * a.shape[1] > 6e6 else 1
    if binning == 2:
        a = cv2.resize(a[: a.shape[0] // 2 * 2, : a.shape[1] // 2 * 2], None, fx=0.5, fy=0.5,
                       interpolation=cv2.INTER_AREA)
    clean, found, _, _ = detect(a, [(8.0, 5), (30.0, 5), (100.0, 5)])
    if found is None:
        return np.empty((0, 3))
    found = found[(found["a"] < 12) & (found["b"] > 0.4) & (found["b"] / found["a"] > 0.4)]
    found = found[np.argsort(-found["flux"])[:MAX_STARS]]
    if not len(found):
        return np.empty((0, 3))
    x, y, _ = sep.winpos(clean, found["x"], found["y"], np.maximum(found["a"], 0.8))
    # Photométrie d'ouverture : sert aussi à comparer la transparence du ciel entre poses
    flux, _, _ = sep.sum_circle(clean, x, y, 5.0)
    if binning == 2:  # centre du pixel regroupé -> coordonnées d'origine
        x, y = 2 * x + 0.5, 2 * y + 0.5
    ok = np.isfinite(x) & np.isfinite(y) & (flux > 0)
    return np.column_stack([x, y, flux])[ok]


def _triangles(points: np.ndarray, neighbours: int = 6):
    """Triangles entre voisins ; sommets rangés selon la longueur du côté opposé."""
    tree = cKDTree(points)
    _, near = tree.query(points, k=min(neighbours + 1, len(points)))
    seen = {tuple(sorted((row[0], i, j))) for row in near for i, j in combinations(row[1:], 2)}
    t = np.array(sorted(seen))
    p = points[t]
    sides = np.stack([np.linalg.norm(p[:, 1] - p[:, 2], axis=1),
                      np.linalg.norm(p[:, 0] - p[:, 2], axis=1),
                      np.linalg.norm(p[:, 0] - p[:, 1], axis=1)], axis=1)
    order = np.argsort(sides, axis=1)
    t = np.take_along_axis(t, order, axis=1)
    s = np.take_along_axis(sides, order, axis=1)
    ok = (s[:, 0] > 5) & (s[:, 0] / s[:, 2] > 0.1)
    s, t = s[ok], t[ok]
    return np.column_stack([s[:, 0] / s[:, 2], s[:, 1] / s[:, 2]]), t


def _similarity(src: np.ndarray, dst: np.ndarray) -> np.ndarray:
    """Similitude exacte (moindres carrés complexes) : dst = a * src + b."""
    zs, zd = src[:, 0] + 1j * src[:, 1], dst[:, 0] + 1j * dst[:, 1]
    ms, md = zs.mean(), zd.mean()
    a = np.vdot(zs - ms, zd - md) / max(np.vdot(zs - ms, zs - ms).real, 1e-12)
    b = md - a * ms
    return np.array([[a.real, -a.imag, b.real], [a.imag, a.real, b.imag], [0, 0, 1]])


def apply(matrix: np.ndarray, points: np.ndarray) -> np.ndarray:
    p = np.column_stack([points, np.ones(len(points))]) @ matrix.T
    return p[:, :2] / p[:, 2:]


def _pairs(matrix, src, dst_tree, radius):
    distance, index = dst_tree.query(apply(matrix, src), distance_upper_bound=radius)
    i = np.flatnonzero(np.isfinite(distance))
    # une étoile de référence ne peut servir qu'une fois : on garde la plus proche
    i = i[np.argsort(distance[i])]
    _, first = np.unique(index[i], return_index=True)
    i = i[first]
    return i, index[i]


def match(stars: np.ndarray, reference: np.ndarray):
    """(homographie pose -> référence, indices appariés, erreur en px) ou None."""
    if len(stars) < MIN_MATCHES or len(reference) < MIN_MATCHES:
        return None
    src, dst = stars[:, :2], reference[:, :2]
    dst_tree = cKDTree(dst)
    needed = max(MIN_MATCHES, int(0.15 * min(len(src), len(dst))))
    for bright in (60, 150, 300):
        shape_s, tri_s = _triangles(src[:bright])
        shape_d, tri_d = _triangles(dst[:bright])
        if not len(tri_s) or not len(tri_d):
            continue
        distance, nearest = cKDTree(shape_d).query(shape_s, distance_upper_bound=0.004)
        candidates = np.flatnonzero(np.isfinite(distance))
        candidates = candidates[np.argsort(distance[candidates])][:1500]
        best, best_count = None, 0
        for c in candidates:
            m = _similarity(src[tri_s[c]], dst[tri_d[nearest[c]]])
            scale = hypot(m[0, 0], m[1, 0])
            if not 0.8 < scale < 1.25:  # même instrument : l'échelle ne change presque pas
                continue
            d, _ = dst_tree.query(apply(m, src[:bright]), distance_upper_bound=4.0)
            count = int(np.isfinite(d).sum())
            if count > best_count:
                best, best_count = m, count
                if count > 0.7 * min(bright, len(src)):
                    break
        if best is None or best_count < MIN_MATCHES:
            continue
        m = best
        for radius in (8.0, 4.0, 2.0):
            i, j = _pairs(m, src, dst_tree, radius)
            if len(i) < MIN_MATCHES:
                break
            if len(i) >= 25:
                fitted, _ = cv2.findHomography(src[i], dst[j], cv2.RANSAC, radius / 2)
            else:
                fitted = _similarity(src[i], dst[j])
            if fitted is None:
                break
            m = fitted
        i, j = _pairs(m, src, dst_tree, 2.0)
        if len(i) >= needed:
            error = float(np.sqrt(np.mean(np.sum((apply(m, src[i]) - dst[j]) ** 2, axis=1))))
            return m, (i, j), error
    return None


def margin(matrices: list[np.ndarray], width: int, height: int) -> int:
    """Bord (px) que certaines poses ne couvrent pas."""
    corners = np.array([[0, 0], [width, 0], [0, height], [width, height]], float)
    worst = 0.0
    for m in matrices:
        p = apply(m, corners)
        x, y = np.sort(p[:, 0]), np.sort(p[:, 1])
        worst = max(worst, x[1], width - x[2], y[1], height - y[2])
    return int(min(np.ceil(worst) + 4, 0.15 * min(width, height)))
