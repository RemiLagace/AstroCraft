"""Catalogue d'étoiles : un seul fichier, téléchargé une fois à la demande de l'utilisateur.

« G18 » de HNSKY (Han Kleijn), tiré de Gaia eDR3 (ESA/Gaia/DPAC). Environ 1 Go : il n'est pas fourni
avec AstroCraft. Une connexion coupée reprend là où elle s'est arrêtée, même après avoir fermé le
programme, et le fichier n'est utilisé qu'une fois sa somme de contrôle vérifiée.
"""

import hashlib
import os
import shutil
import time

from . import archives, skymap
from .errors import UserError
from .project import read_settings

URL = "https://downloads.sourceforge.net/project/hnsky/star_databases/g18_star_database_mag18.zip"
SIZE = 992_590_889
SHA256 = "8f3871037a091ec73dd98a290b0b025bd39904a5eacd57834b681b3bb6591d9f"
CHUNK = 1 << 18
TRIES = 6  # échecs de suite sans rien recevoir avant d'abandonner


def ready() -> bool:
    return skymap.path().is_file()


def method() -> str:
    """Comment reconnaître les étoiles : catalogue (s'il est là, et voulu) ou shape."""
    return "catalogue" if ready() and read_settings()["star_method"] != "shape" else "shape"


def status() -> dict:
    part = skymap.path().with_suffix(".part")
    received = SIZE if ready() else part.stat().st_size if part.is_file() else 0
    return {"ready": ready(), "bytes": SIZE, "received": min(received, SIZE),
            "method": method()}


def remove() -> None:
    for path in (skymap.path(), skymap.path().with_suffix(".part")):
        path.unlink(missing_ok=True)
    skymap.forget()


def download(job) -> dict:
    target = skymap.path()
    if ready():
        return status()
    part = target.with_suffix(".part")
    target.parent.mkdir(parents=True, exist_ok=True)
    if part.is_file() and part.stat().st_size > SIZE:
        part.unlink()
    have = part.stat().st_size if part.is_file() else 0
    free = shutil.disk_usage(target.parent).free
    if SIZE - have + 2e8 > free:
        raise UserError("disk_full", need=round((SIZE - have + 2e8) / 1e9, 1),
                        free=round(free / 1e9, 1))
    failed = 0
    while have < SIZE:
        before, trouble = have, None
        try:
            have = _receive(part, have, job)
        except UserError as e:
            trouble = e
            if e.code != "archive_unreachable":
                raise
        except OSError as e:  # connexion coupée, ou disque plein
            if shutil.disk_usage(target.parent).free < CHUNK * 4:
                raise UserError("save_failed") from e
        have = part.stat().st_size if part.is_file() else 0
        failed = 0 if have > before else failed + 1
        if failed >= TRIES:
            raise trouble or UserError("archive_unreachable", source="sourceforge.net")
        if have < SIZE:
            _wait(job, min(2**failed, 15))
    _verify(part, job)
    os.replace(part, target)
    skymap.forget()
    return status()


def _wait(job, seconds: float) -> None:
    for _ in range(int(seconds * 5)):
        job.check()
        time.sleep(0.2)


def _receive(part, have: int, job) -> int:
    with archives.connect(URL, span=(have, SIZE), timeout=30) as r:
        if r.status != 206:  # ce serveur ne sait pas reprendre : on recommence du début
            have = 0
        first, start = have, time.monotonic()
        with open(part, "ab" if have else "wb") as f:
            while have < SIZE:
                piece = r.read(CHUNK)
                if not piece:
                    break
                f.write(piece[: SIZE - have])
                have += len(piece)
                spent = time.monotonic() - start  # trop tôt, l'estimation n'a pas de sens
                left = round((SIZE - have) * spent / (have - first)) if spent > 5 else None
                job.report(0.97 * min(have / SIZE, 1), "catalogue.download",
                           size=round(have / 1e6), total=round(SIZE / 1e6), left=left)
    return have


def _verify(part, job) -> None:
    digest = hashlib.sha256()
    with open(part, "rb") as f:
        done = 0
        while piece := f.read(1 << 22):
            digest.update(piece)
            done += len(piece)
            job.report(0.97 + 0.03 * done / SIZE, "catalogue.check")
    if digest.hexdigest() != SHA256:
        part.unlink()
        raise UserError("catalogue_damaged")
