"""Démarrage et fermeture du programme."""

import json
import os
import runpy
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from astrocraft import __main__, server
from astrocraft.presence import DELAY, Presence


@pytest.fixture
def program(tmp_path):
    """Un vrai AstroCraft, dans un dossier à part."""
    env = {**os.environ, "ASTROCRAFT_HOME": str(tmp_path), "PYTHONUNBUFFERED": "1"}
    p = subprocess.Popen([sys.executable, "-m", "astrocraft", "--port", "8790", "--no-browser"],
                         stdout=subprocess.PIPE, text=True, env=env)
    port = int(p.stdout.readline().split("127.0.0.1:")[1].split("/")[0])
    for _ in range(100):
        if __main__.already_open("127.0.0.1", port):
            break
        time.sleep(0.1)
    yield p, port
    if p.poll() is None:
        p.kill()
    p.wait()


def test_quitter_ferme_le_programme(program):
    p, port = program
    base = f"http://127.0.0.1:{port}/api/"
    with urllib.request.urlopen(base + "info") as r:
        assert json.load(r)["quit"] is True
    request = urllib.request.Request(base + "quit", b"{}", {"Content-Type": "application/json"})
    with urllib.request.urlopen(request) as r:
        assert r.status == 200
    assert p.wait(10) == 0
    assert not __main__.already_open("127.0.0.1", port)


def test_quitter_impossible_sans_programme():
    client = TestClient(server.app, base_url="http://127.0.0.1")
    assert client.get("/api/info").json()["quit"] is False
    assert client.post("/api/quit", json={}).status_code == 404


def test_un_site_web_ne_peut_pas_fermer_astrocraft(monkeypatch):
    closed = []
    monkeypatch.setattr(server.app.state, "quit", lambda: closed.append(1), raising=False)
    client = TestClient(server.app, base_url="http://127.0.0.1")
    answer = client.post("/api/quit", json={}, headers={"Origin": "https://exemple.org"})
    assert answer.status_code == 403 and not closed


def test_deuxieme_lancement_remontre_le_premier(monkeypatch):
    shown = []
    monkeypatch.setattr(sys, "argv", ["astrocraft"])
    monkeypatch.setattr(__main__, "already_open", lambda *a: True)
    monkeypatch.setattr(__main__.webbrowser, "open", shown.append)
    __main__.main()
    assert shown == ["http://127.0.0.1:8642/"]


@pytest.mark.parametrize("platform, parent, args, detached, expected", [
    ("darwin", 1, [], False, "relance"),  # double-clic
    ("darwin", 1, [], True, "programme"),  # la copie relancée ne recommence pas
    ("darwin", 500, [], False, "programme"),  # depuis un terminal
    ("darwin", 1, ["--no-browser"], False, "programme"),
    ("linux", 1, [], False, "programme")])
def test_app_macos_rend_la_main(monkeypatch, platform, parent, args, detached, expected):
    """Sinon macOS croit l'app encore ouverte, et refuse le double-clic suivant."""
    done = []
    monkeypatch.setattr(sys, "platform", platform)
    monkeypatch.setattr(sys, "argv", ["astrocraft", *args])
    monkeypatch.setattr(os, "getppid", lambda: parent)
    monkeypatch.setenv("SSL_CERT_FILE", "")
    monkeypatch.delenv("ASTROCRAFT_DETACHED", raising=False)
    if detached:
        monkeypatch.setenv("ASTROCRAFT_DETACHED", "1")
    monkeypatch.setattr(subprocess, "Popen", lambda *a, **k: done.append("relance"))
    monkeypatch.setattr(__main__, "main", lambda: done.append("programme"))
    try:
        runpy.run_path(str(Path(__file__).parent.parent / "packaging" / "start.py"))
    except SystemExit:
        pass
    assert done == [expected]


@pytest.mark.parametrize("before", [None, "/opt/lib"])
def test_le_navigateur_garde_les_bibliotheques_du_systeme(monkeypatch, before):
    """OpenCV ajoute son dossier à LD_LIBRARY_PATH ; le navigateur ne doit pas en hériter."""
    seen = []
    monkeypatch.setattr(__main__, "LIBRARIES", before)
    monkeypatch.setenv("LD_LIBRARY_PATH", "/tmp/.mount_astrocraft/cv2/lib64")
    monkeypatch.setattr(__main__.webbrowser, "open",
                        lambda url: seen.append(os.environ.get("LD_LIBRARY_PATH")))
    __main__.show("http://127.0.0.1:8642/")
    assert seen == [before]


def test_fermeture_apres_le_dernier_onglet():
    now = [0.0]
    p = Presence(lambda: now[0])
    now[0] = 10 * DELAY
    assert not p.gone(False)  # le navigateur ne s'est pas encore ouvert
    p.enter()
    p.enter()
    p.leave()
    now[0] += 10 * DELAY
    assert not p.gone(False)  # il reste un onglet
    p.leave()
    now[0] += DELAY - 1
    assert not p.gone(False)
    now[0] += 1
    assert p.gone(False)


def test_un_travail_en_cours_retient_astrocraft():
    """Le délai ne commence qu'à la fin du travail, et une page rouverte l'annule."""
    now = [0.0]
    p = Presence(lambda: now[0])
    p.enter()
    p.leave()
    now[0] += 5 * DELAY
    assert not p.gone(True)
    now[0] += DELAY - 1
    assert not p.gone(False)
    p.enter()
    now[0] += 5 * DELAY
    assert not p.gone(False)


@pytest.mark.parametrize("state, expected", [
    ({"connected": False, "driver": None, "activity": None}, False),
    ({"connected": True, "driver": "simulator", "activity": None}, False),
    ({"connected": True, "driver": "simulator", "activity": "session"}, True),
    ({"connected": True, "driver": "alpaca", "activity": None}, True)])
def test_un_vrai_telescope_retient_astrocraft(monkeypatch, state, expected):
    monkeypatch.setattr(server.jobs, "current", None)
    monkeypatch.setattr(server.rig, "status", lambda: state)
    assert server.busy() is expected


def test_page_ouverte_puis_fermee(program):
    """La connexion d'une page ne retarde pas la fermeture du programme."""
    p, port = program
    base = f"http://127.0.0.1:{port}/api/"
    with urllib.request.urlopen(base + "presence") as page:
        assert page.readline().startswith(b":")
        request = urllib.request.Request(base + "quit", b"{}",
                                         {"Content-Type": "application/json"})
        started = time.monotonic()
        urllib.request.urlopen(request).close()
        assert p.wait(10) == 0
        assert time.monotonic() - started < 2.5


def test_la_fermeture_automatique_se_refuse(monkeypatch, tmp_path):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path))
    monkeypatch.setattr(server, "busy", lambda: False)
    assert not server.stays_open()
    server.put_settings(server.SettingsBody(auto_quit=False))
    assert server.stays_open()
