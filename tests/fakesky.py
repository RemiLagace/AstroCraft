"""Faux ciel et faux catalogue au format « 290-5 » de G18, pour essayer sans Internet."""

import bisect
import sys
import zipfile

import numpy as np
from astropy.wcs import WCS

# Le ciel de G18 : 18 anneaux du pôle Sud au pôle Nord, chacun en parts égales
RINGS = (1, 4, 8, 12, 16, 20, 24, 28, 32, 32, 28, 24, 20, 16, 12, 8, 4, 1)
NORTH = [np.degrees(np.arcsin(1 - k * k / 289)) for k in range(17, 0, -2)]
EDGES = [-90.0, *(-e for e in reversed(NORTH[1:])), *NORTH, 90.0]


def stars(ra, dec, radius, count=3000, seed=1, faintest=17.5) -> np.ndarray:
    """Étoiles au hasard dans un cercle : ascension droite, déclinaison, magnitude."""
    rng = np.random.default_rng(seed)
    low = np.cos(np.radians(radius))
    c, turn = rng.uniform(low, 1, count), rng.uniform(0, 2 * np.pi, count)
    s = np.sqrt(1 - c**2)
    v = np.stack([s * np.cos(turn), s * np.sin(turn), c])  # autour du pôle
    tilt, spin = np.radians(90 - dec), np.radians(ra)
    about_y = np.array([[np.cos(tilt), 0, np.sin(tilt)], [0, 1, 0],
                        [-np.sin(tilt), 0, np.cos(tilt)]])
    about_z = np.array([[np.cos(spin), -np.sin(spin), 0], [np.sin(spin), np.cos(spin), 0],
                        [0, 0, 1]])
    x, y, z = about_z @ about_y @ v
    # Dix fois plus d'étoiles toutes les trois magnitudes environ, comme le vrai ciel
    mag = np.maximum(faintest + np.log10(rng.uniform(1e-3, 1, count)) / 0.33, 7.0)
    return np.column_stack([np.degrees(np.arctan2(y, x)) % 360, np.degrees(np.arcsin(z)),
                            np.round(mag, 1)])


def encode(some: np.ndarray) -> bytes:
    """Une région : 110 octets de titre, puis des paquets de même magnitude et même octet fort."""
    ra = np.round(some[:, 0] / 360 * 0xFFFFFF).astype(int) % 0xFFFFFF
    dec = np.round(some[:, 1] / 90 * 0x7FFFFF).astype(int)
    top, mag = dec >> 16, np.round(some[:, 2] * 10).astype(int) + 16
    out, last = bytearray(b"essai".ljust(109) + b"\5"), None
    for i in np.lexsort((top, mag)):
        if (mag[i], top[i]) != last:
            last = mag[i], top[i]
            out += bytes([255, 255, 255, top[i] + 128, mag[i]])
        out += int(ra[i]).to_bytes(3, "little") + int(dec[i] & 0xFFFF).to_bytes(2, "little")
    return bytes(out)


def catalogue(some: np.ndarray, path=None):
    """Écrit les 290 régions."""
    if not path:
        from astrocraft import skymap  # version Python seulement

        path = skymap.path()
    path.parent.mkdir(parents=True, exist_ok=True)
    areas = {}
    for star in some:
        ring = min(bisect.bisect_right(EDGES, star[1]) - 1, 17)
        part = min(int(star[0] / 360 * RINGS[ring]), RINGS[ring] - 1)
        areas.setdefault((ring + 1, part + 1), []).append(star)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for ring, count in enumerate(RINGS, 1):
            for part in range(1, count + 1):
                here = np.array(areas.get((ring, part), [])).reshape(-1, 3)
                z.writestr(f"g18_{ring:02d}{part:02d}.290", encode(here))
    if known := sys.modules.get("astrocraft.skymap"):
        known.forget()  # la version Python garde les régions lues
    return path


def seen(some, ra, dec, width, height, scale, angle=0.0, mirror=False) -> np.ndarray:
    """Étoiles vues par une caméra : x, y, éclat du pic, magnitude. astropy sert de témoin."""
    wcs = WCS(naxis=2)
    wcs.wcs.ctype = ["RA---TAN", "DEC--TAN"]
    wcs.wcs.crval, wcs.wcs.crpix = [ra, dec], [width / 2 + 0.5, height / 2 + 0.5]
    c, s = np.cos(np.radians(angle)), np.sin(np.radians(angle))
    turn = np.array([[c, -s], [s, c]]) @ np.diag([1 if mirror else -1, 1])
    wcs.wcs.cd = turn * scale / 3600
    x, y = wcs.wcs_world2pix(some[:, :2], 0).T
    ok = (x > -20) & (y > -20) & (x < width + 20) & (y < height + 20)
    near = np.cos(np.radians(some[:, 1] - dec)) > 0.5
    ok &= near
    peak = 0.02 * 10 ** (-0.4 * (some[:, 2] - 15.5))
    return np.column_stack([x, y, np.minimum(peak, 5), some[:, 2]])[ok]
