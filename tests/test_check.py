"""Script de vérification : il doit refuser ce qui fausserait la comparaison entre systèmes."""

import importlib.util
import os
import re
import subprocess
import sys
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


@pytest.mark.parametrize("system, name", [
    ("linux", "AstroCraft-1.2.3-x86_64.AppImage"), ("darwin", "AstroCraft-1.2.3-macos-arm64.dmg"),
    ("win32", "AstroCraft-1.2.3-windows-x86_64.zip")])
def test_application_de_ce_systeme(tmp_path, monkeypatch, system, name):
    """Un APK ou un .msi plus récent, dans le même dossier, n'est pas l'application vérifiée."""
    monkeypatch.setattr(check.sys, "platform", system)
    others = ("AstroCraft-1.2.3-android-arm64_v8a.apk", "AstroCraft-1.2.3-windows-x86_64.msi")
    for age, made in enumerate((name, *others)):
        (tmp_path / made).touch()
        os.utime(tmp_path / made, (1000 + age, 1000 + age))
    assert check.latest(tmp_path, 1000) == tmp_path / name
    assert check.latest(tmp_path, 1001) is None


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
    assert check.windows(build, server=True) == f"Windows Server (build {build})"


def test_machines_de_github():
    """La même version de Rust qu'ici, et aucun secret : tout y est public."""
    text = (ROOT / ".github" / "workflows" / "check.yml").read_text(encoding="utf-8")
    assert f"rustup toolchain install {check.RUST} " in text
    assert "secrets." not in text and "pull_request_target" not in text
    assert "permissions:\n  contents: read\n" in text and "contents: write" not in text
    # Le droit d'attester n'est donné qu'à la dernière partie, qui ne lance rien de notre code
    before, attest = text.split("\n  attest:\n")
    assert ": write" not in before and "run:" not in attest and "checkout" not in attest
    used = [line for line in text.splitlines() if "uses:" in line]
    assert used and all(re.search(r"@[0-9a-f]{40}\b", line) for line in used)


def test_aucun_fichier_de_tests_oublie():
    chosen = [a for part in check.groups().values() for a in part if a.startswith("tests/")]
    assert set(chosen) == {f"tests/{p.name}" for p in (ROOT / "tests").glob("test_*.py")}


def test_fabrique_l_application_native():
    for script in check.SCRIPT.values():
        assert "build-qt" in script and (ROOT / script).is_file()


def test_additionne_les_resultats_de_cargo():
    log = """     Running unittests src/lib.rs
test a ... ok
test result: ok. 29 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: FAILED. 3 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s
"""
    assert check.count_rust(log) == {"passed": 32, "failed": 2, "skipped": 1}
    assert check.count_rust("error: could not compile")["passed"] == 0


@pytest.mark.parametrize("text", [
    '<testsuites><testsuite tests="5" failures="1" errors="1" skipped="1"/></testsuites>',  # pytest
    '<testsuite tests="5" failures="2" disabled="0" skipped="1"/>'])  # ctest
def test_lit_les_resultats_de_pytest_et_de_ctest(tmp_path, text):
    (tmp_path / "a.xml").write_text(text)
    assert check.count(tmp_path / "a.xml") == {"passed": 2, "skipped": 1, "failed": 2}


def test_prend_le_qt_le_plus_recent(tmp_path):
    """6.12 vient après 6.9, même si l'ordre alphabétique dit le contraire."""
    kit = check.KIT[sys.platform].replace("*", "2022")
    for version in ("6.9.3", "6.12.1", "6.10.0"):
        (tmp_path / "qt" / version / kit).mkdir(parents=True)
    env = {"ASTROCRAFT_DEV": str(tmp_path), "PATH": ""}
    assert check.find_qt(env) == tmp_path / "qt" / "6.12.1" / kit


def test_sans_qt_la_verification_echoue(tmp_path, capsys, monkeypatch):
    """Des tests laissés de côté ne doivent pas passer pour des tests réussis."""
    monkeypatch.setattr(check, "visual_studio", lambda env: env)
    fine, _ = check.test_app({"ASTROCRAFT_DEV": str(tmp_path), "PATH": ""})
    assert not fine and "Qt" in capsys.readouterr().out


def test_dossier_regle_avec_un_autre_qt(tmp_path):
    """CMake garderait l'ancien Qt : sur un Mac, l'app demanderait alors un macOS trop récent."""
    qt, folder = tmp_path / "qt" / "6.12.1" / "macos", tmp_path / "fabrication"
    folder.mkdir()
    assert not check.other_qt(folder, qt)  # jamais réglé
    cache = folder / "CMakeCache.txt"
    cache.write_text(f"A:STRING=1\nQt6_DIR:PATH={(qt / 'lib/cmake/Qt6').as_posix()}\nB:BOOL=ON\n")
    assert not check.other_qt(folder, qt)
    cache.write_text("Qt6_DIR:PATH=/opt/homebrew/lib/cmake/Qt6\n")
    assert check.other_qt(folder, qt)
    cache.write_text("A:STRING=1\n")
    assert check.other_qt(folder, qt)
