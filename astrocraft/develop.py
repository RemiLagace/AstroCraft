"""Étape « Embellir » : une chaîne de petites étapes, chacune en cache.

    cadrage ► gradient ► palette ► lumière ► bruit ► détails ► couleurs ► contraste ► étoiles

Chaque étape a deux parties : `measure`, des mesures globales prises sur l'aperçu, et
`apply`, qui transforme l'image. L'aperçu, la loupe 1:1 et l'export utilisent les mêmes
mesures et le même `apply` : ce que l'utilisateur voit est ce qu'il obtient.

L'angle et le cadre choisis par l'utilisateur s'appliquent tout à la fin (classe View) : les
changer ne recalcule rien et ne modifie pas les couleurs.

Déplacer un curseur ne recalcule que son étape et les suivantes. La nébuleuse et les étoiles
suivent des chemins séparés (voir stars.py) et ne se rejoignent qu'à la fin.
"""

import json
import os
import re
import threading
import time
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass

import cv2
import numpy as np
import tifffile

from . import glow
from .errors import UserError
from .fitsio import FitsImage
from .project import Project
from .stars import pixel_noise

VERSION = 10
PREVIEW = 1600  # plus grand côté de l'aperçu
OVERLAP = 96  # recouvrement des tuiles : plus que la portée du plus grand filtre
REACH = 24  # portée de `star_light`
PACKETS = (0.06, 0.22)  # aperçu : parts des pixels les plus vifs, étirées séparément
LAYERS = 5  # détails de 1, 2, 4, 8 et 16 px

# palette -> filtres requis ; l'ordre est celui des préférences automatiques.
# Les noms de trois lettres se lisent rouge-vert-bleu : SHO = SII rouge, Ha vert, OIII bleu.
SHO3 = ("SII", "Ha", "OIII")
DUO_SOURCES = ("RGB.r", "RGB.g", "RGB.b")
PALETTES = {
    "SHO": SHO3,  # Hubble
    "GOLD": SHO3,  # Hubble, vert ramené vers le doré
    "FORAXX": SHO3,  # mélange dynamique : l'OIII décide, pixel par pixel
    "BLUEGOLD": SHO3,  # bleu et orange francs : un gaz est retiré des couleurs de l'autre
    "HSO": SHO3,
    "HOS": SHO3,  # Canada-France-Hawaï
    "OHS": SHO3,
    "NATURAL": SHO3,  # proche des vraies couleurs : Ha et SII rouges, OIII bleu-vert
    "HOO": ("Ha", "OIII"),
    "HALRGB": ("L", "R", "G", "B", "Ha"),
    "LRGB": ("L", "R", "G", "B"),
    "HARGB": ("R", "G", "B", "Ha"),
    "RGB3": ("R", "G", "B"),
    "RGB": ("RGB",),
    "DUO": ("RGB",),  # caméra couleur derrière un filtre à deux bandes Ha + OIII
}
# Palette « Bleu et orange » : parts de SII, Ha et OIII dans le rouge, le vert et le bleu
HYDROGEN = (1, 0, 0.1)  # Ha ajouté aux vraies couleurs : rouge, et un peu de bleu (raie Hb)
BLUEGOLD = ((2.8, 0.95, -1.65), (-0.05, 0.95, 0.25), (-1.9, 0.45, 2.6))
BROAD = {"HALRGB", "LRGB", "HARGB", "RGB3", "RGB"}

# étape -> réglages {nom: (min, max, défaut)}
PARAMS = {
    "crop": {"autocrop": (0, 1, 1), "mirror": (0, 1, 0), "angle": (-180, 180, 0),
             "crop_left": (0, 45, 0),
             "crop_right": (0, 45, 0), "crop_top": (0, 45, 0), "crop_bottom": (0, 45, 0)},
    "gradient": {"gradient": (0, 5, 5), "zones": None},  # 4 : sur mesure, 5 : auto (glow.py)
    "palette": {"palette": None, "mix": None, "base": None},
    "light": {"brightness": (0, 100, 50)},
    "denoise": {"denoise": (0, 100, 50)},
    "detail": {"detail": (0, 100, 35)},
    "colour": {"saturation": (0, 100, 55), "degreen": (0, 100, 70),
               "red": (-50, 50, 0), "green": (-50, 50, 0), "blue": (-50, 50, 0),
               "vivid": None},  # saturation par couleur, avec la palette CUSTOM
    "tone": {"contrast": (0, 100, 35)},
    "stars": {"stars": (0, 100, 70), "starcolour": (0, 100, 40)},
}
# Couleurs dont la saturation se règle à part, et leur place sur le cercle des teintes (degrés)
HUES = {"red": 0, "orange": 30, "yellow": 60, "green": 120, "cyan": 180, "blue": 240,
        "magenta": 300}
STEPS = list(PARAMS)
HEAVY = ("stack", "optics", "starless")  # étapes lourdes, visibles elles aussi
CUSTOM_SKY, AUTO_SKY = 4, 5  # valeurs de « gradient » qui ne sont pas un degré
GLOW = "glow"  # vue de la lueur enlevée par « gradient »
CAN_SKIP = {"gradient", "denoise", "detail", "colour", "tone", "stars"}
STYLES = {
    "natural": {"brightness": 50, "contrast": 35, "saturation": 55, "detail": 35, "denoise": 50,
                "stars": 70},
    "vivid": {"brightness": 60, "contrast": 60, "saturation": 78, "detail": 55, "denoise": 55,
              "stars": 55},
    "soft": {"brightness": 48, "contrast": 12, "saturation": 42, "detail": 8, "denoise": 80,
             "stars": 45},
    "starless": {"brightness": 58, "contrast": 50, "saturation": 68, "detail": 45, "denoise": 60,
                 "stars": 0},
}


def available_palettes(filters: set[str]) -> list[str]:
    found = [p for p, need in PALETTES.items() if set(need) <= filters]
    # Une seule pile en noir et blanc : la teinter au hasard n'aurait pas de sens
    return [*found, "CUSTOM", "MONO"] if found or len(filters) > 1 else ["MONO", "CUSTOM"]


HUBBLE_INFRARED = {"F098M", "F105W", "F110W", "F125W", "F127M", "F139M",
                   "F140W", "F153M", "F160W"}


def wavelength(name: str) -> float:
    """Rang d'un filtre du bleu vers le rouge, lu dans son nom pour ceux des télescopes spatiaux."""
    order = {"B": 445, "OIII": 501, "G": 540, "L": 550, "R": 640, "Ha": 656, "SII": 672}
    if name in order:
        return order[name]
    found = re.fullmatch(r"F(\d{3,4})[A-Z]*", name)
    if not found:
        return 600
    # Hubble compte en nanomètres, sauf dans l'infrarouge où il compte par dizaines
    return float(found[1]) * (10 if name in HUBBLE_INFRARED else 1)


def stack_names(filters) -> set[str]:
    """Piles séparées : une caméra couleur en donne trois."""
    return {s for f in filters for s in (DUO_SOURCES if f == "RGB" else (f,))}


def start_mix(names: list[str]) -> dict[str, list[float]]:
    """Mélange de départ : les plus grandes longueurs d'onde en rouge, les plus courtes en bleu."""
    for order in (("R", "G", "B"), SHO3, DUO_SOURCES):
        if set(order) <= set(names):
            return {n: [float(i == c) for c in range(3)] for i, n in enumerate(order)}
    if not names:
        return {}
    ranked = sorted(names, key=wavelength, reverse=True)
    place = np.linspace(0, 2, len(ranked)) if len(ranked) > 1 else np.array([1.0])
    parts = np.maximum(1 - np.abs(place[:, None] - np.arange(3)), 0)
    if len(ranked) == 2:  # deux filtres : le vert se partage
        parts[:, 1] = 0.5
    parts /= np.maximum(parts.sum(axis=0), 1e-9)
    return {n: [round(float(v), 2) for v in p] for n, p in zip(ranked, parts, strict=True)}


