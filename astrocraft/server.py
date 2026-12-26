"""Serveur local : relie l'interface web au moteur. Contrat : docs/API.md."""

import asyncio
import base64
import json
import mimetypes
import os
import sys
import threading
import time
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Literal
from urllib.parse import urlsplit

from fastapi import FastAPI, Query, Request
from fastapi.concurrency import run_in_threadpool
from fastapi.exceptions import RequestValidationError
from fastapi.responses import FileResponse, JSONResponse, Response, StreamingResponse
from pydantic import BaseModel, Field

from . import (
    APP,
    COMMIT,
    __version__,
    archives,
    catalogue,
    defects,
    develop,
    drives,
    library,
    pipeline,
    quality,
    recipefile,
    stacking,
)
from .errors import UserError
from .jobs import Job, JobRunner
from .presence import Presence
from .project import Project, ProjectStore, home, read_settings, slugify, write_json
from .rig import gallery
from .rig.manager import RigManager

WEB = Path(__file__).parent / "web"
CSP = ("default-src 'self'; img-src 'self' blob: data:; object-src 'none'; "
       "base-uri 'none'; frame-ancestors 'none'")

store = ProjectStore()
jobs = JobRunner()
presence = Presence()
_settings_lock = threading.Lock()


rig = RigManager(read_settings)


@asynccontextmanager
async def lifespan(_):
    yield
    # Quitter AstroCraft ne doit pas laisser une monture tourner sans surveillance
    await run_in_threadpool(rig.disconnect)


app = FastAPI(title="AstroCraft", lifespan=lifespan, docs_url=None, redoc_url=None,
              openapi_url=None)


# --------------------------------------------------------------- protection

def allowed_hosts() -> set[str]:
    extra = os.environ.get("ASTROCRAFT_HOSTS", "")
    return {"127.0.0.1", "localhost", "::1", *(h.strip() for h in extra.split(",") if h.strip())}


@app.middleware("http")
async def guard(request: Request, call_next):
    """Un site web ouvert dans le même navigateur ne doit pas pouvoir piloter AstroCraft."""
    host = urlsplit(f"//{request.headers.get('host', '')}").hostname
    refused = host not in allowed_hosts()  # « DNS rebinding »
    if request.method not in ("GET", "HEAD") and not refused:
        origin = request.headers.get("origin")
        if origin and urlsplit(origin).netloc != request.headers.get("host"):
            refused = True
        kind = request.headers.get("content-type", "").split(";")[0].strip()
        wanted = ("application/octet-stream" if request.url.path == "/api/recipes/open"
                  else "application/json")
        # Ces types obligent le navigateur à demander la permission avant une requête externe
        if kind != wanted:
            refused = True
    if refused:
        return JSONResponse({"error": {"code": "forbidden", "params": {}}}, 403)
    presence.touch()
    response = await call_next(request)
    response.headers["Content-Security-Policy"] = CSP
    response.headers["X-Content-Type-Options"] = "nosniff"
    response.headers.setdefault("Cache-Control", "no-cache")
    return response


@app.exception_handler(UserError)
async def user_error(_, e: UserError):
    status = {"project_not_found": 404, "not_found": 404, "busy": 409}.get(e.code, 400)
    return JSONResponse({"error": e.as_dict()}, status)


@app.exception_handler(RequestValidationError)
async def invalid(_, e: RequestValidationError):
    where = ".".join(str(p) for p in e.errors()[0]["loc"][1:]) if e.errors() else ""
    return JSONResponse({"error": {"code": "invalid", "params": {"field": where}}}, 422)


# --------------------------------------------------------------- général

@app.get("/api/info")
def info():
    locales = []
    for path in sorted((APP / "locales").glob("*.json")):
        try:
            name = json.loads(path.read_text(encoding="utf-8")).get("language.name", path.stem)
        except ValueError:
            continue
        locales.append({"code": path.stem, "name": name})
    return {"version": __version__, "commit": COMMIT, "locales": locales, "home": str(home()),
            "quit": hasattr(app.state, "quit"),
            "auto_quit": getattr(app.state, "auto_quit", False)}


@app.get("/api/presence")
async def stay():
    """Connexion gardée ouverte par la page affichée ; elle tombe quand l'onglet se ferme."""
    async def beat():
        presence.enter()
        try:
            while not getattr(app.state, "closing", False):
                yield ": \n\n"
                await asyncio.sleep(1)
        finally:
            presence.leave()

    return StreamingResponse(beat(), media_type="text/event-stream")


