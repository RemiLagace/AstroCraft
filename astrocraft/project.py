"""Un projet = un dossier contenant project.json, les piles, les captures et les exports.

Les photos originales de l'utilisateur ne sont jamais déplacées, modifiées ni supprimées.
"""

import json
import os
import re
import threading
import time
import unicodedata
from pathlib import Path

from .errors import UserError


def home() -> Path:
    return Path(os.environ.get("ASTROCRAFT_HOME") or Path.home() / "AstroCraft")


SETTINGS = {"language": None, "night": False, "latitude": None, "longitude": None,
            "indi_host": "localhost", "indi_port": 7624, "auto_quit": True, "star_method": None,
            "fast": False}


def read_settings() -> dict:
    """Réglages de l'application, communs à tous les projets."""
    try:
        saved = json.loads((home() / "settings.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        saved = {}
    return {k: saved.get(k, v) for k, v in SETTINGS.items()}


def slugify(text: str) -> str:
    text = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    return re.sub(r"[^A-Za-z0-9]+", "-", text).strip("-")[:60] or "projet"


def write_json(path: Path, data) -> None:
    """Écriture atomique : une panne de courant ne laisse pas un fichier à moitié écrit."""
    tmp = path.with_suffix(f".{threading.get_ident()}.tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp, path)


class Project:
    DEFAULTS = {
        "name": "",
        "created": 0,
        "folders": [],  # dossiers de photos choisis par l'utilisateur
        "picky": "normal",  # sévérité du tri : tolerant | normal | strict
        "overrides": {},  # empreinte -> True/False : choix manuels garder/écarter
        "rejection": "normal",  # rejet des satellites et avions : soft | normal | strong
        "pixels": {"dead": True, "isolated": True, "keep": []},  # défauts du capteur à corriger
        "trails": {"mask": True, "keep": []},  # traces de satellites à retirer
        "clouds": {"mask": True, "keep": []},  # nuages partiels à retirer
        "reference": None,  # empreinte de la pose sur laquelle tout est aligné
        "recipe": {},  # réglages de l'étape « Embellir »
        "built": [],  # piles prêtes : {filter, count, exposure, margin, full, starless}
        "credits": [],  # mentions à citer pour les images venues d'archives publiques
        "wanted": None,  # recette importée : photos attendues
    }

    def __init__(self, path: Path):
        self.path = path
        self.id = path.name
        self.lock = threading.RLock()
        stored = json.loads((path / "project.json").read_text(encoding="utf-8"))
        self.data = {**json.loads(json.dumps(self.DEFAULTS)), **stored}

    def update(self, **changes) -> None:
        with self.lock:
            self.data.update(changes)
            write_json(self.path / "project.json", self.data)

    def dir(self, name: str) -> Path:
        d = self.path / name
        d.mkdir(parents=True, exist_ok=True)
        return d

    def as_dict(self) -> dict:
        return {"id": self.id, "path": str(self.path), **self.data}


class ProjectStore:
    def __init__(self):
        self._open: dict[str, Project] = {}
        self._lock = threading.Lock()

    @property
    def root(self) -> Path:
        return home() / "projets"

    def list(self) -> list[dict]:
        if not self.root.is_dir():
            return []
        out = []
        for d in self.root.iterdir():
            if (d / "project.json").is_file():
                try:
                    p = self.get(d.name)
                except (UserError, ValueError, OSError):
                    continue
                out.append(
                    {"id": p.id, "name": p.data["name"], "created": p.data["created"],
                     "stacked": bool(p.data["built"])}
                )
        return sorted(out, key=lambda p: -p["created"])

    def create(self, name: str) -> Project:
        name = name.strip()[:80] or time.strftime("%Y-%m-%d")
        base = slugify(name)
        with self._lock:
            self.root.mkdir(parents=True, exist_ok=True)
            for n in range(1, 1000):
                path = self.root / (base if n == 1 else f"{base}-{n}")
                try:
                    path.mkdir()
                    break
                except FileExistsError:
                    continue
            write_json(path / "project.json", {"name": name, "created": time.time()})
        return self.get(path.name)

    def get(self, project_id: str) -> Project:
        # L'identifiant vient d'une URL : il ne doit pas permettre de sortir du dossier.
        if not re.fullmatch(r"[A-Za-z0-9-]+", project_id):
            raise UserError("project_not_found")
        with self._lock:
            if project_id not in self._open:
                path = self.root / project_id
                if not (path / "project.json").is_file():
                    raise UserError("project_not_found")
                self._open[project_id] = Project(path)
            return self._open[project_id]
