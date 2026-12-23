"""Photos gardées dans un télescope intelligent : les voir, puis les copier dans un projet.

Le Seestar partage sa mémoire sur le réseau, sans mot de passe : un dossier par objet, et à côté un
dossier « <objet>_sub » pour les photos brutes. Rien n'y est jamais écrit ni effacé.
Les chemins restent ici : l'interface ne manipule que des numéros d'ensembles déjà trouvés.
Même chose en Rust : `rust/rig/src/gallery.rs`.
"""

import hashlib
import logging
import os
import re
import shutil
import threading
import time
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path, PurePosixPath

from ..errors import UserError
from ..library import FITS_SUFFIXES, MAX_FILES
from ..project import slugify
from .alpaca import discover
from .smb import PORT, Share, SmbError

SHARE, ROOT = "EMMC Images", "MyWorks"
LOCAL_NAME = "seestar.local"  # annoncé par le télescope lui-même, si le système sait le demander
SUBS = "_sub"  # fin du nom d'un dossier de photos brutes
THUMBNAIL = "_thn.jpg"
KINDS = {
    "stacked": FITS_SUFFIXES,
    "photos": FITS_SUFFIXES,
    "pictures": {".jpg", ".jpeg", ".png", ".tif", ".tiff"},
    "videos": {".mp4", ".avi", ".mov", ".ser"},
}
DEPTH = 3  # sous-dossiers d'un objet
MAX_PREVIEW = 5_000_000
MISSING = {0xC0000034, 0xC000003A}  # fichier ou dossier absent
# Absent, interdit, en cours d'écriture, en cours d'effacement : ce fichier seulement est perdu
SKIPPED = MISSING | {0xC0000022, 0xC0000043, 0xC0000056}
RETRY_WAIT = 1.0

log = logging.getLogger(__name__)


@dataclass
class File:
    path: str  # dans le partage, avec des « \\ »
    local: PurePosixPath  # sous le dossier de l'ensemble
    kind: str
    size: int
    modified: float


@dataclass
class Set:
    host: str
    name: str
    files: list[File] = field(default_factory=list)
    thumbnail: str | None = None
    newest: tuple = (False, 0.0)  # de la vignette

    @property
    def id(self) -> str:
        return hashlib.sha256(f"{self.host}/{self.name}".encode()).hexdigest()[:16]

    def public(self) -> dict:
        kinds = []
        for kind in KINDS:
            files = [f for f in self.files if f.kind == kind]
            if files:
                kinds.append({"name": kind, "count": len(files),
                              "bytes": sum(f.size for f in files)})
        for k in kinds:  # les vidéos sont lourdes et ne s'empilent pas ici
            k["chosen"] = k["name"] != "videos" or len(kinds) == 1
        last = datetime.fromtimestamp(max(f.modified for f in self.files), UTC)
        return {"id": self.id, "name": self.name, "date": last.strftime("%Y-%m-%dT%H:%M:%SZ"),
                "preview": self.thumbnail is not None, "kinds": kinds}


_known: dict[str, Set] = {}
_lock = threading.Lock()


def address(text: str) -> tuple[str, int]:
    """« 192.168.1.20 », « seestar.local » ou « hôte:port »."""
    text = re.sub(r"^\w+://|[/\\].*$", "", text.strip())
    found = re.fullmatch(r"([\w.-]{1,253})(?::(\d{1,5}))?", text, re.ASCII)
    port = int(found[2] or PORT) if found else 0
    if not 0 < port < 65536:
        raise UserError("invalid_address")
    return found[1], port


def safe(name: str) -> str:
    """Nom accepté par tous les systèmes, et qui ne peut pas sortir du dossier."""
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f\x7f]', "_", name).rstrip(". ")[:150]
    if re.fullmatch(r"(con|prn|aux|nul|com\d|lpt\d)(\..*)?", name, re.IGNORECASE):
        name = f"_{name}"
    return name or "_"


def kind_of(name: str, folder: str) -> str | None:
    suffix = os.path.splitext(name)[1].lower()
    if suffix in FITS_SUFFIXES:
        return "stacked" if "stacked" in name.lower() else "photos"
    if suffix in KINDS["pictures"]:
        # À côté de chaque photo brute, le télescope garde la même en JPEG : inutile ici
        return None if name.lower().endswith(THUMBNAIL) or folder.endswith(SUBS) else "pictures"
    return "videos" if suffix in KINDS["videos"] else None


# ------------------------- voir

def _walk(share: Share, s: Set, path: str, local: PurePosixPath, depth: int, total: list) -> None:
    folder = path.rpartition("\\")[2]
    for e in share.entries(path):
        inside = f"{path}\\{e.name}"
        if e.name.startswith(".") or re.search(r"[\\/]", e.name):
            continue
        if e.folder:
            if depth:
                _walk(share, s, inside, local / safe(e.name), depth - 1, total)
            continue
        if e.name.lower().endswith(THUMBNAIL) and e.size <= MAX_PREVIEW:
            newest = (not folder.endswith(SUBS), e.modified)
            if s.thumbnail is None or newest > s.newest:
                s.thumbnail, s.newest = inside, newest
        kind = kind_of(e.name, folder)
        if kind and e.size:
            total[0] += 1
            if total[0] > MAX_FILES:
                raise UserError("too_many_files", limit=MAX_FILES)
            s.files.append(File(inside, local / safe(e.name), kind, e.size, e.modified))


