"""Télescope simulé : essayer toute l'application sans matériel ni ciel dégagé.

Le ciel est toujours le même au même endroit : deux poses d'une cible montrent les mêmes
étoiles, légèrement décalées et tournées, comme avec un vrai télescope.
"""

import functools
import math
import threading
import time
import zlib

import cv2
import numpy as np

from . import sky
from .base import Driver, Frame, Stopped

WIDTH, HEIGHT = 1600, 1064
SCALE = 2.0 / 3600  # degrés par pixel
FILTERS = ["L", "R", "G", "B", "Ha", "OIII", "SII"]
#           fond du ciel, lumière des étoiles (électrons/s)
RATES = {"L": (6.0, 1.0), "R": (2.0, 0.36), "G": (2.2, 0.36), "B": (1.6, 0.32),
         "Ha": (0.12, 0.2), "OIII": (0.16, 0.18), "SII": (0.12, 0.16)}
# Part de chaque raie (Ha, OIII, SII) et de lumière continue dans chaque filtre
MIX = {"L": (1.0, 1.0, 0.6, 1.0), "R": (0.9, 0.0, 0.6, 0.35), "G": (0.0, 0.6, 0.0, 0.33),
       "B": (0.05, 0.5, 0.0, 0.32), "Ha": (0.9, 0.0, 0.0, 0.03), "OIII": (0.0, 0.9, 0.0, 0.03),
       "SII": (0.0, 0.0, 0.9, 0.03)}
OFFSET, READ_NOISE = 500.0, 2.5
BEST_FOCUS, FOCUS_MAX = 25000, 50000
STARS_PER_DEG2 = 4500
CELL = 0.5  # le ciel est découpé en cases ; chacune a son propre tirage d'étoiles
MAP = 768  # côté de la carte de nébuleuse
SLEW_RATE = 25.0  # degrés par seconde


def _stars(ra: float, dec: float, radius: float) -> np.ndarray:
    """Étoiles (ra, dec, éclat) autour d'un point, identiques à chaque appel."""
    out = []
    for i in range(math.floor((dec - radius) / CELL), math.floor((dec + radius) / CELL) + 1):
        low, high = max(-90.0, i * CELL), min(90.0, (i + 1) * CELL)
        if low >= high:
            continue
        # Moins de cases près des pôles, pour garder des cases à peu près carrées
        count = max(1, round(360 * math.cos(math.radians((low + high) / 2)) / CELL))
        width = 360 / count
        near = min(180.0, radius / max(math.cos(math.radians(max(abs(low), abs(high)))), 1e-3))
        first, last = math.floor((ra - near) / width), math.floor((ra + near) / width)
        for j in {j % count for j in range(first, min(last, first + count - 1) + 1)}:
            rng = np.random.default_rng([zlib.crc32(b"etoiles"), i + 1000, j])
            area = CELL * width * math.cos(math.radians((low + high) / 2))
            n = max(1, round(STARS_PER_DEG2 * area))
            flux = 30.0 / np.maximum(rng.random(n), 1e-3)  # beaucoup de faibles, peu de brillantes
            out.append(np.stack([(j + rng.random(n)) * width, rng.uniform(low, high, n), flux], 1))
    return np.concatenate(out)


def _project(ra, dec, ra0: float, dec0: float):
    """Projection sur le plan de l'image : décalages (est, nord) en degrés."""
    v = sky.unit(ra, dec)
    a, d = math.radians(ra0), math.radians(dec0)
    east = v @ np.array([-math.sin(a), math.cos(a), 0])
    north = v @ np.array([-math.sin(d) * math.cos(a), -math.sin(d) * math.sin(a), math.cos(d)])
    depth = v @ sky.unit(ra0, dec0)
    ok = depth > 0.5
    return (np.degrees(east / np.where(ok, depth, 1)), np.degrees(north / np.where(ok, depth, 1)),
            ok)


def _object_near(ra: float, dec: float) -> tuple[str, float, float, float, str]:
    """Ce qu'on voit dans cette direction : une cible du catalogue, sinon un objet inventé."""
    best = min(sky.catalogue().values(),
               key=lambda c: sky.separation(ra, dec, c["ra"], c["dec"]))
    if sky.separation(ra, dec, best["ra"], best["dec"]) < 1.0:
        return best["id"], best["ra"], best["dec"], best["size"], best["kind"]
    ra0, dec0 = round(ra), max(-90, min(90, round(dec)))
    return f"{ra0},{dec0}", float(ra0), float(dec0), 40.0, "nebula"


