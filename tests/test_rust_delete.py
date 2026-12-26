"""Supprimer un projet : ce qui part, ce qui reste, et ce qui l'empêche."""

import shutil

import numpy as np
import pytest
import synth


@pytest.fixture
def raw(tmp_path):
    """Photos de l'utilisateur, dans son dossier à lui."""
    synth.lights(tmp_path / "photos", synth.field(seed=5, count=150, width=420, height=320), 3, "L",
                 width=420, height=320)
    return tmp_path / "photos"


def files(folder):
    return {p.name: p.read_bytes() for p in folder.iterdir()}


def test_ce_qui_partirait(rust, raw):
    name = rust.project("Contenu", raw)
    folder = rust.home / "projets" / name
    before = rust.get(f"projects/{name}/contents")
    assert (before["photos"], before["exports"], before["users"]) == (0, 0, [])
    assert before["path"] == str(folder)

    rust.run(f"projects/{name}/build")
    rust.export(name, "share", "png")
    taken = folder / "captures" / "M42" / "pose.fits"
    taken.parent.mkdir(parents=True)
    synth.write(taken, np.full((32, 48), 0.1, np.float32))
    other = rust.project("Voisin", taken.parent)
    after = rust.get(f"projects/{name}/contents")
    assert (after["photos"], after["exports"]) == (1, 2)  # ni piles, ni recettes, ni fiches
    assert after["users"] == ["Voisin"]
    rust.call("DELETE", f"projects/{other}")
    parent = rust.project("Parent", folder.parent)  # un dossier plus haut les contient aussi
    assert rust.get(f"projects/{name}/contents")["users"] == ["Parent"]
    assert after["bytes"] == sum(p.stat().st_size for p in folder.rglob("*") if p.is_file())
    assert rust.get(f"projects/{parent}/contents")["users"] == []


def test_les_originaux_restent(rust, raw):
    """Effacé pour de bon, sans toucher aux photos de l'utilisateur ni aux autres projets."""
    originals = files(raw)
    name, other = rust.project("Effacé", raw), rust.project("Gardé", raw)
    rust.run(f"projects/{name}/build")
    rust.ask("POST", f"projects/{name}/preview", {"recipe": {}})  # ses piles sont ouvertes
    left = rust.call("DELETE", f"projects/{name}")
    assert name not in [p["id"] for p in left] and other in [p["id"] for p in left]
    assert not (rust.home / "projets" / name).exists()
    assert rust.get(f"projects/{other}")["counts"]["light"] == 3
    assert files(raw) == originals


def test_un_projet_parti_ne_revient_pas(rust, raw):
    """À la corbeille, donc retiré par l'interface : une demande en retard ne recrée rien."""
    name = rust.project("Corbeille", raw)
    folder = rust.home / "projets" / name
    assert rust.post(f"projects/{name}/close") == {"path": str(folder)}
    shutil.rmtree(folder)
    for method, path in (("GET", ""), ("PATCH", ""), ("GET", "/exports"), ("DELETE", "")):
        assert rust.refused(method, f"projects/{name}{path}") == "project_not_found"
    assert not folder.exists()
    assert rust.project("Corbeille", raw) == name  # son nom est libre
    assert rust.get(f"projects/{name}")["built"] == []


def test_jamais_pendant_un_calcul(rust, raw):
    name, other = rust.project("Occupé", raw), rust.project("Libre")
    rust.post(f"projects/{name}/build")
    assert rust.refused("DELETE", f"projects/{name}") == "busy"
    assert rust.refused("POST", f"projects/{name}/close") == "busy"
    rust.call("DELETE", f"projects/{other}")  # un autre projet, si
    assert rust.wait()["state"] == "done"


@pytest.mark.parametrize("bad", ["..", "%2E%2E", "..%2Fprojets", "", "rien"])
def test_jamais_hors_des_projets(rust, bad):
    keep = rust.project("Témoin sûr")
    status, _, _ = rust.ask("DELETE", f"projects/{bad}")
    assert 400 <= status < 500
    assert (rust.home / "projets" / keep / "project.json").is_file()


def test_effacer_une_image_enregistree(rust, raw):
    """Une seule, et jamais un fichier hors de ce dossier."""
    name = rust.project("Images", raw)
    rust.run(f"projects/{name}/build")
    made = rust.export(name, "share", "png")
    gone = made["share"]
    left = rust.call("DELETE", f"projects/{name}/exports/{gone.name}")
    assert not gone.exists() and made["png"].is_file()
    names = [f["name"] for f in left]
    assert gone.name not in names and made["png"].name in names
    for bad in (gone.name, "..%2Fproject.json", "rien.jpg"):
        assert rust.refused("DELETE", f"projects/{name}/exports/{bad}") == "not_found"
    assert (rust.home / "projets" / name / "project.json").is_file()
