"""Où sont les cibles dans le ciel : hauteur, meilleure heure cette nuit, distance au Soleil.

Formules numpy approchées (quelques centièmes de degré) : bien assez pour choisir une cible
ou refuser un pointage dangereux, instantané, et sans aucun téléchargement.
"""

import functools
import json
import time
from datetime import datetime
from pathlib import Path

import numpy as np

MIN_ALTITUDE = 15.0  # sous cette hauteur : toits, arbres, brume ; le pointage est refusé
GOOD_ALTITUDE = 25.0  # hauteur à atteindre dans la nuit pour conseiller une cible
DARK = -12.0  # hauteur du Soleil sous laquelle le ciel est assez noir
STEP = 600  # pas du calcul de la nuit, en secondes
SIDEREAL = 1.00273790935  # tours du ciel par jour solaire


@functools.cache
def catalogue() -> dict[str, dict]:
    path = Path(__file__).with_name("targets.json")
    return {t["id"]: t for t in json.loads(path.read_text(encoding="utf-8"))}


def unit(ra, dec) -> np.ndarray:
    """Vecteur(s) unitaire(s) (..., 3) depuis des degrés."""
    ra, dec = np.radians(ra), np.radians(dec)
    return np.stack([np.cos(dec) * np.cos(ra), np.cos(dec) * np.sin(ra), np.sin(dec)], axis=-1)


def separation(ra1, dec1, ra2, dec2) -> float:
    """Distance angulaire en degrés ; atan2 reste précis aux très petits angles."""
    a, b = unit(ra1, dec1), unit(ra2, dec2)
    return float(np.degrees(np.arctan2(np.linalg.norm(np.cross(a, b)), np.dot(a, b))))


def _days(t):
    """Jours depuis J2000.0 (temps Unix en entrée)."""
    return np.asarray(t, dtype=float) / 86400 - 10957.5


def _precession(t: float) -> np.ndarray:
    """Matrice J2000 -> équinoxe de la date (IAU 1976)."""
    c = float(_days(t)) / 36525
    zeta, z, theta = np.radians(
        np.array([2306.2181 * c + 0.30188 * c * c, 2306.2181 * c + 1.09468 * c * c,
                  2004.3109 * c - 0.42665 * c * c]) / 3600)

    def rz(a):
        return np.array([[np.cos(a), np.sin(a), 0], [-np.sin(a), np.cos(a), 0], [0, 0, 1]])

    ry = np.array([[np.cos(theta), 0, -np.sin(theta)], [0, 1, 0],
                   [np.sin(theta), 0, np.cos(theta)]])
    return rz(-z) @ ry @ rz(-zeta)


def sidereal(t, longitude: float):
    """Temps sidéral local en degrés (longitude positive vers l'est)."""
    return (280.46061837 + 360.98564736629 * _days(t) + longitude) % 360


def _sun_vector(t) -> np.ndarray:
    """Direction du Soleil, équinoxe de la date (précision 0,01°)."""
    d = _days(t)
    g = np.radians(357.529 + 0.98560028 * d)
    lon = np.radians(280.459 + 0.98564736 * d + 1.915 * np.sin(g) + 0.020 * np.sin(2 * g))
    tilt = np.radians(23.439 - 0.00000036 * d)
    return np.stack([np.cos(lon), np.cos(tilt) * np.sin(lon), np.sin(tilt) * np.sin(lon)], axis=-1)


def _altitude(v: np.ndarray, t, latitude: float, longitude: float):
    lst, lat = np.radians(sidereal(t, longitude)), np.radians(latitude)
    toward = v[..., 0] * np.cos(lst) + v[..., 1] * np.sin(lst)  # cos(dec)·cos(angle horaire)
    return np.degrees(np.arcsin(np.clip(
        np.sin(lat) * v[..., 2] + np.cos(lat) * toward, -1, 1)))


def altaz(ra: float, dec: float, t: float, latitude: float, longitude: float):
    """(hauteur, azimut) en degrés ; azimut compté du nord vers l'est."""
    v = _precession(t) @ unit(ra, dec)
    lst, lat = np.radians(sidereal(t, longitude)), np.radians(latitude)
    toward = v[0] * np.cos(lst) + v[1] * np.sin(lst)
    west = v[0] * np.sin(lst) - v[1] * np.cos(lst)
    azimuth = np.degrees(np.arctan2(-west, np.cos(lat) * v[2] - np.sin(lat) * toward)) % 360
    return float(_altitude(v, t, latitude, longitude)), float(azimuth)


