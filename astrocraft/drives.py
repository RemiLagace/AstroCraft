"""Clés USB, disques externes et autres disques, pour les proposer sans chercher leur dossier."""

import ctypes
import logging
import os
import re
import string
import subprocess
import sys
from pathlib import Path

log = logging.getLogger(__name__)
_MOUNT = re.compile(r"^.+? on (/Volumes/[^/]+) \(([^)]*)\)$", re.MULTILINE)


def _macos() -> list[tuple[str, str]]:
    # /Volumes contient aussi des liens et des disques cachés : seul mount fait la différence
    text = subprocess.run(["/sbin/mount"], capture_output=True, timeout=5).stdout.decode(
        "utf-8", "replace")
    return [(Path(path).name, path) for path, options in _MOUNT.findall(text)
            if "nobrowse" not in options.split(", ")]


def _linux() -> list[tuple[str, str]]:
    user = Path.home().name
    return [(p.name, str(p)) for base in (f"/run/media/{user}", f"/media/{user}")
            if os.path.isdir(base) for p in Path(base).iterdir() if os.path.ismount(p)]


def _letters() -> list[tuple[str, bool]]:
    """(lettre, disque réseau) de chaque lecteur de Windows, sans en ouvrir aucun."""
    kernel = ctypes.windll.kernel32
    present = kernel.GetLogicalDrives()
    return [(letter, kernel.GetDriveTypeW(f"{letter}:\\") == 4)  # 4 : DRIVE_REMOTE
            for i, letter in enumerate(string.ascii_uppercase) if present >> i & 1]


def _label(letter: str) -> str:
    """Nom donné au disque, vide s'il n'en a pas."""
    text = ctypes.create_unicode_buffer(261)
    known = ctypes.windll.kernel32.GetVolumeInformationW(
        f"{letter}:\\", text, len(text), None, None, None, None, 0)
    return text.value if known else ""


def _windows() -> list[tuple[str, str]]:
    """Les autres lettres que celle du dossier personnel, déjà accessible en remontant.

    Un disque réseau est proposé sans l'ouvrir : si son serveur est éteint, Windows attend 20 s.
    """
    own, found = Path.home().drive.upper(), []
    for letter, remote in _letters():
        path = f"{letter}:\\"
        if f"{letter}:" == own or not (remote or os.path.isdir(path)):  # lecteur vide
            continue
        label = "" if remote else _label(letter)
        found.append((f"{label} ({letter}:)" if label else f"{letter}:", path))
    return found


def drives() -> list[dict]:
    """`[{name, path}]`, dans l'ordre des noms. Sans réponse du système : liste vide."""
    find = {"darwin": _macos, "linux": _linux, "win32": _windows}.get(sys.platform)
    try:
        found = find() if find else []
    except (OSError, subprocess.SubprocessError) as e:
        log.warning("disques introuvables : %s", e)
        return []
    return [{"name": name, "path": path} for name, path in
            sorted(found, key=lambda d: d[0].lower())]
