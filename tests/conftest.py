"""Outils communs : dossier AstroCraft jetable et construction de projets."""

import pytest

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


def make_project(folder, name="p"):
    """Projet prêt à empiler : inventaire et mesures de qualité des photos d'un dossier."""
    project = ProjectStore().create(name)
    found = library.scan([str(folder)])
    measures = quality.measure_all(found["frames"], {}, lambda *a: None)
    write_json(project.path / "photos.json", {**found, "measures": measures})
    project.update(folders=[str(folder)])
    return project


def job() -> Job:
    return Job("test", "test")
