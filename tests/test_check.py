"""Script de vérification : il doit refuser ce qui fausserait la comparaison entre systèmes."""

import importlib.util
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent
spec = importlib.util.spec_from_file_location("check", ROOT / "packaging" / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def git(folder, *args):
    subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.org",
                    "-c", "commit.gpgsign=false", *args], cwd=folder, check=True,
                   capture_output=True)


@pytest.fixture
def copy(tmp_path, monkeypatch):
    """Un dépôt « GitHub » et sa copie de travail, sur la branche commune."""
    monkeypatch.setattr(check, "BASE", "essai")
    github, copy = tmp_path / "github", tmp_path / "copie"
    git(tmp_path, "init", "--bare", "-b", "essai", str(github))
    git(tmp_path, "clone", str(github), str(copy))
    git(copy, "switch", "-c", "essai")
    (copy / "a.txt").write_text("a")
    git(copy, "add", ".")
    git(copy, "commit", "-m", "a")
    git(copy, "push", "origin", "essai")
    return copy


def test_dossier_identique_a_github(copy):
    assert check.same_as_github(copy) == "essai"


def test_refuse_un_dossier_modifie(copy):
    (copy / "nouveau.txt").write_text("b")
    with pytest.raises(check.Refused, match="nouveau.txt"):
        check.same_as_github(copy)


def test_refuse_un_commit_pas_encore_pousse(copy):
    git(copy, "commit", "--allow-empty", "-m", "b")
    with pytest.raises(check.Refused, match="GitHub"):
        check.same_as_github(copy)


def test_refuse_un_dossier_en_retard(copy, tmp_path):
    """Le retard se voit même si personne n'a encore fait de git fetch ici."""
    other = tmp_path / "autre"
    git(tmp_path, "clone", str(tmp_path / "github"), str(other))
    git(other, "commit", "--allow-empty", "-m", "b")
    git(other, "push", "origin", "essai")
    with pytest.raises(check.Refused, match="git pull"):
        check.same_as_github(copy)


def test_refuse_une_branche_absente_de_github(copy):
    git(copy, "switch", "-c", "ailleurs")
    with pytest.raises(check.Refused, match="ailleurs"):
        check.same_as_github(copy)


def test_refuse_une_branche_en_retard_sur_la_branche_commune(copy):
    """Sinon, le résultat de la fusion n'aurait été essayé par personne."""
    git(copy, "switch", "-c", "sujet")
    git(copy, "commit", "--allow-empty", "-m", "b")
    git(copy, "push", "origin", "sujet")
    assert check.same_as_github(copy) == "sujet"
    git(copy, "switch", "essai")
    git(copy, "commit", "--allow-empty", "-m", "c")
    git(copy, "push", "origin", "essai")
    git(copy, "switch", "sujet")
    with pytest.raises(check.Refused, match="1 commit"):
        check.same_as_github(copy)


@pytest.mark.parametrize("build, name", [(19045, "Windows 10"), (26200, "Windows 11")])
def test_nom_de_windows(build, name):
    assert check.windows(build).startswith(name)


def test_aucun_fichier_de_tests_oublie():
    chosen = [a for part in check.groups().values() for a in part if a.startswith("tests/")]
    assert set(chosen) == {f"tests/{p.name}" for p in (ROOT / "tests").glob("test_*.py")}