def _clouds(rng, size: int, finest: float) -> np.ndarray:
    """Volutes : somme de bruits lissés, de plus en plus fins."""
    total = np.zeros((size, size), np.float32)
    sigma, weight = size / 6, 1.0
    while sigma >= finest:
        small = max(8, int(size / sigma * 3))
        noise = rng.standard_normal((small, small)).astype(np.float32)
        total += weight * cv2.resize(noise, (size, size), interpolation=cv2.INTER_CUBIC)
        sigma, weight = sigma / 2, weight * 0.6
    return (total - total.mean()) / total.std()


@functools.lru_cache(maxsize=4)
def _object_maps(key: str, size: float, kind: str) -> tuple[np.ndarray, float]:
    """Cartes (Ha, OIII, SII, continu) de l'objet, et degrés par pixel de carte."""
    rng = np.random.default_rng(zlib.crc32(key.encode()))
    radius = min(max(size / 2, 3.0), 20.0) / 60  # l'objet doit tenir dans le champ
    span = radius * 4.5
    y, x = np.mgrid[-1:1:MAP * 1j, -1:1:MAP * 1j].astype(np.float32) * (span / 2 / radius)
    maps = np.zeros((4, MAP, MAP), np.float32)
    angle = rng.uniform(0, math.pi)
    u = x * math.cos(angle) + y * math.sin(angle)
    v = y * math.cos(angle) - x * math.sin(angle)
    if kind == "galaxy":
        v = v * 2.2  # disque vu de biais
        r, phi = np.hypot(u, v), np.arctan2(v, u)
        arms = 1 + 0.6 * np.cos(2 * phi - 7 * np.log(r + 0.08))
        dust = np.exp(0.25 * _clouds(rng, MAP, 3))
        disc = np.exp(-3 * r) * arms * dust
        maps[3] = 14 * disc + 40 * np.exp(-14 * r)
        maps[0] = 1.2 * disc * np.clip(_clouds(rng, MAP, 3), 0, None)  # régions roses
    elif kind == "cluster":
        maps[3] = 2.5 * np.exp(-6 * np.hypot(x, y))
    else:
        r = np.hypot(u, v * 1.25) + 0.16 * _clouds(rng, MAP, 12)
        wisps = np.exp(0.45 * _clouds(rng, MAP, 2.5))
        lanes = 1 - 0.75 / (1 + np.exp(-(_clouds(rng, MAP, 6) - 1.0) * 5))  # poussières sombres
        body = 1 / (1 + np.exp((r - 0.9) * 7))
        maps[0] = 3.0 * body * wisps * lanes  # hydrogène : partout
        maps[1] = 2.2 * np.exp(-((r / 0.5) ** 2)) * np.exp(0.3 * _clouds(rng, MAP, 4)) * lanes
        maps[2] = 1.8 * np.exp(-(((r - 0.85) / 0.17) ** 2)) * wisps * lanes  # soufre : au bord
        maps[3] = 0.5 * body
    return maps, span / MAP


@functools.lru_cache(maxsize=1)
def _hot_pixels() -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(4242)  # toujours les mêmes, comme sur un vrai capteur
    n = WIDTH * HEIGHT // 15000
    return rng.integers(0, WIDTH * HEIGHT, n), (10 ** rng.uniform(-1, 1.3, n)).astype(np.float32)


