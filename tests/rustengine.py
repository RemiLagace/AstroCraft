"""Le moteur Rust, appelé par ses routes comme le fait l'application (`docs/API.md`).

Rien ici ne dépend de la version Python : ces essais resteront quand elle partira.
"""

import ctypes
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).parents[1]


class Reply(ctypes.Structure):
    _fields_ = [("status", ctypes.c_int32), ("type", ctypes.c_char_p),
                ("data", ctypes.POINTER(ctypes.c_uint8)), ("size", ctypes.c_size_t),
                ("headers", ctypes.c_char_p), ("own", ctypes.c_void_p)]


def cargo(*what: str) -> list[dict]:
    """Ce que `cargo` a fabriqué, une pièce par ligne ; la dernière est celle qu'on a demandée.

    Sans `cargo`, l'essai échoue : ignoré, il laisserait croire que le moteur a été vérifié.
    """
    if not shutil.which("cargo"):
        pytest.fail("cargo est introuvable : voir app/README.md")
    done = subprocess.run(["cargo", "build", "--quiet", "--message-format", "json", *what],
                          cwd=ROOT / "rust", capture_output=True, text=True, encoding="utf-8")
    assert done.returncode == 0, done.stderr
    return [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]


def compiled(*what: str) -> Path:
    """Bibliothèque du moteur, ou d'un exemple, jamais une vieille."""
    built = cargo(*(what or ("-p", "astrocraft-bridge")))
    end = {"win32": ".dll", "darwin": ".dylib"}.get(sys.platform, ".so")
    return next(Path(f) for b in reversed(built) if "cdylib" in b.get("target", {}).get(
        "crate_types", ()) for f in b.get("filenames", ()) if f.endswith(end))


class RustEngine:
    """Un moteur et son dossier AstroCraft."""

    def __init__(self, folder: Path):
        folder.mkdir(parents=True, exist_ok=True)
        # Un seul moteur par bibliothèque chargée : la copier donne un moteur à part
        library = compiled()
        own = folder / library.name
        shutil.copy(library, own)
        self.home = folder / "home"
        self.lib = ctypes.CDLL(str(own))
        self.lib.ac_request.restype = ctypes.POINTER(Reply)
        self.lib.ac_request.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_char_p,
                                        ctypes.c_size_t]
        self.lib.ac_free.argtypes = [ctypes.POINTER(Reply)]
        self.lib.ac_start(str(self.home).encode(), str(ROOT / "app" / "locales").encode())

    def close(self) -> None:
        self.lib.ac_stop()

    def ask(self, method: str, path: str, body=None) -> tuple[int, bytes, dict]:
        """Statut, contenu et en-têtes. `body` : octets d'un fichier, ou valeur JSON."""
        data = body if isinstance(body, bytes) else json.dumps(body or {}).encode()
        reply = self.lib.ac_request(method.encode(), f"/api/{path}".encode(), data, len(data))
        a = reply.contents
        out = a.status, ctypes.string_at(a.data, a.size), json.loads(a.headers)
        self.lib.ac_free(reply)
        return out

    def call(self, method: str, path: str, body=None):
        """Réponse JSON d'une demande qui doit réussir."""
        status, data, _ = self.ask(method, path, body)
        assert status == 200, (method, path, data[:300])
        return json.loads(data)

    def get(self, path: str):
        return self.call("GET", path)

    def post(self, path: str, body=None):
        return self.call("POST", path, body)

    def refused(self, method: str, path: str, body=None) -> str:
        """Code d'une erreur prévue. Un défaut du moteur (500) n'en est pas une."""
        status, data, _ = self.ask(method, path, body)
        assert 400 <= status < 500, (method, path, status, data[:300])
        return json.loads(data)["error"]["code"]

    def wait(self) -> dict:
        """La tâche en cours, une fois finie, bien ou mal."""
        for _ in range(6000):
            job = self.get("job")
            if job["state"] != "running":
                return job
            time.sleep(0.02)
        raise AssertionError("tâche sans fin")

    def run(self, path: str, body=None):
        """Résultat d'une tâche qui doit réussir."""
        self.post(path, body)
        job = self.wait()
        assert job["state"] == "done", job
        return job["result"]

    def project(self, name: str, *folders: Path) -> str:
        """Nouveau projet, avec les photos de ces dossiers."""
        made = self.post("projects", {"name": name})["id"]
        for folder in folders:
            self.run(f"projects/{made}/folders", {"path": str(folder)})
        return made

    def built(self, project: str) -> list[dict]:
        """Piles du projet, avec le chemin de leurs fichiers."""
        folder = self.home / "projets" / project
        stored = json.loads((folder / "project.json").read_text(encoding="utf-8"))["built"]
        return [{**b, **{k: folder / "cache" / b[k] for k in ("stack", "full", "starless")}}
                for b in stored]

    def export(self, project: str, *formats: str, **options) -> dict[str, Path]:
        """Exporte et rend le chemin de chaque sorte de fichier."""
        made = self.run(f"projects/{project}/export", {"formats": formats, **options})
        return {f["kind"]: Path(f["path"]) for f in made}

    def reset(self) -> None:
        """Ce qu'un essai a changé pour tout le moteur."""
        self.call("DELETE", "catalogue")
        self.call("PUT", "settings", {"star_method": None, "fast": False})
