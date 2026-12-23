"""Repérage dans le ciel : quelles étoiles connues sont sur cette image, et à quel pixel exactement.

    en-tête ──► région du ciel ──► étoiles du catalogue ──► triangles ──► ajustement ──► positions

Le catalogue est « G18 » (HNSKY), tiré de Gaia : 205 millions d'étoiles, toutes celles jusqu'à la
magnitude 18 en bleu. Il n'est pas fourni avec AstroCraft : l'utilisateur le télécharge une fois
(1 Go), puis tout se fait sans Internet. Il reste compressé, et seules les régions utiles sont lues.

Aucun autre logiciel n'est appelé. Mêmes calculs que `skymap.rs`.
"""

import json
import math
import re
import zipfile
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np
from scipy.spatial import cKDTree

from . import register
from .project import home, slugify

VERSION = 1  # repérage et retrait des étoiles d'après le catalogue
DEPTH = 18.0  # magnitude jusqu'où le catalogue est complet
MAX_RADIUS = 20.0  # degrés : au-delà, la projection plane n'a plus de sens
ARCSEC = 180 * 3600 / math.pi

# Le ciel est partagé en 18 anneaux, du pôle Sud au pôle Nord, et chaque anneau en parts égales
RINGS = (1, 4, 8, 12, 16, 20, 24, 28, 32, 32, 28, 24, 20, 16, 12, 8, 4, 1)
EDGES = [math.degrees(math.asin(k * k / 289 - 1)) for k in range(1, 18, 2)]
EDGES = [-90.0, *EDGES, *(-e for e in reversed(EDGES[:-1])), 90.0]


def path() -> Path:
    return home() / "catalogue" / "g18.zip"


# --------------------------------------------------------------- lecture du catalogue

def areas(ra: float, dec: float, radius: float) -> list[tuple[int, int]]:
    """Régions (anneau, part), comptées à partir de 1, que touche un cercle du ciel."""
    out = []
    low, high = dec - radius, dec + radius
    if low <= -90 or high >= 90:
        half = 180.0
    else:
        half = math.degrees(math.asin(min(1.0, math.sin(math.radians(radius))
                                          / math.cos(math.radians(dec)))))
    for ring, count in enumerate(RINGS):
        if EDGES[ring + 1] < low or EDGES[ring] > high:
            continue
        width = 360 / count
        for part in range(count):
            gap = abs((ra - (part + 0.5) * width + 180) % 360 - 180)
            if gap <= half + width / 2:
                out.append((ring + 1, part + 1))
    return out


def decode(data: bytes) -> np.ndarray:
    """Étoiles d'une région : ascension droite, déclinaison (degrés), magnitude.

    Cinq octets par étoile. Une ligne d'en-tête (FF FF FF) donne la magnitude et l'octet fort de la
    déclinaison des étoiles qui la suivent.
    """
    if len(data) < 110 or data[109] != 5:
        raise ValueError("catalogue")
    rows = np.frombuffer(data, np.uint8, offset=110)
    rows = rows[: len(rows) // 5 * 5].reshape(-1, 5).astype(np.int32)
    ra = rows[:, 0] | rows[:, 1] << 8 | rows[:, 2] << 16
    head = ra == 0xFFFFFF
    last = np.maximum.accumulate(np.where(head, np.arange(len(rows)), 0))
    top, mag = rows[last, 3] - 128, (rows[last, 4] - 16) / 10
    dec = (top << 16) + (rows[:, 4] << 8) + rows[:, 3]
    star = ~head
    return np.column_stack([ra[star] * (360 / 0xFFFFFF), dec[star] * (90 / 0x7FFFFF), mag[star]])


def forget() -> None:
    _area.cache_clear()


@lru_cache(maxsize=8)
def _area(archive: str, ring: int, part: int) -> np.ndarray:
    with zipfile.ZipFile(archive) as z:
        return decode(z.read(f"g18_{ring:02d}{part:02d}.290"))


def around(archive: Path, ra: float, dec: float, radius: float) -> np.ndarray:
    """Étoiles d'un cercle du ciel, de la plus brillante à la plus faible."""
    found = [np.empty((0, 3))]
    limit = math.cos(math.radians(radius))
    sin0, cos0 = math.sin(math.radians(dec)), math.cos(math.radians(dec))
    for ring, part in areas(ra, dec, radius):
        s = _area(str(archive), ring, part)
        d = np.radians(s[:, 1])
        near = np.sin(d) * sin0 + np.cos(d) * cos0 * np.cos(np.radians(s[:, 0] - ra)) > limit
        found.append(s[near])
    found = np.concatenate(found)
    return found[np.argsort(found[:, 2], kind="stable")]


def project(stars: np.ndarray, ra: float, dec: float) -> np.ndarray:
    """Projection sur le plan tangent en (ra, dec), en secondes d'arc."""
    a, d = np.radians(stars[:, 0] - ra), np.radians(stars[:, 1])
    sin0, cos0 = math.sin(math.radians(dec)), math.cos(math.radians(dec))
    far = sin0 * np.sin(d) + cos0 * np.cos(d) * np.cos(a)
    return ARCSEC * np.column_stack([
        np.cos(d) * np.sin(a) / far,
        (cos0 * np.sin(d) - sin0 * np.cos(d) * np.cos(a)) / far])


def unproject(x: float, y: float, ra: float, dec: float) -> tuple[float, float]:
    """Inverse de `project`, pour un point."""
    x, y = x / ARCSEC, y / ARCSEC
    sin0, cos0 = math.sin(math.radians(dec)), math.cos(math.radians(dec))
    far = cos0 - y * sin0
    return ((ra + math.degrees(math.atan2(x, far))) % 360,
            math.degrees(math.atan2(sin0 + y * cos0, math.hypot(x, far))))


# --------------------------------------------------------------- ce que dit l'en-tête

def _angle(value, hours: bool) -> float | None:
    """Degrés, écrits en nombre ou en « 16 30 12.0 »."""
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, int | float):
        return float(value) if math.isfinite(value) else None
    parts = re.findall(r"\d+(?:\.\d+)?", str(value))
    if len(parts) == 1:
        try:
            return float(value)
        except ValueError:
            return None
    if len(parts) != 3:
        return None
    angle = float(parts[0]) + float(parts[1]) / 60 + float(parts[2]) / 3600
    if str(value).strip().startswith("-"):
        angle = -angle
    return 15 * angle if hours else angle


