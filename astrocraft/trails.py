"""Repérage des traînées de satellites et d'avions dans une image brute calibrée.

Une traînée trop pâle pour être vue pixel par pixel ressort quand on additionne des centaines de
pixels le long de la bonne droite. On retire donc les étoiles et le fond, puis on additionne selon
toutes les droites possibles (transformée de Radon rapide), par tronçons de plusieurs longueurs
pour attraper aussi les traînées qui ne traversent qu'une partie de l'image.
"""

import cv2
import numpy as np

from .engine import native
from .exact import hypot

COARSE = 1024  # plus grand côté, en pixels, de l'image où l'on cherche les droites
MAX_TRAILS = 8  # au-delà, l'image est à rejeter, pas à réparer
# Seuil en sigmas. Les alignements fortuits d'étoiles montent à 7,9 dans un champ très dense, et ils
# reviendraient au même endroit sur toutes les images : rien ne pourrait boucher ces trous-là.
DETECT = 8.5
DOUBT = 7.2  # entre les deux, on regarde la droite ajustée de près avant de trancher
HOT = 5  # au-dessus, en sigmas : une étoile, ou une traînée vive
STAR = 1.5  # valeur donnée aux pixels brillants, en sigmas
SURE = 8.0  # signal exigé le long de la droite ajustée dans les cas douteux
REACH = 30  # demi-largeur explorée autour d'une droite, en pixels réduits
EMPTY = np.zeros((0, 5))


