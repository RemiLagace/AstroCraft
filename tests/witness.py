"""Projets témoins : les mêmes photos et les mêmes piles à chaque fois, sur chaque système.

`test_rust_references.py` garde les résultats que le moteur en tire. Tout est écrit en entiers de
16 bits : un dernier chiffre arrondi autrement par un autre processeur n'y change rien.
"""

from pathlib import Path

import cv2
import numpy as np
import synth

# --------------------------------------------------------------- photos


def photos(folder: Path) -> Path:
    """Deux filtres, une trace, un nuage, une pose floue, un pixel mort, darks et flats."""
    sky = synth.field(count=200)
    rng = np.random.default_rng(5)
    x, y = np.meshgrid(np.arange(synth.W), np.arange(synth.H))
    flat = np.float32(1 - 0.3 * np.hypot(x / synth.W - 0.5, y / synth.H - 0.5))
    dark = np.float32(0.01 + 0.004 * (x > 400))
    for i in range(4):
        noise = rng.normal(0, 0.002, (2, *flat.shape))
        synth.write(folder / f"dark_{i}.fit", dark + noise[0], EXPTIME=60.0, IMAGETYP="Dark")
        synth.write(folder / f"bias_{i}.fit", 0.004 + noise[1], EXPTIME=0.0, IMAGETYP="Bias")
        for name in ("Ha", "OIII"):
            synth.write(folder / f"flat_{name}_{i}.fit", 0.5 * flat * (1 + 0.05 * i) + noise[1],
                        EXPTIME=1.0, IMAGETYP="Flat", FILTER=name)
    for name, seed in (("Ha", 0), ("OIII", 50)):
        for i in range(7):
            matrix = synth.transform(dx=3.2 * i, dy=-2.1 * i, degrees=0.3 * i)
            fwhm = 7.0 if name == "Ha" and i == 6 else 3.5
            a = synth.frame(sky, matrix, seed=seed + i, fwhm=fwhm) + synth.nebula(peak=0.03)
            if name == "Ha" and i == 2:
                along = np.arange(60, 560)
                for k in range(-1, 2):
                    a[np.int32(80 + 0.6 * along) + k, along] += 0.02
            if name == "OIII" and i == 5:  # le tiers gauche passe sous un nuage
                part = np.clip((230 - x) / 40, 0, 1)
                a = synth.SKY + (a - synth.SKY) * (1 - 0.6 * part) + 0.02 * part
            a = a * flat + dark
            a[200, 300] = 0.9
            a[int(rng.integers(50, 450)), int(rng.integers(50, 590))] += 0.5
            synth.write(folder / f"{name}_{i}.fit", a, FILTER=name, EXPTIME=60.0, IMAGETYP="Light",
                        **{"DATE-OBS": f"2026-01-01T0{i}:00:00"})
    return folder


# --------------------------------------------------------------- piles à embellir

W, H = 1800, 1240  # assez grand pour un aperçu réduit de moitié
SETS = {"gaz": ["SII", "Ha", "OIII"], "large": ["L", "R", "G", "B", "Ha"], "couleur": ["RGB"]}


