"""Disques proposés dans le choix d'un dossier."""

import os
import subprocess
import sys

import pytest
from fastapi.testclient import TestClient

from astrocraft import drives, server

MOUNT = """\
/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
/dev/disk3s3 on /Volumes/Recovery (apfs, local, journaled, nobrowse)
/dev/disk6s1 on /Volumes/Clé d'été (2) (exfat, local, nodev, nosuid, noowners)
//moi@serveur/photos on /Volumes/photos (smbfs, nodev, nosuid, mounted by moi)
/dev/disk7s1 on /Library/Developer/Volumes/iOS (apfs, local, nobrowse)
"""


@pytest.fixture
def mac(monkeypatch):
    monkeypatch.setattr(sys, "platform", "darwin")
    monkeypatch.setattr(drives.subprocess, "run", lambda *a, **k: subprocess.CompletedProcess(
        a, 0, MOUNT.encode()))


def test_macos_sans_les_disques_caches(mac):
    assert drives.drives() == [{"name": "Clé d'été (2)", "path": "/Volumes/Clé d'été (2)"},
                               {"name": "photos", "path": "/Volumes/photos"}]


def test_un_systeme_muet_ne_bloque_pas_le_choix(monkeypatch):
    def slow(*a, **k):
        raise subprocess.TimeoutExpired("mount", 5)

    monkeypatch.setattr(sys, "platform", "darwin")
    monkeypatch.setattr(drives.subprocess, "run", slow)
    assert drives.drives() == []


def test_windows_sans_ouvrir_les_disques_reseau(monkeypatch):
    """Serveur éteint : ouvrir sa lettre bloquerait chaque clic une vingtaine de secondes."""
    class Home:
        drive = "C:"

    opened = []

    def isdir(path):
        opened.append(path)
        return path != "E:\\"  # lecteur de DVD vide

    monkeypatch.setattr(sys, "platform", "win32")
    monkeypatch.setattr(drives.Path, "home", lambda: Home)
    monkeypatch.setattr(drives, "_letters", lambda: [
        ("C", False), ("D", False), ("E", False), ("F", False), ("P", True)])
    monkeypatch.setattr(drives, "_label", {"D": "", "F": "Clé USB"}.__getitem__)
    monkeypatch.setattr(os.path, "isdir", isdir)
    assert drives.drives() == [{"name": "Clé USB (F:)", "path": "F:\\"},
                               {"name": "D:", "path": "D:\\"}, {"name": "P:", "path": "P:\\"}]
    assert opened == ["D:\\", "E:\\", "F:\\"]


def test_linux_seulement_les_disques_montes(monkeypatch, tmp_path):
    user = drives.Path.home().name
    for name in ("cle", "vide"):
        (tmp_path / name).mkdir()
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr(os.path, "isdir", lambda p: p == f"/run/media/{user}")
    monkeypatch.setattr(os.path, "ismount", lambda p: str(p).endswith("cle"))
    monkeypatch.setattr(drives.Path, "iterdir", lambda self: iter(sorted(tmp_path.glob("*"))))
    assert [d["name"] for d in drives.drives()] == ["cle"]


def test_les_disques_sont_dans_les_raccourcis(monkeypatch):
    monkeypatch.setattr(server.drives, "drives", lambda: [{"name": "Clé", "path": "/Volumes/Clé"}])
    client = TestClient(server.app, base_url="http://127.0.0.1")
    shortcuts = client.get("/api/browse").json()["shortcuts"]
    assert shortcuts[0]["code"] == "home"
    assert shortcuts[-1] == {"code": "drive", "name": "Clé", "path": "/Volumes/Clé"}


@pytest.mark.parametrize("platform, expected", [("linux", True), ("darwin", False),
                                                ("win32", False)])
def test_l_aide_pour_une_cle_absente_est_pour_linux(monkeypatch, platform, expected):
    """Là, une clé branchée n'est pas toujours montée d'elle-même."""
    monkeypatch.setattr(server.drives, "drives", list)
    client = TestClient(server.app, base_url="http://127.0.0.1")
    monkeypatch.setattr(sys, "platform", platform)
    assert client.get("/api/browse").json()["mount_first"] is expected