def look(host: str) -> list[Set]:
    """Ensembles d'un télescope, les plus récents d'abord."""
    sets: dict[str, Set] = {}
    with _connect(host) as share:
        try:
            folders = share.entries(ROOT)
        except SmbError as e:
            if e.status in MISSING:  # télescope neuf : aucune photo encore
                return []
            raise
        total = [0]
        for e in folders:
            if not e.folder or e.name.startswith(".") or re.search(r"[\\/]", e.name):
                continue
            title = e.name.removesuffix(SUBS) or e.name
            s = sets.setdefault(title, Set(host, title))
            _walk(share, s, f"{ROOT}\\{e.name}", PurePosixPath(safe(e.name)), DEPTH, total)
    found = [s for s in sets.values() if s.files]
    return sorted(found, key=lambda s: (-max(f.modified for f in s.files), s.name))


def find(host: str | None = None) -> dict:
    """Photos du télescope à cette adresse ; sans adresse, du premier trouvé sur le réseau."""
    def places():
        if host:
            yield host
            return
        yield from dict.fromkeys(d["host"] for d in discover())
        yield LOCAL_NAME

    for place in places():
        try:
            sets = look(place)
        except OSError as e:
            log.info("pas de photos à %s : %s", place, e)
            if host:
                raise UserError("gallery_unreachable", host=address(host)[0]) from e
            continue
        with _lock:
            _known.update({s.id: s for s in sets})
        return {"host": place, "sets": [s.public() for s in sets]}
    raise UserError("gallery_not_found")


def known(number: str) -> Set:
    with _lock:
        if number in _known:
            return _known[number]
    raise UserError("gallery_expired")


def preview(number: str) -> bytes:
    s = known(number)
    if s.thumbnail is None:
        raise UserError("not_found")
    data = bytearray()
    try:
        with _connect(s.host) as share:
            for piece in share.read(s.thumbnail):
                data += piece
                if len(data) > MAX_PREVIEW:
                    raise UserError("not_found")
    except OSError as e:
        raise UserError("not_found") from e
    if not data.startswith(b"\xff\xd8\xff"):
        raise UserError("not_found")
    return bytes(data)


# ------------------------- copier

def choose(s: Set, kinds: list[str] | None) -> list[File]:
    if kinds is None:
        kinds = [k["name"] for k in s.public()["kinds"] if k["chosen"]]
    files = [f for f in s.files if f.kind in kinds]
    if not files:
        raise UserError("invalid", field="kinds")
    return files


def folder_name(s: Set) -> str:
    return f"telescope-{slugify(s.name)}"


def download(s: Set, files: list[File], folder: Path, job) -> dict:
    """Copie les fichiers qui manquent dans `folder`.

    Arrêté en route, il garde ce qui est complet : des heures de photos ne se recopient pas.
    """
    missing = [f for f in files if not _here(folder / f.local, f.size)]
    total, done, received = sum(f.size for f in missing), 0, 0
    folder.mkdir(parents=True, exist_ok=True)
    need, free = total + 200_000_000, shutil.disk_usage(folder).free
    if need > free:
        raise UserError("disk_full", need=round(need / 1e9, 1), free=round(free / 1e9, 1))
    failed, share = 0, None

    def tell(now: int) -> None:
        job.report(min(now / max(total, 1), 1), "archive.download", done=done,
                   total=len(missing), size=round(now / 1e6))

    try:
        for f in missing:
            for attempt in range(3):
                try:
                    share = share or _connect(s.host)
                    _copy(share, f, folder / f.local, lambda got, at=received: tell(at + got))
                    break
                except OSError as e:
                    if getattr(e, "status", 0) in SKIPPED:
                        failed += 1
                        break
                    share = _close(share)
                    lost = e
                job.check()
                if attempt == 2:
                    raise UserError("gallery_lost") from lost
                time.sleep(RETRY_WAIT * (attempt + 1))
            received += f.size
            done += 1
            tell(received)
    finally:
        _close(share)
    return {"files": len(files) - failed, "failed": failed, "folder": str(folder)}


def _here(path: Path, size: int) -> bool:
    return path.is_file() and path.stat().st_size == size


def _connect(host: str) -> Share:
    name, port = address(host)
    return Share(name, SHARE, port)


def _close(share: Share | None) -> None:
    if share:
        share.close()


def _copy(share: Share, f: File, path: Path, tell) -> None:
    part = path.with_name(f"{path.name}.part")
    try:
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            out = open(part, "wb")
        except OSError as e:
            raise UserError("save_failed") from e
        with out:
            got = 0
            for piece in share.read(f.path):
                try:
                    out.write(piece)
                except OSError as e:
                    raise UserError("save_failed") from e
                got += len(piece)
                tell(got)
        try:
            os.utime(part, (f.modified, f.modified))
            os.replace(part, path)
        except OSError as e:
            raise UserError("save_failed") from e
    finally:
        part.unlink(missing_ok=True)
