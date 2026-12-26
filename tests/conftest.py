"""Outils communs : le moteur Rust, appelé par ses routes ou un calcul à la fois."""

import json
import shutil
import subprocess
from pathlib import Path

import pytest
from rustengine import RustEngine
from rusttools import Tools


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
