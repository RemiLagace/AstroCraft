"""Outils communs : dossier AstroCraft jetable et construction de projets."""

import io
import json
import shutil
import subprocess
from pathlib import Path

import pytest
import tifffile
from rustengine import RustEngine
from rusttools import Tools

from astrocraft import develop, library, quality
from astrocraft.jobs import Job
from astrocraft.project import ProjectStore, write_json


@pytest.fixture(autouse=True)
def astrocraft_home(tmp_path, monkeypatch):
    """Aucun test ne touche au vrai dossier de l'utilisateur."""
    home = tmp_path / "home"
    monkeypatch.setenv("ASTROCRAFT_HOME", str(home))
    develop._open.clear()
    yield home
    develop._open.clear()


@pytest.fixture(scope="session")
def shared_engine(tmp_path_factory):
    engine = RustEngine(tmp_path_factory.mktemp("moteur"))
    yield engine
    engine.close()


@pytest.fixture
def rust(shared_engine):
    """Le moteur Rust, commun à tous les essais : chacun y crée ses propres projets."""
    yield shared_engine
    shared_engine.wait() if shared_engine.get("job") else None
    shared_engine.reset()


@pytest.fixture(scope="session")
def tools(tmp_path_factory):
    """Les calculs du moteur Rust, appelés un par un."""
    return Tools(tmp_path_factory.mktemp("outils"))


def make_project(folder, name="p"):
    """Projet prêt à empiler : inventaire et mesures de qualité des photos d'un dossier."""
    project = ProjectStore().create(name)
    found = library.scan([str(folder)])
    measures = quality.measure_all(found["frames"], {}, lambda *a: None)
    write_json(project.path / "photos.json", {**found, "measures": measures})
    project.update(folders=[str(folder)])
    return project


def rust_example(package: str, name: str, *options: str) -> str:
    """Compile un programme d'essai en Rust et donne son chemin : jamais un vieux programme.

    Les tests qui s'en servent sont ignorés sans `cargo`.
    """
    if not shutil.which("cargo"):
        pytest.skip("cargo absent")
    done = subprocess.run(["cargo", "build", "-q", "-p", package, "--example", name, *options,
                           "--message-format", "json"], cwd=Path(__file__).parents[1] / "rust",
                          capture_output=True, text=True, encoding="utf-8")
    assert done.returncode == 0, done.stderr
    built = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    return next(b["executable"] for b in reversed(built) if b.get("executable"))


def software(data: bytes) -> str | None:
    """Champ standard « Software » d'une image, celui que montrent les autres logiciels."""
    if data[:4] == b"\x89PNG":
        at = data.find(b"tEXtSoftware\0")
        size = int.from_bytes(data[at - 4 : at], "big")
        return data[at + 13 : at + 4 + size].decode() if at > 0 else None
    if data[:2] == b"\xff\xd8":  # l'EXIF d'un JPEG est un petit TIFF sans image
        at = data.find(b"Exif\0\0")
        if at < 0:
            return None
        data = data[at + 6 :]
    with tifffile.TiffFile(io.BytesIO(data)) as t:
        return t.pages[0].tags[305].value


def job() -> Job:
    return Job("test", "test")
