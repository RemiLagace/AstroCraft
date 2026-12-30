"""Une release refuse un fichier que personne n'a vérifié. GitHub n'est jamais appelé."""

import importlib.util
import json
import re
import zipfile
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent
spec = importlib.util.spec_from_file_location("release", ROOT / "packaging" / "release.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

COMMIT = "abcdef1" + "0" * 33


def apk(path, commit="abcdef1", signer=b"CN=AstroCraft"):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as inside:
        inside.writestr("lib/arm64-v8a/libastrocraft_arm64-v8a.so",
                        b"\0AstroCraft\0" + commit.encode() + b"\0")
        inside.comment = signer


def report(path, file, result="RÉUSSI", commit="abcdef1 (identique à GitHub)"):
    path.write_text(f"Système      : essai\nCommit       : {commit}\n"
                    f"Empreinte    : {release.digest(file)}\nRésultat     : {result}\n",
                    encoding="utf-8")


@pytest.fixture
def folder(tmp_path):
    """Une release complète et juste."""
    files = {key: tmp_path / name for key, name in release.names("1.2.3").items()}
    for key, file in files.items():
        file.write_bytes(key.encode())
    apk(files["android"])
    for system in release.SYSTEMS.values():
        report(tmp_path / f"rapport-{system}.txt", files[system])
    (tmp_path / f"{files['installer'].name}.txt").write_text(
        f"Empreinte    : {release.digest(files['installer'])}\n"
        f"Fait avec    : {release.digest(files['windows'])}\n", encoding="utf-8")
    return tmp_path


def test_release_complete(folder):
    files = release.check_all(folder, "1.2.3", COMMIT)
    lines = release.sums(files).splitlines()
    assert len(lines) == 5 and all(re.fullmatch(r"[0-9a-f]{64}  AstroCraft-\S+", s) for s in lines)


def test_fichier_change_apres_la_verification(folder):
    for name in release.names("1.2.3").values():
        if name.endswith(".apk"):
            continue
        before = (folder / name).read_bytes()
        (folder / name).write_bytes(before + b"!")
        with pytest.raises(release.Refused, match="n'est pas le fichier vérifié|n'a pas été fait"):
            release.check_all(folder, "1.2.3", COMMIT)
        (folder / name).write_bytes(before)
    release.check_all(folder, "1.2.3", COMMIT)


@pytest.mark.parametrize("change", [
    {"result": "ÉCHEC"}, {"commit": "1234567 (identique à GitHub)"}, {"commit": "abcdef1"},
    {"commit": "abcdef1, dossier modifié (identique à GitHub)"}])
def test_rapport_qui_ne_convient_pas(folder, change):
    report(folder / "rapport-macos.txt", folder / release.names("1.2.3")["macos"], **change)
    with pytest.raises(release.Refused, match="rapport-macos"):
        release.check_all(folder, "1.2.3", COMMIT)


def test_fichier_ou_rapport_absent(folder):
    for name in [*release.names("1.2.3").values(), "rapport-linux.txt"]:
        kept = (folder / name).read_bytes()
        (folder / name).unlink()
        with pytest.raises(release.Refused):
            release.check_all(folder, "1.2.3", COMMIT)
        (folder / name).write_bytes(kept)


@pytest.mark.parametrize("change", [{"signer": b"CN=AstroCraft-essai"}, {"commit": "1234567"},
                                    {"commit": "abcdef1-dirty"}])
def test_apk_a_refuser(folder, change):
    apk(folder / release.names("1.2.3")["android"], **change)
    with pytest.raises(release.Refused, match="android"):
        release.check_all(folder, "1.2.3", COMMIT)


@pytest.mark.parametrize("exists", [False, True])
def test_brouillon_cree_ou_repris(monkeypatch, exists):
    """Un second brouillon du même nom mélangerait les fichiers : l'ancien est vidé et déplacé."""
    said = []

    def tell(*command):
        said.append(" ".join(command))
        return {"git rev-parse": COMMIT, "gh release list": json.dumps(
            [{"tagName": "v1.2.3", "isDraft": True}] if exists else []),
            "gh release view": json.dumps({"assets": [{"name": "vieux.zip"}]}),
        }.get(" ".join(command[:2 if command[0] == "git" else 3]), "")

    monkeypatch.setattr(release, "tell", tell)
    release.draft("v1.2.3")
    written = [s for s in said if re.match("gh release (?!list|view)", s)]
    if exists:
        assert written == ["gh release delete-asset v1.2.3 vieux.zip --yes",
                           f"gh release edit v1.2.3 --draft --target {COMMIT}"]
    else:
        assert len(written) == 1 and "create v1.2.3 --draft --prerelease" in written[0]


def test_noms_des_scripts():
    """Un script de fabrication qui renomme son fichier doit être suivi ici."""
    scripts = ("linux/inside-qt.sh", "macos/build-qt.sh", "windows/build-qt.ps1",
               "windows/build-msi.ps1", "android/build.sh")
    made = "\n".join((ROOT / "packaging" / p).read_text(encoding="utf-8-sig") for p in scripts)
    for part in ("-x86_64.AppImage", "-macos-$(uname -m).dmg", "-windows-x86_64.zip",
                 "-windows-x86_64", "-android-$abi.apk"):
        assert part in made
    # Les noms que les gens voient : « AstroCraft », la version, le système
    assert all(n.startswith("AstroCraft-1.2.3-") for n in release.names("1.2.3").values())
    assert "AstroCraft-qt" not in made
    assert re.fullmatch(r"\d+\.\d+\.\d+", release.version())


def test_identifiants_definitifs():
    """Changés après une première release, ils feraient une autre application."""
    cmake = (ROOT / "app" / "CMakeLists.txt").read_text(encoding="utf-8")
    for name in ("QT_ANDROID_PACKAGE_NAME", "MACOSX_BUNDLE_GUI_IDENTIFIER"):
        assert f"    {name} io.github.remilagace.astrocraft " in cmake
    installer = (ROOT / "packaging/windows/astrocraft.wxs").read_text(encoding="utf-8")
    assert 'UpgradeCode="E39A47D0-846A-4CD7-A201-D0F8FFFEDB75"' in installer


def test_meme_version_partout():
    for name in ("rust/Cargo.toml", "native/Cargo.toml", "pyproject.toml"):
        text = (ROOT / name).read_text(encoding="utf-8")
        assert re.search(r'^version = "([^"]+)"', text, re.M)[1] == release.version(), name
