"""Fond du ciel irrégulier : une surface souple, ajustée partout sauf sur l'objet désigné.

Une lueur et une grande nébuleuse pâle se ressemblent trop pour qu'un calcul les sépare à coup
sûr. L'utilisateur pose donc un cercle sur son objet ; le ciel autour suffit à deviner la lueur
qui passe derrière. Surface : splines cubiques pénalisées (P-splines), les plus raides possible.
"""

from dataclasses import dataclass

import cv2
import numpy as np
from scipy.interpolate import BSpline

from .exact import hypot

PIECES = (6, 8)  # morceaux de la surface, petit et grand côté
STIFF = 0.3  # raideur : plus grand = plus lisse ; choisie sur huit séries réelles
BOXES = (20, 30)  # zones de mesure, petit et grand côté
# Réglés sur M16 (Hubble, sans lueur de ville) plus une lueur connue, puis contrôlés sur M51 (Webb)
CALM = 60  # « Auto » : part des zones, les moins détaillées, où le ciel est jugé calme
DOUBT = 0.3  # désaccord, en bruits d'un pixel, au-delà duquel la nébuleuse a pu être entamée


@dataclass
class Glow:
    weights: np.ndarray  # (lignes, colonnes) coefficients des splines
    spans: tuple  # étendue verticale et horizontale couverte

    def __call__(self, u: np.ndarray, v: np.ndarray) -> np.ndarray:
        rows, columns = (np.float32(_design(x, span, n - 3)) for x, span, n in
                         zip((v, u), self.spans, self.weights.shape, strict=True))
        return rows @ np.float32(self.weights) @ columns.T


def _design(x, span, pieces: int) -> np.ndarray:
    low, high = span
    step = (high - low) / pieces
    knots = low + step * np.arange(-3, pieces + 4)
    return BSpline.design_matrix(np.clip(x, low, high - 1e-9 * step), knots, 3).toarray()


def _penalty(rows: int, columns: int) -> np.ndarray:
    """Courbure de la surface."""
    second = [np.diff(np.eye(n), 2, axis=0) for n in (rows, columns)]
    first = [np.diff(np.eye(n), 1, axis=0) for n in (rows, columns)]
    a, b = (d.T @ d for d in second)
    c, d = (d.T @ d for d in first)
    return np.kron(a, np.eye(columns)) + np.kron(np.eye(rows), b) + np.kron(c, d)


def mad(a) -> float:
    return 1.4826 * float(np.median(np.abs(a - np.median(a)))) or 1e-9


