"""Montre ce qu'AstroCraft a trouvé à corriger, pour que l'utilisateur accepte ou refuse.

Trois sortes : défauts du capteur, traces de satellites, nuages partiels.
"""

import json
import threading

import cv2
import numpy as np

from . import pipeline, register, stacking
from .errors import UserError
from .exact import hypot
from .fitsio import FitsImage
from .jobs import Job
from .project import Project
from .quality import autostretch

SHOWN = 60  # défauts entourés de chaque sorte : les plus marqués, sinon l'image est illisible
_lock = threading.Lock()
_last: tuple = (None, None)


def examine(project: Project) -> tuple[stacking.Frame, np.ndarray]:
    """La photo de référence avec ses défauts, et leurs valeurs d'origine (gardées en mémoire)."""
    global _last
    frames = pipeline.graded(project)
    plan = pipeline.Plan(project, frames)
    info = plan.reference
    if info.get("finished") or FitsImage(info["path"]).channels != 1:
        raise UserError("not_found")
    chosen = stacking.pick_calibration(frames, [info])
    same = [f for f in frames if f["kind"] == "light"
            and (f["width"], f["height"]) == (info["width"], info["height"])]
    key = pipeline.signature(project.id, info["id"], chosen, sorted(f["id"] for f in same))
    with _lock:
        if _last[0] != key:
            with FitsImage(info["path"]) as im:
                bayer = stacking.bayer_pattern(im.header, im.height, im._flip)
            calibration = stacking.build_calibration(chosen, bayer, Job("pixels", project.id))
            frame = stacking.Frame(info, calibration, stuck=stacking.find_stuck(same))
            frame.open()
            try:
                stacking.find_defects(frame)
                original = frame.calibration.apply(
                    frame.image.read(), 0, 0).ravel()[frame.odd[0]]
            finally:
                frame.close()
            _last = key, (frame, original)
        return _last[1]


def groups(where: np.ndarray, width: int, height: int) -> list[dict]:
    """Pixels morts voisins réunis en un seul défaut : une colonne se juge d'un coup."""
    if not len(where):
        return []
    mask = np.zeros((height, width), np.uint8)
    mask.ravel()[where] = 1
    _, _, stats, _ = cv2.connectedComponentsWithStats(mask, connectivity=8)
    return [{"box": [int(x), int(y), int(x + w - 1), int(y + h - 1)], "count": int(n)}
            for x, y, w, h, n in stats[1:][np.argsort(-stats[1:, 4])]]


def describe(project: Project) -> dict:
    frame, original = examine(project)
    width, height = frame.info["width"], frame.info["height"]
    where, values = frame.odd
    lone = ~np.isin(where, frame.stuck)
    gap = (original - values)[lone]
    order = np.argsort(-np.abs(gap))[:SHOWN]
    y, x = np.divmod(where[lone][order], width)
    dead = groups(frame.stuck, width, height)
    return {
        "photo": frame.info["name"], "width": width, "height": height,
        "dead": [{**d, "kind": "dead"} for d in dead[:SHOWN]],
        "isolated": [{"box": [int(a), int(b), int(a), int(b)], "count": 1,
                      "kind": "hot" if g > 0 else "cold"}
                     for a, b, g in zip(x, y, gap[order], strict=True)],
        "total": {"dead": len(frame.stuck), "isolated": int(lone.sum())},
        "choice": stacking.clean_fixes(project.data["pixels"]),
    }


def _grey(a: np.ndarray) -> np.ndarray:
    return a.mean(axis=0) if len(a) == 3 else a[0]


def _read(frame: stacking.Frame, fixed: bool, *box) -> np.ndarray:
    view = stacking.Frame(frame.info, frame.calibration, odd=frame.odd if fixed else None)
    view.open()
    try:
        return view.read(*box)
    finally:
        view.close()