def busy() -> bool:
    """Un travail en cours, ou un vrai télescope que le chien de garde protège du Soleil."""
    job, state = jobs.current, rig.status()
    return bool((job and job.state == "running") or state["activity"]
                or (state["connected"] and state["driver"] != "simulator"))


def stays_open() -> bool:
    """Vrai si AstroCraft doit rester ouvert même sans page : travail en cours, ou choix."""
    return busy() or not read_settings()["auto_quit"]


@app.post("/api/quit")
def leave():
    """Ferme AstroCraft : lancé d'un double-clic, il n'a pas de fenêtre à fermer."""
    if not hasattr(app.state, "quit"):
        raise UserError("not_found")
    if jobs.current:
        jobs.current.cancel()
    app.state.quit()
    return {}


@app.get("/api/settings")
def get_settings():
    return read_settings()


class SettingsBody(BaseModel):
    language: str | None = Field(None, max_length=12)
    night: bool = False
    latitude: float | None = Field(None, ge=-90, le=90)
    longitude: float | None = Field(None, ge=-180, le=180)
    indi_host: str = Field("localhost", min_length=1, max_length=253)
    indi_port: int = Field(7624, ge=1, le=65535)
    auto_quit: bool = True
    star_method: Literal["shape", "catalogue"] | None = None
    fast: bool = False


def change_settings(**changes) -> dict:
    with _settings_lock:
        merged = {**read_settings(), **changes}
        home().mkdir(parents=True, exist_ok=True)
        write_json(home() / "settings.json", merged)
    return merged


@app.put("/api/settings")
def put_settings(body: SettingsBody):
    return change_settings(**body.model_dump(exclude_unset=True))


@app.get("/api/browse")
def browse(path: str = ""):
    here = Path(path).expanduser() if path else Path.home()
    if not here.is_absolute() or not here.is_dir():
        raise UserError("folder_missing", path=path)
    folders, count = [], 0
    try:
        with os.scandir(here) as entries:
            for e in entries:
                try:
                    if e.name.startswith("."):
                        continue
                    if e.is_dir():
                        folders.append({"name": e.name, "path": str(here / e.name)})
                    elif Path(e.name).suffix.lower() in library.FITS_SUFFIXES:
                        count += 1
                except OSError:
                    continue
    except PermissionError as e:
        raise UserError("folder_forbidden", path=str(here)) from e
    shortcuts = [{"code": code, "path": str(p)} for code, p in (
        ("home", Path.home()), ("pictures", Path.home() / "Pictures"),
        ("pictures", Path.home() / "Images"), ("downloads", Path.home() / "Downloads"),
        ("downloads", Path.home() / "Téléchargements"), ("captures", store.root),
    ) if p.is_dir()]
    shortcuts += [{"code": "drive", **d} for d in drives.drives()]
    return {"path": str(here), "parent": str(here.parent) if here.parent != here else None,
            "folders": sorted(folders, key=lambda f: f["name"].lower()), "fits": count,
            "shortcuts": shortcuts, "mount_first": sys.platform == "linux"}


@app.get("/api/job")
def job_status():
    return jobs.current.as_dict() if jobs.current else None


@app.post("/api/job/cancel")
def job_cancel():
    if jobs.current:
        jobs.current.cancel()
    return job_status()


# --------------------------------------------------------------- projets