def find_trails(a: np.ndarray) -> np.ndarray:
    """Tableau (N, 5) : x0, y0, x1, y1, demi-largeur, en pixels de l'image d'origine."""
    h, w = a.shape
    if min(h, w) < 128:
        return EMPTY.copy()
    step = max(1, -(-max(h, w) // (2 * COARSE)))
    small = a if step == 1 else cv2.resize(
        a[: h // step * step, : w // step * step], (w // step, h // step),
        interpolation=cv2.INTER_AREA,
    )
    z, raw, hot, bright = _flatten(small)
    counts, trails = {}, []
    known = (z != 0).astype(np.float32)
    for _ in range(2 * MAX_TRAILS):  # les fausses pistes comptent aussi
        # Refait à chaque tour : une traînée vive éteindrait sinon sa voisine plus pâle.
        calm = _calm(z, hot)
        guess = _best_line(calm, known, counts)
        if guess is None:
            break
        line, half, real = _refine(calm, raw, bright, *guess)
        # Effacée dans tous les cas, sinon la même droite ressortirait au tour suivant.
        cv2.line(z, *_ends(line), 0.0, int(2 * half + 3))
        if real:
            trails.append([*((np.array(line) + 0.5) * step - 0.5), (half + 0.5) * step + 1])
            if len(trails) == MAX_TRAILS:
                break
    return np.array(trails, dtype=np.float64).reshape(-1, 5)


def trail_mask(trails, y0: int, y1: int, x0: int, x1: int) -> np.ndarray | None:
    """Pixels de la région couverts par une traînée ; None si aucune n'est donnée."""
    if trails is None or len(trails) == 0:
        return None
    mask = np.zeros((y1 - y0, x1 - x0), dtype=bool)
    ys = np.arange(y0, y1, dtype=np.float32)[:, None]
    xs = np.arange(x0, x1, dtype=np.float32)[None]
    for ax, ay, bx, by, half in np.asarray(trails, dtype=float):
        length = max(hypot(bx - ax, by - ay), 1e-6)
        ux, uy = (bx - ax) / length, (by - ay) / length
        # Bande de lignes touchées seulement : une région loin de la traînée ne coûte rien.
        top = max(y0, int(np.floor(min(ay, by) - half))) - y0
        end = min(y1, int(np.ceil(max(ay, by) + half)) + 1) - y0
        if top >= end or max(ax, bx) + half < x0 or min(ax, bx) - half > x1:
            continue
        dy, dx = ys[top:end] - np.float32(ay), xs - np.float32(ax)
        across = dx * np.float32(uy) - dy * np.float32(ux)
        along = dx * np.float32(ux) + dy * np.float32(uy)
        mask[top:end] |= (np.abs(across) <= half) & (along >= -half) & (along <= length + half)
    return mask


def _ends(line):
    x0, y0, x1, y1 = (int(round(v)) for v in line)
    return (x0, y0), (x1, y1)


def _spread(a) -> float:
    a = a[np.isfinite(a)]
    return float(1.4826 * np.median(np.abs(a - np.median(a)))) if a.size else 0.0


def _flatten(small: np.ndarray):
    """Image sans fond ni étoiles en sigmas, la même avec, pixels vifs, astres très brillants."""
    h, w = small.shape
    # Médiane de petites cases : ni une étoile ni une traînée n'occupe la majorité d'un voisinage.
    cell = 8
    # Écrêtée avant la moyenne des cases, sinon une traînée très vive creuse un fossé à ses côtés.
    middle = np.median(small[::3, ::3])
    tiny = np.minimum(small, middle + 10 * _spread(small[::3, ::3]))
    tiny = cv2.resize(tiny, (max(w // cell, 8), max(h // cell, 8)), interpolation=cv2.INTER_AREA)
    sky = cv2.medianBlur(cv2.copyMakeBorder(tiny, 2, 2, 2, 2, cv2.BORDER_REFLECT), 5)
    raw = small - cv2.resize(sky[2:-2, 2:-2], (w, h), interpolation=cv2.INTER_LINEAR)
    raw -= np.median(raw[::3, ::3])
    noise = max(_spread(raw[::3, ::3]), 1e-12)
    raw /= noise

    hot = (raw > HOT).astype(np.uint8)
    _, labels = cv2.connectedComponents(hot, connectivity=8)
    thick = cv2.distanceTransform(hot, cv2.DIST_L2, 3)
    ys, xs = np.nonzero(thick >= 5)
    holes = cv2.dilate(hot, np.ones((3, 3), np.uint8)) - hot  # pourtour des étoiles
    bright = []
    if len(ys):
        # Coeur de chaque astre très brillant : le pixel le plus loin du bord de sa tache.
        order = np.argsort(-thick[ys, xs])
        _, firsts = np.unique(labels[ys[order], xs[order]], return_index=True)
        for y, x in zip(ys[order][firsts], xs[order][firsts], strict=True):
            radius = float(thick[y, x])
            bright.append((x, y, radius))
            # Le halo et la base des aigrettes dépassent de la partie saturée.
            cv2.circle(holes, (int(x), int(y)), int(2.5 * radius + 2), 1, -1)

    # Les pixels brillants comptent tous pour STAR : une étoile pèse à peine, alors qu'une
    # traînée vive, brillante sur toute sa longueur, reste très au-dessus du hasard.
    z = np.clip(raw, -3, 3)
    z[hot > 0] = STAR
    z[holes > 0] = 0
    box = (65, 65)
    seen = cv2.blur((holes == 0).astype(np.float32), box) + 1e-3
    mean = cv2.blur(z, box) / seen
    var = cv2.blur(z * z, box) / seen - mean * mean
    z = (z - mean) / np.sqrt(np.maximum(var, 0.5))
    z[holes > 0] = 0
    # Lignes et colonnes du capteur ; correction bornée pour ne pas gommer une traînée verticale.
    for axis in (0, 1):
        used = np.maximum((z != 0).sum(axis, keepdims=True), 1)
        z -= np.clip(z.sum(axis, keepdims=True) / used, -0.3, 0.3)
    z[holes > 0] = 0
    return z, raw, hot > 0, np.array(bright, dtype=float).reshape(-1, 3)


def _calm(z: np.ndarray, hot: np.ndarray) -> np.ndarray:
    """Baisse le poids des zones contrastées : une nébuleuse fluctue en grand, pas le bruit."""
    # Moyenne locale à zéro, sinon une traînée effacée (à zéro) ressort sur ses abords négatifs.
    used = (z != 0).astype(np.float32)
    z = z - used * cv2.blur(z, (65, 65)) / (cv2.blur(used, (65, 65)) + 1e-3)
    # Médiane de cases : une nébuleuse en remplit la majorité, une traînée jamais ; elle ne
    # s'affaiblit donc pas elle-même.
    smooth = cv2.blur(np.where(hot, 0, z), (5, 5))
    h, w = z.shape
    cells = (max(w // 13, 5), max(h // 13, 5))
    rough = cv2.resize(smooth * smooth, cells, interpolation=cv2.INTER_AREA)
    rough = cv2.resize(cv2.medianBlur(rough, 5), (w, h), interpolation=cv2.INTER_LINEAR)
    return z / np.maximum(rough / max(float(np.median(rough)), 1e-6), 1)


def _views(img: np.ndarray):
    """Quatre orientations, pour que toute droite penche de 0 à 45 degrés vers la droite."""
    return img, img[:, ::-1], img.T, img.T[:, ::-1]


def _strips(img: np.ndarray, sizes):
    """Sommes le long des droites, par tronçons de `sizes` lignes (transformée de Radon rapide).

    Rend, pour chaque taille, la première ligne et un tableau (décalage, tronçon, x + marge).
    Les plus courts se chevauchent à moitié : une courte traînée à cheval sur deux tronçons
    perdrait sinon la moitié de son signal dans chacun, si brillante soit-elle.
    """
    h, w = img.shape
    span = w + h  # une droite peut entrer dans l'image par le côté : départ jusqu'à -h
    # Deux tampons réutilisés : allouer à chaque étape coûterait plus que le calcul.
    cur, new = np.zeros((h, span), np.float32).ravel(), np.empty(2 * (h + max(sizes)) * span, "f4")
    cur.reshape(h, span)[:, h:] = img
    size, blocks = 1, h
    while blocks > 1:
        old = cur[: size * blocks * span].reshape(size, blocks, span)
        size, pairs, blocks = size * 2, blocks // 2, (blocks + 1) // 2
        if size == min(sizes):
            late = np.empty((size, (old.shape[1] - 1) // 2, span), np.float32)
            for s in range(size):
                _join(old[s // 2], 1, late[s], (s + 1) // 2)
            yield size, size // 2, late
        out = new[: size * blocks * span].reshape(size, blocks, span)
        for s in range(size):
            half = old[s // 2]
            _join(half, 0, out[s, :pairs], (s + 1) // 2)
            if blocks > pairs:  # dernier tronçon sans suite : il dépasse du bas de l'image
                out[s, -1] = half[-1]
        if size == 2:
            cur = np.empty_like(new)
        cur, new = new, cur
        if size in sizes:
            yield size, 0, out


def _join(half, first, out, shift):
    """Bout à bout : tronçons `first`, `first` + 2... et leurs suivants décalés de `shift`."""
    n, end = len(out), half.shape[1] - shift
    upper, lower = half[first::2][:n], half[first + 1 :: 2][:n]
    np.add(upper[:, :end], lower[:, shift:], out=out[:, :end])
    out[:, end:] = upper[:, end:]


def _best_line(z: np.ndarray, known: np.ndarray, counts: dict):
    """Tronçon de droite le plus significatif (x0, y0, x1, y1) et ses sigmas, ou None."""
    img = cv2.resize(z, None, fx=0.5, fy=0.5, interpolation=cv2.INTER_AREA)
    if native:
        cover = cv2.resize(known, (img.shape[1], img.shape[0]), interpolation=cv2.INTER_AREA)
        img *= 1 / max(float(np.std(img)), 1e-6)
        found = native.best_line(img, cover, DOUBT)
        return None if found is None else _place(img.shape, *found)
    if not counts:
        cover = cv2.resize(known, (img.shape[1], img.shape[0]), interpolation=cv2.INTER_AREA)
        for q, view in enumerate(_views(cover)):
            for size, top, n in _strips(view, _sizes(view.shape[0])):
                counts[q, size, top] = np.sqrt(n).astype(np.float16)
    img = img * (1 / max(float(np.std(img)), 1e-6))
    best, found = DOUBT, None
    for q, view in enumerate(_views(img)):
        margin = view.shape[0]
        for size, top, total in _strips(view, _sizes(view.shape[0])):
            flat = total.reshape(-1, total.shape[2])
            weight = counts[q, size, top].reshape(flat.shape).astype(np.float32)
            np.maximum(weight, np.sqrt(size * 0.4), out=weight)  # coins : trop peu de pixels
            side = cv2.blur(flat, (8, 1), borderType=cv2.BORDER_CONSTANT)
            score = np.empty(flat.shape, np.float32)
            for width in (1, 3):
                core = flat if width == 1 else cv2.blur(flat, (3, 1))
                # Plus brillant que ses DEUX côtés : un bord de nébuleuse n'a qu'un côté sombre.
                score[:, :7] = score[:, -7:] = -9
                np.maximum(side[:, :-14], side[:, 14:], out=score[:, 7:-7])
                np.subtract(core[:, 7:-7], score[:, 7:-7], out=score[:, 7:-7])
                score[:, 7:-7] *= np.sqrt(width) / weight[:, 7:-7]
                sample = score[::7, margin:-7:5]
                score /= max(_spread(sample), 1.0)
                k = int(np.argmax(score))
                if score.flat[k] > best:
                    best = float(score.flat[k])
                    row, x = divmod(k, flat.shape[1])
                    s, b = divmod(row, total.shape[1])
                    found = q, size, s, top + b * size, x - margin
    return None if found is None else _place(img.shape, *found, best)


def _place(shape, q, size, s, v0, x, score):
    """Tronçon trouvé dans l'orientation `q` -> (x0, y0, x1, y1) dans l'image, et ses sigmas."""
    u = np.array([x, x + s], dtype=float)
    v = np.array([v0, v0 + size - 1], dtype=float)
    if q & 1:
        u = (shape[0] if q & 2 else shape[1]) - 1 - u
    if q & 2:
        u, v = v, u
    return tuple((np.array([u[0], v[0], u[1], v[1]]) + 0.5) * 2 - 0.5), score


def _sizes(rows: int):
    full = 1 << int(np.ceil(np.log2(rows)))
    return full, full // 2, full // 4, full // 8


def _cross(line, shape):
    """Prolonge la droite jusqu'aux bords ; rend aussi la place du tronçon d'origine (0 à 1)."""
    x0, y0, x1, y1 = line
    dx, dy = x1 - x0, y1 - y0
    lo, hi = -np.inf, np.inf
    for p, d, n in ((x0, dx, shape[1]), (y0, dy, shape[0])):
        if abs(d) > 1e-9:
            t = sorted((-p / d, (n - 1 - p) / d))
            lo, hi = max(lo, t[0]), min(hi, t[1])
    if hi - lo < 1e-6:
        return None
    ends = x0 + lo * dx, y0 + lo * dy, x0 + hi * dx, y0 + hi * dy
    return ends, (np.clip((0 - lo) / (hi - lo), 0, 1), np.clip((1 - lo) / (hi - lo), 0, 1))


def _corridor(img, ends):
    """Image redressée : une ligne par pas le long de la droite, REACH pixels de chaque côté."""
    x0, y0, x1, y1 = ends
    length = hypot(x1 - x0, y1 - y0)
    ux, uy = (x1 - x0) / length, (y1 - y0) / length
    m = np.array([[-uy, ux, x0 + REACH * uy], [ux, uy, y0 - REACH * ux]])
    size = (2 * REACH + 1, max(int(length), 2))
    return cv2.warpAffine(img, m, size, flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP,
                          borderMode=cv2.BORDER_CONSTANT, borderValue=0)


def _refine(z, raw, bright, guess, score):
    """Ajuste droite, étendue et demi-largeur ; dit aussi si c'est bien une traînée."""
    line = guess
    for spread in (6, 2):  # balayage large, puis fin autour du résultat
        crossed = _cross(line, z.shape)
        if crossed is None:
            return guess, 3, False
        ends, (t0, t1) = crossed
        strip = _corridor(z, ends)
        n = len(strip)
        a, b = int(t0 * n), max(int(t1 * n), int(t0 * n) + 2)
        chunk = max(8, (b - a) // 24)
        rows = (b - a) // chunk
        if rows < 4:
            return guess, 3, False
        blocks = strip[a : a + rows * chunk].reshape(rows, chunk, -1).sum(1)
        blocks = cv2.blur(blocks, (3, 1))
        pos = np.linspace(0, 1, rows)
        grid = np.linspace(-spread, spread, 25)
        # Décalage différent à chaque bout du tronçon : corrige position et angle d'un coup.
        best = -np.inf, 0.0, 0.0
        for d0 in grid:
            for d1 in grid:
                at = REACH + d0 + (d1 - d0) * pos
                lo = at.astype(int)
                f = at - lo
                r = np.arange(rows)
                total = (blocks[r, lo] * (1 - f) + blocks[r, lo + 1] * f).sum()
                if total > best[0]:
                    best = total, d0, d1
        _, d0, d1 = best
        x0, y0, x1, y1 = ends
        length = hypot(x1 - x0, y1 - y0)
        nx, ny = -(y1 - y0) / length, (x1 - x0) / length
        pa, pb = a / n, (a + rows * chunk) / n
        line = (
            x0 + (x1 - x0) * pa + d0 * nx, y0 + (y1 - y0) * pa + d0 * ny,
            x0 + (x1 - x0) * pb + d1 * nx, y0 + (y1 - y0) * pb + d1 * ny,
        )

    crossed = _cross(line, z.shape)
    if crossed is None:
        return guess, 3, False
    ends, (t0, t1) = crossed
    strip = _corridor(z, ends)
    chunk = max(8, len(strip) // 64)
    rows = len(strip) // chunk
    blocks = strip[: rows * chunk].reshape(rows, chunk, -1)
    core = blocks[:, :, REACH - 1 : REACH + 2]
    flank = np.concatenate([blocks[:, :, 4 : REACH - 10], blocks[:, :, REACH + 11 : -4]], axis=2)
    used = np.maximum((core != 0).sum((1, 2)), 1)
    level = core.sum((1, 2)) / used - flank.sum((1, 2)) / np.maximum((flank != 0).sum((1, 2)), 1)
    a, b = int(t0 * rows), max(int(np.ceil(t1 * rows)), int(t0 * rows) + 1)
    # Étendue la plus vraisemblable : somme maximale de (niveau - une fraction du niveau moyen).
    gain = level - 0.4 * max(float(np.mean(level[a:b])), 0.05)
    gain[used < 0.3 * np.median(used)] = 0  # croisement déjà effacé : ni pour ni contre
    first, last, top, run, start = 0, 0, -np.inf, 0.0, 0
    for i, g in enumerate(gain):
        if run <= 0:
            run, start = 0.0, i
        run += g
        if run > top:
            top, first, last = run, start, i + 1
    inside = level[first:last]
    sigma = 1 / np.sqrt(np.median(used))
    # Sans son dixième le plus brillant, une vraie traînée reste visible, même clignotante ; un
    # noeud de nébuleuse ou deux étoiles alignées, non.
    kept = np.sort(inside)[: max(len(inside) * 9 // 10, 1)]
    long_enough = (last - first) * chunk >= 0.12 * min(z.shape)
    real = long_enough and kept.mean() * np.sqrt(len(kept)) > (
        2.5 if score > DETECT else SURE
    ) * sigma
    if real and len(bright) and last - first < rows / 2:
        # Éclat réel : dans `z`, les pixels vifs sont tous ramenés à la même valeur.
        glow = _corridor(raw, ends)[first * chunk : last * chunk, REACH - 1 : REACH + 2]
        glow = np.median(glow.reshape(last - first, -1), axis=1)
        real = not _is_spike(ends, first / rows, last / rows, glow, bright)

    pad = 2  # la fin d'une traînée pâle est incertaine : mieux vaut couvrir trop que pas assez
    first, last = max(first - pad, 0), min(last + pad, rows)
    first = 0 if first <= 3 else first
    last = rows if last >= rows - 3 else last
    x0, y0, x1, y1 = ends
    p, q = first / rows, last / rows
    final = (x0 + (x1 - x0) * p, y0 + (y1 - y0) * p, x0 + (x1 - x0) * q, y0 + (y1 - y0) * q)
    return final, _half_width(raw, ends, first * chunk, last * chunk), bool(real)


def _is_spike(ends, p, q, glow, bright) -> bool:
    """Aigrette : trait court centré sur une étoile brillante et qui pâlit en s'en éloignant."""
    a, b = np.array(ends[:2]), np.array(ends[2:])
    length = hypot(*(b - a))
    u = (b - a) / length
    d = bright[:, :2] - a
    where = (d @ u / length - p) / (q - p)
    off = np.abs(d[:, 0] * u[1] - d[:, 1] * u[0])
    # Position de chaque morceau : une traînée qui croise l'étoile, elle, ne pâlit pas.
    at = (np.arange(len(glow)) + 0.5) / len(glow)
    for center in where[(off < bright[:, 2] + 2) & (where > -0.15) & (where < 1.15)]:
        away = np.abs(at - center)
        near = away < away.max() / 2
        if np.median(glow[~near]) < 0.5 * np.median(glow[near]):
            return True
    return False


def _half_width(raw, ends, a, b) -> float:
    """Distance au centre où la traînée se perd dans le fond, ailes comprises."""
    strip = np.minimum(_corridor(raw, ends)[a:b], 30)
    offsets = np.abs(np.arange(2 * REACH + 1) - REACH)
    outer = offsets > 20
    width = 1.5
    # Médiane : insensible aux étoiles. Moyenne : voit les éclats d'un feu clignotant.
    for profile, sigmas in ((np.median(strip, axis=0), 3.0), (np.mean(strip, axis=0), 4.0)):
        profile = profile - np.median(profile[outer])
        limit = max(sigmas * _spread(profile[outer]), 0.02)
        lit = profile > limit
        for side in (lit[REACH:], lit[REACH::-1]):
            dark = np.flatnonzero(~(side | np.append(side[1:], False)))  # tolère un creux isolé
            dark = dark[dark > 0]
            width = max(width, float(dark[0] - 1 if len(dark) else REACH))
    return width + 1