def _known(name: str) -> tuple[float, float] | None:
    """Position d'une cible connue, d'après son nom."""
    def simple(text):
        return slugify(str(text)).replace("-", "").lower()

    listed = json.loads((Path(__file__).parent / "rig" / "targets.json").read_text("utf-8"))
    for t in listed:
        if name and simple(name) in {simple(n) for n in (t["id"], *t["name"].values())}:
            return t["ra"], t["dec"]
    return None


def place(header) -> dict | None:
    """{ra, dec, scale} d'après l'en-tête d'une photo ; `scale` ("/pixel) vaut None si inconnue."""
    position = None
    for one, two in (("RA", "DEC"), ("OBJCTRA", "OBJCTDEC"), ("CRVAL1", "CRVAL2")):
        if one == "CRVAL1" and not str(header.get("CTYPE1", "")).startswith("RA"):
            continue
        ra, dec = _angle(header.get(one), True), _angle(header.get(two), False)
        if ra is not None and dec is not None and 0 <= ra <= 360 and -90 <= dec <= 90:
            position = ra % 360, dec
            break
    position = position or _known(str(header.get("OBJECT", "")).strip())
    if position is None:
        return None

    def size(*names):
        for name in names:
            value = header.get(name)
            if isinstance(value, int | float) and math.isfinite(value) and value > 0:
                return float(value)
        return None

    scale = size("PIXSCALE", "SCALE")
    pixel, focal = size("XPIXSZ", "PIXSZ"), size("FOCALLEN", "FOCAL")
    if scale is None and pixel and focal:
        scale = 206.265 * pixel / focal
    return {"ra": position[0], "dec": position[1],
            "scale": scale if scale and 0.05 < scale < 60 else None}


# --------------------------------------------------------------- reconnaître le champ

def powers(p: np.ndarray, degree: int) -> np.ndarray:
    x, y = p[:, 0], p[:, 1]
    return np.column_stack([x**i * y**j for i in range(degree + 1) for j in range(degree + 1 - i)])


def _fit(src: np.ndarray, dst: np.ndarray, degree: int) -> np.ndarray:
    return np.linalg.lstsq(powers(src, degree), dst, rcond=None)[0]