def describe(project: Project) -> dict:
    stored = pipeline.load_frames(project)
    frames = pipeline.graded(project, stored)
    data = project.data
    counts = {k: sum(f["kind"] == k for f in frames)
              for k in ("light", "dark", "flat", "bias", "stacked")}
    lights = [f for f in frames if f["kind"] == "light"]
    counts["kept"] = sum(f["keep"] for f in lights)
    filters: dict[str, dict] = {}
    for f in lights:
        g = filters.setdefault(f["filter"], {"filter": f["filter"], "count": 0, "kept": 0,
                                             "exposure": 0})
        g["count"] += 1
        if f["keep"]:
            g["kept"] += 1
            g["exposure"] += f["exposure"]
    wanted = None
    if data["wanted"]:
        have = {f["id"] for f in frames}
        used = [w for w in data["wanted"] if w["used"]]
        missing = [w["name"] for w in used if w["id"] not in have]
        wanted = {"total": len(used), "found": len(used) - len(missing), "missing": missing}
    built = [{k: b.get(k) for k in ("filter", "count", "exposure", "margin", "coverage",
                                    "trails", "stars")}
             for b in data["built"]]
    names = {b["filter"] for b in built} or {f["filter"] for f in lights if f["keep"]}
    stacks = [s for b in built for s in ("RGB.r", "RGB.g", "RGB.b")
              if b["filter"] == "RGB"] + [b["filter"] for b in built if b["filter"] != "RGB"]
    stacks = stacks or sorted(develop.stack_names(names))
    return {
        "id": project.id, "name": data["name"], "path": str(project.path),
        "folders": data["folders"], "credits": data["credits"],
        "picky": data["picky"], "rejection": data["rejection"], "pixels": data["pixels"],
        "trails": data["trails"], "clouds": data["clouds"],
        "recipe": develop.sanitize(data["recipe"]), "built": built,
        "ignored": stored["ignored"], "wanted": wanted, "counts": counts,
        "filters": list(filters.values()), "heavy": pipeline.status(project, frames),
        "palettes": develop.available_palettes(names),
        "mix": develop.start_mix(stacks),
        "mixes": {p: develop.palette_mix(p, stacks)
                  for p in develop.available_palettes(names) if p != "CUSTOM"} if names else {},
        "steps": [{"id": s, "can_skip": s in develop.CAN_SKIP,
                   "params": {k: list(v) for k, v in p.items() if v}}
                  for s, p in develop.PARAMS.items()],
        "styles": develop.STYLES,
    }


@app.get("/api/projects")
def list_projects():
    return store.list()


class NameBody(BaseModel):
    name: str = Field("", max_length=200)


@app.post("/api/projects")
def create_project(body: NameBody):
    return describe(store.create(body.name))


@app.get("/api/projects/{pid}")
def get_project(pid: str):
    return describe(store.get(pid))


class PatchBody(BaseModel):
    name: str | None = Field(None, max_length=200)
    picky: str | None = None
    rejection: str | None = None
    pixels: dict | None = None
    trails: dict | None = None
    clouds: dict | None = None
    recipe: dict | None = None


@app.patch("/api/projects/{pid}")
def patch_project(pid: str, body: PatchBody):
    project, changes = store.get(pid), {}
    if body.name is not None and body.name.strip():
        changes["name"] = body.name.strip()[:80]
    if body.picky is not None:
        if body.picky not in quality.LIMITS:
            raise UserError("invalid", field="picky")
        changes["picky"] = body.picky
    if body.rejection is not None:
        if body.rejection not in stacking.REJECTION:
            raise UserError("invalid", field="rejection")
        changes["rejection"] = body.rejection
    if body.pixels is not None:
        changes["pixels"] = stacking.clean_fixes(body.pixels)
    if body.trails is not None:
        changes["trails"] = stacking.clean_trails(body.trails)
    if body.clouds is not None:
        changes["clouds"] = stacking.clean_clouds(body.clouds)
    if body.recipe is not None:
        changes["recipe"] = develop.sanitize(body.recipe)
    if changes:
        project.update(**changes)
    return describe(project)


class FolderBody(BaseModel):
    path: str | None = None


def link_folder(project: Project, path: Path) -> None:
    """Ajoute un dossier de photos au projet, sauf s'il est dans un dossier déjà choisi."""
    with project.lock:
        known = [Path(f) for f in project.data["folders"]]
        if not any(path == k or k in path.parents for k in known):
            project.update(folders=[*project.data["folders"], str(path)])


def scan_work(project: Project):
    def work(job: Job):
        def reading(p, done, total):
            job.report(0.2 * p, "scan.read", done=done, total=total)

        found = library.scan(project.data["folders"], reading)
        measures = pipeline.load_frames(project)["measures"]
        lights = [f for f in found["frames"] if f["kind"] == "light"]

        def measuring(p, done, total):
            job.report(0.2 + 0.8 * p, "scan.measure", done=done, total=total)

        quality.measure_all(lights, measures, measuring)
        write_json(project.path / "photos.json", {**found, "measures": measures})
        return {"frames": len(found["frames"])}

    return work


