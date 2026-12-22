"""Contrôle de qualité : mesure chaque pose et explique pourquoi l'écarter."""

import os
from concurrent.futures import ThreadPoolExecutor, as_completed

import cv2
import numpy as np
import sep

from .fitsio import FitsImage
from .register import odd_pixels

WINDOW = 2048  # les étoiles sont mesurées dans un carré central de cette taille

# Limites par rapport à la médiane des poses du même filtre
LIMITS = {
    "tolerant": {"blur": 1.8, "clouds": 0.35, "sky": 3.0, "trail": 0.45},
    "normal": {"blur": 1.4, "clouds": 0.55, "sky": 2.0, "trail": 0.6},
    "strict": {"blur": 1.2, "clouds": 0.75, "sky": 1.5, "trail": 0.7},
}


def measure_array(a: np.ndarray) -> dict:
    """Taille des étoiles (HFD), nombre, allongement et fond de ciel d'une image mono."""
    a = np.ascontiguousarray(a, dtype=np.float32)
    background = sep.Background(a, bw=64, bh=64)
    result = {"stars": 0, "hfd": None, "round": None,
              "sky": float(background.globalback), "noise": float(background.globalrms)}
    if background.globalrms <= 0:
        return result
    try:
        found = sep.extract(a - background.back(), 6.0, err=background.globalrms, minarea=6)
    except Exception:  # champ surchargé : sep abandonne ; on réessaie plus sévèrement
        try:
            found = sep.extract(a - background.back(), 40.0, err=background.globalrms, minarea=9)
        except Exception:
            return result
    # On ne garde que ce qui ressemble à une étoile non saturée
    ok = (found["flag"] == 0) & (found["a"] < 15) & (found["a"] > 0.6) & (found["b"] > 0.3)
    found = found[ok]
    result["stars"] = int(len(found))
    if len(found) < 5:
        return result
    bright = found[np.argsort(found["flux"])[-300:]]
    radius, _ = sep.flux_radius(a - background.back(), bright["x"], bright["y"],
                                6.0 * bright["a"], 0.5, normflux=bright["flux"], subpix=5)
    radius = radius[np.isfinite(radius) & (radius > 0)]
    if len(radius):
        result["hfd"] = float(2 * np.median(radius))
    result["round"] = float(np.median(bright["b"] / bright["a"]))
    return result


def measure(info: dict) -> dict:
    with FitsImage(info["path"]) as im:
        h, w = im.height, im.width
        ch = 1 if im.channels == 3 else 0
        y0, x0 = max(0, (h - WINDOW) // 2) & ~1, max(0, (w - WINDOW) // 2) & ~1
        a = im.read(ch, y0, min(h, y0 + WINDOW), x0, min(w, x0 + WINDOW))
        if im.channels == 1:  # sans darks, des points chauds passeraient pour des étoiles fines
            where, values = odd_pixels(a, info["bayer"])
            a.ravel()[where] = values
        if info["bayer"]:  # superpixel 2x2 : efface la grille de Bayer
            a = a[: a.shape[0] // 2 * 2, : a.shape[1] // 2 * 2]
            a = (a[::2, ::2] + a[1::2, ::2] + a[::2, 1::2] + a[1::2, 1::2]) / 4
        return measure_array(a)


def measure_all(frames: list[dict], cache: dict, report) -> dict:
    """Mesures par empreinte ; `cache` évite de remesurer une photo déjà vue."""
    todo = [f for f in frames if f["id"] not in cache]
    workers = min(8, max(1, (os.cpu_count() or 2) - 1))
    with ThreadPoolExecutor(workers) as pool:
        futures = {pool.submit(measure, f): f for f in todo}
        try:
            for n, future in enumerate(as_completed(futures), 1):
                f = futures[future]
                try:
                    m = future.result()
                except (OSError, ValueError, TypeError):
                    m = {"stars": 0, "hfd": None, "round": None, "sky": 0, "noise": 0,
                         "damaged": True}
                cache[f["id"]] = m
                report(n / len(todo), n, len(todo))
        except BaseException:
            pool.shutdown(cancel_futures=True)
            raise
    return cache


def grade(frames: list[dict], measures: dict, picky: str, overrides: dict) -> list[dict]:
    """Ajoute à chaque pose : mesures, problèmes trouvés, et si elle est gardée."""
    limits = LIMITS.get(picky, LIMITS["normal"])
    groups: dict = {}
    for f in frames:
        groups.setdefault((f["filter"], f["exposure"], f["width"]), []).append(f)
    out = []
    for group in groups.values():
        good = [measures[f["id"]] for f in group if f["id"] in measures]

        def median(key, values=good):
            v = [m[key] for m in values if m.get(key)]
            return float(np.median(v)) if len(v) >= 4 else None  # trop peu pour comparer

        ref = {k: median(k) for k in ("hfd", "stars", "sky")}
        for f in group:
            m = measures.get(f["id"])
            problems = []
            if m and not f.get("finished"):  # une image déjà empilée est prise telle quelle
                if m.get("damaged"):
                    problems.append("damaged")
                elif m["stars"] < 5:
                    problems.append("nostars")
                else:
                    if ref["hfd"] and m["hfd"] and m["hfd"] > limits["blur"] * ref["hfd"]:
                        problems.append("blur")
                    if ref["stars"] and m["stars"] < limits["clouds"] * ref["stars"]:
                        problems.append("clouds")
                    if ref["sky"] and m["sky"] > limits["sky"] * ref["sky"]:
                        problems.append("sky")
                    if m["round"] and m["round"] < limits["trail"]:
                        problems.append("trail")
            keep = overrides.get(f["id"], not problems)
            out.append({**f, "measure": m, "problems": problems, "keep": keep,
                        "manual": f["id"] in overrides})
    return sorted(out, key=lambda f: (f["filter"], f["date"], f["name"]))


def autostretch(a: np.ndarray) -> np.ndarray:
    """Aperçu 8 bits : rend visible une image brute, presque noire autrement."""
    med = float(np.median(a))
    mad = float(np.median(np.abs(a - med))) * 1.4826 or 1e-6
    black = max(0.0, med - 2.8 * mad)
    x = np.clip((a - black) / max(float(a.max()) - black, 1e-6), 0, 1)
    m0 = min(max((med - black) / max(float(a.max()) - black, 1e-6), 1e-6), 0.99)
    target = 0.2
    m = m0 * (target - 1) / (2 * target * m0 - target - m0)
    x = (m - 1) * x / ((2 * m - 1) * x - m)
    return (np.clip(x, 0, 1) * 255).astype(np.uint8)


def thumbnail(path: str, width: int) -> bytes:
    with FitsImage(path) as im:
        step = max(1, im.width // (width * 2)) if width < im.width else 1
        a = im.read(1 if im.channels == 3 else 0, step=step)
    if a.shape[1] > width:
        a = cv2.resize(a, (width, round(a.shape[0] * width / a.shape[1])),
                       interpolation=cv2.INTER_AREA)
    ok, jpg = cv2.imencode(".jpg", autostretch(a), [cv2.IMWRITE_JPEG_QUALITY, 85])
    return jpg.tobytes()
