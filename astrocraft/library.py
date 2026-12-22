"""Inventaire des photos : lit les en-têtes FITS et classe chaque fichier tout seul."""

import hashlib
import math
import os
import re
import warnings
from pathlib import Path

from astropy.io import fits

from .errors import UserError

FITS_SUFFIXES = {".fits", ".fit", ".fts"}
OTHER_PHOTOS = {".cr2", ".cr3", ".nef", ".arw", ".dng", ".raf", ".orf", ".xisf", ".tif", ".tiff",
                ".ser", ".fz"}
MAX_FILES = 20000

# Nom interne -> graphies rencontrées dans les en-têtes (minuscules, sans séparateur)
FILTERS = {
    "Ha": {"ha", "halpha", "hα", "hydrogen", "hydrogenalpha", "h"},
    "OIII": {"oiii", "o3", "o", "oxygen"},
    "SII": {"sii", "s2", "s", "sulfur", "sulphur"},
    "L": {"l", "lum", "luminance", "clear"},
    "R": {"r", "red", "rouge"},
    "G": {"g", "green", "vert"},
    "B": {"b", "blue", "bleu"},
}
COLOUR = "RGB"  # capteur couleur (matrice de Bayer)
MONO = "Mono"  # capteur monochrome, filtre inconnu


def canonical_filter(raw: str | None, bayer: bool) -> str:
    if bayer:
        return COLOUR
    key = re.sub(r"[\s_\-]+", "", str(raw or "")).lower()
    key = re.sub(r"\d+(\.\d+)?nm$", "", key)  # « Ha 7nm » -> « ha »
    for name, spellings in FILTERS.items():
        if key in spellings:
            return name
    return re.sub(r"[^A-Za-z0-9]", "", str(raw or ""))[:12] or MONO


def classify(header, name: str, folder: str = "") -> str:
    """light | dark | flat | bias | stacked"""
    if header.get("STACKCNT", 0) or header.get("NCOMBINE", 0) or name.lower().startswith("stacked"):
        return "stacked"
    if header.get("NAXIS", 0) == 3 and header.get("BAYERPAT"):
        return "stacked"  # déjà en couleurs malgré un capteur à motif : empilée par le télescope
    # On regarde d'abord l'en-tête, puis le nom du fichier, puis celui de son dossier.
    for text in (str(header.get("IMAGETYP") or header.get("FRAME") or ""), name, folder):
        found = re.findall(r"dark|flat|bias|offset|light", text.lower())
        if "dark" in found:  # y compris « dark flat »
            return "dark"
        for word in found:
            return {"offset": "bias"}.get(word, word)
        if text and text is not name and text is not folder:
            return "light"  # l'en-tête dit autre chose : une photo
    return "light"


def named(name: str, pattern: str) -> float | None:
    """Réglage écrit dans le nom du fichier, quand l'en-tête ne le dit pas."""
    found = re.search(pattern, name, re.IGNORECASE)
    return float(found[1]) if found else None


def exposure_of(header, name: str) -> float:
    value = number(header.get("EXPTIME", header.get("EXPOSURE")), None)
    if value is None:
        return named(name, r"exp_(\d+(?:\.\d+)?)") or named(name, r"_(\d+(?:\.\d+)?)s\d*_") or 0.0
    if "EXPTIME" not in header and str(header.get("INSTRUME", "")).lower().startswith("stellina"):
        value /= 1000  # écrite en millisecondes
    return value


def number(value, default=0.0) -> float:
    try:
        return float(value)
    except (TypeError, ValueError):
        return default


def first(*values):
    return next((v for v in values if v is not None), None)


def setting(header, *names) -> float | None:
    """Réglage de la caméra, ou None si le fichier ne le dit pas."""
    for name in names:
        value = number(header.get(name), None)
        if value is not None and math.isfinite(value):
            return value
    return None


def image_hdu(hdus):
    for i, hdu in enumerate(hdus):
        if hdu.header.get("NAXIS", 0) >= 2:
            return i, hdu
    return None, None


