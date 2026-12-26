"""Moteur d'empilement d'AstroCraft.

Toutes les poses, tous filtres confondus, sont alignées sur UNE référence : une seule
interpolation par pixel, et les filtres se superposent sans deuxième alignement.
L'image finale est calculée par bandes, en relisant dans chaque fichier la zone utile :
aucun fichier temporaire, et une mémoire bornée quel que soit le nombre de poses.
"""

import os
import warnings
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field

import cv2
import numpy as np

from . import clouds, register, trails
from .engine import native
from .errors import UserError
from .exact import hypot
from .fitsio import FitsImage
from .jobs import Job

ORDER = ["Ha", "L", "RGB", "G", "R", "B", "OIII", "SII", "Mono"]  # choix de la référence
VERSION = 13  # à augmenter si le résultat du calcul change : invalide le cache
ANALYSIS = 12  # idem, quand la mesure de chaque pose change
REJECTION = {"soft": (4.5, 4.0), "normal": (3.5, 3.0), "strong": (3.0, 2.4)}
GRID = (12, 16)  # mesures du fond de ciel par pose


def free_memory() -> int:
    try:
        return os.sysconf("SC_AVPHYS_PAGES") * os.sysconf("SC_PAGE_SIZE")
    except (ValueError, OSError, AttributeError):
        return 4 * 2**30


def worker_count(bytes_each: float) -> int:
    fits_in_memory = int(free_memory() * 0.5 / max(bytes_each, 1))
    return max(1, min(8, (os.cpu_count() or 2) - 1, fits_in_memory))


# --------------------------------------------------------------- calibration

@dataclass
class Calibration:
    dark: np.ndarray | None = None  # dark, ou bias s'il n'y a pas de dark
    flat: np.ndarray | None = None  # normalisé à 1

    def apply(self, a: np.ndarray, y0: int, x0: int) -> np.ndarray:
        box = np.s_[y0 : y0 + a.shape[0], x0 : x0 + a.shape[1]]
        if self.dark is not None:
            a -= self.dark[box]
        if self.flat is not None:
            a /= self.flat[box]
        return a


def combine_plain(paths: list[str], job: Job, normalise=False, subtract=None) -> np.ndarray:
    """Moyenne avec rejet, sans alignement (darks, flats, bias)."""
    images = [FitsImage(p) for p in paths]
    try:
        h, w = images[0].height, images[0].width
        gains = [1.0] * len(images)
        if normalise:  # la lumière des flats varie d'une pose à l'autre
            # Le bias ne suit pas la lumière : on le retire avant de comparer les poses
            base = 0.0 if subtract is None else subtract[::8, ::8]
            levels = [float(np.median(im.read(step=8) - base)) for im in images]
            gains = [levels[0] / max(v, 1e-6) for v in levels]
        rows = max(16, int(2**28 / (4 * w * len(images))))
        out = np.empty((h, w), np.float32)
        for y in range(0, h, rows):
            job.check()
            base = 0.0 if subtract is None else subtract[y : y + rows]
            cube = np.stack([(im.read(0, y, min(h, y + rows)) - base) * g
                             for im, g in zip(images, gains, strict=True)])
            out[y : y + rows] = clipped_mean(cube, np.ones(len(images)), 0.0)
    finally:
        for im in images:
            im.close()
    return out


def near(a, b, tolerance: float) -> bool:
    """Réglages compatibles ; un réglage que le fichier ne dit pas ne bloque rien."""
    return a is None or b is None or abs(a - b) <= tolerance


def same_exposure(a: dict, b: dict) -> bool:
    return abs(a["exposure"] - b["exposure"]) <= 0.1 * max(b["exposure"], 0.1)


def misfit(frame: dict, light: dict) -> str | None:
    """Raison pour laquelle un fichier de calibration ne va pas avec une photo."""
    kind = frame["kind"]
    if (frame["width"], frame["height"]) != (light["width"], light["height"]):
        return "size"
    if kind == "flat":  # un flat ne dépend que de l'optique et du filtre
        return None if frame["filter"] == light["filter"] else "filter"
    if not (near(frame.get("gain"), light.get("gain"), 0.5)
            and near(frame.get("offset"), light.get("offset"), 0.5)):
        return "gain"
    if kind == "dark":
        if not same_exposure(frame, light):
            return "exposure"
        if not near(frame.get("temperature"), light.get("temperature"), 5):
            return "temperature"
    return None


def pick_calibration(frames: list[dict], lights: list[dict]) -> dict[str, list[str]]:
    """Fichiers de calibration qui vont avec ces photos ; rien si elles sont déjà calibrées."""
    first = lights[0]
    if all(f["calibrated"] for f in lights):
        return {"dark": [], "flat": [], "bias": []}
    out = {kind: [f["path"] for f in frames if f["kind"] == kind and not misfit(f, first)]
           for kind in ("dark", "flat", "bias")}
    # Un flat contient lui aussi du signal d'obscurité : les darks pris à sa durée l'enlèvent
    flats = [f for f in frames if f["path"] in set(out["flat"])]
    flatdark = [f["path"] for f in frames if flats and f["kind"] == "dark"
                and (f["width"], f["height"]) == (first["width"], first["height"])
                and same_exposure(f, flats[0])
                and near(f.get("gain"), flats[0].get("gain"), 0.5)
                and near(f.get("offset"), flats[0].get("offset"), 0.5)]
    return {**out, "flatdark": flatdark} if flatdark else out