def hour_angle(ra: float, dec: float, t: float, longitude: float) -> float:
    """Heures depuis le passage au méridien, de -12 à +12 (positif = déjà passé)."""
    v = _precession(t) @ unit(ra, dec)
    return float((sidereal(t, longitude) - np.degrees(np.arctan2(v[1], v[0])) + 180) % 360
                 - 180) / 15


def sun_separation(ra: float, dec: float, t: float) -> float:
    a, b = _precession(t) @ unit(ra, dec), _sun_vector(t)
    return float(np.degrees(np.arccos(np.clip(a @ b, -1, 1))))


def sun_altitude(t, latitude: float, longitude: float):
    return _altitude(_sun_vector(t), t, latitude, longitude)


def sun_on_path(ra1: float, dec1: float, ra2: float, dec2: float, t: float) -> float:
    """Plus petite distance au Soleil pendant un pointage, en degrés.

    On ne sait pas quel chemin prendra la monture : on regarde l'arc le plus court et celui de
    deux moteurs (ascension droite, déclinaison) partant ensemble à la même vitesse. Si le tube
    est déjà près du Soleil, le début du trajet ne compte pas tant qu'il s'en éloigne.
    """
    a, b = unit(ra1, dec1), unit(ra2, dec2)
    k = np.linspace(0, 1, 181)
    arc = a + (b - a) * k[:, None]
    length = np.linalg.norm(arc, axis=1, keepdims=True)
    arc = arc / np.where(length > 1e-6, length, 1)
    across, up = (ra2 - ra1 + 180) % 360 - 180, dec2 - dec1
    travel = k * max(abs(across), abs(up))
    motors = unit(ra1 + np.copysign(np.minimum(travel, abs(across)), across),
                  dec1 + np.copysign(np.minimum(travel, abs(up)), up))
    sun = _precession(t).T @ _sun_vector(t)
    nearest = 180.0
    for path in (arc, motors):
        distance = np.degrees(np.arccos(np.clip(path @ sun, -1, 1)))
        closer = np.flatnonzero(np.diff(distance) < 0)  # premier rapprochement
        nearest = min(nearest, float(distance[closer[0] :].min()) if len(closer) else 180.0)
    return nearest


def tonight(t: float, latitude: float, longitude: float) -> np.ndarray:
    """Instants noirs de la nuit en cours, sinon de la prochaine ; vide s'il ne fait pas noir."""
    times = t + np.arange(0, 86400 + STEP, STEP)
    dark = sun_altitude(times, latitude, longitude) < DARK
    if not dark.any():
        return times[:0]
    first = int(np.argmax(dark))
    rest = dark[first:]
    length = len(rest) if rest.all() else int(np.argmin(rest))
    return times[first : first + length]


def targets(latitude: float | None, longitude: float | None, t: float | None = None) -> list[dict]:
    """Catalogue avec hauteur actuelle et meilleure heure (heure de l'ordinateur)."""
    t = time.time() if t is None else t
    items = [dict(c) for c in catalogue().values()]
    if latitude is None or longitude is None:
        for c in items:
            c.update(altitude=None, best=None, best_altitude=None, visible=None)
        return sorted(items, key=lambda c: c["difficulty"])
    v = unit([c["ra"] for c in items], [c["dec"] for c in items]) @ _precession(t).T
    now = _altitude(v, t, latitude, longitude)
    night = tonight(t, latitude, longitude)
    curve = _altitude(v[:, None], night, latitude, longitude) if len(night) else None
    for i, c in enumerate(items):
        c.update(altitude=round(float(now[i]), 1), best=None, best_altitude=None, visible=False)
        if curve is not None:
            k = int(np.argmax(curve[i]))
            high = float(curve[i, k])
            c["best_altitude"] = round(high, 1)
            c["visible"] = high >= GOOD_ALTITUDE
            if high >= MIN_ALTITUDE:
                c["best"] = datetime.fromtimestamp(float(night[k])).strftime("%H:%M")

    # Haut dans le ciel, mais une cible facile passe devant une autre à peine plus haute
    def rank(c):
        return (not c["visible"], 12 * c["difficulty"] - (c["best_altitude"] or 0))

    return sorted(items, key=rank)
