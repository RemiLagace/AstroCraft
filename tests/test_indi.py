"""Client INDI : protocole contre un faux serveur, puis pilotage des simulateurs officiels."""

import base64
import os
import shutil
import socket
import subprocess
import threading
import time
import zlib

import numpy as np
import pytest
from astropy.io import fits

from astrocraft.errors import UserError
from astrocraft.project import ProjectStore
from astrocraft.rig import indi, sky
from astrocraft.rig.manager import RigManager

DRIVERS = ["indi_simulator_telescope", "indi_simulator_ccd", "indi_simulator_wheel",
           "indi_simulator_focus"]
needs_indi = pytest.mark.skipif(
    not all(shutil.which(p) for p in ["indiserver", *DRIVERS]), reason="indiserver absent")


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait(test, timeout=15):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if result := test():
            return result
        time.sleep(0.02)
    raise AssertionError("délai dépassé")


def test_numbers_and_epoch():
    assert indi.parse_number("-0:30:00") == -0.5
    assert indi.parse_number(" 12.25 ") == 12.25
    assert np.isnan(indi.parse_number("zut"))
    ra, dec = indi.to_jnow(324.867, 50.703, 1_790_000_000)
    assert 0.1 < sky.separation(ra, dec, 324.867, 50.703) < 0.5  # 26 ans de précession
    assert sky.separation(*indi.to_j2000(ra, dec, 1_790_000_000), 324.867, 50.703) < 1e-5


def test_protocol_stream():
    """Messages découpés n'importe où, accents Latin-1, image compressée, suppression."""
    image = os.urandom(200_000)
    blob = base64.encodebytes(zlib.compress(image))
    stream = (
        b'<defNumberVector device="M" name="N" state="Ok"><defNumber name="A" min="0" max="9">\n'
        b"1:30:00\n</defNumber></defNumberVector>\n"
        b'<defTextVector device="M" name="T"><defText name="X">\xe9t\xe9</defText></defTextVector>'
        b'<defBLOBVector device="M" name="CCD1"><defBLOB name="CCD1"/></defBLOBVector>'
        b'<message device="M" message="a &amp; b"/>'
        b'<setBLOBVector device="M" name="CCD1" state="Ok"><oneBLOB name="CCD1" size="200000" '
        b'format=".fits.z">' + blob + b"</oneBLOB></setBLOBVector>"
        b'<delProperty device="M" name="T"/>'
        b'<setNumberVector device="M" name="N" state="Busy"><oneNumber name="A">2</oneNumber>'
        b"</setNumberVector>")
    server = socket.create_server(("127.0.0.1", 0))
    seen, done = threading.Event(), threading.Event()
    end = stream.index(b"<delProperty")

    def serve():
        peer, _ = server.accept()
        with peer:
            peer.recv(1000)
            for i in range(0, 700, 7):
                peer.sendall(stream[i : i + 7])
            peer.sendall(stream[700:end])
            seen.wait(5)  # supprimée aussitôt, la propriété T pourrait passer inaperçue
            peer.sendall(stream[end:])
            done.wait(5)

    threading.Thread(target=serve, daemon=True).start()
    c = indi.Client("127.0.0.1", server.getsockname()[1])
    assert c.wait(lambda: ("M", "T") in c.vectors, 3)
    seen.set()
    assert c.wait(lambda: (v := c.vectors.get(("M", "N"))) and v.state == "Busy", 3)
    n = c.get("M", "N")
    assert n.values["A"] == 2 and n.limits["A"] == (0, 9) and c.get("M", "T") is None
    _, form, data = c.get("M", "CCD1").values["CCD1"]
    assert form == ".fits" and data == image
    done.set()  # le serveur raccroche : tout appel doit échouer proprement, sans bloquer
    wait(lambda: not c.alive, 3)
    with pytest.raises(UserError) as e:
        c.wait(lambda: False, 5)
    assert e.value.code == "rig_connection_lost"
    server.close()


def test_unreachable():
    with pytest.raises(UserError) as e:
        RigManager(dict).connect("indi", "127.0.0.1", free_port())
    assert e.value.code == "indi_unreachable"