def describe_calibration(frames: list[dict], lights: list[dict]) -> dict:
    """Ce qui sera corrigé, et les fichiers laissés de côté avec leur raison."""
    raw = [f for f in lights if not f["calibrated"]]
    if not raw:
        return {"state": "done", "dark": 0, "flat": 0, "bias": 0, "notes": []}
    used = {"dark": set(), "flat": set(), "bias": set()}
    notes = set()
    settings = {(f["exposure"], f.get("gain"), f.get("offset"), f.get("temperature"),
                 f["width"], f["height"]): f for f in raw}
    for light in settings.values():
        chosen = pick_calibration(frames, [light])
        for kind, paths in used.items():
            paths.update(chosen[kind])
            if not chosen[kind] and kind != "bias":
                reasons = {misfit(f, light) for f in frames if f["kind"] == kind}
                # La raison la plus utile : celle du fichier qui a failli convenir
                notes.update(f"{kind}_{r}" for r in ("temperature", "exposure", "gain",
                                                     "filter", "size") if r in reasons)
        if chosen["flat"] and not (chosen["dark"] or chosen["bias"]):
            notes.add("flat_alone")
    counts = {k: len(v) for k, v in used.items()}
    return {"state": "auto" if any(counts.values()) else "none", **counts, "notes": sorted(notes)}


def build_calibration(chosen: dict[str, list[str]], bayer: str | None, job: Job) -> Calibration:
    bias = combine_plain(chosen["bias"], job) if chosen["bias"] else None
    dark = combine_plain(chosen["dark"], job) if chosen["dark"] else bias
    flat = None
    if chosen["flat"]:
        base = combine_plain(chosen["flatdark"], job) if chosen.get("flatdark") else bias
        flat = combine_plain(chosen["flat"], job, normalise=True, subtract=base)
        if bayer:  # chaque couleur est ramenée à 1 séparément : le flat ne teinte pas l'image
            for y in (0, 1):
                for x in (0, 1):
                    flat[y::2, x::2] /= max(float(np.median(flat[y::2, x::2])), 1e-6)
        else:
            flat /= max(float(np.median(flat)), 1e-6)
        np.clip(flat, 0.05, None, out=flat)
    return Calibration(dark, flat)


# --------------------------------------------------------------- une pose

def bayer_pattern(header, height: int, flipped: bool) -> str | None:
    """Motif de Bayer de l'image telle qu'elle est affichée (ligne 0 en haut)."""
    raw = str(header.get("BAYERPAT", "")).strip().upper()
    if len(raw) != 4 or set(raw) - set("RGB"):
        return None
    dx, dy = int(header.get("XBAYROFF", 0) or 0) % 2, int(header.get("YBAYROFF", 0) or 0) % 2
    if flipped:
        dy = (dy + height - 1) % 2
    grid = [raw[:2], raw[2:]]
    return "".join(grid[(y + dy) % 2][(x + dx) % 2] for y in (0, 1) for x in (0, 1))


KERNEL = np.array([[1, 2, 1], [2, 4, 2], [1, 2, 1]], np.float32) / 4