def _add_stars(image: np.ndarray, x, y, flux, sigma: float, trail: tuple[float, float]) -> None:
    """Dessine les étoiles d'un coup ; profil de Moffat, plus réaliste qu'une gaussienne."""
    steps = np.linspace(-0.5, 0.5, 9) if any(trail) else [0.0]
    alpha = sigma * 1.75
    for bright in (False, True):  # seules les brillantes méritent un grand timbre
        pick = (flux > 2000) == bright
        half = int(math.ceil(sigma * (11 if bright else 5)))
        inside = pick & (x > -half) & (x < WIDTH + half) & (y > -half) & (y < HEIGHT + half)
        if not inside.any():
            continue
        offsets = np.arange(-half, half + 1)
        for step in steps:
            sx, sy = x[inside] + step * trail[0], y[inside] + step * trail[1]
            ix, iy = np.round(sx).astype(int), np.round(sy).astype(int)
            px, py = ix[:, None] + offsets, iy[:, None] + offsets
            r2 = ((px - sx[:, None]) ** 2)[:, None, :] + ((py - sy[:, None]) ** 2)[:, :, None]
            stamp = (1 + r2 / alpha**2) ** -3.0 * (2 / (math.pi * alpha**2))
            stamp *= (flux[inside] / len(steps))[:, None, None]
            rows = np.broadcast_to(py[:, :, None], stamp.shape)
            cols = np.broadcast_to(px[:, None, :], stamp.shape)
            ok = (rows >= 0) & (rows < HEIGHT) & (cols >= 0) & (cols < WIDTH)
            image += np.bincount(rows[ok] * WIDTH + cols[ok], stamp[ok],
                                 WIDTH * HEIGHT).reshape(HEIGHT, WIDTH).astype(np.float32)


def render(ra: float, dec: float, filt: str, seconds: float, number: int = 0,
           defocus: float = 0.0) -> np.ndarray:
    """Une pose de `seconds` secondes ; `number` règle la dérive, le bruit et les accidents."""
    rng = np.random.default_rng([zlib.crc32(b"pose"), number])
    cloudy, trailed = number % 11 == 7, number % 17 == 12
    sky_rate, star_rate = RATES[filt]
    # Petite dérive d'une pose à l'autre, plus une légère rotation du champ
    dx = 14 * math.sin(number / 9) + rng.normal(0, 1.5)
    dy = 10 * math.sin(number / 13 + 1) + rng.normal(0, 1.5)
    angle = math.radians(0.25 * math.sin(number / 40) + rng.normal(0, 0.01))
    cos, sin = math.cos(angle), math.sin(angle)
    clear = 0.2 if cloudy else rng.uniform(0.94, 1.0)

    # Nord en haut, est à gauche, première ligne en haut
    def to_pixel(east, north):
        u, v = -east / SCALE, -north / SCALE
        return cos * u - sin * v + WIDTH / 2 + dx, sin * u + cos * v + HEIGHT / 2 + dy

    key, ra0, dec0, size, kind = _object_near(ra, dec)
    maps, step = _object_maps(key, size, kind)
    glow = sum(m * k for m, k in zip(maps, MIX[filt], strict=True) if k)
    e0, n0, _ = _project(np.array([ra0]), np.array([dec0]), ra, dec)
    corners = np.float32([[0, 0], [MAP, 0], [0, MAP]])
    placed = [to_pixel(e0[0] - (cx - MAP / 2) * step, n0[0] - (cy - MAP / 2) * step)
              for cx, cy in corners]
    glow = cv2.warpAffine(glow, cv2.getAffineTransform(corners, np.float32(placed)),
                          (WIDTH, HEIGHT), flags=cv2.INTER_LINEAR)
    image = glow * (0.35 * clear * seconds)

    stars = _stars(ra, dec, 0.55)
    if kind == "cluster":
        local = np.random.default_rng(zlib.crc32(key.encode()) + 1)
        n, spread = 900, min(max(size / 2, 4), 18) / 60 * 0.4
        extra = np.stack([
            ra0 + local.normal(0, spread, n) / max(math.cos(math.radians(dec0)), 0.05),
            np.clip(dec0 + local.normal(0, spread, n), -90, 90),
            25.0 / np.maximum(local.random(n), 0.01)], 1)
        stars = np.concatenate([stars, extra])
    east, north, ok = _project(stars[:, 0], stars[:, 1], ra, dec)
    x, y = to_pixel(east[ok], north[ok])
    sigma = math.sqrt((1.2 * rng.uniform(0.97, 1.1)) ** 2 + defocus**2)
    direction = rng.uniform(0, 2 * math.pi)
    trail = (14 * math.cos(direction), 14 * math.sin(direction)) if trailed else (0.0, 0.0)
    _add_stars(image, x, y, stars[ok, 2] * star_rate * clear * seconds, min(sigma, 6.0), trail)

    # Pollution lumineuse : plus forte vers le bas
    ramp = np.linspace(0.9, 1.15, HEIGHT, dtype=np.float32)[:, None]
    image += ramp * sky_rate * seconds * (1.7 if cloudy else 1.0) + 0.005 * seconds
    where, rate = _hot_pixels()
    np.add.at(image.reshape(-1), where, rate * seconds)
    noise = rng.standard_normal(image.shape, dtype=np.float32)
    image += noise * np.sqrt(image + READ_NOISE**2) + OFFSET
    return np.clip(np.rint(image), 0, 65535).astype(np.uint16)