@pytest.fixture(scope="module")
def server(tmp_path_factory):
    # Dossier personnel à part : INDI y écrit ses réglages, pas dans ceux de l'utilisateur
    home, port = tmp_path_factory.mktemp("indi"), free_port()
    process = subprocess.Popen(
        ["indiserver", "-p", str(port), "-u", str(home / "socket"), *DRIVERS],
        env={**os.environ, "HOME": str(home)}, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL)

    def ready():
        with socket.socket() as s:
            return s.connect_ex(("127.0.0.1", port)) == 0

    wait(ready, 5)
    yield process, port
    process.terminate()
    process.wait(5)


@needs_indi
def test_real_simulators(server, tmp_path, monkeypatch):
    """Tout le parcours dans un seul test : brancher les simulateurs prend du temps."""
    process, port = server
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path))
    monkeypatch.setattr(sky, "sun_altitude", lambda *a: -40.0)
    # Près du pôle et 4 h après le méridien : c'est là que démarre la monture simulée, lente
    ra, dec = 324.867, 75.0
    lon = float((ra + 62 - sky.sidereal(time.time(), 0) + 180) % 360 - 180)
    place = {"latitude": 45.0, "longitude": lon}
    rig = RigManager(lambda: place)

    def idle(timeout=20):
        wait(lambda: rig.status()["activity"] is None, timeout)
        return rig.status()

    s = rig.connect("indi", "127.0.0.1", port)
    assert s["names"] == {"mount": "Telescope Simulator", "camera": "CCD Simulator",
                          "wheel": "Filter Simulator", "focuser": "Focuser Simulator"}
    assert {"R", "G", "B", "Ha", "OIII", "SII", "L"} <= set(s["filters"])
    if s["mount"]["parked"]:
        rig.unpark()
        idle()

    # Pointage : la monture reçoit bien la position de la date, et nous relisons du J2000
    rig.goto(ra=ra, dec=dec)
    s = idle(30)
    assert s["error"] is None and s["mount"]["tracking"]
    assert sky.separation(s["mount"]["ra"], s["mount"]["dec"], ra, dec) < 0.02
    raw = rig._driver.client.get("Telescope Simulator", "EQUATORIAL_EOD_COORD").values
    assert sky.separation(raw["RA"] * 15, raw["DEC"], ra, dec) > 0.1

    before = s["focuser"]["position"]
    rig.focus(500)
    assert idle()["focuser"]["position"] == before + 500

    plan = [{"filter": "Ha", "exposure": 0.2, "count": 2}]
    project = ProjectStore().create("indi")
    rig.start_session(project, None, plan)
    s = idle(30)
    assert s["session"]["state"] == "done" and s["session"]["frames"] == 2, s["session"]
    assert s["filter"] == "Ha" and rig.shot_jpeg()[:2] == b"\xff\xd8"
    files = list((project.path / "captures" / "indi" / "Ha").glob("*.fits"))
    assert len(files) == 2
    with fits.open(files[0]) as h:
        assert h[0].data.shape == (s["camera"]["height"], s["camera"]["width"])
        assert h[0].data.dtype == np.uint16 and h[0].header["INSTRUME"]
        assert not {"SITELAT", "SITELONG"} & set(h[0].header)

    # Arrêt d'urgence pendant un long pointage, puis pendant une longue pose
    rig.goto(ra=ra, dec=dec - 40)
    wait(lambda: rig._driver.status()["mount"]["slewing"], 5)
    rig.stop()
    s = idle(3)
    assert not s["mount"]["tracking"]
    assert sky.separation(s["mount"]["ra"], s["mount"]["dec"], ra, dec - 40) > 1
    rig.take_shot(30)
    wait(lambda: rig.status()["camera"]["exposing"])
    time.sleep(0.3)
    rig.stop()
    assert idle(3)["error"] is None
    rig.take_shot(0.1)  # l'image de la pose interrompue ne doit pas être prise pour celle-ci
    assert idle()["error"] is None

    # Serveur coupé en pleine pose : erreur claire, aucun blocage
    rig.take_shot(30)
    wait(lambda: rig.status()["camera"]["exposing"])
    process.terminate()
    wait(lambda: not rig.status()["connected"], 5)
    s = idle(3)
    assert s["error"]["code"] == "rig_connection_lost" and s["mount"] is None
    rig.stop()
    rig.disconnect()