@app.post("/api/projects/{pid}/folders")
def add_folder(pid: str, body: FolderBody):
    project = store.get(pid)
    if body.path is not None:
        path = Path(body.path).expanduser()
        if not path.is_absolute() or not path.is_dir():
            raise UserError("folder_missing", path=body.path)
        link_folder(project, path)
    return jobs.start("scan", pid, scan_work(project)).as_dict()


@app.delete("/api/projects/{pid}/folders")
def remove_folder(pid: str, body: FolderBody):
    project = store.get(pid)
    project.update(folders=[f for f in project.data["folders"] if f != body.path])
    stored = pipeline.load_frames(project)
    roots = [Path(f) for f in project.data["folders"]]
    stored["frames"] = [f for f in stored["frames"]
                        if any(r in Path(f["path"]).parents for r in roots)]
    write_json(project.path / "photos.json", stored)
    return describe(project)


# --------------------------------------------------------------- archives publiques

@app.get("/api/archives/sources")
def archive_sources():
    return {"sources": archives.SOURCES, "suggestions": archives.suggestions(),
            "per_filter": archives.PER_FILTER, "max_per_filter": archives.MAX_PER_FILTER}


@app.get("/api/archives/search")
def archive_search(q: str = Query(max_length=200), source: str = Query(max_length=20)):
    target = archives.resolve(q)
    return {"target": target,
            "sets": [archives.public(s) for s in archives.search(target, source)]}


@app.get("/api/archives/preview/{number}")
def archive_preview(number: str):
    return Response(archives.preview(number), media_type="image/jpeg",
                    headers={"Cache-Control": "private, max-age=86400"})


class ArchiveBody(BaseModel):
    set: str = Field(max_length=40)
    filters: list[str] | None = Field(None, max_length=40)
    per_filter: int = Field(archives.PER_FILTER, ge=1, le=archives.MAX_PER_FILTER)


class JobPart:
    """Une partie d'une tâche : son avancement de 0 à 1 occupe seulement [start, end]."""

    def __init__(self, job: Job, start: float, end: float):
        self.job, self.start, self.end = job, start, end
        self.check, self.cancel = job.check, job.cancel

    def report(self, progress: float, code: str, **params) -> None:
        self.job.report(self.start + progress * (self.end - self.start), code, **params)


@app.post("/api/projects/{pid}/archives")
def archive_download(pid: str, body: ArchiveBody):
    project = store.get(pid)
    wanted = archives.known(body.set)
    archives.plan(wanted, body.filters, body.per_filter)  # refuse tout de suite un choix vide
    folder = project.path / "telechargements" / archives.folder_name(wanted)

    def work(job: Job):
        done = archives.download(wanted, body.filters, body.per_filter, folder,
                                 JobPart(job, 0, 0.8))
        with project.lock:
            link_folder(project, folder)
            if wanted["credit"] not in project.data["credits"]:
                project.update(credits=[*project.data["credits"], wanted["credit"]])
        return {**done, **scan_work(project)(JobPart(job, 0.8, 1))}

    return jobs.start("archives", pid, work).as_dict()


# --------------------------------------------------------------- catalogue d'étoiles

@app.get("/api/catalogue")
def catalogue_status():
    return catalogue.status()


@app.post("/api/catalogue")
def catalogue_download():
    def work(job: Job):
        catalogue.download(job)
        change_settings(star_method="catalogue")  # demandé pour s'en servir
        return catalogue.status()

    return jobs.start("catalogue", "", work).as_dict()


@app.delete("/api/catalogue")
def catalogue_remove():
    if jobs.current and jobs.current.state == "running":
        raise UserError("busy")
    catalogue.remove()
    return catalogue.status()


# --------------------------------------------------------------- photos gardées dans un télescope

class GalleryBody(BaseModel):
    host: str | None = Field(None, max_length=260)


@app.post("/api/gallery")
def gallery_find(body: GalleryBody):
    # POST : une page web étrangère ne doit pas pouvoir faire visiter une adresse à AstroCraft
    return gallery.find(body.host)


@app.get("/api/gallery/preview/{number}")
def gallery_preview(number: str):
    return Response(gallery.preview(number), media_type="image/jpeg",
                    headers={"Cache-Control": "private, max-age=3600"})


class GalleryChoice(BaseModel):
    set: str = Field(max_length=40)
    kinds: list[str] | None = Field(None, max_length=10)