def palette_mix(palette: str, names: list[str]) -> dict[str, list[float]]:
    """Parts de chaque pile dans une palette, pour en faire le départ d'un mélange.

    Exactes pour les palettes simples. Les autres (calcul pixel par pixel, luminance) n'ont pas
    d'équivalent exact : `Light.compose` part de leur vrai rendu et n'ajoute que les écarts.
    """
    known = {
        "HOO": {"Ha": [1, 0.2, 0], "OIII": [0, 0.8, 1]},
        "GOLD": {"SII": [0.3, 0.2, 0], "Ha": [0.7, 0.6, 0], "OIII": [0, 0.2, 1]},
        "FORAXX": {"SII": [0.5, 0, 0], "Ha": [0.5, 0.5, 0], "OIII": [0, 0.5, 1]},
        "NATURAL": {"SII": [0.25, 0, 0], "Ha": [0.75, 0.05, 0.1], "OIII": [0, 0.85, 0.9]},
        "BLUEGOLD": {n: [row[i] for row in BLUEGOLD] for i, n in enumerate(SHO3)},
        "RGB": {n: [float(i == c) for c in range(3)] for i, n in enumerate(DUO_SOURCES)},
        "DUO": {"RGB.r": [1, 0.2, 0], "RGB.g": [0, 0.4, 0.5], "RGB.b": [0, 0.4, 0.5]},
    }.get(palette)
    if known is None and palette in ("SHO", "HSO", "HOS", "OHS"):
        order = [{"S": "SII", "H": "Ha", "O": "OIII"}[c] for c in palette]
        known = {n: [float(o == n) for o in order] for n in SHO3}
    if known is None and palette in BROAD:
        known = {n: [float(n == c) for c in "RGB"] for n in "RGB"}
        if "Ha" in PALETTES[palette]:
            known["Ha"] = HYDROGEN
    if palette == "MONO" and names:
        known = {Palette.names({"palette": "MONO"}, names)[0]: (1, 1, 1)}
    if known is None:
        return start_mix(names)
    return {n: [float(v) for v in known.get(n, (0, 0, 0))] for n in names}


def as_number(value, default: float) -> float:
    try:
        value = float(value)
    except (TypeError, ValueError, OverflowError):
        return float(default)
    return value if np.isfinite(value) else float(default)


def clean_mix(mix) -> dict | None:
    """Mélange personnalisé : {pile: [part de rouge, de vert, de bleu]}, parts de -4 à 4."""
    if not isinstance(mix, dict):
        return None
    out = {}
    for name, parts in list(mix.items())[:12]:
        if isinstance(parts, list) and len(parts) == 3:
            out[str(name)[:12]] = [min(max(as_number(v, 0), -4.0), 4.0) for v in parts]
    return out or None


def clean_vivid(vivid) -> dict[str, float]:
    """Saturation par couleur : {couleur: -100..100}, sans les couleurs laissées à zéro."""
    if not isinstance(vivid, dict):
        return {}
    found = {h: min(max(as_number(vivid.get(h), 0), -100.0), 100.0) for h in HUES}
    return {h: v for h, v in found.items() if v}


def clean_zones(zones) -> list[list[float]]:
    """Cercles protégés [x, y, rayon], en parts de l'image d'origine."""
    out = []
    for zone in zones[:12] if isinstance(zones, list) else []:
        if isinstance(zone, list) and len(zone) == 3:
            x, y, r = (as_number(v, -1) for v in zone)
            if 0 <= x <= 1 and 0 <= y <= 1 and r > 0:
                out.append([round(x, 4), round(y, 4), round(min(max(r, 0.01), 1.0), 4)])
    return out


def sanitize(recipe: dict) -> dict:
    """Recette complète et valide, quelle que soit l'entrée."""
    out = {}
    for params in PARAMS.values():
        for key, limits in params.items():
            if limits is None:
                continue
            value = as_number(recipe.get(key), limits[2])
            if key == "angle" and not -180 <= value <= 180:
                value = (value + 180) % 360 - 180
            out[key] = min(max(value, limits[0]), limits[1])
    for key in ("gradient", "autocrop", "mirror"):
        out[key] = int(out[key])
    out["palette"] = str(recipe["palette"])[:12] if recipe.get("palette") else None
    out["mix"] = clean_mix(recipe.get("mix"))
    out["base"] = recipe["base"] if recipe.get("base") in list(PALETTES) else None
    out["vivid"] = clean_vivid(recipe.get("vivid"))
    out["zones"] = clean_zones(recipe.get("zones"))
    off = recipe.get("off") if isinstance(recipe.get("off"), list) else []
    out["off"] = [s for s in STEPS if s in off and s in CAN_SKIP]
    out["optics"] = min(max(as_number(recipe.get("optics"), 50.0), 0.0), 100.0)
    return out


# --------------------------------------------------------------- outils

def mad(a) -> float:
    return 1.4826 * float(np.median(np.abs(a - np.median(a)))) or 1e-9


def poly(u, v, degree):
    return [u**i * v**j for i in range(degree + 1) for j in range(degree + 1 - i)]


def surface(k, degree, u, v) -> np.ndarray:
    u, v = np.asarray(u, np.float32), np.asarray(v, np.float32)[:, None]
    out = np.zeros((len(v), len(u)), np.float32)
    n = 0
    for i in range(degree + 1):
        for j in range(degree + 1 - i):
            out += np.float32(k[n]) * (u**i)[None] * v**j
            n += 1
    return out


