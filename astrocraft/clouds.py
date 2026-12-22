"""Repérage des nuages qui ne couvrent qu'une partie d'une pose.

Un nuage se voit mal dans le fond du ciel, mais il affaiblit les étoiles qu'il couvre. On compare
donc chaque étoile à son éclat habituel dans les autres poses, zone par zone. Un arbre ou le bord
d'un abri est trouvé de la même façon.
"""

import cv2
import numpy as np
from scipy.spatial import cKDTree

from . import register

CELLS = (16, 24)  # lignes, colonnes de la carte
NEAR = 9  # étoiles consultées pour juger une zone
ENOUGH = 40  # étoiles communes : en dessous, on ne juge pas
CLEAR_OF_LIMIT = 2.5  # éclat exigé, en multiple de l'étoile la plus faible de la pose
VEILED = 0.70  # éclat restant sous lequel une zone est voilée
EDGE = 0.85  # le nuage s'étend jusqu'ici autour d'une zone voilée
SMALLEST = 0.015  # part de l'image : plus petit, c'est un hasard
_grain = np.random.default_rng(7).random((509, 509), np.float32)


def brightness(frames: list) -> list[np.ndarray | None]:
    """Éclat des étoiles de chaque pose, zone par zone, comparé aux autres (1 = habituel)."""
    if len(frames) < 3:
        return [None] * len(frames)
    placed = [register.apply(f.matrix, f.stars[:, :2]) for f in frames]
    main = max(range(len(frames)), key=lambda i: len(placed[i]))
    sky = placed[main]
    flux = np.full((len(frames), len(sky)), np.nan)
    seen = np.zeros_like(flux, bool)  # l'étoile tombe dans le champ de cette pose
    spots = []
    for i, f in enumerate(frames):
        w, h = f.info["width"], f.info["height"]
        spots.append(register.apply(np.linalg.inv(f.matrix), sky))
        x, y = spots[-1].T
        seen[i] = (x > 20) & (x < w - 20) & (y > 20) & (y < h - 20)
        if len(placed[i]):
            far, j = cKDTree(placed[i]).query(sky, distance_upper_bound=4.0)
            ok = np.isfinite(far)
            flux[i, ok] = f.stars[j[ok], 2] * f.gain
    # Étoiles qu'on retrouve d'habitude : leur absence veut alors dire quelque chose
    usual = (seen.sum(axis=0) >= 3) & \
        ((np.isfinite(flux) & seen).sum(axis=0) >= 0.6 * np.maximum(seen.sum(axis=0), 1))
    if usual.sum() < ENOUGH:
        return [None] * len(frames)
    # Éclat habituel : plutôt celui des bonnes poses, car un nuage peut durer longtemps
    habit = np.nanpercentile(flux[:, usual], 70, axis=0)
    ratio = flux[:, usual] / habit
    ratio[~np.isfinite(ratio)] = 0.0
    gy, gx = CELLS
    out = []
    for i, f in enumerate(frames):
        w, h = f.info["width"], f.info["height"]
        # Une étoile à la limite du visible disparaît au moindre voile : elle ne prouve rien
        faint = np.percentile(f.stars[:, 2], 5) * f.gain if len(f.stars) else np.inf
        ok = seen[i, usual] & (habit > CLEAR_OF_LIMIT * faint)
        if ok.sum() < ENOUGH:
            out.append(None)
            continue
        yy, xx = np.mgrid[0:gy, 0:gx]
        centres = np.column_stack([((xx + 0.5) * w / gx).ravel(), ((yy + 0.5) * h / gy).ravel()])
        far, j = cKDTree(spots[i][usual][ok]).query(centres, k=NEAR)
        level = np.median(ratio[i, ok][j], axis=1)
        level[far[:, NEAR // 2] > 0.2 * max(w, h)] = np.nan  # étoiles trop loin pour juger
        out.append(level.reshape(gy, gx))
    return out


def find_clouds(frames: list) -> None:
    """Remplit `clouds` (zones voilées) et `veil` (éclat restant), et corrige `gain`."""
    for f in frames:
        f.clouds, f.veil = None, 1.0
    for _ in range(2):  # le gain d'une pose à moitié voilée était faux : on recommence une fois
        for f, level in zip(frames, brightness(frames), strict=True):
            if level is None or not np.isfinite(level).any():
                continue
            clear = float(np.nanpercentile(level, 85))
            if clear <= 0:
                continue
            level = np.nan_to_num(level / clear, nan=1.0)
            f.clouds = _zones(level)
            if f.clouds is not None:
                f.veil = float(np.median(level[f.clouds & (level < EDGE)]))
                f.gain /= clear


def _zones(level: np.ndarray) -> np.ndarray | None:
    _, label = cv2.connectedComponents((level < EDGE).astype(np.uint8), connectivity=4)
    zones = np.zeros(level.shape, bool)
    for k in range(1, label.max() + 1):
        zone = label == k
        if (level[zone] < VEILED).sum() >= SMALLEST * level.size:
            zones |= zone
    if not zones.any():
        return None
    return cv2.dilate(zones.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0


def cloud_mask(zones: np.ndarray, height: int, width: int, y0: int, y1: int, x0: int,
               x1: int) -> np.ndarray:
    """Pixels de la région à laisser aux autres poses.

    Au bord, de moins en moins de pixels sont retirés, au hasard : la pile change de nombre de
    poses en douceur, sans couture visible.
    """
    gy, gx = zones.shape
    x = (np.arange(x0, x1, dtype=np.float32) + 0.5) * gx / width - 0.5
    y = (np.arange(y0, y1, dtype=np.float32) + 0.5) * gy / height - 0.5
    mapx, mapy = np.meshgrid(x, y)
    part = cv2.remap(zones.astype(np.float32), mapx, mapy, cv2.INTER_LINEAR,
                     borderMode=cv2.BORDER_REPLICATE)
    grain = _grain[np.arange(y0, y1)[:, None] % 509, np.arange(x0, x1)[None] % 509]
    return part > grain
