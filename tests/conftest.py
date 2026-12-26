"""Outils communs : le moteur Rust, appelé par ses routes ou un calcul à la fois."""

import pytest
from rustengine import RustEngine, cargo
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


def rust_example(package: str, name: str) -> str:
    """Compile un programme d'essai en Rust et donne son chemin : jamais un vieux programme."""
    built = cargo("-p", package, "--example", name)
    return next(b["executable"] for b in reversed(built) if b.get("executable"))
