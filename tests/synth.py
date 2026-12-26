"""Ciel synthétique : tout ce qui est mesuré par les tests est connu d'avance.

Les images sont dans le repère « écran » (ligne 0 en haut). `matrix` va de la pose vers la
référence, comme dans `register`.
"""

from pathlib import Path

import numpy as np
from astropy.io import fits

H, W = 500, 640
NOISE = 0.003
SKY = 0.05


def field(seed=1, count=220, width=W, height=H, peaks=(0.02, 0.6), margin=25) -> np.ndarray:
    """Étoiles (x, y, éclat du pic) dans le repère de référence."""
    rng = np.random.default_rng(seed)
    x = rng.uniform(margin, width - margin, count)
    y = rng.uniform(margin, height - margin, count)
    peak = np.exp(rng.uniform(np.log(peaks[0]), np.log(peaks[1]), count))
    return np.column_stack([x, y, peak])


def transform(dx=0.0, dy=0.0, degrees=0.0, width=W, height=H) -> np.ndarray:
    """Rotation autour du centre puis décalage (pose -> référence)."""
    t = np.radians(degrees)
    c, s = np.cos(t), np.sin(t)
    cx, cy = (width - 1) / 2, (height - 1) / 2
    return np.array([[c, -s, cx - c * cx + s * cy + dx],
                     [s, c, cy - s * cx - c * cy + dy],
                     [0, 0, 1]], float)


def apply(matrix: np.ndarray, points: np.ndarray) -> np.ndarray:
    """Points (x, y) déplacés par une matrice 3 x 3."""
    p = np.column_stack([points, np.ones(len(points))]) @ matrix.T
    return p[:, :2] / p[:, 2:]


def add_stars(image: np.ndarray, stars: np.ndarray, fwhm=3.5, beta=None) -> np.ndarray:
    """Ajoute des étoiles gaussiennes (ou de Moffat si `beta`) à des positions fractionnaires."""
    h, w = image.shape
    r = int(5 * fwhm)
    for x, y, peak in stars:
        x0, x1 = max(0, int(x) - r), min(w, int(x) + r + 1)
        y0, y1 = max(0, int(y) - r), min(h, int(y) + r + 1)
        if x0 >= x1 or y0 >= y1:
            continue
        yy, xx = np.mgrid[y0:y1, x0:x1]
        d2 = (xx - x) ** 2 + (yy - y) ** 2
        if beta:
            alpha = fwhm / (2 * np.sqrt(2 ** (1 / beta) - 1))
            image[y0:y1, x0:x1] += peak * (1 + d2 / alpha**2) ** -beta
        else:
            image[y0:y1, x0:x1] += peak * np.exp(-d2 / (2 * (fwhm / 2.3548) ** 2))
    return image


def frame(stars, matrix=None, *, width=W, height=H, sky=SKY, slope=(0.0, 0.0), noise=NOISE,
          transparency=1.0, fwhm=3.5, beta=None, seed=0) -> np.ndarray:
    """Une pose : fond (avec pente, liée à la caméra), étoiles, bruit gaussien."""
    matrix = np.eye(3) if matrix is None else matrix
    yy, xx = np.mgrid[0:height, 0:width]
    image = sky + slope[0] * (xx / width - 0.5) + slope[1] * (yy / height - 0.5)
    image = image.astype(np.float64)
    positions = apply(np.linalg.inv(matrix), stars[:, :2])
    add_stars(image, np.column_stack([positions, stars[:, 2] * transparency]), fwhm, beta)
    if noise:
        image += np.random.default_rng(seed).normal(0, noise, image.shape)
    return image.astype(np.float32)


def nebula(width=W, height=H, peak=0.15) -> np.ndarray:
    yy, xx = np.mgrid[0:height, 0:width]
    r2 = ((xx - width * 0.55) / (width * 0.18)) ** 2 + ((yy - height * 0.45) / (height * 0.2)) ** 2
    return (peak * np.exp(-r2)).astype(np.float32)


def write(path: Path, image: np.ndarray, roworder="TOP-DOWN", floating=False, **header) -> str:
    """Écrit un FITS. `image` est vue à l'écran : (h, w) ou (3, h, w)."""
    data = image if roworder == "TOP-DOWN" else image[..., ::-1, :]
    if floating:
        data = data.astype(np.float32)
    else:
        data = np.round(np.clip(data, 0, 1) * 65535).astype(np.uint16)
    hdu = fits.PrimaryHDU(np.ascontiguousarray(data))
    if roworder:
        hdu.header["ROWORDER"] = roworder
    for key, value in header.items():
        hdu.header[key.replace("_", "-") if key == "DATE_OBS" else key] = value
    path.parent.mkdir(parents=True, exist_ok=True)
    hdu.writeto(path, overwrite=True)
    return str(path)


def lights(folder: Path, stars, count, name="Ha", prefix=None, start=0, **options) -> list[str]:
    """Une série de poses avec un léger dithering."""
    rng = np.random.default_rng(100 + start)
    paths = []
    for i in range(count):
        m = transform(*rng.uniform(-6, 6, 2), degrees=rng.uniform(-0.3, 0.3),
                      width=options.get("width", W), height=options.get("height", H))
        image = frame(stars, m, seed=1000 + start + i, **options)
        paths.append(write(folder / f"{prefix or name}_{i:02d}.fits", image, IMAGETYP="Light",
                           FILTER=name, EXPTIME=120.0,
                           DATE_OBS=f"2026-01-01T{start // 60:02d}:{(start + i) % 60:02d}:00"))
    return paths


def aperture(image: np.ndarray, x: float, y: float, radius=8) -> float:
    """Somme dans un disque (image déjà débarrassée du fond)."""
    xi, yi = int(round(x)), int(round(y))
    yy, xx = np.mgrid[-radius : radius + 1, -radius : radius + 1]
    cut = image[yi - radius : yi + radius + 1, xi - radius : xi + radius + 1]
    return float(cut[np.hypot(xx, yy) <= radius].sum())


def empty_mask(stars, shape, radius=10) -> np.ndarray:
    """Pixels loin de toute étoile."""
    yy, xx = np.mgrid[0 : shape[0], 0 : shape[1]]
    mask = np.ones(shape, bool)
    for x, y, _ in stars:
        mask &= (xx - x) ** 2 + (yy - y) ** 2 > radius**2
    return mask