def boxes(size: tuple[int, int], count=BOXES) -> list[tuple[slice, slice]]:
    """Zones de mesure d'une image, ligne par ligne, sans les vides."""
    (h, w), (ny, nx) = size, count
    found = [np.s_[i * h // ny : (i + 1) * h // ny, j * w // nx : (j + 1) * w // nx]
             for i in range(ny) for j in range(nx)]
    return [b for b in found if b[0].start < b[0].stop and b[1].start < b[1].stop]


def details(a: np.ndarray) -> tuple[np.ndarray, float]:
    """Détails de taille moyenne dans chaque zone, sans ceux que le bruit explique ; et le bruit.

    Une nébuleuse a des filaments et des bords ; la lueur du ciel n'en a pas.
    """
    # Autour de zéro, l'arrondi du lissage est plus petit : il ferait changer de camp une zone à la
    # limite du calme, donc le fond, d'un processeur à l'autre
    a = a - np.float32(np.median(a))
    soft = cv2.GaussianBlur(a, (0, 0), 3)
    band, grain = soft - cv2.GaussianBlur(soft, (0, 0), 12), a - cv2.GaussianBlur(a, (0, 0), 1.5)
    places = boxes(a.shape)
    wide, fine = (np.array([mad(x[b]) for b in places]) for x in (band, grain))
    share = np.percentile((wide / fine) ** 2, 10)  # ce que le bruit seul laisse dans la bande
    return np.sqrt(np.maximum(wide**2 - share * fine**2, 0)), float(np.median(fine))


def calm(found: np.ndarray, part: float) -> np.ndarray:
    return found <= np.percentile(found, part)


def suggest(found: list[np.ndarray], u: np.ndarray, v: np.ndarray) -> list[float]:
    """Cercle [x, y, rayon] autour de la région la plus riche en détails, tous filtres confondus."""
    ratio = abs((u[-1] - u[0]) / max(len(u) - 1, 1)) / max(
        abs((v[-1] - v[0]) / max(len(v) - 1, 1)), 1e-12)
    pu, pv = np.array([(np.median(u[xs]), np.median(v[ys]))
                       for ys, xs in boxes((len(v), len(u)))]).T
    rich = np.zeros(len(pu))
    for t in found:
        low, high = np.percentile(t, [50, 95])
        rich += np.clip((t - low) / max(high - low, 1e-12), 0, 1) / len(found)
    away = hypot(pu[:, None] - pu, (pv[:, None] - pv) * ratio)
    best, zone = -np.inf, None
    for n in range(15):
        r = (0.06 + 0.02 * n) * max(1.0, ratio)
        # Une zone sans détails coûte : le cercle s'arrête au bord de l'objet
        score = np.round((away <= 2 * r) @ (rich - 0.2), 9)
        i = int(np.argmax(score))
        if score[i] > best:
            best, zone = score[i], [(pu[i] + 1) / 2, (pv[i] + 1) / 2, min(r, 1.0)]
    return [round(float(x), 4) for x in zone]


def fit(a: np.ndarray, u: np.ndarray, v: np.ndarray, zones: list) -> Glow:
    """`u`, `v` : -1..1 sur l'image d'origine. `zones` : [x, y, rayon], en parts de l'image
    (le rayon, en part de la largeur)."""
    h, w = a.shape
    tall = h > w
    ny, nx = BOXES[::-1] if tall else BOXES
    pieces = PIECES[::-1] if tall else PIECES
    # Un pixel est carré : la même distance vaut plus en v qu'en u si l'image est large
    ratio = abs((u[-1] - u[0]) / max(w - 1, 1)) / max(abs((v[-1] - v[0]) / max(h - 1, 1)), 1e-12)
    points = []
    for i in range(ny):
        for j in range(nx):
            ys, xs = slice(i * h // ny, (i + 1) * h // ny), slice(j * w // nx, (j + 1) * w // nx)
            if a[ys, xs].size:
                points.append((np.median(u[xs]), np.median(v[ys]), np.percentile(a[ys, xs], 30)))
    pu, pv, z = np.array(points, float).T
    free = np.ones(len(z), bool)
    for x, y, r in zones:
        free &= hypot(pu - (2 * x - 1), (pv - (2 * y - 1)) * ratio) > 2 * r
    spans = (float(v[0]), float(v[-1])), (float(u[0]), float(u[-1]))
    shape = pieces[0] + 3, pieces[1] + 3
    if free.sum() < 12:  # tout est protégé : on n'enlève qu'une constante
        return Glow(np.full(shape, np.percentile(z, 20)), spans)
    rows, columns = (_design(p, span, n) for p, span, n in
                     zip((pv, pu), spans, pieces, strict=True))
    design = np.einsum("ni,nj->nij", rows, columns).reshape(len(z), -1)
    # Un soupçon de rappel : sous un grand cercle, la surface reste définie
    penalty = STIFF * _penalty(*shape) + 1e-9 * np.eye(design.shape[1])
    middle = np.median(z[free])
    ok = free
    for _ in range(12):
        k = np.linalg.solve(design[ok].T @ design[ok] + penalty, design[ok].T @ (z[ok] - middle))
        rest = z - middle - design @ k
        spread = mad(rest[ok])
        new = free & (rest < 3 * spread) & (rest > -5 * spread)  # autres objets, oubliés
        if new.sum() < max(12, 0.3 * free.sum()) or (new == ok).all():
            break
        ok = new
    return Glow(k.reshape(shape) + middle, spans)  # les splines somment à 1