def read_info(path: Path) -> dict | None:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        with fits.open(path, memmap=True, do_not_scale_image_data=True) as hdus:
            _, hdu = image_hdu(hdus)
            if hdu is None:
                return None
            h = hdu.header
            colour3 = h.get("NAXIS", 0) == 3 and h.get("NAXIS3", 0) == 3
            bayer = bool(h.get("BAYERPAT")) and not colour3
            stat = path.stat()
            return {
                "id": fingerprint(path, stat.st_size),
                "path": str(path),
                "name": path.name,
                "kind": classify(h, path.name, path.parent.name),
                "filter": canonical_filter(h.get("FILTER"), bayer or colour3),
                "bayer": bayer,
                "exposure": exposure_of(h, path.name),
                "gain": first(setting(h, "GAIN"), named(path.name, r"gain_(\d+)")),
                "offset": setting(h, "OFFSET", "BLKLEVEL"),
                "temperature": first(setting(h, "CCD-TEMP", "SET-TEMP", "DET-TEMP"),
                                     named(path.name, r"_(-?\d+)C(?:_|\.)")),
                "date": str(h.get("DATE-OBS", "")),
                "object": str(h.get("OBJECT", "")).strip(),
                "width": int(h["NAXIS1"]),
                "height": int(h["NAXIS2"]),
                "calibrated": str(h.get("CALSTAT", "")) != "" or path.stem.endswith("_cal"),
                "size": stat.st_size,
                "mtime": stat.st_mtime,
            }


def fingerprint(path: Path, size: int) -> str:
    """Identité d'un fichier, indépendante de son nom et de son dossier.

    Taille + trois extraits : quasi instantané, même sur des centaines de gros fichiers.
    """
    digest = hashlib.sha256(str(size).encode())
    with open(path, "rb") as f:
        for position in (0, size // 2, max(0, size - 65536)):
            f.seek(position)
            digest.update(f.read(65536))
    return digest.hexdigest()[:20]


def is_work_folder(names: list[str]) -> bool:
    """Un dossier contenant un .seq est un dossier de travail de Siril, pas des originaux."""
    return any(n.lower().endswith(".seq") for n in names)


def scan(folders: list[str], report=None) -> dict:
    frames, seen = [], set()
    ignored = {"unreadable": 0, "work": 0, "other_format": 0}
    candidates: list[Path] = []
    for folder in folders:
        root = Path(folder)
        if not root.is_dir():
            raise UserError("folder_missing", path=folder)
        for current, dirs, names in os.walk(root):
            dirs[:] = sorted(d for d in dirs if not d.startswith("."))
            fits_names = [n for n in names if Path(n).suffix.lower() in FITS_SUFFIXES]
            ignored["other_format"] += sum(Path(n).suffix.lower() in OTHER_PHOTOS for n in names)
            if is_work_folder(names):
                ignored["work"] += len(fits_names)
                continue
            for n in sorted(fits_names):
                path = Path(current) / n
                candidates.append(path)
            if len(candidates) > MAX_FILES:
                raise UserError("too_many_files", limit=MAX_FILES)
    for i, path in enumerate(candidates):
        if report:
            report(i / len(candidates), i, len(candidates))
        try:
            info = read_info(path)
        except (OSError, ValueError, KeyError, TypeError):
            info = None
        if info is None:
            ignored["unreadable"] += 1
        elif info["id"] not in seen:  # la même photo copiée deux fois ne compte qu'une fois
            seen.add(info["id"])
            frames.append(info)
    if frames and not any(f["kind"] == "light" for f in frames):
        # Rien que des images déjà empilées (Hubble, Webb, pile d'un télescope intelligent...) :
        # elles servent de départ, telles quelles
        for f in frames:
            if f["kind"] == "stacked":
                f.update(kind="light", finished=True, calibrated=True)
    return {"frames": frames, "ignored": ignored}
