"""Étapes lourdes, en graphe avec cache sur disque.

    poses ──► analyse ──► empilement ──► netteté optique ──► sans étoiles
              (par pose)  (par filtre)   (par filtre)        (par filtre)

Chaque résultat porte une signature : le condensé de ses réglages ET de la signature de ce
dont il dépend. Changer un réglage change la signature de cette étape et des suivantes
seulement ; tout le reste est relu. Revenir à un ancien réglage retrouve l'ancien résultat.
"""

import hashlib
import json
import os
import time
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

import cv2
import numpy as np
from astropy.io import fits

from . import catalogue, develop, library, quality, skymap, stacking, stars
from .errors import UserError
from .fitsio import FitsImage
from .jobs import Job
from .project import Project, read_settings, write_json

OPTICS_VERSION = 7
STARLESS_VERSION = 8  # retrait d'après la forme ; d'après le catalogue : `skymap.VERSION`
CACHE_LIMIT = int(float(os.environ.get("ASTROCRAFT_CACHE_GB", 15)) * 1e9)


def signature(*parts) -> str:
    text = json.dumps(parts, sort_keys=True, default=str)
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def load_frames(project: Project) -> dict:
    try:
        return json.loads((project.path / "photos.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {"frames": [], "ignored": {}, "measures": {}}


def graded(project: Project, stored: dict | None = None) -> list[dict]:
    stored = stored or load_frames(project)
    lights = [f for f in stored["frames"] if f["kind"] == "light"]
    others = [{**f, "keep": True, "problems": [], "measure": None}
              for f in stored["frames"] if f["kind"] != "light"]
    data = project.data
    return quality.grade(lights, stored["measures"], data["picky"], data["overrides"]) + others


class Dead:
    """Pixels morts d'une taille d'image.

    Ils se cherchent dans les photos de tous les filtres : ajouter un filtre peut donc changer les
    piles des autres. Leur condensé est gardé dans le cache, pour ne refaire ces piles que s'ils
    ont changé.
    """

    def __init__(self, cache: Path, frames: list[dict], shape: tuple[int, int]):
        self.photos = [f for f in frames
                       if f["kind"] == "light" and (f["width"], f["height"]) == shape]
        self.sample = [f["id"] for f in stacking.stuck_sample(self.photos)]
        self.key = signature("stuck", stacking.ANALYSIS, self.sample)
        self.note = cache / f"morts-{self.key}.json"

    @property
    def mark(self):
        """Ce que la signature d'une pile en retient."""
        if not self.sample:
            return []
        try:
            return json.loads(self.note.read_text(encoding="utf-8"))["pixels"]
        except (OSError, ValueError, KeyError):
            return ["?", self.key]  # pas encore cherchés : aucune pile du cache ne correspond

    def search(self) -> np.ndarray | None:
        """Les cherche, sauf si c'est déjà fait."""
        if self.mark != ["?", self.key]:
            return None
        found = stacking.find_stuck(self.photos)
        write_json(self.note, {"count": len(found), "pixels":
                               signature(found.tobytes().hex()) if len(found) else []})
        return found


class Plan:
    """Ce qu'il faut pour chaque filtre, et ce qui est déjà dans le cache."""

    def __init__(self, project: Project, frames: list[dict]):
        self.project = project
        self.cache = project.dir("cache")
        self.frames = frames
        self.groups, self.skipped = stacking.group_lights(frames)
        lights = {f["id"]: f for f in frames if f["kind"] == "light"}
        # On garde la référence d'une fois à l'autre, même écartée de l'empilement :
        # elle ne fixe que le cadrage, et en changer obligerait à tout réempiler.
        shape = {(f["width"], f["height"]) for v in self.groups.values() for f in v}
        if any(f.get("finished") for v in self.groups.values() for f in v):
            shape = set()  # images de tailles diverses : la plus grande fixe le cadre
        reference = lights.get(project.data["reference"])
        if not reference or (reference["width"], reference["height"]) not in shape:
            reference = stacking.choose_reference(self.groups)
        self.reference = reference
        amount = develop.sanitize(project.data["recipe"])["optics"]
        self.method = catalogue.method()
        self.fast = read_settings()["fast"]
        fixes = stacking.clean_fixes(project.data["pixels"])
        choice = stacking.clean_trails(project.data["trails"])
        cloudy = stacking.clean_clouds(project.data["clouds"])
        self.nodes = {}
        for name, group in self.groups.items():
            # Chaque photo reçoit les fichiers pris avec ses réglages (durée, gain, température)
            by_path = {f["path"]: f["id"] for f in frames}
            chosen, keys = {}, {}
            for f in group:
                picked = stacking.pick_calibration(frames, [f])
                key = signature({k: sorted(by_path[p] for p in v) for k, v in picked.items()})
                chosen[key], keys[f["id"]] = picked, key
            cal_key = next(iter(chosen)) if len(chosen) == 1 else signature(sorted(keys.items()))
            # Garder une trace ne concerne que le filtre de sa photo
            streaks = {**choice, "keep": [k for k in choice["keep"] if k[0] in keys]
                       if choice["mask"] else []}
            veils = {**cloudy, "keep": [k for k in cloudy["keep"] if k in keys]
                     if cloudy["mask"] else []}
            dead = Dead(self.cache, frames, (group[0]["width"], group[0]["height"])).mark
            stack = signature("stack", stacking.VERSION, name, sorted(f["id"] for f in group),
                              dead, cal_key, project.data["rejection"], reference["id"],
                              *([fixes] if fixes != stacking.FIXES else []),
                              *(["trails", streaks] if streaks != stacking.TRAILS else []),
                              *(["clouds", veils] if veils != stacking.CLOUDS else []))
            optics = signature("optics", OPTICS_VERSION, stack, amount,
                               *(["fast"] if self.fast else [])) if amount else stack
            bare = signature(STARLESS_VERSION, optics) if self.method != "catalogue" else \
                signature("sky", skymap.VERSION, STARLESS_VERSION, optics)
            self.nodes[name] = {
                "calibrations": chosen, "cal_keys": keys, "count": len(group),
                "calibration": stacking.describe_calibration(frames, group),
                "stack": self.cache / f"stack-{stack}.fit",
                "optics": self.cache / f"{'optics' if amount else 'stack'}-{optics}.fit",
                "starless": self.cache / f"starless-{bare}.fit",
            }
        self.amount = amount

    def status(self) -> list[dict]:
        return [{"filter": name, "count": n["count"], "calibration": n["calibration"],
                 **{k: n[k].is_file() for k in ("stack", "optics", "starless")}}
                for name, n in self.nodes.items()]

    @property
    def ready(self) -> bool:
        return all(all(s[k] for k in ("stack", "optics", "starless")) for s in self.status())


def status(project: Project, frames: list[dict]) -> dict:
    """État des étapes lourdes pour l'interface, sans rien calculer."""
    try:
        plan = Plan(project, frames)
    except UserError as e:
        return {"ready": False, "filters": [], "error": e.as_dict()}
    return {"ready": plan.ready, "filters": plan.status(), "error": None,
            "skipped": plan.skipped, "reference": plan.reference["name"]}


def write_fits(path: Path, data: np.ndarray, **keys) -> None:
    header = fits.Header()
    for key, value in keys.items():
        header[key] = value
    header["ROWORDER"] = "BOTTOM-UP"
    header["CREATOR"] = "AstroCraft"
    data = data[:, ::-1]
    tmp = path.with_suffix(".tmp")
    # Les pixels sont écrits ici, par bandes : astropy met vingt fois plus de temps
    head = fits.PrimaryHDU(data[0] if len(data) == 1 else data, header).header.tostring()
    with open(tmp, "wb") as f:
        f.write(head.encode("ascii"))
        for plane in data:
            for y in range(0, len(plane), 256):
                f.write(plane[y : y + 256].astype(">f4").tobytes())
        f.write(bytes(-data.size * 4 % 2880))  # un fichier FITS se complète par blocs
    os.replace(tmp, path)


def write_coverage(path: Path, used: np.ndarray, count: int) -> None:
    """Carte du nombre de poses utilisées par pixel : blanc = toutes, sombre = moins."""
    small = cv2.resize(used.astype(np.float32), None, fx=0.25, fy=0.25,
                       interpolation=cv2.INTER_AREA)
    ok, data = cv2.imencode(".png", (small * 255 / count + 0.5).astype(np.uint8))
    path.write_bytes(data.tobytes())


def write_calibration_view(path: Path, group: list) -> None:
    """Une photo avant et après calibration, côte à côte."""
    frame = next((f for f in group if f.calibration.dark is not None
                  or f.calibration.flat is not None), None)
    if frame is None:
        return
    with FitsImage(frame.info["path"]) as im:
        raw = im.read()
    step = max(1, round(raw.shape[1] / 700))
    views = []
    for a in (raw.copy(), frame.calibration.apply(raw, 0, 0)):
        small = cv2.resize(a, None, fx=1 / step, fy=1 / step, interpolation=cv2.INTER_AREA)
        middle = float(np.median(small))
        spread = 1.4826 * float(np.median(np.abs(small - middle))) or 1e-6
        views.append((small - middle) / spread)
    # Chaque vue est réglée sur son propre bruit de fond : les défauts restants ressortent
    pair = np.hstack([views[0], np.full((len(views[0]), 6), 9, np.float32), views[1]])
    ok, data = cv2.imencode(".jpg", (np.clip(pair / 9 + 0.35, 0, 1) * 255).astype(np.uint8))
    path.write_bytes(data.tobytes())


def read_planes(path: Path) -> list[np.ndarray]:
    with FitsImage(path) as im:
        return [im.read(c) for c in range(im.channels)]


def build(project: Project, job: Job) -> dict:
    """Calcule seulement ce qui manque."""
    started = time.monotonic()
    frames = graded(project)
    plan = Plan(project, frames)
    stuck = search_dead(plan, job)
    if stuck:
        plan = Plan(project, frames)  # le nom des piles en dépend
    before = plan.status()
    project.update(reference=plan.reference["id"])
    check_disk(plan)

    missing = [name for name, n in plan.nodes.items() if not n["stack"].is_file()]
    heavy = [name for name, n in plan.nodes.items()
             if not (n["optics"].is_file() and n["starless"].is_file())]
    split = 0.75 if missing else 0.0  # part de la barre de progression pour l'empilement
    if missing:
        build_stacks(plan, missing, stuck, job, lambda p, *a, **k: job.report(p * split, *a, **k))
    if heavy:
        build_star_steps(plan, heavy, job,
                         lambda p, *a, **k: job.report(split + p * (1 - split), *a, **k))

    built, lost = [], []
    for name, n in plan.nodes.items():
        info = json.loads(n["stack"].with_suffix(".json").read_text(encoding="utf-8"))
        lost += info["lost"]
        built.append({"filter": name, "count": info["count"], "exposure": info["exposure"],
                      "margin": info["margin"], "coverage": info["coverage"],
                      "trails": info["trails"],
                      "map": n["stack"].with_suffix(".png").name,
                      "stack": n["stack"].name, "full": n["optics"].name,
                      "starless": n["starless"].name,
                      "stars": how_removed(plan, n["starless"])})
    project.update(built=built)
    prune(plan)
    reused = [s["filter"] for s in before if s["stack"]]
    return {"built": built, "lost": lost, "skipped": plan.skipped, "reused": reused,
            "seconds": round(time.monotonic() - started, 1)}


def how_removed(plan: Plan, starless: Path) -> str:
    """shape | catalogue | unsolved (ciel non reconnu : retirées d'après leur forme)."""
    if plan.method != "catalogue":
        return plan.method
    try:
        return json.loads(starless.with_suffix(".json").read_text(encoding="utf-8"))["stars"]
    except (OSError, ValueError, KeyError):
        return "catalogue"


def find_sky(plan: Plan) -> dict | None:
    """Reconnaît le ciel une fois pour tous les filtres : leurs piles sont superposées."""
    try:
        with fits.open(plan.reference["path"]) as hdus:
            hint = skymap.place(library.image_hdu(hdus)[1].header)
    except (OSError, ValueError, AttributeError):
        return None
    if hint is None:
        return None
    for node in sorted(plan.nodes.values(), key=lambda n: -n["count"]):
        with FitsImage(node["stack"]) as im:
            image = im.read(1 if im.channels == 3 else 0)
        try:
            found = skymap.locate(image, hint)
        except (OSError, ValueError, KeyError, zipfile.BadZipFile, zlib.error):
            return None  # catalogue abîmé : l'ancienne méthode prend la suite
        if found:
            return found
    return None


def check_disk(plan: Plan) -> None:
    import shutil

    f = plan.reference
    size = f["width"] * f["height"] * 4 * (3 if f["filter"] == "RGB" else 1)
    todo = sum(not s[k] for s in plan.status() for k in ("stack", "optics", "starless"))
    free = shutil.disk_usage(plan.cache).free
    if todo * size * 1.1 > free:
        raise UserError("disk_full", need=round(todo * size / 1e9, 1), free=round(free / 1e9, 1))


def search_dead(plan: Plan, job: Job) -> dict:
    """Pixels morts pas encore cherchés, par taille d'image."""
    out = {}
    for group in plan.groups.values():
        shape = group[0]["width"], group[0]["height"]
        job.check()
        found = Dead(plan.cache, plan.frames, shape).search()
        if found is not None:
            out[shape] = found
    return out


def build_stacks(plan: Plan, names: list[str], stuck: dict, job: Job, report) -> None:
    if plan.reference.get("finished"):
        for i, name in enumerate(names):
            job.check()
            report(i / len(names), "stack.stack", filter=name, count=1)
            info = plan.groups[name][0]
            data, used, about = stacking.adopt(info, plan.reference)
            path = plan.nodes[name]["stack"]
            write_coverage(path.with_suffix(".png"), used, 1)
            write_json(path.with_suffix(".json"), about)
            write_fits(path, data, FILTER=name, STACKCNT=1, LIVETIME=info["exposure"])
        return
    folder = plan.project.dir("cache/poses")
    calibrations, prepared, stuck = {}, {}, dict(stuck)
    for name in names:
        n = plan.nodes[name]
        report(0.0, "stack.calibrate", filter=name)
        for key, chosen in n["calibrations"].items():
            if key not in calibrations:
                with FitsImage(plan.groups[name][0]["path"]) as im:
                    bayer = stacking.bayer_pattern(im.header, im.height, im._flip)
                calibrations[key] = stacking.build_calibration(chosen, bayer, job)
        shape = plan.groups[name][0]["width"], plan.groups[name][0]["height"]
        if shape not in stuck:
            stuck[shape] = stacking.find_stuck(Dead(plan.cache, plan.frames, shape).photos)
        prepared[name] = [stacking.Frame(f, calibrations[n["cal_keys"][f["id"]]],
                                         stuck=stuck[shape])
                          for f in plan.groups[name]]
        write_calibration_view(n["stack"].with_suffix(".jpg"), prepared[name])
    todo = [(f, signature(plan.nodes[name]["cal_keys"][f.info["id"]], f.stuck.tobytes().hex())
             if len(f.stuck) else plan.nodes[name]["cal_keys"][f.info["id"]])
            for name in names for f in prepared[name]]
    reference = next((f for f, _ in todo if f.info["id"] == plan.reference["id"]), None)
    if reference is None:
        reference = stacking.Frame(plan.reference, stacking.Calibration())
        todo.append((reference, "reference"))

    fixes = stacking.clean_fixes(plan.project.data["pixels"])

    def prepare(frame, key):
        stacking.analyse_cached(frame, key, folder)
        stacking.choose_fixes(frame, fixes)

    colours = 3 if plan.reference["filter"] == "RGB" else 1
    pixels = plan.reference["width"] * plan.reference["height"]
    workers = stacking.worker_count(pixels * 4 * (2 + 4 * colours))
    with ThreadPoolExecutor(workers) as pool:
        futures = [pool.submit(prepare, f, key) for f, key in todo]
        try:
            for i, future in enumerate(as_completed(futures), 1):
                future.result()
                report(0.25 * i / len(futures), "stack.stars", done=i, total=len(futures))
        except BaseException:
            pool.shutdown(cancel_futures=True)
            raise

    total, done = sum(len(prepared[n]) for n in names), 0
    for name in names:
        group = prepared[name]
        base, share = 0.25 + 0.75 * done / total, 0.75 * len(group) / total

        def progress(p, base=base, share=share, name=name, count=len(group)):  # noqa: B008
            report(base + share * p, "stack.stack", filter=name, count=count)

        progress(0)
        data, used, info = stacking.stack_filter(group, reference, plan.project.data["rejection"],
                                           job, progress,
                                           stacking.clean_trails(plan.project.data["trails"]),
                                           stacking.clean_clouds(plan.project.data["clouds"]))
        path = plan.nodes[name]["stack"]
        write_coverage(path.with_suffix(".png"), used, info["count"])
        write_json(path.with_suffix(".json"), info)
        write_fits(path, data, FILTER=name, STACKCNT=info["count"], LIVETIME=info["exposure"],
                   **{"DATE-OBS": group[0].info["date"]})
        done += len(group)


def build_star_steps(plan: Plan, names: list[str], job: Job, report) -> None:
    progress = dict.fromkeys(names, 0.0)
    sky = None
    if plan.method == "catalogue" and any(not plan.nodes[n]["starless"].is_file() for n in names):
        report(0.0, "stars.locate")
        sky = find_sky(plan)

    def tell(name, value, code):
        progress[name] = value
        report(sum(progress.values()) / len(names), code, filter=name)

    def work(name):
        n = plan.nodes[name]
        if n["optics"].is_file():
            planes = read_planes(n["optics"])
        else:
            planes = read_planes(n["stack"])
            for c, plane in enumerate(planes):
                planes[c] = stars.sharpen_optics(
                    plane, plan.amount,
                    lambda p, c=c: tell(name, 0.4 * (c + p) / len(planes), "stars.optics"),
                    fast=plan.fast)
            write_fits(n["optics"], np.stack(planes), FILTER=name)
        if not n["starless"].is_file():
            for c, plane in enumerate(planes):
                def told(p, c=c):
                    tell(name, 0.4 + 0.6 * (c + p) / len(planes), "stars.remove")

                planes[c] = stars.remove_known_stars(plane, f"{name}/{c}", sky["stars"], told) \
                    if sky else stars.remove_stars(plane, f"{name}/{c}", told)
            if plan.method == "catalogue":
                write_json(n["starless"].with_suffix(".json"),
                           {"stars": "catalogue" if sky else "unsolved",
                            **{k: v for k, v in (sky or {}).items() if k != "stars"}})
            write_fits(n["starless"], np.stack(planes), FILTER=name)

    pixels = plan.reference["width"] * plan.reference["height"]
    with ThreadPoolExecutor(min(3, stacking.worker_count(pixels * 4 * 14))) as pool:
        futures = [pool.submit(work, name) for name in names]
        try:
            for future in as_completed(futures):
                future.result()
        except BaseException:
            job.cancel()  # arrête aussi les autres filtres au prochain compte rendu
            pool.shutdown(cancel_futures=True)
            raise


def prune(plan: Plan) -> None:
    """Oublie les plus vieux résultats quand le cache dépasse sa limite."""
    current = {n[k] for n in plan.nodes.values() for k in ("stack", "optics", "starless")}
    for n in current:
        os.utime(n)
    files = sorted(plan.cache.glob("*.fit"), key=lambda p: p.stat().st_mtime)
    total = sum(p.stat().st_size for p in files)
    for p in files:
        if total <= CACHE_LIMIT:
            break
        if p not in current:
            total -= p.stat().st_size
            p.unlink()
            p.with_suffix(".json").unlink(missing_ok=True)
            p.with_suffix(".png").unlink(missing_ok=True)
            p.with_suffix(".jpg").unlink(missing_ok=True)