def _recognise(plane: np.ndarray, seen: np.ndarray, area: float, limits: tuple[float, float]):
    """Première correspondance : (étoiles reconnues, similitude, miroir) ou None.

    `plane` : catalogue en secondes d'arc, `seen` : étoiles de l'image, les brillantes d'abord.
    `limits` : pixels par seconde d'arc permis.
    """
    tree = cKDTree(seen)
    shaped = {}

    def triangles(key, points):
        if key not in shaped:
            shaped[key] = register._triangles(points)
        return shaped[key]

    best = None
    for known, bright in ((60, 60), (60, 150), (120, 120), (250, 60), (250, 250), (500, 150)):
        if (known > 60 and known / 2 >= len(plane)) or (bright > 60 and bright / 2 >= len(seen)):
            continue
        some = plane[:known]
        shape_k, tri_k = triangles(("k", known), some)
        shape_s, tri_s = triangles(("s", bright), seen[:bright])
        if not len(tri_k) or not len(tri_s):
            continue
        near = cKDTree(shape_s).query_ball_point(shape_k, 0.004)
        i = np.repeat(np.arange(len(near)), [len(n) for n in near])
        if not len(i):
            continue
        j = np.concatenate([n for n in near if n]).astype(int)
        # Similitude de chaque paire de triangles, en nombres complexes. Vu en miroir, un triangle
        # tourne dans l'autre sens.
        zk = some[tri_k[i]] @ (1, 1j)
        zs = seen[tri_s[j]] @ (1, 1j)

        def turn(z):
            return np.sign(((z[:, 1] - z[:, 0]).conj() * (z[:, 2] - z[:, 0])).imag)

        flip = turn(zk) != turn(zs)
        zk = np.where(flip[:, None], -zk.conj(), zk)
        mk, ms = zk.mean(1), zs.mean(1)
        dk, ds = zk - mk[:, None], zs - ms[:, None]
        turned = (dk.conj() * ds).sum(1) / (np.abs(dk) ** 2).sum(1)
        ok = np.flatnonzero((np.abs(turned) > limits[0]) & (np.abs(turned) < limits[1]))
        gap = np.hypot(*(shape_k[i] - shape_s[j]).T)
        ok = ok[np.argsort(gap[ok], kind="stable")][:20000]
        z = some @ (1, 1j)
        chance = known * min(1.0, bright * math.pi * 16 / area)
        needed = max(10, 0.25 * min(len(some), bright, len(seen)), 6 + 4 * chance)
        for start in range(0, len(ok), 500):
            pick = ok[start : start + 500]
            moved = np.where(flip[pick, None], -z.conj(), z) * turned[pick, None]
            moved += (ms - turned * mk)[pick, None]
            d, _ = tree.query(np.stack([moved.real, moved.imag], -1), distance_upper_bound=4.0)
            count = np.isfinite(d).sum(1)
            k = int(count.argmax())
            if best is None or count[k] > best[0]:
                c = pick[k]
                best = int(count[k]), turned[c], (ms - turned * mk)[c], bool(flip[c])
            if best[0] >= max(needed, 0.5 * min(len(some), len(seen))):
                break
        if best and best[0] >= needed:
            return best
    return None