def fit_background(a: np.ndarray, u: np.ndarray, v: np.ndarray, degree: int,
                   among: np.ndarray | None = None) -> np.ndarray:
    """Coefficients d'un fond lisse, ajusté sur les zones les plus sombres de l'image.

    `among` : zones permises ; toutes par défaut.
    """
    h, w = a.shape
    ny, nx = 20, 30
    pts = []
    for i in range(ny):
        for j in range(nx):
            ys, xs = slice(i * h // ny, (i + 1) * h // ny), slice(j * w // nx, (j + 1) * w // nx)
            box = a[ys, xs]
            if box.size:
                pts.append((np.median(u[xs]), np.median(v[ys]), np.percentile(box, 30)))
    pu, pv, z = np.array(pts, float).T
    terms = np.stack(poly(pu, pv, degree))
    ok = among = np.ones(len(z), bool) if among is None else among
    k = np.zeros(len(terms))
    for _ in range(8):
        k = np.linalg.lstsq(terms[:, ok].T, z[ok], rcond=None)[0]
        rest = z - k @ terms
        # Rejet dissymétrique : ce qui dépasse du fond est de la nébuleuse, pas du gradient
        spread = mad(rest[ok])
        new = among & (rest < 1.0 * spread) & (rest > -3.5 * spread)
        if new.sum() < 4 * len(terms) or (new == ok).all():
            break
        ok = new
    return k


@dataclass
class AutoSky:
    """Fond suivi sur le ciel calme seulement : la nébuleuse, pleine de détails, ne l'attire pas."""
    k: np.ndarray
    details: np.ndarray
    doubt: float  # désaccord entre deux idées du ciel calme, en bruits d'un pixel


def fit_auto(a: np.ndarray, u: np.ndarray, v: np.ndarray) -> AutoSky:
    found, noise = glow.details(a)
    k, strict, large = (fit_background(a, u, v, 3, glow.calm(found, part))
                        for part in (glow.CALM, glow.CALM - 20, glow.CALM + 20))
    # Le vrai fond ne dépend pas des zones choisies. S'il en dépend, la nébuleuse est partout.
    places = np.linspace(u[0], u[-1], 30), np.linspace(v[0], v[-1], 20)
    return AutoSky(k, found, float(surface(strict - large, 3, *places).std()) / noise)


def midtone(level: float, target: float) -> float:
    level = min(max(level, 1e-6), 0.999)
    return level * (target - 1) / (2 * target * level - target - level)


def stretch(x, m):
    """Courbe des tons moyens."""
    x = np.clip(x, 0, 1)
    return (m - 1) * x / ((2 * m - 1) * x - m)


def stretch_fine(x, calm, m):
    """Courbe appliquée au ciel lissé ; le détail fin s'y ajoute selon la pente locale.

    Appliquée pixel par pixel, elle creuserait le bruit du côté sombre : des points noirs que la
    réduction du bruit prendrait ensuite pour du détail.
    """
    at = np.clip(calm, 0, 1)
    return stretch(at, m) + (x - calm) * m * (1 - m) / ((2 * m - 1) * at - m) ** 2


def smoothstep(x, low, high):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


B3 = np.array([1, 4, 6, 4, 1], np.float32) / 16


def wavelet(a: np.ndarray) -> tuple[list[np.ndarray], np.ndarray]:
    layers, current = [], a
    for j in range(LAYERS):
        kernel = np.zeros(4 * 2**j + 1, np.float32)
        kernel[:: 2**j] = B3
        smooth = cv2.sepFilter2D(current, -1, kernel, kernel, borderType=cv2.BORDER_REFLECT_101)
        layers.append(current - smooth)
        current = smooth
    return layers, current


def ramp(x: np.ndarray, low: float, high: float) -> np.ndarray:
    """`smoothstep`, écrit à la place de `x`."""
    x -= np.float32(low)
    x *= np.float32(1 / (high - low))
    np.clip(x, 0, 1, out=x)
    rest = 3 - 2 * x
    x *= x
    x *= rest
    return x


def star_light(sky: np.ndarray, full: np.ndarray, noise: float) -> np.ndarray:
    """Lumière des étoiles sans le grain : seul ce qui dépasse du bruit compte.

    Chaque pixel dépend de ses voisins jusqu'à REACH. Calculs faits sur place : de grands tableaux
    provisoires feraient attendre les fils les uns après les autres.
    """
    def size(a):
        a = cv2.GaussianBlur(a, (0, 0), 0.9)
        return np.abs(a, out=a)

    light = full - sky
    sure = ramp(cv2.GaussianBlur(light, (0, 0), 0.9), 0.8 * noise, 3.0 * noise)
    # Un halo est pâle mais étendu : vu plus large, il sort du bruit et s'éteint en douceur
    wide = ramp(cv2.GaussianBlur(light, (0, 0), 4.0), 0.15 * noise, 1.5 * noise)
    np.maximum(sure, wide, out=sure)
    # Dans les halos, le grain se verrait autour de l'étoile une fois celui du ciel adouci : la
    # lumière n'y garde que les détails qui dépassent nettement du bruit
    soft = cv2.medianBlur(light, 5)  # une médiane : un flou ferait déborder le cœur en anneau
    smooth = cv2.GaussianBlur(soft, (0, 0), 3.0)
    soft -= smooth
    soft *= ramp(size(soft), 0.6 * noise, 1.8 * noise)
    smooth += soft
    light -= smooth
    light *= ramp(size(light), 2 * noise, 6 * noise)
    light += smooth
    light *= sure
    return light


def only_stars(sky: np.ndarray, full: np.ndarray, noise: float) -> np.ndarray:
    """Image complète sans le grain."""
    return sky + star_light(sky, full, noise)


def shares(step: int) -> list[int]:
    """Taille des paquets de pixels d'origine d'un pixel d'aperçu, du plus vif au reste."""
    sizes, left = [], step * step
    for part in PACKETS:
        if left > 1:
            sizes.append(max(1, round(part * step * step)))
            left -= sizes[-1]
    return [*sizes, left]


def packets(light: np.ndarray, step: int) -> list[np.ndarray]:
    """Lumière des étoiles réduite : une image par paquet, moyenne de ses pixels d'origine."""
    h, w = light.shape[0] // step, light.shape[1] // step
    blocks = light[: h * step, : w * step].reshape(h, step, w, step).swapaxes(1, 2)
    blocks = np.sort(blocks.reshape(h, w, step * step), axis=2)
    out, end = [], step * step
    for size in shares(step):
        out.append(blocks[..., end - size : end].mean(axis=2))
        end -= size
    return out


def dark_border(profile: np.ndarray, level: float) -> tuple[int, int]:
    """Largeur du bord sombre au début et à la fin d'un profil d'éclat.

    Un bord abîmé perd d'un coup une bonne part de sa lumière ; un dégradé du ciel ou une
    nébuleuse sombre varie en douceur, et ce ciel-là se garde.
    """
    n = len(profile)
    edge = n // 5

    def width(p):
        # Le dégradé mesuré juste à l'intérieur, prolongé jusqu'au bord
        where = np.arange(n // 8, n // 4)
        inner = p[where]
        slope, start = np.polyfit(where, inner, 1)
        usual = start + slope * np.arange(edge)
        spread = mad(inner - start - slope * where)
        bright = np.flatnonzero(p[:edge] >= usual - max(0.08 * abs(level), 4 * spread))
        return int(bright[0]) if len(bright) else edge

    return width(profile), width(profile[::-1])


# --------------------------------------------------------------- étapes

@dataclass
class Area:
    """Zone rendue, en pixels de la grille de travail ; `step` = pixels d'origine par pixel."""
    y0: int
    y1: int
    x0: int
    x1: int
    step: int
    width: int
    height: int

    def uv(self):
        return (2 * (np.arange(self.x0, self.x1) + 0.5) * self.step / self.width - 1,
                2 * (np.arange(self.y0, self.y1) + 0.5) * self.step / self.height - 1)


@dataclass
class View:
    """Cadre de sortie : rectangle tourné, placé dans la zone utile de l'image.

    Coordonnées continues (le pixel i couvre [i, i + 1]) ; angle positif = sens horaire.
    Le miroir (gauche-droite) vient en premier, puis la rotation, puis le cadre.
    """
    centre: tuple[float, float]
    angle: float  # degrés
    left: float  # coin du cadre, dans le repère tourné centré sur `centre`
    top: float
    width: int
    height: int
    mirror: bool = False

    @classmethod
    def build(cls, r, box) -> "View":
        y0, y1, x0, x1 = box
        w, h = x1 - x0, y1 - y0
        quarter = round(r["angle"] / 90)
        tilt = np.radians(r["angle"] - 90 * quarter)  # -45..45 degrés
        c, s = float(np.cos(tilt)), float(abs(np.sin(tilt)))
        # Plus grand rectangle de même format sans coin vide
        k = min(w / (w * c + h * s), h / (w * s + h * c))
        w, h = w * k, h * k
        if quarter % 2:
            w, h = h, w
        w, h = int(w + 1e-6), int(h + 1e-6)
        left, right = round(w * r["crop_left"] / 100), round(w * r["crop_right"] / 100)
        top, bottom = round(h * r["crop_top"] / 100), round(h * r["crop_bottom"] / 100)
        return cls(((x0 + x1) / 2, (y0 + y1) / 2), r["angle"], left - w / 2, top - h / 2,
                   max(16, w - left - right), max(16, h - top - bottom), bool(r["mirror"]))

    def matrix(self) -> np.ndarray:
        """Sortie -> source, en coordonnées continues (2x3)."""
        a = np.radians(self.angle)
        c, s = np.round([np.cos(a), np.sin(a)], 12)
        turn = np.array([[c, s], [-s, c]])
        if self.mirror:
            turn[0] *= -1
        shift = turn @ [self.left, self.top] + np.array(self.centre)
        return np.column_stack([turn, shift])


# Entre les étapes circule un dictionnaire. Avant « lumière » : {pile: (sans étoiles, complet)}
# en linéaire. Après : {"sky": image RVB sans étoiles, "stars": [couches d'étoiles RVB]}.
#
# Éclaircir une moyenne donne plus que la moyenne des pixels éclaircis : réduites d'abord, les
# petites étoiles seraient bien plus blanches dans l'aperçu qu'à l'export. L'aperçu réduit ajoute
# donc à chaque pile une image complète par paquet de pixels (voir `packets`) :
# {pile: (sans étoiles, complet, *paquets)}. Chacune a sa couche d'étoiles, et `Stars` en fait la
# moyenne. Les mesures ne lisent que `complet`.

class Gradient:
    @staticmethod
    def measure(x, r, area):
        u, v = area.uv()
        degree = r["gradient"]
        if degree == CUSTOM_SKY:
            return {name: glow.fit(planes[0], u, v, r["zones"]) for name, planes in x.items()}
        if degree == AUTO_SKY:
            return {name: fit_auto(planes[0], u, v) for name, planes in x.items()}
        return {name: fit_background(planes[0], u, v, degree) for name, planes in x.items()}

    @staticmethod
    def apply(x, r, stats, area):
        u, v = area.uv()
        out = {}
        for name, planes in x.items():
            sky = stats[name](u, v) if r["gradient"] == CUSTOM_SKY else \
                surface(stats[name].k, 3, u, v) if r["gradient"] == AUTO_SKY else \
                surface(stats[name], r["gradient"], u, v)
            out[name] = tuple(p - sky for p in planes)
        return out


def model(r) -> str:
    """Palette dont on suit les calculs : pour un mélange, celle dont il est parti."""
    return r["base"] if r["palette"] == "CUSTOM" and r["base"] else r["palette"]


class Palette:
    @staticmethod
    def names(r, available):
        palette = r["palette"]
        if palette == "CUSTOM" and r["base"]:
            own = Palette.names({"palette": r["base"]}, available)
            return own + [n for n in available if n not in own and any(r["mix"].get(n, ()))]
        if palette in ("RGB", "DUO"):
            return list(DUO_SOURCES)
        if palette == "MONO":
            return [next(f for f in ("L", "Ha", "RGB.g", *available) if f in available)]
        if palette == "CUSTOM":
            # Une pile à zéro partout ne compte pas, pas même dans les mesures de lumière
            return [n for n in available if any(r["mix"].get(n, ()))] or \
                [n for n in available if n in r["mix"]]
        return list(PALETTES[palette])

    @classmethod
    def measure(cls, x, r, area):
        names = cls.names(r, x)
        units = {}
        if model(r) not in BROAD:
            # Chaque gaz est ramené au même éclat, mesuré sur la nébuleuse sans les étoiles
            for n in names:
                calm = cv2.medianBlur(x[n][0], 5)
                noise = mad(x[n][0] - calm)
                units[n] = max(float(np.percentile(calm, 99.5)), 6 * noise, 1e-9)
            strongest = max(units.values())
            for n in names:  # un filtre presque vide ne doit pas devenir du bruit coloré
                units[n] = max(units[n], strongest / 10)
        else:
            # Couleurs naturelles : en moyenne, les étoiles brillantes sont blanches
            colours = [n for n in names if n in ("R", "G", "B", *DUO_SOURCES)]
            total = sum(x[n][1] - x[n][0] for n in colours)
            bright = total >= np.percentile(total, 99.5)
            for n in names:
                units[n] = max(float((x[n][1] - x[n][0])[bright].mean()), 1e-9)
            # Même échelle générale que la bande étroite : l'objet vers 1
            scale = max(float(np.percentile(x[n][0] / units[n], 99.5)) for n in colours)
            for n in names:
                units[n] *= max(scale, 1e-6)
            if "Ha" in names and "R" in names:
                units["Ha"], units["added"] = cls.hydrogen(x, units["R"], bright)
        return units

    @staticmethod
    def hydrogen(x, red_unit: float, bright) -> tuple[float, float]:
        """Échelle du Ha où les étoiles valent autant que dans le rouge, et part à ajouter.

        Le filtre Ha laisse aussi passer la lumière ordinaire des étoiles et des galaxies (le
        continuum). À cette échelle, « Ha - R » l'annule et ne garde que l'hydrogène.
        """
        red, ha = (x[n][1] - x[n][0] for n in ("R", "Ha"))
        clear = bright & (red < 0.5 * red.max()) & (red > 0) & (ha > 0)  # sans les saturées
        ratio = float(np.median(ha[clear] / red[clear])) if clear.sum() > 20 else \
            float(ha[bright].mean() / max(red[bright].mean(), 1e-9))
        unit = max(red_unit * ratio, 1e-9)
        pure = cv2.medianBlur(x["Ha"][0] / np.float32(unit) - x["R"][0] / np.float32(red_unit), 5)
        # L'hydrogène le plus vif atteint 0,6 fois l'éclat de l'objet, sans jamais le noyer
        return unit, min(1.0, 0.6 / max(float(np.percentile(pure, 99.5)), 1e-6))

    @classmethod
    def apply(cls, x, r, stats, area):
        out = {n: tuple(p / np.float32(stats[n]) for p in x[n]) for n in cls.names(r, x)}
        if "added" in stats:
            # Ajouté avant l'étirement, et pris dans l'image sans étoiles : elles ne rougissent pas
            ha = out.pop("Ha")[0]
            pure = np.float32(stats["added"]) * (ha - out["R"][0])
            parts = r["mix"]["Ha"] if r["palette"] == "CUSTOM" else HYDROGEN
            for n, part in zip("RGB", parts, strict=True):
                if part:
                    out[n] = tuple(p + np.float32(part) * pure for p in out[n])
        return out


def sky_target(r) -> float:
    """Éclat donné au ciel par l'étirement."""
    return 0.05 + 0.22 * r["brightness"] / 100


SOFT = 3.0  # lissage du ciel sous les étoiles, en pixels d'origine


class Light:
    @staticmethod
    def measure(x, r, area):
        target = sky_target(r)
        limits = {}
        for n, (sky, *_) in x.items():
            med = float(np.median(sky))
            low = sky[sky <= med]  # le bruit se lit du côté sombre, sans la nébuleuse
            sigma = 1.4826 * float(np.median(med - low)) or 1e-6
            limits[n] = (med - 2.8 * sigma, float(np.percentile(sky, 99.95)), med)
        # Marge au-dessus du plus brillant de l'objet : son cœur garde du détail
        white = max(2.5 * max(w for _, w, _ in limits.values()), 2.0)
        return {n: (b, white, midtone((med - b) / (white - b), target))
                for n, (b, _, med) in limits.items()}

    @staticmethod
    def compose(p: dict, r, gain=None):
        """Piles étirées -> (image rouge, vert, bleu ; rapport luminance / couleur).

        Les valeurs sous zéro sont gardées jusqu'à la réduction du bruit : les couper ici ne
        laisserait que la moitié positive du grain, qui teinterait le ciel en pleine taille.
        """
        palette = model(r)
        if palette == "MONO":
            return np.minimum(np.dstack([*p.values()] * 3), 1), None
        if palette == "CUSTOM":
            out = [sum(np.float32(r["mix"][n][c]) * a for n, a in p.items()) for c in range(3)]
            shape = next(iter(p.values())).shape
            rgb = np.dstack([np.broadcast_to(o, shape) for o in out])
            return np.minimum(rgb, 1).astype(np.float32), None
        if palette in ("RGB", "DUO"):
            rgb = [p[n] for n in DUO_SOURCES]
            if palette == "DUO":  # le Ha n'atteint que le rouge ; l'OIII, le vert et le bleu
                h, o = rgb[0], (rgb[1] + rgb[2]) / 2
                rgb = [h, 0.2 * h + 0.8 * o, o]
        elif palette in BROAD:
            rgb = [p["R"], p["G"], p["B"]]
        elif palette == "HOO":
            h, o = p["Ha"], p["OIII"]
            rgb = [h, 0.2 * h + 0.8 * o, o]
        else:
            s, h, o = p["SII"], p["Ha"], p["OIII"]
            if palette == "GOLD":
                rgb = [np.maximum(s, 0.3 * s + 0.7 * h), 0.6 * h + 0.2 * s + 0.2 * o, o]
            elif palette == "FORAXX":
                a = np.maximum(o, 1e-4) ** (1 - o)
                b = np.maximum(o * h, 1e-4) ** (1 - o * h)
                rgb = [a * s + (1 - a) * h, b * h + (1 - b) * o, o]
            elif palette == "NATURAL":
                rgb = [0.75 * h + 0.25 * s, 0.85 * o + 0.05 * h, 0.9 * o + 0.1 * h]
            elif palette == "BLUEGOLD":
                # L'hydrogène brille partout : c'est le soufre en trop qui fait l'orangé des bords,
                # et l'oxygène en trop, le bleu du centre. Les écarts se comptent depuis le ciel,
                # qui reste ainsi neutre.
                sky = np.float32(sky_target(r))
                s, h, o = s - sky, h - sky, o - sky
                rgb = [0.5 * sky + np.float32(a) * s + np.float32(b) * h + np.float32(c) * o
                       for a, b, c in BLUEGOLD]
            else:  # SHO, HSO, HOS, OHS : une lettre par couleur
                letters = {"S": s, "H": h, "O": o}
                rgb = [letters[c] for c in palette]
        rgb = np.dstack(rgb)
        if r["palette"] == "CUSTOM":
            # Écarts avec la palette de départ, comptés depuis le ciel : il reste neutre
            start = palette_mix(palette, list(p))
            moves = np.array([np.subtract(r["mix"][n], start[n]) for n in p], np.float32)
            if np.abs(moves).max() > 1e-6:
                sky = np.float32(sky_target(r))
                for a, move in zip(p.values(), moves, strict=True):
                    rgb = rgb + (a - sky)[..., None] * move
        if "L" in p:
            mean = rgb.mean(axis=2)
            if gain is None:
                gain = np.clip(p["L"] / np.maximum(mean, 0.02), 0, 5)
            rgb = p["L"][..., None] + (rgb - mean[..., None]) * gain[..., None]
        return np.minimum(rgb, 1), gain

    @classmethod
    def apply(cls, x, r, stats, area):
        def stretched(planes, fine=None):
            out = {}
            for n, (b, w, m) in stats.items():
                level = (planes[n] - b) / (w - b)
                out[n] = stretch(level, m) if fine is None else \
                    stretch_fine((fine[n][0] - b) / (w - b), level, m)
            return out

        def tones(planes, gain=None, fine=None, r=r):
            return cls.compose(stretched(planes, fine), r, gain)

        # L'éclat ajouté par les étoiles et le rapport luminance / couleur se lisent sur un ciel
        # lissé : lus pixel par pixel, ils grossiraient le bruit en grains colorés
        sigma = SOFT / area.step
        calm = {n: cv2.GaussianBlur(x[n][0], (0, 0), sigma) if sigma > 0.3 else x[n][0]
                for n in stats}
        smooth, gain = tones(calm)
        sky, _ = tones(calm, gain, x)
        if model(r) in ("BLUEGOLD", "GOLD", "FORAXX"):
            # Soustraire des filtres ou garder le plus fort des deux transforme leur grain en
            # couleur : elle se lit donc sur le ciel lissé, et seul l'éclat garde ses détails fins
            mix = r["mix"] if r["palette"] == "CUSTOM" else palette_mix(r["palette"], list(stats))
            soft, sharp = stretched(calm), stretched(calm, x)
            grain = sum(np.float32(np.mean(mix[n])) * (sharp[n] - soft[n]) for n in stats)
            sky = np.minimum(smooth, 1) + grain[..., None]
        plain = r
        if model(r) == "BLUEGOLD":  # retirer un gaz fausserait la couleur des étoiles
            plain = {**r, "palette": "SHO"}
            smooth = tones(calm, r=plain)[0]
        smooth = np.maximum(smooth, 0)

        def layer(k):
            """Couche d'étoiles telle que « écran(ciel, étoiles) » redonne l'image complète."""
            full = tones({n: calm[n] + (x[n][k] - x[n][0]) for n in stats}, r=plain)[0]
            out = np.clip((np.maximum(full, 0) - smooth) / np.maximum(1 - smooth, 0.02), 0, 1)
            if model(r) not in BROAD:  # liseré magenta typique des étoiles en bande étroite
                out[..., 1] = np.maximum(out[..., 1], (out[..., 0] + out[..., 2]) / 2)
            return out

        planes = len(x[next(iter(stats))])
        if planes == 2:
            return {"sky": sky, "stars": [layer(1)]}
        # float16 : ces couches restent en mémoire à chaque changement de lumière
        return {"sky": sky, "stars": [layer(k).astype(np.float16) for k in range(2, planes)]}


class Denoise:
    @staticmethod
    def measure(x, r, area):
        """Bruit par taille de détail."""
        layers, _ = wavelet(x["sky"].mean(axis=2))
        return [mad(layer) for layer in layers]

    @staticmethod
    def apply(x, r, stats, area):
        amount = r["denoise"] / 100
        rgb = x["sky"]
        y = rgb.mean(axis=2)
        chroma = rgb - y[..., None]
        layers, base = wavelet(y)
        bright = smoothstep(base, 0.12, 0.45)
        y = base
        for j, layer in enumerate(layers):
            strength = amount * float(np.clip(1.5 - np.log2(2**j * area.step) / 4, 0, 1))
            if strength:
                # Seuil progressif : un détail net dépasse le bruit et reste intact
                limit = 3.5 * strength * stats[j] * (1 - 0.5 * bright)
                size = np.abs(layer)
                layer = layer * np.clip((size - limit) / np.maximum(size, 1e-9), 0, 1) \
                    * (1 - 0.5 * strength * (size < 2 * limit))
            y = y + layer
        sigma = 9 * amount / area.step
        if sigma > 0.3:
            chroma = cv2.GaussianBlur(chroma, (0, 0), sigma)
        return {**x, "sky": np.clip(y[..., None] + chroma, 0, 1)}


class Detail:
    @staticmethod
    def measure(x, r, area):
        return None

    @staticmethod
    def apply(x, r, stats, area):
        amount = r["detail"] / 100
        rgb = np.maximum(x["sky"], 0)
        y = rgb.mean(axis=2)
        layers, base = wavelet(y)
        protect = smoothstep(base, 0.10, 0.35)  # accentue l'objet, pas le ciel
        added = np.zeros_like(y)
        for j, layer in enumerate(layers):
            size = 2**j * area.step
            if size <= 64:
                gain = 1.5 * amount * np.exp(-((np.log2(size) - 3.5) ** 2) / 4)
                added += gain * layer / (1 + np.abs(layer) / 0.08)
        sharp = np.maximum(y + protect * added, 0)
        return {**x, "sky": np.clip(rgb * (sharp / np.maximum(y, 1e-3))[..., None], 0, 1)}


class Colour:
    @staticmethod
    def measure(x, r, area):
        return None

    @staticmethod
    def apply(x, r, stats, area):
        if r["palette"] == "MONO":
            return x
        rgb = np.maximum(x["sky"], 0)
        for c, name in enumerate(("red", "green", "blue")):
            if r[name]:
                rgb[..., c] **= np.float32(2 ** (-r[name] / 50))
        excess = np.maximum(rgb[..., 1] - (rgb[..., 0] + rgb[..., 2]) / 2, 0)
        rgb[..., 1] -= excess * np.float32(r["degreen"] / 100)
        y = rgb.mean(axis=2)[..., None]
        # Le ciel presque noir reste neutre : la couleur n'y est que du bruit
        boost = 1.5 * (r["saturation"] / 50) ** 1.3 * (0.35 + 0.65 * smoothstep(y, 0.06, 0.28))
        if r["vivid"]:
            boost = boost * Colour.by_hue(rgb, r["vivid"])
        return {**x, "sky": np.clip(y + (rgb - y) * boost, 0, 1)}

    @staticmethod
    def by_hue(rgb, vivid) -> np.ndarray:
        """Facteur de saturation de chaque pixel : 0 à -100, 1 à zéro, 2,5 à +100.

        Entre deux couleurs voisines, il passe de l'une à l'autre sans marche visible.
        """
        gains = [1 + v * (0.015 if v > 0 else 0.01) for v in (vivid.get(h, 0) for h in HUES)]
        red, green, blue = np.moveaxis(rgb, 2, 0)
        hue = np.degrees(np.arctan2(np.sqrt(3) / 2 * (green - blue), red - (green + blue) / 2))
        return np.interp(hue, [*HUES.values()], gains, period=360).astype(np.float32)[..., None]


class Tone:
    @staticmethod
    def measure(x, r, area):
        y = x["sky"].mean(axis=2)
        return float(np.percentile(y, 25))  # le ciel

    @staticmethod
    def apply(x, r, stats, area):
        c = r["contrast"] / 100
        rgb = np.maximum(x["sky"], 0)
        y = rgb.mean(axis=2)
        pivot = min(max(1.6 * stats, 0.12), 0.45)
        # Courbe en S : assombrit sous le pivot, éclaircit au-dessus, fixe 0, pivot et 1
        k = 1 + 1.3 * c
        curve = np.where(y < pivot, pivot * (y / pivot) ** k,
                         1 - (1 - pivot) * ((1 - y) / (1 - pivot)) ** k)
        return {**x, "sky": np.clip(rgb * (curve / np.maximum(y, 1e-3))[..., None], 0, 1)}


class Stars:
    @staticmethod
    def measure(x, r, area):
        return None

    @staticmethod
    def apply(x, r, stats, area):
        amount = r["stars"] / 100
        # Dernière étape : un négatif resté jusqu'ici deviendrait presque blanc en 16 bits
        sky, layers = np.clip(x["sky"], 0, 1), []
        if not amount:
            return {**x, "sky": sky}
        for layer in x["stars"]:
            layer = layer.astype(np.float32, copy=False)
            y = layer.mean(axis=2)[..., None]
            layer = y + (layer - y) * np.float32(r["starcolour"] / 50)
            if amount < 1:  # le curseur efface d'abord les petites, puis amincit les grosses
                layer = np.clip(layer, 0, 1) ** np.float32(1 + 1.2 * (1 - amount)) * amount**0.6
            layers.append(np.clip(layer, 0, 1))
        layer = layers[0]
        if len(layers) > 1:
            layer = sum(np.float32(n / area.step**2) * a
                        for n, a in zip(shares(area.step), layers, strict=True))
        return {**x, "sky": 1 - (1 - sky) * (1 - layer)}


NODES = {"gradient": Gradient, "palette": Palette, "light": Light, "denoise": Denoise,
         "detail": Detail, "colour": Colour, "tone": Tone, "stars": Stars}
NEUTRAL = {"gradient": {"gradient": 0}}  # « sauter » le gradient = n'enlever qu'une constante


class Developer:
    """Piles d'un projet, ouvertes et prêtes à être rendues."""

    def __init__(self, built: list[dict], folder):
        self.lock = threading.RLock()
        self.images: dict[str, tuple[FitsImage, FitsImage, int]] = {}
        self.heavy: dict[str, dict[str, tuple[FitsImage, int]]] = {}
        for b in built:
            starless, full = FitsImage(folder / b["starless"]), FitsImage(folder / b["full"])
            stack = FitsImage(folder / b["stack"])
            for c, name in enumerate(DUO_SOURCES if full.channels == 3 else [b["filter"]]):
                self.heavy[name] = {"stack": (stack, c), "optics": (full, c),
                                    "starless": (starless, c)}
            if full.channels == 3:
                for c, name in enumerate("rgb"):
                    self.images[f"RGB.{name}"] = (starless, full, c)
            else:
                self.images[b["filter"]] = (starless, full, 0)
        self.filters = {b["filter"] for b in built}
        first = next(iter(self.images.values()))[0]
        self.height, self.width = first.height, first.width
        self.margin = max(b["margin"] for b in built)
        self.scale = max(1, int(np.ceil(max(self.height, self.width) / PREVIEW)))
        self._small = None
        self._cache: OrderedDict = OrderedDict()
        self.computed: list[str] = []  # étapes recalculées au dernier rendu

    # ------------------------------------------------- cache

    def _memo(self, key, compute, label=None):
        if key in self._cache:
            self._cache.move_to_end(key)
            return self._cache[key]
        value = self._cache[key] = compute()
        if label:
            self.computed.append(label)
        while len(self._cache) > 90:
            self._cache.popitem(last=False)
        return value

    def recipe(self, raw: dict) -> dict:
        r = sanitize(raw)
        choices = available_palettes(self.filters)
        if r["palette"] not in choices:
            r["palette"] = choices[0]
        if r["palette"] == "CUSTOM":
            if r["base"] not in choices:
                r["base"] = None
            mix = {n: v for n, v in (r["mix"] or {}).items() if n in self.images}
            if r["base"]:  # une pile absente du mélange garde sa part d'origine
                mix = {**palette_mix(r["base"], list(self.images)), **mix}
            if not mix:  # point de départ : une couleur par pile
                mix = start_mix(list(self.images))
            r["mix"] = mix
        else:
            # Sans effet : ne doit pas invalider le cache
            r["mix"], r["base"], r["vivid"] = None, None, {}
        return r

    @staticmethod
    def _settings(step: str, r: dict) -> dict:
        used = {k: r[k] for k in PARAMS[step]}
        if step == "crop":  # l'angle et le cadre n'agissent qu'à la fin
            used = {"autocrop": r["autocrop"]}
        if step == "gradient" and r["gradient"] != CUSTOM_SKY:
            used["zones"] = []  # sans effet : ne doit pas invalider le cache
        if step in ("light", "colour"):
            used["palette"] = r["palette"]
        if step in r["off"]:
            return NEUTRAL.get(step, {"off": True})
        return used

    def key(self, step: str, r: dict) -> str:
        """Signature : réglages de cette étape et de toutes celles d'avant."""
        chain = STEPS[: STEPS.index(step) + 1]
        return json.dumps([(s, self._settings(s, r)) for s in chain], sort_keys=True)

    # ------------------------------------------------- cadrage

    def small(self) -> dict:
        if self._small is None:
            s = self.scale

            def shrink(item):
                name, (starless, full, c) = item
                out = []
                for im in (starless, full):
                    a = im.read(c)[: self.height // s * s, : self.width // s * s]
                    out.append(cv2.resize(a, (a.shape[1] // s, a.shape[0] // s),
                                          interpolation=cv2.INTER_AREA) if s > 1 else a)
                planes = out[0], only_stars(*out, pixel_noise(out[1]))
                return name, planes

            with ThreadPoolExecutor(3) as pool:
                small = dict(pool.map(shrink, self.images.items()))
            if s > 1:
                for name, planes in small.items():
                    small[name] = *planes, *(planes[0] + a for a in self._packets(name))
            self._small = small
        return self._small

    def _packets(self, name: str, view="optics") -> list[np.ndarray]:
        """Lumière des étoiles prise à pleine taille, comme à l'export, puis rangée en paquets."""
        (starless, c), (full, _) = self.heavy[name]["starless"], self.heavy[name][view]
        noise, s = self.noise(name, view), self.scale
        height, width = self.height // s, self.width // s
        out = [np.empty((height, width), np.float32) for _ in shares(s)]
        side = max(1, 512 // s)

        def work(tile):
            y, x = tile
            yy, xx = min(y + side, height), min(x + side, width)
            y0, x0 = max(0, y * s - REACH), max(0, x * s - REACH)
            region = y0, min(self.height, yy * s + REACH), x0, min(self.width, xx * s + REACH)
            light = star_light(starless.read(c, *region), full.read(c, *region), noise)
            inner = light[y * s - y0 : yy * s - y0, x * s - x0 : xx * s - x0]
            for a, part in zip(out, packets(inner, s), strict=True):
                a[y:yy, x:xx] = part

        tiles = [(y, x) for y in range(0, height, side) for x in range(0, width, side)]
        with ThreadPoolExecutor(min(8, os.cpu_count() or 2)) as pool:
            list(pool.map(work, tiles))
        return out

    def noise(self, name: str, view="optics") -> float:
        """Bruit d'un pixel d'origine dans une pile."""
        def compute():
            im, c = self.heavy[name][view]
            y, x = self.height // 4, self.width // 4
            return pixel_noise(im.read(c, y, 3 * y, x, 3 * x))
        return self._memo(("noise", name, view), compute)

    def _auto_border(self) -> tuple[int, int, int, int]:
        """Bords sombres (vignettage non corrigé), en pixels d'origine : haut, bas, g., d."""
        m = max(1, self.margin // self.scale + 1)
        views = [cv2.medianBlur(sky[m:-m, m:-m], 5) for sky, *_ in self.small().values()]

        levels = [float(np.median(a)) for a in views]

        def border(axis):
            # L'ombre d'un vignettage est ronde : on mesure aussi près des coins
            found = np.array([[dark_border(np.median(band, axis=axis), level)
                               for band in np.array_split(a, 5, axis=axis)]
                              for a, level in zip(views, levels, strict=True)])
            # Un bord abîmé l'est dans tous les filtres ; une nébuleuse n'en assombrit qu'un
            return (found.max(axis=0) * (found > 0).all(axis=0)).max(axis=0)

        # Un sens après l'autre, le plus touché d'abord : un coin n'est rogné qu'une fois
        first = 0 if border(0).sum() >= border(1).sum() else 1
        cut = {}
        for axis in (first, 1 - first):
            low, high = cut[axis] = border(axis)
            views = [np.moveaxis(np.moveaxis(a, 1 - axis, 0)[low : a.shape[1 - axis] - high],
                                 0, 1 - axis) for a in views]
        worst = [*cut[1], *cut[0]]
        return tuple(int(v) * self.scale for v in worst)

    def box(self, r) -> tuple[int, int, int, int]:
        """Zone utile (y0, y1, x0, x1) en pixels d'origine, alignée sur la grille d'aperçu."""
        with self.lock:
            top = bottom = left = right = 0
            if r["autocrop"]:
                top, bottom, left, right = self._memo("border", self._auto_border)
        my = mx = self.margin
        s = self.scale

        def limits(a, b, size):
            a, b = min(a, int(size * 0.45)), min(b, int(size * 0.45))
            return -(-a // s) * s, (size - b) // s * s

        return (*limits(my + top, my + bottom, self.height),
                *limits(mx + left, mx + right, self.width))

    def _area(self, r, region=None) -> Area:
        if region is None:
            y0, y1, x0, x1 = (v // self.scale for v in self.box(r))
            return Area(y0, y1, x0, x1, self.scale, self.width, self.height)
        return Area(*region, 1, self.width, self.height)

    # ------------------------------------------------- calcul

    def _preview_state(self, step: str, r: dict) -> dict:
        def compute():
            area = self._area(r)
            if step == "crop":
                box = np.s_[area.y0 : area.y1, area.x0 : area.x1]
                return {n: tuple(p[box] for p in planes) for n, planes in self.small().items()}
            before = self._preview_state(STEPS[STEPS.index(step) - 1], r)
            if step in r["off"] and step not in NEUTRAL:
                return before if step != "stars" else Stars.apply(
                    before, {"stars": 100, "starcolour": 50}, None, area)
            local = {**r, **self._settings(step, r)}
            return NODES[step].apply(before, local, self._stats(step, r, self.scale), area)

        return self._memo(("state", self.key(step, r)), compute, step)

    def _stats(self, step: str, r: dict, scale: int):
        """Mesures globales d'une étape, toujours tirées de l'aperçu (sauf le grain 1:1)."""
        local = {**r, **self._settings(step, r)}
        previous = STEPS[STEPS.index(step) - 1]
        if step == "denoise" and scale == 1 and self.scale > 1:
            return self._memo(("grain", self.key(previous, r)), lambda: self._grain(r))
        return self._memo(("stats", self.key(step, r)), lambda: NODES[step].measure(
            self._preview_state(previous, r), local, self._area(r)))

    def _grain(self, r):
        """Bruit réel, mesuré à l'échelle 1:1 dans la zone la plus sombre."""
        y = self._preview_state("light", r)["sky"].mean(axis=2)
        smooth = cv2.boxFilter(y, -1, (75, 75))
        inner = smooth[40:-40, 40:-40] if min(smooth.shape) > 160 else smooth
        off = 40 if inner is not smooth else 0
        sy, sx = np.unravel_index(np.argmin(inner), inner.shape)
        y0, y1, x0, x1 = self.box(r)
        side = 512
        cy = int(np.clip(y0 + (sy + off) * self.scale - side // 2, y0, max(y0, y1 - side)))
        cx = int(np.clip(x0 + (sx + off) * self.scale - side // 2, x0, max(x0, x1 - side)))
        region = (cy, min(cy + side, y1), cx, min(cx + side, x1))
        return Denoise.measure(self._run_region(r, region, "light"), r, None)

    def _run_region(self, r, region, last="stars") -> dict:
        area = self._area(r, region)
        names = set(Palette.names(r, self.images))
        x = {}
        for n, (starless, full, c) in self.images.items():
            if n in names:
                sky = starless.read(c, *region)
                x[n] = sky, only_stars(sky, full.read(c, *region), self.noise(n))
        for step in STEPS[1 : STEPS.index(last) + 1]:
            if step in r["off"] and step not in NEUTRAL:
                if step == "stars":
                    x = Stars.apply(x, {"stars": 100, "starcolour": 50}, None, area)
                continue
            local = {**r, **self._settings(step, r)}
            x = NODES[step].apply(x, local, self._stats(step, r, 1), area)
        return x

    def _until(self, r: dict, view: str | None) -> dict:
        """Pour voir l'image à une étape : les étapes suivantes sont neutralisées."""
        if view not in STEPS:
            return r
        # La lumière reste toujours active : sans elle, l'image linéaire paraît noire.
        later = [s for s in STEPS[STEPS.index(view) + 1 :] if s in CAN_SKIP]
        return {**r, "off": sorted({*r["off"], *later}, key=STEPS.index)}

    # ------------------------------------------------- sorties

    def preview(self, raw: dict, view: str | None = None) -> tuple[np.ndarray, dict]:
        r = self._until(self.recipe(raw), view)
        with self.lock:
            self.computed = []
            started = time.monotonic()
            image = self._framed_preview(r, view)
            info = {"computed": list(dict.fromkeys(self.computed)),
                    "ms": round((time.monotonic() - started) * 1000),
                    "place": self._place(r), "size": self._size(r), "auto": self._advice(r)}
        return image, info

    def _advice(self, r) -> list[float] | None:
        """Fond « auto » : [1 s'il a pu entamer la nébuleuse, puis le cercle à proposer]."""
        if r["gradient"] != AUTO_SKY or "gradient" in r["off"]:
            return None
        names, stats = Palette.names(r, self.images), self._stats("gradient", r, self.scale)

        def compute():
            used = [stats[n] for n in names]
            return [int(max(s.doubt for s in used) > glow.DOUBT),
                    *glow.suggest([s.details for s in used], *self._area(r).uv())]

        return self._memo(("advice", self.key("gradient", r), tuple(names)), compute)

    def _size(self, r) -> tuple[int, int]:
        """Largeur et hauteur de l'image finale, en pixels."""
        view = View.build(r, self.box(r))
        return view.width, view.height

    def _place(self, r) -> list[float]:
        """Point de l'aperçu -> point de l'image d'origine, en parts de chacune : matrice 2x3
        ligne par ligne, puis largeur de l'image d'origine en largeurs d'aperçu."""
        view = View.build(r, self.box(r))
        m = view.matrix() * np.array([[view.width, view.height, 1]])
        m /= np.array([[self.width], [self.height]])
        return [round(float(v), 7) for v in (*m.ravel(), self.width / view.width)]

    def samples(self, raw, width: int) -> list[tuple[str, bytes]]:
        """L'image dans chaque palette, en petit et sans les filtres fins : pour choisir."""
        base = sanitize(raw)
        out = []
        for name in available_palettes(self.filters):
            r = self.recipe({**base, "palette": name, "off": [*base["off"], "denoise", "detail"]})
            with self.lock:
                image = self._framed_preview(r)
            height = max(1, round(image.shape[0] * width / image.shape[1]))
            small = cv2.resize(image, (width, height), interpolation=cv2.INTER_AREA)
            out.append((name, to_jpeg(small, 85)))
        return out

    def _shrink(self, im: FitsImage, c: int) -> np.ndarray:
        s = self.scale
        a = im.read(c)[: self.height // s * s, : self.width // s * s]
        return cv2.resize(a, (a.shape[1] // s, a.shape[0] // s),
                          interpolation=cv2.INTER_AREA) if s > 1 else a

    def _heavy_view(self, r, view: str, region=None) -> np.ndarray:
        """Résultat d'une étape lourde, avec la palette et la lumière de l'image finale.

        Mêmes mesures globales et même chemin que le rendu normal : d'une étape à l'autre, seul
        change ce que l'étape a fait. Les étoiles ont leur couche ici aussi : l'étirement du ciel,
        lu sur un voisinage lissé, les trouerait.
        """
        if region is None:
            area = self._area(r)
            box = np.s_[area.y0 : area.y1, area.x0 : area.x1]
            x = {n: tuple(a[box] for a in self._memo(
                    ("small", view, n), lambda n=n: self._heavy_small(n, view)))
                 for n in Palette.names(r, self.images)}
        else:
            y0, y1, x0, x1 = region
            a, b = max(0, y0 - OVERLAP), min(self.height, y1 + OVERLAP)
            c, d = max(0, x0 - OVERLAP), min(self.width, x1 + OVERLAP)
            area, x = self._area(r, (a, b, c, d)), {}
            for n in Palette.names(r, self.images):
                (im, k), (starless, _) = self.heavy[n][view], self.heavy[n]["starless"]
                full = im.read(k, a, b, c, d)
                x[n] = (full, full) if view == "starless" else (full - star_light(
                    starless.read(k, a, b, c, d), full, self.noise(n, view)), full)
        out = Stars.apply(self._lit(x, r, area, ("gradient", "palette", "light")),
                          {"stars": 100, "starcolour": 50}, None, area)["sky"]
        return out if region is None else out[y0 - a : y1 - a, x0 - c : x1 - c]

    def _lit(self, x, r, area, steps) -> dict:
        for step in steps:
            local = {**r, **self._settings(step, r)}
            x = NODES[step].apply(x, local, self._stats(step, r, area.step), area)
        return x

    def _glow_view(self, r, region=None) -> np.ndarray:
        """Ce que « gradient » a enlevé, posé sur un ciel uni.

        Même palette et même lumière que la photo : la lueur a l'éclat qu'elle y avait. L'étirer
        davantage ferait paraître grave une correction minuscule.
        """
        area, stats = self._area(r, region), self._stats("gradient", r, self.scale)
        names = Palette.names(r, self.images)

        def surfaces(area):
            # Une image nulle, moins la surface : l'opposé de ce qui a été enlevé
            empty = np.zeros((area.y1 - area.y0, area.x1 - area.x0), np.float32)
            local = {**r, **self._settings("gradient", r)}
            made = Gradient.apply({n: (empty,) for n in names}, local, stats, area)
            return {n: -a for n, (a,) in made.items()}

        def levels():
            """Pour chaque pile : point le plus bas de la surface, et éclat du ciel corrigé."""
            sky, low = self._preview_state("gradient", r), surfaces(self._area(r))
            return {n: (low[n].min(), np.float32(np.median(sky[n][0]))) for n in names}

        level = self._memo(("glow", self.key("gradient", r), tuple(names)), levels)
        x = {n: a - level[n][0] + level[n][1] for n, a in surfaces(area).items()}
        return self._lit({n: (a, a) for n, a in x.items()}, r, area, ("palette", "light"))["sky"]

    def _heavy_small(self, name: str, view: str) -> tuple[np.ndarray, ...]:
        """Pile réduite d'une étape lourde : (sans étoiles, complète, *paquets), grain compris."""
        full = self._shrink(*self.heavy[name][view])
        if view == "starless":
            return full, full
        if self.scale == 1:
            starless = self._shrink(*self.heavy[name]["starless"])
            return full - star_light(starless, full, self.noise(name, view)), full
        if view == "optics":  # déjà rangés pour l'aperçu normal
            first, _, *planes = self.small()[name]
            parts = [a - first for a in planes]
        else:
            parts = self._packets(name, view)
        sizes = shares(self.scale)
        sky = full - sum(np.float32(n / sum(sizes)) * a for n, a in zip(sizes, parts, strict=True))
        return sky, full, *(sky + a for a in parts)

    def steps(self, raw: dict, width: int) -> list[tuple[str, bytes]]:
        """Une vignette par étape : l'image telle qu'elle est après cette étape."""
        out = []
        for view in (*HEAVY, *STEPS):
            image, _ = self.preview(raw, view)
            height = max(1, round(image.shape[0] * width / image.shape[1]))
            small = cv2.resize(image, (width, height), interpolation=cv2.INTER_AREA)
            out.append((view, to_jpeg(small, 82)))
        return out

    def _framed_preview(self, r, view=None) -> np.ndarray:
        image = (self._heavy_view(r, view) if view in HEAVY
                 else self._glow_view(r) if view == GLOW
                 else self._preview_state("stars", r)["sky"])
        box, s = self.box(r), self.scale
        out = View.build(r, box)
        m = out.matrix()
        size = max(1, round(out.width / s)), max(1, round(out.height / s))
        # Du pixel d'aperçu vers le pixel d'aperçu source, centres de pixels compris
        m[:, 2] = (m[:, 2] - [box[2], box[0]]) / s + m[:, :2] @ [0.5, 0.5] - 0.5
        if size == (image.shape[1], image.shape[0]) and np.allclose(m, np.eye(3)[:2], atol=1e-6):
            return image
        return cv2.warpAffine(image, m, size, flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP,
                              borderMode=cv2.BORDER_REPLICATE)

    def framed(self, r, view: View, y0, y1, x0, x1, step=None) -> np.ndarray:
        """Zone 1:1 du cadre de sortie, tourné ou non."""
        m = view.matrix()
        corners = np.array([[x, y, 1] for x in (x0, x1) for y in (y0, y1)], float) @ m.T
        sx0, sy0 = np.floor(corners.min(axis=0) + 1e-6).astype(int)
        sx1, sy1 = np.ceil(corners.max(axis=0) - 1e-6).astype(int)
        straight = view.angle % 90 == 0
        pad = 0 if straight else 4
        sy0, sy1 = max(0, sy0 - pad), min(self.height, sy1 + pad)
        sx0, sx1 = max(0, sx0 - pad), min(self.width, sx1 + pad)
        if step in HEAVY:
            source = self._heavy_view(r, step, (sy0, sy1, sx0, sx1))
        elif step == GLOW:
            source = self._glow_view(r, (sy0, sy1, sx0, sx1))
        else:
            source = self.region(r, sy0, sy1, sx0, sx1)
        if straight:  # quart de tour : aucun pixel n'est interpolé
            source = source[:, ::-1] if view.mirror else source
            return np.ascontiguousarray(np.rot90(source, -round(view.angle / 90)))
        m[:, 2] += m[:, :2] @ [x0 + 0.5, y0 + 0.5] - [sx0, sy0] - 0.5
        out = cv2.warpAffine(source, m, (x1 - x0, y1 - y0),
                             flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP,
                             borderMode=cv2.BORDER_REPLICATE)
        return np.clip(out, 0, 1)

    def warm(self, r) -> None:
        """Calcule d'avance toutes les mesures globales."""
        with self.lock:
            self._preview_state("stars", r)
            for name in self.images:
                self.noise(name)
            for step in STEPS[1:]:
                if step not in r["off"] or step in NEUTRAL:
                    self._stats(step, r, 1)

    def region(self, r, y0, y1, x0, x1) -> np.ndarray:
        """Zone 1:1, calculée avec une bordure pour les filtres locaux."""
        a, b = max(0, y0 - OVERLAP), min(self.height, y1 + OVERLAP)
        c, d = max(0, x0 - OVERLAP), min(self.width, x1 + OVERLAP)
        out = self._run_region(r, (a, b, c, d))["sky"]
        return out[y0 - a : y1 - a, x0 - c : x1 - c]

    def loupe(self, raw, fx: float, fy: float, width=640, height=420, view=None) -> np.ndarray:
        r = self._until(self.recipe(raw), view)
        out = View.build(r, self.box(r))
        width, height = min(width, out.width), min(height, out.height)
        x = int(np.clip(fx * out.width - width / 2, 0, out.width - width))
        y = int(np.clip(fy * out.height - height / 2, 0, out.height - height))
        with self.lock:
            return self.framed(r, out, y, y + height, x, x + width, view)

    def full(self, raw, report) -> np.ndarray:
        """Image complète en 16 bits, calculée par tuiles."""
        r = self.recipe(raw)
        self.warm(r)
        view = View.build(r, self.box(r))
        out = np.empty((view.height, view.width, 3), np.uint16)
        side = 1024
        tiles = [(y, x) for y in range(0, view.height, side) for x in range(0, view.width, side)]
        with self.lock:
            frozen = Frozen(self)  # les mesures ne bougent plus pendant l'export

        def work(tile):
            y, x = tile
            yy, xx = min(y + side, view.height), min(x + side, view.width)
            out[y:yy, x:xx] = np.round(frozen.framed(r, view, y, yy, x, xx) * 65535)

        with ThreadPoolExecutor(min(8, os.cpu_count() or 2)) as pool:
            jobs = [pool.submit(work, t) for t in tiles]
            try:
                for n, job in enumerate(jobs, 1):
                    job.result()
                    report(n / len(jobs))
            except BaseException:
                pool.shutdown(cancel_futures=True)
                raise
        return out


class Frozen(Developer):
    """Copie d'un Developer dont le cache ne bouge plus : utilisable par plusieurs fils."""

    def __init__(self, source: Developer):
        self.__dict__.update(source.__dict__)
        self._cache = dict(source._cache)

    def _memo(self, key, compute, label=None):
        value = self._cache.get(key)
        return compute() if value is None else value


_open: dict[str, tuple[str, Developer]] = {}
_open_lock = threading.Lock()


def developer(project: Project) -> Developer:
    built = project.data["built"]
    if not built:
        raise UserError("not_stacked")
    folder = project.dir("cache")
    if not all((folder / b[k]).is_file() for b in built for k in ("full", "starless", "stack")):
        raise UserError("not_stacked")
    stamp = json.dumps(built)
    with _open_lock:
        current = _open.get(project.id)
        if not current or current[0] != stamp:
            _open.clear()  # un seul projet ouvert à la fois : les aperçus sont volumineux
            _open[project.id] = current = (stamp, Developer(built, folder))
        return current[1]


def to_jpeg(rgb: np.ndarray, quality=90) -> bytes:
    a = (rgb[..., ::-1] * 255 + 0.5).astype(np.uint8)
    return cv2.imencode(".jpg", a, [cv2.IMWRITE_JPEG_QUALITY, quality])[1].tobytes()


# « screen » (fond d'écran) porte sa taille : -1320x2868.jpg
FORMATS = {"share": "-web.jpg", "screen": "-{}x{}.jpg", "jpeg": ".jpg",
           "png": ".png", "tiff": ".tif"}


def export_kind(name: str) -> str:
    """Format d'un fichier exporté, d'après son nom."""
    if re.search(r"-\d+x\d+\.jpg$", name):
        return "screen"
    return next((k for k, suffix in FORMATS.items() if name.endswith(suffix)), "recipe")


def screen_box(width: int, height: int, screen: dict) -> tuple[int, int, int, int]:
    """Partie de l'image (y0, y1, x0, x1) qui remplira un écran, sans la déformer.

    `x`, `y` : centre voulu, en parts de l'image ; `zoom` : 1 = le plus grand cadre possible.
    """
    k = min(width / screen["width"], height / screen["height"]) / max(screen["zoom"], 1.0)
    w = min(max(round(screen["width"] * k), 1), width)
    h = min(max(round(screen["height"] * k), 1), height)
    x0 = min(max(round(screen["x"] * width - w / 2), 0), width - w)
    y0 = min(max(round(screen["y"] * height - h / 2), 0), height - h)
    return y0, y0 + h, x0, x0 + w


def export(project: Project, raw: dict, formats: list[str], stem: str, job,
           screen: dict | None = None) -> list[dict]:
    from . import recipefile

    dev = developer(project)
    recipe = dev.recipe(raw)
    image = dev.full(recipe, lambda p: job.report(0.7 * p, "export.render"))
    folder = project.dir("exports")
    note = recipefile.build(project, recipe)
    embedded = recipefile.dumps(note)
    number = 1  # un export n'écrase jamais le précédent
    taken = {re.sub(r"(-web|-\d+x\d+)?\.\w+$", "", p.name) for p in folder.iterdir()}
    while f"{stem}-{number}" in taken:
        number += 1
    stem = f"{stem}-{number}"
    files = []

    def add(kind, path):
        files.append({"kind": kind, "name": path.name, "path": str(path),
                      "size": path.stat().st_size})

    kinds = [k for k in FORMATS if k in formats and (k != "screen" or screen)]
    for n, kind in enumerate(kinds):
        job.report(0.7 + 0.3 * n / len(kinds), "export.write", format=kind)
        suffix = FORMATS[kind]
        if kind == "screen":
            suffix = suffix.format(screen["width"], screen["height"])
        path = folder / f"{stem}{suffix}"
        if kind == "tiff":
            tifffile.imwrite(path, image, photometric="rgb", compression="zlib",
                             description=embedded.decode("ascii"), metadata=None,
                             software=recipefile.SOFTWARE)
        else:
            a = image[..., ::-1]
            if kind == "share" and max(a.shape) > 2048:
                f = 2048 / max(a.shape)
                a = cv2.resize(a, None, fx=f, fy=f, interpolation=cv2.INTER_AREA)
            if kind == "screen":
                y0, y1, x0, x1 = screen_box(a.shape[1], a.shape[0], screen)
                larger = screen["width"] > x1 - x0
                a = cv2.resize(np.ascontiguousarray(a[y0:y1, x0:x1]),
                               (screen["width"], screen["height"]),
                               interpolation=cv2.INTER_CUBIC if larger else cv2.INTER_AREA)
            a = (np.ascontiguousarray(a) / np.float32(257) + 0.5).astype(np.uint8)
            if kind == "png":
                data = cv2.imencode(".png", a)[1].tobytes()
                path.write_bytes(recipefile.embed_png(data, embedded))
            else:
                quality = 90 if kind == "share" else 95
                data = cv2.imencode(".jpg", a, [cv2.IMWRITE_JPEG_QUALITY, quality])[1].tobytes()
                path.write_bytes(recipefile.embed_jpeg(data, embedded))
        add(kind, path)
    path = folder / f"{stem}.json"
    path.write_text(json.dumps(note, ensure_ascii=False, indent=2), encoding="utf-8")
    add("recipe", path)
    return files
