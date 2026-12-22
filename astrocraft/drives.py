"""Clés USB, disques externes et autres disques, pour les proposer sans chercher leur dossier."""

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


def _windows() -> list[tuple[str, str]]:
    """Les autres lettres que celle du dossier personnel, déjà accessible en remontant."""
    own = Path.home().drive.upper()
    return [(f"{letter}:", f"{letter}:\\") for letter in string.ascii_uppercase
            if f"{letter}:" != own and os.path.isdir(f"{letter}:\\")]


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