def _settle(p: np.ndarray, seen: np.ndarray, w: int, h: int) -> np.ndarray | None:
    """Ajuste des positions approximatives d'après les étoiles brillantes de l'image."""
    inside = np.flatnonzero((p[:, 0] > 0) & (p[:, 1] > 0) & (p[:, 0] < w) & (p[:, 1] < h))
    inside = inside[: len(seen) * 3 // 2]
    size, middle = float(max(w, h)), np.array([w / 2, h / 2])
    tree, q = cKDTree(seen), (p - middle) / size
    for radius, degree in ((8, 1), (5, 2), (3, 3), (2, 3)):
        i, k = register._pairs(np.eye(3), p[inside], tree, radius)
        if len(i) < 10:
            return None
        while degree > 1 and (degree + 1) * (degree + 2) * 3 // 2 > len(i):
            degree -= 1
        p = powers(q, degree) @ _fit(q[inside[i]], seen[k] - middle, degree) + middle
    return p


def _vote(p: np.ndarray, tree: cKDTree, reach=8.0) -> np.ndarray | None:
    """Décalage le plus fréquent entre ces étoiles et leurs voisines sur l'image."""
    near = tree.query_ball_point(p, reach)
    count = [len(n) for n in near]
    if not sum(count):
        return None
    d = tree.data[np.concatenate([n for n in near if n]).astype(int)] - np.repeat(p, count, axis=0)
    bins = np.arange(-reach - 0.5, reach + 1, 0.5)
    votes, _, _ = np.histogram2d(d[:, 0], d[:, 1], bins)
    votes = cv2.boxFilter(votes, -1, (3, 3), normalize=False, borderType=cv2.BORDER_CONSTANT)
    y, x = np.unravel_index(votes.argmax(), votes.shape)
    if votes[y, x] < max(6, 0.3 * len(p)):
        return None
    close = np.hypot(d[:, 0] - bins[y] - 0.25, d[:, 1] - bins[x] - 0.25) < 1.0
    return np.median(d[close], axis=0) if close.any() else None


def _refine(p: np.ndarray, seen: np.ndarray, w: int, h: int):
    """Ajuste les positions région par région, avec toutes les étoiles : (positions, paires, écart).

    `p` et `seen` vont des plus brillantes aux plus faibles.
    """
    size, middle = float(max(w, h)), np.array([w / 2, h / 2])
    inside = np.flatnonzero((p[:, 0] > -10) & (p[:, 1] > -10)
                            & (p[:, 0] < w + 10) & (p[:, 1] < h + 10))[: len(seen)]
    tree, q = cKDTree(seen), (p - middle) / size
    pairs, error = 0, math.inf
    for _ in range(2):
        across = int(np.clip(math.sqrt(len(inside) / 60), 1, 16))
        down = max(1, round(across * h / w))
        cell = (np.clip(p[inside, 1] * down // h, 0, down - 1) * across
                + np.clip(p[inside, 0] * across // w, 0, across - 1)).astype(int)
        order = np.argsort(cell, kind="stable")
        mine, theirs = [], []
        for part in np.split(inside[order], np.flatnonzero(np.diff(cell[order])) + 1):
            shift = _vote(p[part[:120]], tree) if len(part) >= 6 else None
            if shift is None:
                continue
            d, k = tree.query(p[part] + shift, distance_upper_bound=1.5)
            mine.append(part[np.isfinite(d)])
            theirs.append(k[np.isfinite(d)])
        if not mine:
            return None
        i, k = np.concatenate(mine), np.concatenate(theirs)
        degree = 5 if len(i) > 400 else 3 if len(i) > 60 else 2 if len(i) > 25 else 1
        good = np.ones(len(i), bool)
        for _ in range(3):
            fit = _fit(q[i[good]], seen[k[good]] - middle, degree)
            gap = np.hypot(*(powers(q[i], degree) @ fit + middle - seen[k]).T)
            good = gap < max(4 * np.median(gap[good]), 0.5)
        p = powers(q, degree) @ fit + middle
        pairs, error = int(good.sum()), float(np.median(gap[good]))
    return p, pairs, error


def locate(image: np.ndarray, hint: dict | None, archive: Path | None = None) -> dict | None:
    """Étoiles du catalogue présentes sur l'image, ou None si le ciel n'est pas reconnu.

    {stars: [x, y, magnitude], pairs, error, ra, dec, scale} ; `error` = écart médian en pixels.
    """
    from . import stars as tools

    if hint is None:
        return None
    archive = archive or path()
    h, w = image.shape
    bright = register.find_stars(image)[:, :2]
    if len(bright) < 10:
        return None
    half = math.hypot(w, h) / 2 / 3600
    given = hint["scale"]
    usual = (2, 1.3, 3.1, 0.85, 0.55, 4.8, 0.36, 7.5)
    guesses = [(given, 1.2)] if given else [(s, 1.25) for s in usual]
    for scale, slack in guesses:
        radius = half * scale
        if radius > MAX_RADIUS:
            continue
        # Le télescope ne vise pas toujours là où il le dit : on cherche aussi tout autour
        turns = [k * math.pi / 3 for k in range(6)]
        steps = [(0, 0), *((math.cos(a), math.sin(a)) for a in turns)]
        for east, north in steps[: 7 if given else 1]:
            dec = hint["dec"] + 0.8 * radius * north
            if abs(dec) > 90:
                continue
            ra = (hint["ra"] + 0.8 * radius * east / max(math.cos(math.radians(dec)), 0.02)) % 360
            plane = project(around(archive, ra, dec, radius), ra, dec)
            start = _recognise(plane, bright, float(w * h), (1 / scale / slack, slack / scale))
            if start is None:
                continue
            found = _finish(image, archive, (ra, dec), start, bright, tools)
            if found:
                return found
    return None


def _finish(image, archive, centre, start, bright, tools) -> dict | None:
    h, w = image.shape
    _, turned, shift, flip = start
    # Vrai centre de l'image, pour lire tout le champ, coins compris
    z = (complex(w / 2, h / 2) - shift) / turned
    z = -z.conjugate() if flip else z
    ra, dec = unproject(z.real, z.imag, *centre)
    scale = 1 / abs(turned)
    radius = min(1.05 * math.hypot(w, h) / 2 * scale / 3600 + 0.02, MAX_RADIUS)
    known = around(archive, ra, dec, radius)
    z = project(known, *centre) @ (1, 1j)
    z = (-z.conj() if flip else z) * turned + shift
    p = _settle(np.stack([z.real, z.imag], -1), bright, w, h)
    if p is None:
        return None
    found, noise = tools.catalogue(image, 5.0)
    found = found[found[:, 2] > 15 * noise]
    seen = found[np.argsort(-found[:, 5], kind="stable"), :2]
    if len(seen) < 10:
        return None
    done = _refine(p, seen, w, h)
    if done is None or done[1] < 12 or done[2] > 0.8:
        return None
    p, pairs, error = done
    inside = (p[:, 0] > -40) & (p[:, 1] > -40) & (p[:, 0] < w + 40) & (p[:, 1] < h + 40)
    return {"stars": np.column_stack([p, known[:, 2]])[inside], "pairs": pairs,
            "error": round(error, 3), "ra": round(ra, 4), "dec": round(dec, 4),
            "scale": round(float(scale), 4)}