def photo(project: Project, width: int = 1400) -> bytes:
    """La photo telle quelle, réduite : c'est sur elle que les défauts sont entourés."""
    frame, _ = examine(project)
    a = _grey(_read(frame, True, 0, frame.info["height"], 0, frame.info["width"]))
    scale = min(1.0, width / a.shape[1])
    a = cv2.resize(a, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
    ok, data = cv2.imencode(".jpg", autostretch(a), [cv2.IMWRITE_JPEG_QUALITY, 85])
    return data.tobytes()


def zoom(project: Project, x: int, y: int, side: int = 30, scale: int = 10) -> bytes:
    """Un défaut de près : tel quel à gauche, corrigé à droite, avec le même contraste."""
    frame, _ = examine(project)
    height, width = frame.info["height"], frame.info["width"]
    y0 = int(np.clip(y - side // 2, 0, max(0, height - side)))
    x0 = int(np.clip(x - side // 2, 0, max(0, width - side)))
    box = y0, min(height, y0 + side), x0, min(width, x0 + side)
    before, after = (_read(frame, fixed, *box) for fixed in (False, True))
    level = float(np.median(after))
    spread = max(1.4826 * float(np.median(np.abs(after - level))), 1e-6)
    views = []
    for a in (before, after):
        a = np.clip((a - level) / (16 * spread) + 0.25, 0, 1)
        a = np.dstack([a[2], a[1], a[0]] if len(a) == 3 else [a[0]] * 3)  # ordre d'OpenCV
        views.append(cv2.resize((a * 255).astype(np.uint8), None, fx=scale, fy=scale,
                                interpolation=cv2.INTER_NEAREST))
    gap = np.full((views[0].shape[0], 12, 3), 255, np.uint8)
    ok, data = cv2.imencode(".png", np.hstack([views[0], gap, views[1]]))
    return data.tobytes()


# --------------------------------------------------------------- traces de satellites

def _found(project: Project, what: str) -> list[tuple[dict, dict]]:
    """(pile, photo avec ses traces ou ses nuages) d'après le dernier empilement."""
    out = []
    for b in project.data["built"]:
        try:
            text = (project.dir("cache") / b["stack"]).with_suffix(".json").read_text("utf-8")
        except OSError:
            continue
        out += [(b, s) for s in json.loads(text).get(what, [])]
    return out


def describe_trails(project: Project) -> dict:
    frames = {f["id"]: f for f in pipeline.load_frames(project)["frames"]}
    photos, trails = {}, []
    for built, s in _found(project, "streaks"):
        f = frames.get(s["id"])
        if not f:
            continue
        photos[f["id"]] = {"name": f["name"], "width": f["width"], "height": f["height"],
                           "filter": built["filter"]}
        trails += [{"photo": f["id"], "line": t[:4], "half": t[4]} for t in s["trails"]]
    return {"photos": photos, "trails": trails,
            "choice": stacking.clean_trails(project.data["trails"])}


def _trail_photo(project: Project, photo_id: str) -> np.ndarray:
    info = next((f for f in pipeline.load_frames(project)["frames"] if f["id"] == photo_id), None)
    if not info:
        raise UserError("not_found")
    with FitsImage(info["path"]) as im:
        a = im.read(1 if im.channels == 3 else 0)
    return cv2.blur(a, (2, 2)) if info["bayer"] else a  # efface la grille de Bayer


def trail_photo(project: Project, photo_id: str, width: int = 1400) -> bytes:
    a = _trail_photo(project, photo_id)
    scale = min(1.0, width / a.shape[1])
    a = cv2.resize(a, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
    ok, data = cv2.imencode(".jpg", autostretch(a), [cv2.IMWRITE_JPEG_QUALITY, 85])
    return data.tobytes()


def _strip(a: np.ndarray, x: np.ndarray, y: np.ndarray, size: tuple[int, int]) -> np.ndarray:
    """Couloir redressé, sans son dégradé ni l'éclat des étoiles, puis réduit dans sa longueur.

    Additionner des dizaines de pixels le long de la trace la fait sortir du bruit.
    """
    strip = cv2.remap(a, np.float32(x), np.float32(y), cv2.INTER_LINEAR,
                      borderMode=cv2.BORDER_CONSTANT, borderValue=np.nan)
    level = float(np.nanmedian(strip))
    spread = 1.4826 * float(np.nanmedian(np.abs(strip - level))) or 1e-6
    strip = np.clip(np.nan_to_num(strip - level), -4 * spread, 4 * spread)
    edge = max(2, len(strip) // 6)
    strip -= np.vstack([strip[:edge], strip[-edge:]]).mean(axis=0)[None]
    return cv2.resize(strip, size, interpolation=cv2.INTER_AREA)


def trail_zoom(project: Project, photo_id: str, line: list[int]) -> bytes:
    """Le couloir d'une trace : sur la photo en haut, au même endroit de la pile en bas."""
    found = next(((b, s, t) for b, s in _found(project, "streaks") if s["id"] == photo_id
                  for t in s["trails"] if t[:4] == line), None)
    if not found:
        raise UserError("not_found")
    built, streak, (x0, y0, x1, y1, half) = found
    length = max(float(hypot(x1 - x0, y1 - y0)), 1.0)
    ux, uy = (x1 - x0) / length, (y1 - y0) / length
    along = np.linspace(0, length, int(np.clip(length, 600, 6000)))[None]
    across = np.linspace(-4 * half, 4 * half, max(90, int(8 * half)))[:, None]
    x, y = x0 + along * ux - across * uy, y0 + along * uy + across * ux
    top = _strip(_trail_photo(project, photo_id), x, y, (600, 90))
    p = register.apply(np.array(streak["matrix"]), np.column_stack([x.ravel(), y.ravel()]))
    with FitsImage(project.dir("cache") / built["stack"]) as im:
        stack = im.read(im.channels // 2)
    bottom = _strip(stack, p[:, 0].reshape(x.shape), p[:, 1].reshape(x.shape), (600, 90))
    # Le contraste de la photo sert aux deux : ce qui manque en bas a vraiment disparu
    spread = 1.4826 * float(np.median(np.abs(top - np.median(top)))) or 1e-6
    views = [np.uint8(np.clip(a / (9 * spread) + 0.3, 0, 1) * 255) for a in (top, bottom)]
    ok, data = cv2.imencode(".png", np.vstack([views[0], np.full((8, 600), 255, np.uint8),
                                               views[1]]))
    return data.tobytes()


# --------------------------------------------------------------- nuages

def describe_clouds(project: Project) -> dict:
    frames = {f["id"]: f for f in pipeline.load_frames(project)["frames"]}
    out = []
    for built, s in _found(project, "clouds"):
        f = frames.get(s["id"])
        if f:
            cells = "".join(s["zones"])
            out.append({"photo": f["id"], "name": f["name"], "filter": built["filter"],
                        "width": f["width"], "height": f["height"], "zones": s["zones"],
                        "veil": s["veil"], "part": cells.count("1") / len(cells)})
    return {"clouds": out, "choice": stacking.clean_clouds(project.data["clouds"])}


def cloud_zoom(project: Project, photo_id: str, side: int = 300) -> bytes:
    """Un carré au coeur du nuage : sur la photo à gauche, dans la pile à droite.

    Même agrandissement et même éclat pour une étoile hors du nuage : la différence est le nuage.
    """
    found = next(((b, s) for b, s in _found(project, "clouds") if s["id"] == photo_id), None)
    if not found:
        raise UserError("not_found")
    built, s = found
    a = _trail_photo(project, photo_id)
    height, width = a.shape
    zones = np.array([[int(c) for c in row] for row in s["zones"]], np.uint8)
    deep = cv2.distanceTransform(np.pad(zones, 1), cv2.DIST_L2, 5)[1:-1, 1:-1]
    row, column = np.unravel_index(np.argmax(deep), deep.shape)
    reach = min(max(width, height) / 12, width / 2, height / 2)
    cx = np.clip((column + 0.5) * width / zones.shape[1], reach, width - reach)
    cy = np.clip((row + 0.5) * height / zones.shape[0], reach, height - reach)
    move = np.array([[side / (2 * reach), 0, side / 2 - cx * side / (2 * reach)],
                     [0, side / (2 * reach), side / 2 - cy * side / (2 * reach)], [0, 0, 1]])
    with FitsImage(project.dir("cache") / built["stack"]) as im:
        stack = im.read(im.channels // 2)
    soft = max(2 * reach / side / 2, 0.5)
    views = []
    for image, m in ((a * np.float32(s["gain"]), move),
                     (stack, move @ np.linalg.inv(np.array(s["matrix"])))):
        image = cv2.GaussianBlur(np.nan_to_num(image), (0, 0), soft)
        view = cv2.warpPerspective(image, m, (side, side), flags=cv2.INTER_LINEAR)
        # Sans la lueur du ciel : ce sont les étoiles qu'on compare
        views.append(view - cv2.GaussianBlur(np.minimum(view, np.percentile(view, 95)), (0, 0), 12))
    top = max(float(np.percentile(views[1], 99.7)), 1e-6)
    views = [np.uint8(255 * np.sqrt(np.clip(v / top + 0.04, 0, 1))) for v in views]
    ok, data = cv2.imencode(".png", np.hstack([views[0], np.full((side, 12), 255, np.uint8),
                                               views[1]]))
    return data.tobytes()