def stack(folder: Path, name: str, channels=1, width=W, height=H, core=0.0) -> dict:
    """Une pile : pente du ciel, bord sombre, nébuleuse, étoiles et bruit, avec et sans étoiles.

    `core` : éclat d'un cœur très vif, plein de nuages, au milieu.
    """
    rng = np.random.default_rng(len(name) * 100 + ord(name[-1]))
    planes = {"stack": [], "full": [], "starless": []}
    count = width * height // 6000
    stars = synth.field(seed=5, count=count, width=width, height=height, peaks=(0.004, 0.9))
    yy, xx = np.mgrid[0:height, 0:width]
    for c in range(channels):
        k = rng.uniform(0.4, 1.0)
        sky = 0.01 + 0.004 * k * xx / width + 0.002 * yy / height
        sky += k * synth.nebula(width, height, 0.05) + 0.01 * k * np.exp(
            -((xx - width * (0.2 + 0.2 * c)) ** 2 + (yy - height * 0.7) ** 2) / (0.1 * width) ** 2)
        if core:
            far = (xx - width / 2) ** 2 + (yy - height / 2) ** 2
            clouds = 1 + 0.3 * np.sin(xx / 21 + c) * np.sin(yy / 17)
            sky += core * (0.6 + 0.4 * k) * clouds * np.exp(-far / (0.05 * width) ** 2)
        sky[:, : width // 50] *= 0.6
        sky = sky + rng.normal(0, 0.0012, sky.shape)
        mine = stars.copy()
        mine[:, 2] *= rng.uniform(0.3, 1.0, len(stars))
        full = synth.add_stars(sky.copy(), mine, 3.2, beta=3)
        planes["starless"].append(sky)
        planes["full"].append(full)
        planes["stack"].append(cv2.GaussianBlur(full, (0, 0), 1.0) + rng.normal(0, 5e-4, sky.shape))
    out = {"filter": name, "count": 10, "exposure": 600.0, "margin": 7}
    for kind, images in planes.items():
        out[kind] = f"{kind}-{name}.fits"
        synth.write(folder / out[kind], np.array(images if channels == 3 else images[0]),
                    roworder="BOTTOM-UP")
    return out


def stacks(folder: Path, label: str) -> list[dict]:
    """Un jeu de `SETS`, ou « petit » : aperçu à l'échelle 1:1."""
    if label == "petit":
        return [stack(folder, f, 1, 700, 500) for f in ("Ha", "OIII")]
    return [stack(folder, f, 3 if f == "RGB" else 1) for f in SETS[label]]


# --------------------------------------------------------------- recettes

HEAVY = ["stack", "optics", "starless"]
STEPS = ["crop", "gradient", "palette", "light", "denoise", "detail", "colour", "tone", "stars"]
MIX = {"palette": "CUSTOM", "vivid": {"red": 60, "blue": -50, "cyan": 30}}
RECIPES = {
    "defaut": {},
    "sur_mesure": {"gradient": 4, "zones": [[0.55, 0.45, 0.15]]},
    "tout_protege": {"gradient": 4, "zones": [[0.5, 0.5, 1.0]]},
    "gradient_3": {"gradient": 3},
    "auto": {"gradient": 5},
    "sans_recadrage": {"autocrop": 0},
    "curseurs": {"brightness": 72, "denoise": 100, "detail": 90, "saturation": 90, "degreen": 15,
                 "red": 25, "green": -10, "blue": 5, "contrast": 85, "stars": 100,
                 "starcolour": 90},
    "zero": dict.fromkeys(
        ("brightness", "denoise", "detail", "saturation", "contrast", "stars"), 0),
    "sauts": {"off": ["gradient", "denoise", "detail", "colour", "tone", "stars"]},
    "cadre": {"mirror": 1, "angle": 90, "crop_left": 12, "crop_top": 5},
    "demi_tour": {"angle": 180, "crop_right": 30},
}


def previews(palettes: list[str], names: list[str]) -> list[tuple[dict, str | None]]:
    """Toutes les palettes, toutes les étapes, tous les réglages : (recette, vue)."""
    cases = [({"palette": p}, None) for p in palettes] + [(r, None) for r in RECIPES.values()]
    cases += [({}, view) for view in (*HEAVY, *STEPS)]
    cases += [({"palette": p}, "glow") for p in palettes]
    cases += [(RECIPES[k], "glow") for k in ("sur_mesure", "auto", "sauts", "cadre")]
    cases += [({}, "mask"), (RECIPES["cadre"], "mask")]
    cases += [(MIX, None), ({**MIX, "mix": {n: [0.5, -0.2, 0.7] for n in names}}, None)]
    return cases + [({**MIX, "base": p, "mix": {names[0]: [0.6, 0.4, 0.1]}}, None)
                    for p in palettes]


def loupes() -> list[tuple[dict, float, float, str | None]]:
    """Zone 1:1, au centre, dans un coin, tournée, et à chaque étape : (recette, x, y, vue)."""
    cases = [({}, 0.5, 0.45, None), ({}, 0, 1, None), ({"angle": 33, "mirror": 1}, 0.4, 0.6, None),
             ({"angle": -90}, 0.9, 0.1, None), (RECIPES["curseurs"], 0.5, 0.5, None),
             (RECIPES["sauts"], 0.5, 0.5, None)]
    cases += [({}, 0.5, 0.5, view) for view in (*HEAVY, *STEPS, "glow", "mask")]
    return [*cases, ({**RECIPES["sur_mesure"], "angle": 33}, 0.4, 0.6, "glow")]


EXPORTS = [{}, {"angle": 11, "crop_left": 8}, {**RECIPES["curseurs"], "angle": 90, "mirror": 1}]