@app.post("/api/projects/{pid}/gallery")
def gallery_download(pid: str, body: GalleryChoice):
    project = store.get(pid)
    wanted = gallery.known(body.set)
    files = gallery.choose(wanted, body.kinds)
    folder = project.path / "telechargements" / gallery.folder_name(wanted)

    def work(job: Job):
        folder.mkdir(parents=True, exist_ok=True)
        # Dès le départ : arrêté en route, le projet connaît déjà les photos reçues
        link_folder(project, folder)
        done = gallery.download(wanted, files, folder, JobPart(job, 0, 0.8))
        return {**done, **scan_work(project)(JobPart(job, 0.8, 1))}

    return jobs.start("gallery", pid, work).as_dict()


# --------------------------------------------------------------- photos

@app.get("/api/projects/{pid}/frames")
def frames(pid: str):
    keys = ("id", "name", "kind", "filter", "exposure", "date", "object", "width", "height",
            "measure", "problems", "keep", "manual")
    return [{k: f.get(k, False) for k in keys} for f in pipeline.graded(store.get(pid))]


class KeepBody(BaseModel):
    ids: list[str] = Field(max_length=library.MAX_FILES)
    keep: bool | None = None


@app.post("/api/projects/{pid}/frames")
def keep_frames(pid: str, body: KeepBody):
    project = store.get(pid)
    known = {f["id"] for f in pipeline.load_frames(project)["frames"]}
    with project.lock:
        overrides = dict(project.data["overrides"])
        for i in body.ids:
            if body.keep is None:
                overrides.pop(i, None)
            elif i in known:
                overrides[i] = body.keep
        project.update(overrides=overrides)
    return describe(project)


@app.get("/api/projects/{pid}/frames/{frame}/image")
def frame_image(pid: str, frame: str, width: int = 400):
    project = store.get(pid)
    info = next((f for f in pipeline.load_frames(project)["frames"] if f["id"] == frame), None)
    if not info:
        raise UserError("not_found")
    width = min(max(width, 64), 2400)
    # v2 : sens de lecture corrigé
    small = project.dir("cache/vignettes") / f"{frame}-{width}-v2.jpg"
    if not small.is_file():
        try:
            data = quality.thumbnail(info["path"], width)
        except (OSError, ValueError, TypeError) as e:
            raise UserError("not_found") from e
        if width > 640:  # les grandes vues ne sont pas gardées
            return Response(data, media_type="image/jpeg")
        tmp = small.with_suffix(f".{threading.get_ident()}.tmp")
        tmp.write_bytes(data)
        os.replace(tmp, small)
    # L'empreinte est dans l'adresse : cette image ne changera jamais
    return FileResponse(small, media_type="image/jpeg",
                        headers={"Cache-Control": "private, max-age=31536000, immutable"})


# --------------------------------------------------------------- calcul et rendu

@app.post("/api/projects/{pid}/build")
def build(pid: str):
    project = store.get(pid)
    return jobs.start("build", pid, lambda job: pipeline.build(project, job)).as_dict()


@app.get("/api/projects/{pid}/coverage/{name}")
def coverage(pid: str, name: str):
    project = store.get(pid)
    built = next((b for b in project.data["built"] if b["filter"] == name), None)
    path = built and project.dir("cache") / built["map"]
    if not path or not path.is_file():
        raise UserError("not_found")
    return FileResponse(path, media_type="image/png")


@app.get("/api/projects/{pid}/pixels")
def pixels(pid: str):
    return defects.describe(store.get(pid))


@app.get("/api/projects/{pid}/pixels/photo")
def pixels_photo(pid: str):
    return Response(defects.photo(store.get(pid)), media_type="image/jpeg")


@app.get("/api/projects/{pid}/pixels/zoom")
def pixels_zoom(pid: str, x: int, y: int):
    return Response(defects.zoom(store.get(pid), x, y), media_type="image/png")


@app.get("/api/projects/{pid}/trails")
def trails(pid: str):
    return defects.describe_trails(store.get(pid))


@app.get("/api/projects/{pid}/trails/{photo}/photo")
def trails_photo(pid: str, photo: str):
    return Response(defects.trail_photo(store.get(pid), photo), media_type="image/jpeg")


@app.get("/api/projects/{pid}/trails/{photo}/zoom")
def trails_zoom(pid: str, photo: str, x0: int, y0: int, x1: int, y1: int):
    return Response(defects.trail_zoom(store.get(pid), photo, [x0, y0, x1, y1]),
                    media_type="image/png")