def demosaic(a: np.ndarray, pattern: str, y0: int = 0, x0: int = 0) -> np.ndarray:
    """Matrice de Bayer -> 3 couleurs (interpolation bilinéaire normalisée)."""
    out = np.empty((3, *a.shape), np.float32)
    for c, colour in enumerate("RGB"):
        mask = np.zeros(a.shape, np.float32)
        for i, letter in enumerate(pattern):
            if letter == colour:
                mask[(i // 2 - y0) % 2 :: 2, (i % 2 - x0) % 2 :: 2] = 1
        weight = cv2.filter2D(mask, -1, KERNEL, borderType=cv2.BORDER_CONSTANT)
        out[c] = cv2.filter2D(a * mask, -1, KERNEL, borderType=cv2.BORDER_CONSTANT)
        out[c] /= np.maximum(weight, 1e-6)
    return out


@dataclass
class Frame:
    info: dict
    calibration: Calibration
    stars: np.ndarray | None = None
    matrix: np.ndarray | None = None  # pose -> référence
    noise: np.ndarray | None = None  # par couleur
    sky: np.ndarray | None = None  # grille de fond par couleur : (C, gy, gx)
    trails: np.ndarray | None = None  # traces de satellites : x0, y0, x1, y1, demi-largeur
    stuck: np.ndarray | None = None  # pixels morts du capteur, laissés aux autres poses
    odd: tuple | None = None  # pixels défectueux : positions à plat, valeurs
    clouds: np.ndarray | None = None  # zones voilées par un nuage
    veil: float = 1.0  # éclat qui reste aux étoiles sous ce nuage
    gain: float = 1.0  # corrige la transparence du ciel
    offset: np.ndarray | None = None  # polynôme de fond par couleur
    image: FitsImage | None = field(default=None, repr=False)

    def open(self) -> None:
        self.image = FitsImage(self.info["path"])
        im = self.image
        self.pattern = None
        if im.channels == 1:
            self.pattern = bayer_pattern(im.header, im.height, im._flip)

    def close(self) -> None:
        if self.image:
            self.image.close()
            self.image = None

    def read(self, y0: int, y1: int, x0: int, x1: int) -> np.ndarray:
        """Zone calibrée, en couleurs s'il y a lieu : (C, h, w)."""
        im = self.image
        if im.channels == 3:
            return np.stack([im.read(c, y0, y1, x0, x1) for c in range(3)])
        a = self.calibration.apply(im.read(0, y0, y1, x0, x1), y0, x0)
        if self.odd is not None:
            where, values = self.odd
            i, j = np.searchsorted(where, (y0 * im.width, y1 * im.width))
            y, x = np.divmod(where[i:j], im.width)
            ok = (x >= x0) & (x < x1)
            a[y[ok] - y0, x[ok] - x0] = values[i:j][ok]
        return demosaic(a, self.pattern, y0, x0) if self.pattern else a[None]


def mad(a: np.ndarray) -> float:
    return 1.4826 * float(np.median(np.abs(a - np.median(a))))


def find_defects(frame: Frame) -> np.ndarray:
    """Remplit `odd` : pixels morts du capteur et pixels isolés de cette pose (fichier ouvert).

    Rend la pose entière corrigée, comme `Frame.read`, sans relire le fichier.
    """
    if frame.image.channels != 1:
        return frame.read(0, frame.image.height, 0, frame.image.width)
    raw = frame.calibration.apply(frame.image.read(), 0, 0)
    colours = bool(frame.pattern)
    if frame.stuck is not None and len(frame.stuck):
        values = register.fill(raw, frame.stuck, colours)
        raw.ravel()[frame.stuck] = values
        where, others = register.odd_pixels(raw, colours)
        where, first = np.unique(np.concatenate([frame.stuck, where]), return_index=True)
        frame.odd = where, np.concatenate([values, others])[first]
    else:
        frame.odd = register.odd_pixels(raw, colours)
    raw.ravel()[frame.odd[0]] = frame.odd[1]
    return demosaic(raw, frame.pattern) if colours else raw[None]


# Ce que l'utilisateur accepte de corriger ; `keep` = zones laissées telles quelles, en pixels du
# capteur : [x0, y0, x1, y1] compris
FIXES = {"dead": True, "isolated": True, "keep": []}


def clean_fixes(raw) -> dict:
    """Choix valides seulement : il peut venir d'une recette inconnue."""
    raw = raw if isinstance(raw, dict) else {}
    keep = set()
    for box in raw.get("keep") if isinstance(raw.get("keep"), list) else []:
        if isinstance(box, list) and len(box) == 4 and \
                all(isinstance(v, int) and 0 <= v < 10**6 for v in box):
            keep.add(tuple(box))
    return {"dead": raw.get("dead") is not False, "isolated": raw.get("isolated") is not False,
            "keep": [list(b) for b in sorted(keep)[:1000]]}


def choose_fixes(frame: Frame, choice: dict) -> None:
    """Retire les corrections refusées. L'analyse, elle, les ignore toujours : un point chaud ne
    doit jamais passer pour une étoile au moment d'aligner."""
    if choice == FIXES or frame.odd is None:
        return
    where, values = frame.odd
    stuck = frame.stuck if frame.stuck is not None else np.empty(0, np.int64)
    y, x = np.divmod(where, frame.info["width"])
    dead = np.isin(where, stuck)
    fixed = np.where(dead, choice["dead"], choice["isolated"])
    for x0, y0, x1, y1 in choice["keep"]:
        fixed &= ~((x >= x0) & (x <= x1) & (y >= y0) & (y <= y1))
    frame.odd = (where[fixed], values[fixed]) if fixed.any() else None
    frame.stuck = where[fixed & dead]


def analyse(frame: Frame) -> None:
    frame.open()
    try:
        h, w = frame.image.height, frame.image.width
        a = find_defects(frame)
        frame.stars = register.find_stars(a[1] if len(a) == 3 else a[0])
        # Bruit : différence entre pixels voisins (insensible aux étoiles et à la nébuleuse)
        frame.noise = np.array([mad(c[::7, 4::9] - c[::7, 2::9][:, : c[::7, 4::9].shape[1]])
                                / np.sqrt(2) for c in a])
        frame.trails = trails.find_trails(a[1] if len(a) == 3 else a[0])
        gy, gx = GRID
        frame.sky = np.array([[[np.median(c[i * h // gy : (i + 1) * h // gy : 5,
                                            j * w // gx : (j + 1) * w // gx : 5])
                                for j in range(gx)] for i in range(gy)] for c in a])
    finally:
        frame.close()


# --------------------------------------------------------------- normalisation

def poly_terms(u, v):
    return np.stack([np.ones_like(u), u, v, u * u, u * v, v * v])


def match_background(frame: Frame, reference: Frame, width: int, height: int) -> None:
    """Fond de la pose -> fond de la référence, avec une différence lisse sur le champ.

    Après un retournement au méridien le gradient change de côté : une simple constante
    ferait rejeter de bons pixels.
    """
    gy, gx = GRID
    yy, xx = np.mgrid[0:gy, 0:gx]
    centres = np.column_stack([((xx + 0.5) * width / gx).ravel(),
                               ((yy + 0.5) * height / gy).ravel()])
    p = register.apply(frame.matrix, centres)
    gridx, gridy = p[:, 0] * gx / width - 0.5, p[:, 1] * gy / height - 0.5
    inside = (gridx >= 0) & (gridx <= gx - 1) & (gridy >= 0) & (gridy <= gy - 1)
    if frame.clouds is not None:  # la lueur du nuage fausserait le fond du reste de la pose
        clear = ~clouds.cloud_mask(frame.clouds, gy, gx, 0, gy, 0, gx).ravel()
        if (inside & clear).sum() >= 20:
            inside &= clear
    terms = poly_terms(2 * p[:, 0] / width - 1, 2 * p[:, 1] / height - 1)
    frame.offset = np.zeros((len(frame.sky), 6))
    for c in range(len(frame.sky)):
        ref_sky = reference.sky[c].astype(np.float32)
        target = cv2.remap(ref_sky, gridx.astype(np.float32)[None], gridy.astype(np.float32)[None],
                           cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)[0]
        delta = target - frame.gain * frame.sky[c].ravel()
        ok = inside.copy()
        for _ in range(3):
            if ok.sum() < 20:
                frame.offset[c] = 0
                frame.offset[c, 0] = np.median(delta[inside]) if inside.any() else 0
                break
            frame.offset[c] = np.linalg.lstsq(terms[:, ok].T, delta[ok], rcond=None)[0]
            rest = delta - frame.offset[c] @ terms
            ok = inside & (np.abs(rest) <= 3 * max(mad(rest[inside]), 1e-9))


# --------------------------------------------------------------- empilement

def clipped_mean(cube: np.ndarray, weights: np.ndarray, noise_floor: float,
                 limits=REJECTION["normal"], used: np.ndarray | None = None) -> np.ndarray:
    """Moyenne pondérée sur l'axe 0 après rejet des valeurs aberrantes. NaN = pas de donnée.

    Le rejet se décide pixel par pixel, et chaque pixel est divisé par le poids des poses
    réellement gardées à cet endroit : une pose traversée par un satellite sert partout ailleurs.
    `used` reçoit le nombre de poses gardées par pixel.
    """
    n = cube.shape[0]
    shape = cube.shape[1:]
    if native:
        count = np.empty(shape, np.uint16) if used is None or not used.flags.c_contiguous else used
        out = native.clipped_mean(cube.reshape(n, -1), weights.astype(np.float32), noise_floor,
                                  limits, count.reshape(-1))
        if used is not None and count is not used:
            used[...] = count
        return out.reshape(shape)
    weights = weights.astype(np.float32)[:, None]
    flat = cube.reshape(n, -1)
    valid = np.isfinite(flat)
    if n >= 3:
        ordered = np.sort(flat.T, axis=1)  # NaN rangés à la fin
        count = valid.sum(axis=0)
        rows = np.arange(len(count))

        def quantile(q):
            position = np.maximum(count - 1, 0) * q
            low = position.astype(np.intp)
            high = np.minimum(low + 1, np.maximum(count - 1, 0))
            t = (position - low).astype(np.float32)
            return ordered[rows, low] * (1 - t) + ordered[rows, high] * t

        centre = quantile(0.5)
        # Écart-type tiré du centre de la distribution : un satellite ne l'influence pas
        sigma = np.maximum((quantile(0.75) - quantile(0.25)) / 1.349, noise_floor)
        del ordered
        with np.errstate(invalid="ignore"):
            deviation = flat - centre
            keep = valid & (deviation > -limits[0] * sigma) & (deviation < limits[1] * sigma)
        lost = ~keep.any(axis=0) & valid.any(axis=0)
        keep[:, lost] = valid[:, lost]
    else:
        keep = valid
    if used is not None:
        used[...] = keep.sum(axis=0).reshape(shape)
    w = keep * weights
    total = w.sum(axis=0)
    out = np.where(keep, flat, 0)
    out *= weights
    result = out.sum(axis=0) / np.maximum(total, 1e-12)
    return result.reshape(shape).astype(np.float32)


def warp_strip(frame: Frame, y0: int, y1: int, width: int, noise: float, out=None):
    """Portion de la pose qui tombe dans les lignes y0..y1 de la référence.

    Rend (image (C, h, w), pixels touchés par une trace de satellite ou None). L'image est
    écrite dans `out` s'il est donné.
    """
    im = frame.image
    shape = (y1 - y0, width)
    inverse = np.linalg.inv(frame.matrix)
    edge = register.apply(inverse, np.array(
        [[x, y] for y in (y0, y1) for x in np.linspace(0, width, 9)], float))
    pad = 6
    sx0, sy0 = np.floor(edge.min(axis=0)).astype(int) - pad
    sx1, sy1 = np.ceil(edge.max(axis=0)).astype(int) + pad
    sx0, sx1 = np.clip([sx0, sx1], 0, im.width)
    sy0, sy1 = np.clip([sy0, sy1], 0, im.height)
    channels = len(frame.sky)
    if out is None:
        out = np.empty((channels, *shape), np.float32)
    if sx1 - sx0 < 8 or sy1 - sy0 < 8:
        out[...] = np.nan
        return out, None
    source = frame.read(sy0, sy1, sx0, sx1)
    move_in = np.array([[1, 0, sx0], [0, 1, sy0], [0, 0, 1]], float)
    move_out = np.array([[1, 0, 0], [0, 1, -y0], [0, 0, 1]], float)
    m = move_out @ frame.matrix @ move_in
    size = (shape[1], shape[0])
    streak = trails.trail_mask(frame.trails, sy0, sy1, sx0, sx1)
    if frame.clouds is not None:
        veiled = clouds.cloud_mask(frame.clouds, im.height, im.width, sy0, sy1, sx0, sx1)
        streak = veiled if streak is None else streak | veiled
    if frame.stuck is not None and len(frame.stuck):
        i, j = np.searchsorted(frame.stuck, (sy0 * im.width, sy1 * im.width))
        y, x = np.divmod(frame.stuck[i:j], im.width)
        ok = (x >= sx0) & (x < sx1)
        if ok.any():
            dead = np.zeros((sy1 - sy0, sx1 - sx0), np.uint8)
            dead[y[ok] - sy0, x[ok] - sx0] = 1
            dead = cv2.dilate(dead, np.ones((3, 3), np.uint8)) > 0
            streak = dead if streak is None else streak | dead
    if streak is not None:
        streak = cv2.warpPerspective(streak.astype(np.uint8), m, size, flags=cv2.INTER_NEAREST,
                                     borderMode=cv2.BORDER_CONSTANT, borderValue=0) > 0
        streak = streak if streak.any() else None
    # Zone vraiment couverte par la pose (3 px de retrait : bords de l'interpolation)
    top, end = max(0, 3 - sy0), im.height - 3 - sy0
    left, right = max(0, 3 - sx0), im.width - 3 - sx0
    if native:
        native.warp(source, np.linalg.inv(m).ravel().tolist(), y0, im.height,
                    [int(v) for v in (top, end, left, right)], 15 * noise, frame.gain,
                    frame.offset.astype(np.float32).tolist(), out)
        return out, streak
    inside = np.zeros((sy1 - sy0, sx1 - sx0), np.uint8)
    inside[top:end, left:right] = 1
    missing = cv2.warpPerspective(inside, m, size, flags=cv2.INTER_NEAREST,
                                  borderMode=cv2.BORDER_CONSTANT, borderValue=0) == 0
    any_missing = bool(missing.any())
    u = (2 * np.arange(width, dtype=np.float32) / width - 1)[None]
    v = (2 * np.arange(y0, y1, dtype=np.float32) / im.height - 1)[:, None]
    box = np.ones((3, 3), np.uint8)
    for c in range(channels):
        sharp = cv2.warpPerspective(source[c], m, size, flags=cv2.INTER_LANCZOS4,
                                    borderMode=cv2.BORDER_REPLICATE)
        # Lanczos creuse un anneau noir autour des étoiles vives : on borne par le voisinage
        soft = cv2.warpPerspective(source[c], m, size, flags=cv2.INTER_LINEAR,
                                   borderMode=cv2.BORDER_REPLICATE)
        low, high = cv2.erode(soft, box), cv2.dilate(soft, box)
        steep = (cv2.subtract(high, low) > 15 * noise).astype(np.uint8)
        cv2.copyTo(cv2.min(cv2.max(sharp, low), high), steep, sharp)
        k = frame.offset[c].astype(np.float32)
        sharp *= np.float32(frame.gain)
        sharp += (k[0] + k[2] * v + k[5] * v * v) + (k[1] + k[4] * v) * u
        sharp += k[3] * u * u
        if any_missing:
            sharp[missing] = np.nan
        out[c] = sharp
    return out, streak


def integrate(frames: list[Frame], reference: Frame, job: Job, report, limits):
    """Rend (image, nombre de poses utilisées pour chaque pixel)."""
    height, width = reference.info["height"], reference.info["width"]
    channels = len(frames[0].sky)
    noise = np.array([f.noise * f.gain for f in frames])  # (N, C)
    weights = 1.0 / np.maximum(noise, 1e-9) ** 2
    weights /= weights.max(axis=0)
    floor = 0.8 * np.median(noise, axis=0)
    out = np.zeros((channels, height, width), np.float32)
    used = np.zeros((channels, height, width), np.uint16)
    # Assez de lignes pour être rapide, assez peu pour que chaque fil tienne en mémoire. Leur nombre
    # change un peu l'image : le même qu'en Rust, jamais d'après la mémoire libre.
    rows = int(np.clip(2**27 / (4 * width * channels * len(frames)), 32, 512))
    each = rows * width * channels * len(frames) * 4 * 4
    strips = range(0, height, rows)

    def work(y0):
        y1 = min(height, y0 + rows)
        cube = np.empty((len(frames), channels, y1 - y0, width), np.float32)
        streaks = {}
        for i, f in enumerate(frames):
            job.check()
            _, streak = warp_strip(f, y0, y1, width, float(f.noise.mean()), cube[i])
            if streak is not None:
                streaks[i] = streak
        if streaks:
            # Un pixel sous une trace est laissé aux autres poses... s'il y en a d'autres
            others = np.zeros(cube.shape[2:], bool)
            for i in range(len(frames)):
                good = np.isfinite(cube[i, 0])
                others |= good & ~streaks[i] if i in streaks else good
            for i, streak in streaks.items():
                cube[i][:, streak & others] = np.nan
        for c in range(channels):
            out[c, y0:y1] = clipped_mean(cube[:, c], weights[:, c], float(floor[c]), limits,
                                         used[c, y0:y1])

    for f in frames:
        f.open()
    try:
        with ThreadPoolExecutor(worker_count(each)) as pool:
            futures = [pool.submit(work, y) for y in strips]
            try:
                for n, future in enumerate(as_completed(futures), 1):
                    future.result()
                    report(n / len(futures))
            except BaseException:
                pool.shutdown(cancel_futures=True)
                raise
    finally:
        for f in frames:
            f.close()
    return out, used.min(axis=0)


def group_lights(frames: list[dict]) -> tuple[dict[str, list[dict]], dict[str, int]]:
    groups: dict[str, list[dict]] = {}
    for f in frames:
        if f["kind"] == "light" and f["keep"]:
            groups.setdefault(f["filter"], []).append(f)
    if any(f.get("finished") for v in groups.values() for f in v):
        if "RGB" in groups and len(groups) > 1:
            raise UserError("mixed_cameras")
        # Une image déjà empilée par filtre : celle qui a reçu le plus de lumière
        return {k: [max(v, key=lambda f: (f["exposure"], f["width"] * f["height"], f["id"]))]
                for k, v in groups.items()}, {}
    skipped = {k: len(v) for k, v in groups.items() if len(v) < 2}
    groups = {k: v for k, v in groups.items() if len(v) >= 2}
    if not groups:
        raise UserError("not_enough_frames")
    if "RGB" in groups and len(groups) > 1:
        raise UserError("mixed_cameras")
    # Couleur et monochrome ne se mélangent pas : l'interface propose d'écarter l'un des deux
    sizes = {(f["width"], f["height"]) for v in groups.values() for f in v}
    if len(sizes) > 1:
        raise UserError("mixed_sizes")
    return groups, skipped


def choose_reference(groups: dict[str, list[dict]]) -> dict:
    """La meilleure pose du filtre principal : beaucoup d'étoiles, et fines."""
    everything = [f for v in groups.values() for f in v]
    if any(f.get("finished") for f in everything):
        return max(everything, key=lambda f: (f["width"] * f["height"], f["id"]))
    name = min(groups, key=lambda k: ORDER.index(k) if k in ORDER else 99)

    def score(f):
        m = f.get("measure") or {}
        return (m.get("stars", 0) / (m.get("hfd") or 5.0) ** 2, f["id"])

    return max(groups[name], key=score)


def sky_matrix(source, target) -> np.ndarray | None:
    """Homographie entre deux images, d'après les coordonnées célestes de leurs en-têtes."""
    from astropy.wcs import WCS, FITSFixedWarning

    with warnings.catch_warnings():
        warnings.simplefilter("ignore", FITSFixedWarning)
        try:
            first, second = (WCS(im.header, naxis=2) for im in (source, target))
            if not (first.has_celestial and second.has_celestial):
                return None
            x, y = np.meshgrid(np.linspace(0, source.width - 1, 9),
                               np.linspace(0, source.height - 1, 9))
            stored = source.height - 1 - y if source._flip else y
            sky = first.all_pix2world(x.ravel(), stored.ravel(), 0)
            u, v = second.all_world2pix(*sky, 0, quiet=True)
        except Exception:  # en-tête incomplet ou incohérent : on se rabat sur les étoiles
            return None
    v = target.height - 1 - v if target._flip else v
    ok = np.isfinite(u) & np.isfinite(v)
    if ok.sum() < 20:
        return None
    points = np.column_stack([x.ravel(), y.ravel()])[ok]
    return cv2.findHomography(points, np.column_stack([u, v])[ok], 0)[0]


def adopt(info: dict, reference: dict) -> tuple[np.ndarray, np.ndarray, dict]:
    """Prend une image déjà empilée comme pile d'un filtre, dans le cadre de la référence."""
    width, height = reference["width"], reference["height"]
    with FitsImage(info["path"]) as im:
        planes = [im.read(c) for c in range(im.channels)]
        if info["id"] != reference["id"]:
            with FitsImage(reference["path"]) as target:
                matrix = sky_matrix(im, target)
                if matrix is None:
                    found = register.match(
                        register.find_stars(planes[len(planes) // 2]),
                        register.find_stars(target.read(target.channels // 2)))
                    matrix = found and found[0]
            if matrix is None:
                raise UserError("align_failed", filter=info["filter"])
    out, seen = [], None
    for a in planes:
        a[a == 0] = np.nan  # hors du champ : les mosaïques sont remplies de zéros
        if info["id"] != reference["id"]:
            shrink = 1 / max(np.sqrt(abs(np.linalg.det(matrix[:2, :2]))), 1e-6)
            if shrink > 1.5:  # vers une image moins fine : on lisse avant, sinon ça crénelle
                a = cv2.GaussianBlur(a, (0, 0), 0.4 * shrink)
            a = cv2.warpPerspective(a, matrix, (width, height), flags=cv2.INTER_CUBIC,
                                    borderMode=cv2.BORDER_CONSTANT, borderValue=np.nan)
        good = np.isfinite(a)
        seen = good if seen is None else seen & good
        if good.mean() < 0.02:
            raise UserError("align_failed", filter=info["filter"])
        some = a[::4, ::4][good[::4, ::4]]
        level, top = np.percentile(some, [50, 99.95])
        # Chaque observatoire a son unité : l'éclat des étoiles vives est ramené vers 0,5
        a = 0.01 + (a - level) * np.float32(0.5 / max(top - level, 1e-12))
        a[~good] = 0.01
        out.append(a.astype(np.float32))
    return np.stack(out), seen.astype(np.uint16), {
        "count": 1, "coverage": 1.0, "exposure": info["exposure"], "margin": 0, "trails": 0,
        "streaks": [], "clouds": [],
        "lost": [], "finished": True}


def align(frames: list[Frame], reference: Frame) -> list[str]:
    """Remplit matrix et gain des poses d'un filtre ; rend les noms des poses perdues."""
    # Les flux se comparent à l'intérieur du filtre ; la géométrie, à la référence commune
    local = max(frames, key=lambda f: len(f.stars) / float(np.mean(f.noise)))
    bridge = register.match(local.stars, reference.stars)
    lost = []
    for f in frames:
        near = register.match(f.stars, local.stars)
        direct = register.match(f.stars, reference.stars)
        if near:
            i, j = near[1]
            f.gain = float(np.clip(np.median(local.stars[j, 2] / f.stars[i, 2]), 0.2, 5))
        if direct:
            f.matrix = direct[0]
        elif near and bridge:
            f.matrix = bridge[0] @ near[0]
        else:
            lost.append(f.info["name"])
    return lost


LONE = 5.0  # sigmas : au-dessous, la « trace » est aussi dans une autre pose


def keep_moving_trails(group: list[Frame]) -> None:
    """Oublie les « traces » vues au même endroit du ciel dans plusieurs poses.

    Un satellite ne repasse pas exactement au même endroit : ce qui revient est l'aigrette d'une
    étoile brillante. La masquer partout ne laisserait presque plus de poses à cet endroit.
    """
    lines = []  # (pose, rang, extrémités dans la référence, demi-largeur)
    for i, f in enumerate(group):
        for k, t in enumerate(f.trails if f.trails is not None else ()):
            lines.append((i, k, register.apply(f.matrix, t[:4].reshape(2, 2)), t[4]))
    fixed = set()
    for i, k, ends, half in lines:
        along = ends[1] - ends[0]
        length = max(float(hypot(*along)), 1.0)
        along = along / length
        for j, _, other, other_half in lines:
            if i == j:
                continue
            offset = other - ends[0]
            t = np.sort(offset @ along)
            low, high = max(t[0], 0.0), min(t[1], length)
            if high - low < 0.3 * length:
                continue  # pas la même portion de droite
            across = offset @ np.array([-along[1], along[0]])
            t = offset @ along
            gap = np.interp([low, high], t[np.argsort(t)], across[np.argsort(t)])
            if np.abs(gap).max() < max(half, other_half, 20.0):
                fixed.add((i, k))
                break
    for i, f in enumerate(group):
        if f.trails is not None and len(f.trails):
            f.trails = f.trails[[(i, k) not in fixed for k in range(len(f.trails))]]


def lone_score(plane: np.ndarray, other: np.ndarray, to_other: np.ndarray, trail,
               gains: tuple[float, float]) -> float:
    """À quel point une trace est présente dans une pose et absente d'une autre, en sigmas."""
    x0, y0, x1, y1, half = trail
    length = max(float(hypot(x1 - x0, y1 - y0)), 1.0)
    ux, uy = (x1 - x0) / length, (y1 - y0) / length
    t = np.linspace(0, length, int(min(length, 4000)))[:, None]
    # Même densité de points que l'image en travers, jusqu'à deux fois la largeur du couloir
    d = np.linspace(-2.4 * half, 2.4 * half, 2 * int(2.4 * half) + 1)[None]
    px, py = x0 + t * ux - d * uy, y0 + t * uy + d * ux
    q = register.apply(to_other, np.column_stack([px.ravel(), py.ravel()]))

    def sample(image, x, y):
        return cv2.remap(image, np.float32(x).reshape(px.shape), np.float32(y).reshape(px.shape),
                         cv2.INTER_LINEAR, borderMode=cv2.BORDER_CONSTANT, borderValue=np.nan)

    difference = sample(plane, px, py) * gains[0] - sample(other, q[:, 0], q[:, 1]) * gains[1]
    if np.isfinite(difference).mean() < 0.3:
        return np.inf  # hors du champ de l'autre pose : rien à comparer, on garde le doute
    difference -= np.nanmedian(difference)
    limit = 3 * 1.4826 * float(np.nanmedian(np.abs(difference)))
    difference = np.clip(difference, -limit, limit)  # restes d'étoiles
    flank = np.abs(d[0]) > 1.3 * half
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)  # colonne hors du champ : mise à 0 ensuite
        blocks = np.array([np.nanmean(b, axis=0) for b in np.array_split(difference, 24)
                           if np.isfinite(b).mean() > 0.3])
    blocks = cv2.blur(np.float32(np.nan_to_num(blocks)), (3, 1))
    level = blocks - blocks[:, flank].mean(axis=1, keepdims=True)
    error = level.std(axis=0, ddof=1) / np.sqrt(len(level))
    score = level.mean(axis=0) / np.maximum(error, np.median(error))
    return float(score[~flank].max())


def keep_lone_trails(group: list[Frame]) -> None:
    """Vérifie chaque trace dans une autre pose : un satellite n'y est plus.

    Dans un champ très dense, des étoiles alignées au hasard ressemblent à une trace pâle ; mais
    elles sont dans toutes les poses.
    """
    calm = sorted(group, key=lambda f: float(np.mean(f.noise)) * f.gain)

    def plane(frame):
        frame.open()
        try:
            a = frame.read(0, frame.image.height, 0, frame.image.width)
            return a[1] if len(a) == 3 else a[0]
        finally:
            frame.close()

    def check(frame):
        other = calm[0] if calm[0] is not frame else calm[1]
        to_other = np.linalg.inv(other.matrix) @ frame.matrix
        mine, theirs = plane(frame), plane(other)
        frame.trails = frame.trails[[lone_score(mine, theirs, to_other, t,
                                                (frame.gain, other.gain)) > LONE
                                     for t in frame.trails]]

    todo = [f for f in group if f.trails is not None and len(f.trails)]
    if todo:
        pixels = todo[0].info["width"] * todo[0].info["height"]
        with ThreadPoolExecutor(worker_count(pixels * 40)) as pool:
            list(pool.map(check, todo))


# Traces à retirer ; `keep` = celles que l'utilisateur garde : [photo, x0, y0, x1, y1]
TRAILS = {"mask": True, "keep": []}


def clean_trails(raw) -> dict:
    """Choix valides seulement : il peut venir d'une recette inconnue."""
    raw = raw if isinstance(raw, dict) else {}
    keep = set()
    for item in raw.get("keep") if isinstance(raw.get("keep"), list) else []:
        if isinstance(item, list) and len(item) == 5 and isinstance(item[0], str) and \
                all(isinstance(v, int) and -10**6 < v < 10**6 for v in item[1:]):
            keep.add((item[0][:64], *item[1:]))
    return {"mask": raw.get("mask") is not False, "keep": [list(k) for k in sorted(keep)[:1000]]}


def trail_name(frame: Frame, trail) -> list:
    return [frame.info["id"], *(int(round(float(v))) for v in trail[:4])]


def choose_trails(group: list[Frame], choice: dict) -> None:
    """Laisse dans l'empilement les traces que l'utilisateur ne veut pas retirer."""
    for f in group:
        if f.trails is not None and len(f.trails):
            f.trails = f.trails[[choice["mask"] and trail_name(f, t) not in choice["keep"]
                                 for t in f.trails]]


# Nuages à retirer ; `keep` = photos dont on garde aussi la partie voilée
CLOUDS = {"mask": True, "keep": []}


def clean_clouds(raw) -> dict:
    """Choix valides seulement : il peut venir d'une recette inconnue."""
    raw = raw if isinstance(raw, dict) else {}
    keep = raw.get("keep") if isinstance(raw.get("keep"), list) else []
    return {"mask": raw.get("mask") is not False,
            "keep": sorted({k[:64] for k in keep if isinstance(k, str)})[:5000]}


def stack_filter(frames: list[Frame], reference: Frame, rejection: str, job: Job, report,
                 choice: dict = TRAILS, cloud_choice: dict = CLOUDS):
    """Rend (image, couverture, infos) pour un filtre dont les poses sont déjà analysées."""
    width, height = reference.info["width"], reference.info["height"]
    lost = align(frames, reference)
    group = [f for f in frames if f.matrix is not None]
    if len(group) < 2:
        raise UserError("align_failed", filter=frames[0].info["filter"])
    clouds.find_clouds(group)
    veiled = [{"id": f.info["id"], "matrix": f.matrix.tolist(), "veil": round(f.veil, 3),
               "gain": f.gain,
               "zones": ["".join("01"[int(v)] for v in row) for row in f.clouds]}
              for f in group if f.clouds is not None]
    keep_moving_trails(group)
    keep_lone_trails(group)
    found = [{"id": f.info["id"], "matrix": f.matrix.tolist(),
              "trails": [[*trail_name(f, t)[1:], round(float(t[4]), 1)] for t in f.trails]}
             for f in group if f.trails is not None and len(f.trails)]
    choose_trails(group, choice)
    # Fond de référence : la pose la moins bruitée du filtre
    anchor = min(group, key=lambda f: (f.clouds is not None, float(np.mean(f.noise)) * f.gain))
    for f in group:
        if not cloud_choice["mask"] or f.info["id"] in cloud_choice["keep"]:
            f.clouds = None
    anchor_sky = sky_on_reference(anchor, width, height)
    for f in group:
        match_background(f, anchor_sky, width, height)
    data, used = integrate(group, reference, job, report, REJECTION[rejection])
    edge = register.margin([f.matrix for f in group], width, height)
    return data, used, {
        "count": len(group),
        # Part moyenne des poses qui a servi, là où toutes se recouvrent
        "coverage": float(used[edge:-edge, edge:-edge].mean() / len(group)),
        "exposure": sum(f.info["exposure"] for f in group),
        "margin": edge,
        "trails": len(found),
        "streaks": found,
        "clouds": veiled,
        "lost": lost,
    }


def sky_on_reference(frame: Frame, width: int, height: int) -> Frame:
    """Grille de fond de `frame` réexprimée dans le repère de la référence."""
    gy, gx = GRID
    yy, xx = np.mgrid[0:gy, 0:gx]
    centres = np.column_stack([((xx + 0.5) * width / gx).ravel(),
                               ((yy + 0.5) * height / gy).ravel()])
    p = register.apply(np.linalg.inv(frame.matrix), centres)
    mapx = (p[:, 0] * gx / width - 0.5).reshape(gy, gx).astype(np.float32)
    mapy = (p[:, 1] * gy / height - 0.5).reshape(gy, gx).astype(np.float32)
    sky = np.stack([cv2.remap((s * frame.gain).astype(np.float32), mapx, mapy, cv2.INTER_LINEAR,
                              borderMode=cv2.BORDER_REPLICATE) for s in frame.sky])
    return Frame(frame.info, frame.calibration, sky=sky, matrix=np.eye(3))


def stuck_sample(frames: list[dict]) -> list[dict]:
    """La dizaine de poses, réparties dans le dossier, d'après lesquelles `find_stuck` juge."""
    if len(frames) < 5 or any(f.get("finished") for f in frames):
        return []
    ranked = sorted(frames, key=lambda f: f["id"])  # le choix ne dépend pas des poses gardées
    return ranked[:: max(1, len(ranked) // 10)][:10]


def find_stuck(frames: list[dict]) -> np.ndarray:
    """Pixels morts de la caméra."""
    images = [FitsImage(f["path"]) for f in stuck_sample(frames)]
    if not images:
        return np.empty(0, np.int64)
    try:
        if images[0].channels != 1:
            return np.empty(0, np.int64)
        return register.stuck_pixels(images)
    finally:
        for im in images:
            im.close()


def analyse_cached(frame: Frame, calibration_key: str, folder) -> None:
    """Analyse une pose, ou relit l'analyse déjà faite."""
    path = folder / f"{frame.info['id']}-{calibration_key}-{ANALYSIS}.npz"
    try:
        with np.load(path) as z:
            frame.stars, frame.noise, frame.sky = z["stars"], z["noise"], z["sky"]
            frame.trails = z["trails"]
            frame.odd = (z["odd"], z["even"]) if len(z["odd"]) else None
        return
    except (OSError, ValueError, KeyError):
        pass
    analyse(frame)
    tmp = path.with_suffix(".tmp.npz")
    odd, even = frame.odd if frame.odd is not None else (np.empty(0, np.int64),
                                                         np.empty(0, np.float32))
    np.savez(tmp, odd=odd, even=even, stars=frame.stars, noise=frame.noise, sky=frame.sky,
             trails=frame.trails)
    os.replace(tmp, path)