class Simulator(Driver):
    name = "simulator"
    real = False

    def __init__(self, speed: float = 60.0):
        self.speed = speed
        self._lock = threading.Lock()
        self._mount = {"ra": 0.0, "dec": 89.0, "tracking": False, "slewing": False,
                       "parked": False}
        self._focus = BEST_FOCUS + 250  # presque net : il reste un réglage à apprendre
        self._focusing = False
        self._filter = 0
        self._number = 0

    def names(self):
        return {"mount": "AstroCraft Simulator", "camera": "AstroCraft Simulator",
                "wheel": "AstroCraft Simulator", "focuser": "AstroCraft Simulator"}

    def filters(self):
        return list(FILTERS)

    def status(self):
        with self._lock:
            return {
                "mount": dict(self._mount),
                "camera": {"width": WIDTH, "height": HEIGHT, "temperature": -10.0},
                "filter": self._filter,
                "focuser": {"position": self._focus, "max": FOCUS_MAX, "moving": self._focusing},
            }

    def _wait(self, seconds: float, cancel: threading.Event) -> None:
        if cancel.wait(seconds):
            raise Stopped

    def abort(self):
        # Les boucles s'arrêtent d'elles-mêmes : `cancel` est levé avant cet appel.
        self.stop_tracking()

    def stop_tracking(self):
        with self._lock:
            self._mount["tracking"] = False

    def _move(self, ra: float, dec: float, cancel: threading.Event) -> None:
        with self._lock:
            start = sky.unit(self._mount["ra"], self._mount["dec"])
            self._mount["slewing"] = True
        end = sky.unit(ra, dec)
        duration = max(0.4, math.degrees(math.acos(np.clip(start @ end, -1, 1))) / SLEW_RATE)
        duration *= 60 / max(self.speed, 60)
        began = time.monotonic()
        try:
            while (done := (time.monotonic() - began) / duration) < 1:
                v = start + (end - start) * done
                v = v / max(float(np.linalg.norm(v)), 1e-6)
                with self._lock:
                    self._mount["ra"] = math.degrees(math.atan2(v[1], v[0])) % 360
                    self._mount["dec"] = math.degrees(math.asin(np.clip(v[2], -1, 1)))
                self._wait(min(0.05, duration / 5), cancel)
            with self._lock:
                self._mount.update(ra=ra, dec=dec)
        finally:
            with self._lock:
                self._mount["slewing"] = False

    def slew(self, ra, dec, cancel):
        self._move(ra, dec, cancel)
        with self._lock:
            # `stop()` a pu passer juste avant : ne pas relancer le suivi derrière son dos
            self._mount["tracking"] = not cancel.is_set()

    def park(self, cancel):
        self.stop_tracking()
        self._move(0.0, 89.0, cancel)
        with self._lock:
            self._mount["parked"] = True

    def unpark(self, cancel):
        with self._lock:
            self._mount["parked"] = False

    def move_focus(self, position, cancel):
        with self._lock:
            self._focusing = True
        try:
            while self._focus != position:
                self._wait(0.02, cancel)
                with self._lock:
                    gap = position - self._focus
                    self._focus += max(-400, min(400, gap))
        finally:
            with self._lock:
                self._focusing = False

    def select_filter(self, index, cancel):
        if index != self._filter:
            self._wait(0.3 * 60 / max(self.speed, 60), cancel)
            with self._lock:
                self._filter = index

    def expose(self, seconds, cancel):
        began = time.monotonic()
        with self._lock:
            ra, dec, filt = self._mount["ra"], self._mount["dec"], FILTERS[self._filter]
            number, self._number = self._number, self._number + 1
            defocus = (self._focus - BEST_FOCUS) / 400
        data = render(ra, dec, filt, seconds, number, defocus)
        self._wait(max(0.0, seconds / self.speed - (time.monotonic() - began)), cancel)
        return Frame(data, {"INSTRUME": "AstroCraft Simulator", "TELESCOP": "AstroCraft Simulator",
                            "CCD-TEMP": -10.0, "GAIN": 1.0, "ROWORDER": "TOP-DOWN"})