@app.get("/api/projects/{pid}/clouds")
def clouds(pid: str):
    return defects.describe_clouds(store.get(pid))


@app.get("/api/projects/{pid}/clouds/{photo}/zoom")
def clouds_zoom(pid: str, photo: str):
    return Response(defects.cloud_zoom(store.get(pid), photo), media_type="image/png")


@app.get("/api/projects/{pid}/calibration/{name}")
def calibration(pid: str, name: str):
    project = store.get(pid)
    built = next((b for b in project.data["built"] if b["filter"] == name), None)
    path = built and (project.dir("cache") / built["stack"]).with_suffix(".jpg")
    if not path or not path.is_file():
        raise UserError("not_found")
    return FileResponse(path, media_type="image/jpeg")


class PreviewBody(BaseModel):
    recipe: dict = {}
    view: str | None = None


@app.post("/api/projects/{pid}/preview")
def preview(pid: str, body: PreviewBody):
    image, stats = develop.developer(store.get(pid)).preview(body.recipe, body.view)
    auto = {"X-Auto": ",".join(map(str, stats["auto"]))} if stats["auto"] else {}
    return Response(develop.to_jpeg(image), media_type="image/jpeg",
                    headers={**auto, "X-Computed": ",".join(stats["computed"]),
                             "X-Ms": str(stats["ms"]),
                             "X-Place": ",".join(map(str, stats["place"])),
                             "X-Size": ",".join(map(str, stats["size"]))})


@app.get("/api/projects/{pid}/palettes")
def palettes(pid: str, width: int = 220):
    project = store.get(pid)
    samples = develop.developer(project).samples(project.data["recipe"], min(max(width, 80), 480))
    return [{"id": name, "image": "data:image/jpeg;base64," + base64.b64encode(jpg).decode()}
            for name, jpg in samples]


class StepsBody(BaseModel):
    recipe: dict = {}
    width: int = Field(180, ge=80, le=480)


@app.post("/api/projects/{pid}/steps")
def steps(pid: str, body: StepsBody):
    found = develop.developer(store.get(pid)).steps(body.recipe, body.width)
    return [{"id": name, "image": "data:image/jpeg;base64," + base64.b64encode(jpg).decode()}
            for name, jpg in found]


class LoupeBody(PreviewBody):
    x: float = Field(0.5, ge=0, le=1)
    y: float = Field(0.5, ge=0, le=1)
    width: int = Field(640, ge=64, le=1600)
    height: int = Field(420, ge=64, le=1200)


@app.post("/api/projects/{pid}/loupe")
def loupe(pid: str, body: LoupeBody):
    image = develop.developer(store.get(pid)).loupe(body.recipe, body.x, body.y, body.width,
                                                    body.height, body.view)
    return Response(develop.to_jpeg(image, 94), media_type="image/jpeg")


class Screen(BaseModel):
    """Fond d'écran : sa taille en pixels, et la partie de l'image à garder."""
    width: int = Field(ge=64, le=8192)
    height: int = Field(ge=64, le=8192)
    x: float = Field(0.5, ge=0, le=1)
    y: float = Field(0.5, ge=0, le=1)
    zoom: float = Field(1, ge=1, le=10)


class ExportBody(BaseModel):
    formats: list[str]
    screen: Screen | None = None


@app.post("/api/projects/{pid}/export")
def export(pid: str, body: ExportBody):
    project = store.get(pid)
    formats = [f for f in body.formats if f in develop.FORMATS
               and (f != "screen" or body.screen)]
    screen = body.screen.model_dump() if body.screen else None
    if not formats:
        raise UserError("no_format")
    # Une image et sa recette doivent correspondre : pas d'export avec des piles périmées
    if not pipeline.status(project, pipeline.graded(project))["ready"]:
        raise UserError("outdated")
    recipe, stem = project.data["recipe"], slugify(project.data["name"])
    return jobs.start("export", pid, lambda job: develop.export(
        project, recipe, formats, stem, job, screen)).as_dict()


@app.get("/api/projects/{pid}/exports")
def exports(pid: str):
    files = [p for p in store.get(pid).dir("exports").iterdir()
             if p.suffix in (".jpg", ".png", ".tif", ".json")]
    out = [{"kind": develop.export_kind(p.name), "name": p.name, "path": str(p),
            "size": p.stat().st_size, "date": p.stat().st_mtime} for p in files]
    return sorted(out, key=lambda f: (-f["date"], f["name"]))


@app.get("/api/projects/{pid}/exports/{name}")
def export_file(pid: str, name: str):
    folder = store.get(pid).dir("exports")
    path = next((p for p in folder.iterdir() if p.name == name and p.is_file()), None)
    if not path:
        raise UserError("not_found")
    return FileResponse(path, filename=name, content_disposition_type="inline")


@app.get("/api/projects/{pid}/recipe")
def recipe(pid: str):
    project = store.get(pid)
    body = json.dumps(recipefile.build(project), ensure_ascii=False, indent=2)
    name = f"{slugify(project.data['name'])}.json"
    return Response(body, media_type="application/json",
                    headers={"Content-Disposition": f'attachment; filename="{name}"'})


@app.post("/api/recipes/open")
async def open_recipe(request: Request):
    limit, data = 2**30, bytearray()  # un TIFF 16 bits plein format pèse plusieurs centaines de Mo
    async for part in request.stream():
        data += part
        if len(data) > limit:
            raise UserError("file_too_big")
    loaded = recipefile.load(bytes(data))
    project = store.create(loaded["name"] or time.strftime("%Y-%m-%d"))
    recipefile.apply(project, loaded)
    return {"project": describe(project), "same_algorithms": loaded["same_algorithms"],
            "fast": loaded["fast"]}


# --------------------------------------------------------------- télescope

@app.get("/api/rig")
def rig_status():
    return rig.status()


class ConnectBody(BaseModel):
    driver: str
    host: str | None = Field(None, max_length=253)
    port: int | None = Field(None, ge=1, le=65535)


@app.post("/api/rig/connect")
def rig_connect(body: ConnectBody):
    rig.connect(body.driver, body.host, body.port)
    return rig.status()


@app.post("/api/rig/disconnect")
def rig_disconnect():
    rig.disconnect()
    return rig.status()


@app.get("/api/rig/discover")
def rig_discover():
    return rig.discover()


@app.get("/api/targets")
def targets():
    settings = read_settings()
    return rig.targets(settings["latitude"], settings["longitude"])


class GotoBody(BaseModel):
    target: str | None = None
    ra: float | None = None
    dec: float | None = None


@app.post("/api/rig/goto")
def rig_goto(body: GotoBody):
    rig.goto(target=body.target, ra=body.ra, dec=body.dec)
    return rig.status()


@app.post("/api/rig/stop")
def rig_stop():
    rig.stop()
    return rig.status()


@app.post("/api/rig/park")
def rig_park():
    rig.park()
    return rig.status()


@app.post("/api/rig/unpark")
def rig_unpark():
    rig.unpark()
    return rig.status()


class FocusBody(BaseModel):
    steps: int = Field(ge=-100000, le=100000)


@app.post("/api/rig/focus")
def rig_focus(body: FocusBody):
    rig.focus(body.steps)
    return rig.status()


class ShotBody(BaseModel):
    exposure: float
    filter: str | None = None


@app.post("/api/rig/shot")
def rig_shot(body: ShotBody):
    rig.take_shot(body.exposure, body.filter)
    return rig.status()


@app.get("/api/rig/shot.jpg")
def rig_shot_image():
    data = rig.shot_jpeg()
    if not data:
        raise UserError("not_found")
    return Response(data, media_type="image/jpeg")


class SessionBody(BaseModel):
    project: str
    target: str
    plan: list[dict] = Field(min_length=1, max_length=50)


@app.post("/api/rig/session")
def rig_session(body: SessionBody):
    rig.start_session(store.get(body.project), body.target, body.plan)
    return rig.status()


@app.post("/api/rig/session/stop")
def rig_session_stop():
    rig.stop_session()
    return rig.status()


# --------------------------------------------------------------- interface

@app.get("/{path:path}")
def web(path: str):
    folder, file = WEB, WEB / (path or "index.html")
    if path == "icon.svg":
        folder, file = APP, APP / path
    elif path.startswith("locales/"):
        folder, file = APP / "locales", APP / path
    file = file.resolve()
    if folder.resolve() not in file.parents or not file.is_file():
        raise UserError("not_found")
    return FileResponse(file, media_type=mimetypes.guess_type(file.name)[0])
