"""Pilote Alpaca contre un petit faux serveur, fidèle à la référence officielle."""

import json
import socket
import struct
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

import numpy as np
import pytest
from astropy.io import fits

from astrocraft.errors import UserError
from astrocraft.project import ProjectStore
from astrocraft.rig import alpaca, indi, sky
from astrocraft.rig import manager as manager_module
from astrocraft.rig.manager import RigManager

RA, DEC = 324.867, 50.703
WIDTH, HEIGHT = 60, 40


class Refusal(Exception):
    def __init__(self, number, message="refus"):
        self.number, self.message = number, message


class FakeScope:
    """Un télescope intelligent : monture, caméra couleur, roue et mise au point facultatives."""

    def __init__(self, kinds=("Telescope", "Camera", "FilterWheel", "Focuser")):
        self.kinds, self.calls, self.lock = kinds, [], threading.Lock()
        self.connected, self.bytes, self.element = set(), True, 8
        self.absent = {"gains", "gain"}  # membres facultatifs non fournis
        self.system, self.alignment = 1, 0
        self.ra, self.dec, self.goal, self.arrival = 0.0, 80.0, None, 0.0
        self.tracking = self.parked = False
        self.slew_time, self.error, self.sensor, self.offsets = 0.1, None, 2, (1, 0)
        self.wheel, self.focus, self.focus_goal = 0, 1000, 1000
        self.exposure, self.names, self.gain = None, ["L", "Ha"], 0
        self.label, self.server_name = "Faux", "Faux Seestar"
        self.focusing = False
        self.lost, self.mute = 0, False  # ordres à la monture perdus en route ; monture muette
        # Valeur = 1000·x + y : toute erreur d'axe se voit
        x, y = np.meshgrid(np.arange(WIDTH), np.arange(HEIGHT), indexing="ij")
        self.image = (1000 * x + y).astype(np.int32)

    def _moving(self):
        if self.goal and time.monotonic() >= self.arrival:
            self.ra, self.dec = self.goal
            self.goal = None
        return self.goal is not None

    def get(self, kind, member):
        if member in self.absent:
            raise Refusal(0x400, "pas prévu")
        if member == "connected":
            return kind in self.connected
        if member == "interfaceversion":
            return 3
        if kind not in self.connected:
            raise Refusal(0x407, "débranché")
        if self.error and self.error[0] == member:
            raise Refusal(*self.error[1:])
        moving = self._moving()
        values = {
            "telescope": lambda: {
                "rightascension": self.ra, "declination": self.dec, "slewing": moving,
                "tracking": self.tracking, "atpark": self.parked, "canpark": True,
                "canslewasync": True, "equatorialsystem": self.system, "focallength": 0.25,
                "alignmentmode": self.alignment, "sitelatitude": 0.0, "sitelongitude": 0.0,
                "utcdate": time.strftime("%Y-%m-%dT%H:%M:%S.1234567Z", time.gmtime())},
            "camera": lambda: {
                "cameraxsize": WIDTH, "cameraysize": HEIGHT, "numx": WIDTH, "numy": HEIGHT,
                "binx": 1, "biny": 1, "startx": 0, "starty": 0, "exposuremin": 0.001,
                "exposuremax": 600, "maxadu": 65535, "sensortype": self.sensor,
                "bayeroffsetx": self.offsets[0], "bayeroffsety": self.offsets[1],
                "ccdtemperature": 12.34, "gain": self.gain, "gains": [],
                "pixelsizex": 2.9, "pixelsizey": 2.9,
                "camerastate": 2 if self.exposure and time.monotonic() < self.exposure else 0,
                "imageready": bool(self.exposure and time.monotonic() >= self.exposure),
                "lastexposurestarttime": time.strftime("%Y-%m-%dT%H:%M:%S.5", time.gmtime())},
            "filterwheel": lambda: {"names": self.names, "position": self.wheel},
            "focuser": lambda: {"absolute": True, "maxstep": 5000, "maxincrement": 300,
                                "position": self.focus, "ismoving": self.focusing},
        }[kind]()
        if member not in values:
            raise KeyError(member)
        return values[member]

    def put(self, kind, member, p):
        if member == "connected":
            (self.connected.add if p["Connected"] == "True" else self.connected.discard)(kind)
        elif member == "tracking":
            self.tracking = p["Tracking"] == "True"
        elif member == "slewtocoordinatesasync":
            if self.parked:
                raise Refusal(0x408, "au repos")
            if not self.tracking:
                raise Refusal(0x40B, "suivi arrêté")
            self.goal = float(p["RightAscension"]), float(p["Declination"])
            self.arrival = time.monotonic() + self.slew_time
        elif member == "abortslew":
            self.goal, self.tracking = None, True  # l'arrêt rétablit le suivi : cas permis
        elif member in ("park", "unpark"):
            self.parked, self.tracking = member == "park", False
        elif member in ("sitelatitude", "sitelongitude", "utcdate"):
            raise Refusal(0x400)
        elif member == "startexposure":
            assert p["Light"] == "True"
            self.exposure = time.monotonic() + float(p["Duration"])
        elif member == "abortexposure":
            self.exposure = None
        elif member == "gain":
            self.gain = int(p["Gain"])
        elif member == "position":
            self.wheel = int(p["Position"])
        elif member == "move":
            assert abs(int(p["Position"]) - self.focus) <= 300
            self.focus = int(p["Position"])
        elif member == "halt":
            if not self.focusing:  # vu sur un vrai Seestar S50 Pro
                self.focus = 5000
            self.focusing = False
        else:
            raise KeyError(member)

    def image_bytes(self, transaction):
        if self.error and self.error[0] == "imagearray":
            text = self.error[2].encode()
            return struct.pack("<iiIIiiiiiii", 1, self.error[1], transaction, 1, 44, 0, 0, 0, 0, 0,
                               0) + text
        shape = (*self.image.shape, 0)[:3]
        return struct.pack("<iiIIiiiiiii", 1, 0, transaction, 1, 48, 2, self.element,
                           self.image.ndim, *shape) + b"\0" * 4 + self.image.astype(
                               alpaca.TYPES[self.element]).tobytes()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, status, body, kind="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_any(self):
        scope, url = self.server.scope, urlsplit(self.path)
        length = int(self.headers.get("Content-Length") or 0)
        text = self.rfile.read(length).decode() if self.command == "PUT" else url.query
        p = {k: v[0] for k, v in parse_qs(text).items()}
        transaction = int(p["ClientTransactionID"])
        assert int(p["ClientID"]) > 0 and transaction > 0
        out = {"ClientTransactionID": transaction, "ServerTransactionID": 1, "ErrorNumber": 0,
               "ErrorMessage": ""}
        parts = url.path.strip("/").split("/")
        try:
            with scope.lock:
                if parts[:2] == ["management", "v1"]:
                    out["Value"] = {
                        "configureddevices": [
                            {"DeviceName": f"{scope.label} {k}", "DeviceType": k, "DeviceNumber": 0,
                             "UniqueID": f"id-{k}"} for k in scope.kinds],
                        "description": {"ServerName": scope.server_name}}[parts[2]]
                else:
                    _, _, kind, number, member = parts
                    assert number == "0"
                    if kind == "telescope" and (scope.mute or (
                            self.command == "PUT" and scope.lost > 0)):
                        scope.lost -= not scope.mute
                        scope.calls.append(f"perdu {member}")
                        self.close_connection = True
                        return None  # Wi-Fi coupé : ni effet, ni réponse
                    if self.command == "PUT":
                        scope.calls.append(member)
                        scope.put(kind, member, p)
                    elif member == "imagearray":
                        if scope.bytes and "imagebytes" in self.headers["Accept"]:
                            return self.answer(200, scope.image_bytes(transaction),
                                               "application/imagebytes")
                        if scope.error and scope.error[0] == member:
                            raise Refusal(*scope.error[1:])
                        out = {"Type": 2, "Rank": scope.image.ndim,
                               "Value": scope.image.tolist(), **out}
                    else:
                        out["Value"] = scope.get(kind, member)
        except Refusal as e:
            out.update(ErrorNumber=e.number, ErrorMessage=e.message)
        except KeyError as e:
            return self.answer(400, f"inconnu : {e}".encode(), "text/plain")
        return self.answer(200, json.dumps(out).encode())

    do_GET = do_PUT = handle_any


@pytest.fixture
def serve():
    servers = []

    def start(scope=None):
        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.scope = scope or FakeScope()
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True).start()
        servers.append(server)
        return server.scope, server.server_port

    start.servers = servers
    yield start
    for server in servers:
        server.shutdown()
        server.server_close()


def place(hours=-2.0):
    lon = float((RA + hours * 15 - sky.sidereal(time.time(), 0) + 180) % 360 - 180)
    return {"latitude": 45.0, "longitude": lon}


@pytest.fixture
def rig(monkeypatch):
    monkeypatch.setattr(sky, "sun_altitude", lambda *a: -40.0)
    settings = place()
    r = RigManager(lambda: settings)
    r.settings = settings
    yield r
    r.disconnect()


def wait(rig, test, timeout=8):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if test(s := rig.status()):
            return s
        time.sleep(0.01)
    raise AssertionError(f"délai dépassé : {rig.status()}")


def idle(s):
    return s["activity"] is None


# --- images


def test_image_axes_and_formats():
    scope = FakeScope()
    expected = scope.image.T  # [ligne][colonne]
    for element in (2, 8, 9):
        scope.element = element
        got = alpaca.to_rows(alpaca.decode_bytes(scope.image_bytes(7)))
        assert got.shape == (HEIGHT, WIDTH) and np.array_equal(got, expected)
    text = json.dumps({"Type": 2, "Rank": 2, "Value": scope.image.tolist(), "ErrorNumber": 0,
                       "ErrorMessage": "[]"}, indent=1).encode()
    # Des crochets dans le message ne doivent pas être pris pour la fin de l'image
    text = text.replace(b'"[]"', b'""')
    assert np.array_equal(alpaca.to_rows(alpaca.decode_json(text)), expected)
    colour = np.arange(5 * 4 * 3).reshape(5, 4, 3)
    got = alpaca.to_rows(alpaca.decode_json(json.dumps({"Value": colour.tolist()}).encode()))
    assert got.shape == (3, 4, 5) and got[2, 1, 3] == colour[3, 1, 2]
    for bad in (b"", b"\1" + bytes(43), scope.image_bytes(1)[:500]):
        with pytest.raises(ValueError):
            alpaca.decode_bytes(bad)
    with pytest.raises(alpaca.AlpacaError) as e:
        alpaca.decode_json(b'{"Value":null,"ErrorNumber":1035,"ErrorMessage":"x"}')
    assert e.value.number == 0x40B


# --- pilotage


def test_full_session(serve, rig, tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path))
    scope, port = serve()
    s = rig.connect("alpaca", "127.0.0.1", port)
    assert s["driver"] == "alpaca" and s["names"]["mount"] == "Faux Telescope"
    assert s["filters"] == ["L", "Ha"] and s["camera"]["width"] == WIDTH and s["last"] is None
    assert "sitelatitude" in scope.calls and "utcdate" not in scope.calls  # heure déjà juste
    rig.focus(700)  # plus que MaxIncrement : en trois mouvements
    assert wait(rig, idle)["focuser"]["position"] == 1700
    assert scope.calls.count("move") == 3
    project = ProjectStore().create("alpaca")
    rig.start_session(project, "Sh2-124", [{"filter": "Ha", "exposure": 0.05, "count": 2}])
    s = wait(rig, idle)
    assert s["session"]["state"] == "done", s["session"]
    assert s["last"] == {"hfd": None, "stars": 0} and s["filter"] == "Ha"
    # EquatorialSystem = topocentrique : la monture a reçu la position de la date
    here = scope.ra * 15, scope.dec
    assert sky.separation(*here, *indi.to_jnow(RA, DEC)) < 0.01 < sky.separation(*here, RA, DEC)
    assert sky.separation(s["mount"]["ra"], s["mount"]["dec"], RA, DEC) < 0.01
    files = list((project.path / "captures").rglob("*.fits"))
    assert len(files) == 2
    with fits.open(files[0]) as h:
        assert np.array_equal(h[0].data, scope.image.T.astype(np.uint16))
        head = h[0].header
        assert (head["BAYERPAT"], head["ROWORDER"]) == ("GRBG", "TOP-DOWN")
        assert (head["CCD-TEMP"], head["FOCALLEN"]) == (12.34, 250)
        assert not [k for k in head if "LAT" in k or "LONG" in k]
    rig.park()
    assert wait(rig, idle)["mount"]["parked"]
    rig.unpark()
    assert not wait(rig, idle)["mount"]["parked"]
    rig.disconnect()
    assert not scope.connected and not scope.tracking


def test_j2000_mount_without_wheel_or_focuser(serve, rig):
    scope, port = serve(FakeScope(("Telescope", "Camera")))
    scope.system, scope.bytes, scope.sensor = 2, False, 0  # J2000, JSON, noir et blanc
    scope.absent |= {"ccdtemperature", "lastexposurestarttime", "alignmentmode", "canpark"}
    s = rig.connect("alpaca", "http://127.0.0.1/", port)
    assert s["filters"] == [] and s["focuser"] is None and s["names"]["wheel"] is None
    assert s["camera"]["temperature"] is None
    rig.goto("Sh2-124")
    wait(rig, idle)
    assert scope.ra * 15 == pytest.approx(RA) and scope.dec == pytest.approx(DEC)
    rig.take_shot(0.02)
    s = wait(rig, idle)
    assert s["error"] is None and s["shot"] == 1 and rig.shot_jpeg()[:2] == b"\xff\xd8"
    assert "BAYERPAT" not in rig._last.header and rig._last.data[3, 50] == 50003
    with pytest.raises(UserError) as e:
        rig.focus(1)
    assert e.value.code == "no_focuser"


def test_device_errors(serve, rig):
    scope, port = serve()
    rig.connect("alpaca", "127.0.0.1", port)
    scope.error = ("imageready", 0x500, "capteur en panne")
    rig.take_shot(0.02)
    assert wait(rig, idle)["error"]["code"] == "exposure_failed"
    scope.error = ("imagearray", 0x402, "pas d'image")
    rig.take_shot(0.02)
    assert wait(rig, idle)["error"]["code"] == "exposure_failed"
    scope.error = None
    scope.connected.discard("camera")
    rig.take_shot(0.02)
    s = wait(rig, idle)
    assert s["error"] == {"code": "device_lost", "params": {"device": "Faux Camera"}}


def test_stop_and_lost_server(serve, rig):
    scope, port = serve()
    scope.slew_time = 60
    rig.connect("alpaca", "127.0.0.1", port)
    rig.goto("Sh2-124")
    wait(rig, lambda s: scope.goal)
    began = time.monotonic()
    rig.stop()
    s = wait(rig, idle, 2)
    assert time.monotonic() - began < 1 and scope.goal is None and not scope.tracking
    assert not s["mount"]["tracking"] and s["error"] is None
    rig.take_shot(60)
    wait(rig, lambda s: scope.exposure)
    rig.stop()
    wait(rig, idle, 2)
    assert scope.exposure is None
    rig.take_shot(60)
    wait(rig, lambda s: scope.exposure)
    server = serve.servers.pop()
    server.shutdown()
    server.server_close()
    s = wait(rig, lambda s: not s["connected"] and s["activity"] is None)
    assert s["error"]["code"] == "rig_connection_lost"


@pytest.fixture
def hurried(monkeypatch):
    monkeypatch.setattr(manager_module, "SETTLE", 0.1)
    monkeypatch.setattr(manager_module, "WARN", 0.4)


def pointing(serve, rig):
    """Un télescope en plein pointage, long."""
    scope, port = serve()
    scope.slew_time = 60
    rig.connect("alpaca", "127.0.0.1", port)
    rig.goto("Sh2-124")
    wait(rig, lambda s: scope.goal)
    return scope


def test_ordre_d_arret_perdu_puis_repete(serve, rig, hurried):
    """Deux arrêts (le nôtre et celui du pointage interrompu) se perdent : le suivant arrive."""
    scope = pointing(serve, rig)
    scope.lost = 6
    rig.stop()
    wait(rig, lambda s: scope.goal is None and not scope.tracking, 4)
    assert scope.lost == 0
    s = wait(rig, lambda s: idle(s) and not s["mount"]["slewing"])
    rig._stopping.thread.join(2)
    assert not rig._stopping.thread.is_alive() and rig.status()["error"] is None, s
    # Une fois l'arrêt confirmé, plus aucun ordre : la monture peut être relancée à la raquette
    scope.calls.clear()
    scope.tracking = True
    time.sleep(0.5)
    assert scope.tracking and not {"abortslew", "tracking"} & set(scope.calls)


def test_arret_non_confirme(serve, rig, hurried):
    """L'utilisateur le sait vite, et l'avertissement disparaît quand la monture répond enfin."""
    scope = pointing(serve, rig)
    scope.mute = True
    rig.stop()
    s = wait(rig, lambda s: s["error"] and idle(s))
    assert s["error"] == {"code": "stop_unconfirmed", "params": {}} and scope.goal
    scope.mute = False
    wait(rig, lambda s: s["error"] is None)
    assert scope.goal is None and not scope.tracking


def test_un_nouveau_pointage_n_est_pas_arrete(serve, rig, hurried):
    scope = pointing(serve, rig)
    scope.mute = True
    rig.stop()
    wait(rig, idle)
    scope.mute, scope.slew_time = False, 0.3
    rig.goto("Sh2-124")
    s = wait(rig, idle)
    time.sleep(0.4)
    assert s["error"] is None and scope.tracking and scope.goal is None


def test_debrancher_attend_l_arret(serve, rig, hurried):
    scope = pointing(serve, rig)
    scope.lost = 6
    rig.disconnect()
    assert scope.goal is None and not scope.tracking and not scope.connected


def test_l_arret_repete_ne_coupe_pas_une_photo(serve, rig, hurried):
    scope = pointing(serve, rig)
    scope.lost = 8
    rig.stop()
    wait(rig, idle)
    rig.take_shot(60)
    wait(rig, lambda s: scope.exposure)
    wait(rig, lambda s: scope.goal is None and not scope.tracking)
    assert scope.exposure and rig.status()["activity"] == "shot"


def test_perte_vue_vite_si_les_refus_sont_lents(serve, rig, monkeypatch):
    """Windows met deux secondes à refuser une connexion : la perte ne doit pas attendre autant
    de refus qu'ailleurs."""
    _, port = serve()
    rig.connect("alpaca", "127.0.0.1", port)

    def refuse(*args, **kwargs):
        time.sleep(2)
        raise ConnectionRefusedError

    monkeypatch.setattr(alpaca.Api, "request", refuse)
    s = wait(rig, lambda s: not s["connected"])
    assert s["error"]["code"] == "rig_connection_lost"


def test_unreachable(serve, rig):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    with pytest.raises(UserError) as e:
        rig.connect("alpaca", "127.0.0.1", port)
    assert (e.value.code, e.value.params) == (
        "alpaca_unreachable", {"host": "127.0.0.1", "port": port})
    _, port = serve(FakeScope(("Dome",)))
    with pytest.raises(UserError) as e:
        rig.connect("alpaca", "127.0.0.1", port)
    assert e.value.code == "alpaca_no_device"


@pytest.mark.parametrize(("server_name", "shown"), [
    ("Faux Seestar", "Faux Seestar"), ("ASCOM Alpaca", "Faux")])
def test_discovery(serve, rig, monkeypatch, server_name, shown):
    scope, port = serve()
    scope.server_name = server_name
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        s.settimeout(3)
        # Port à part et boucle locale seulement : le test n'interroge pas le vrai réseau
        monkeypatch.setattr(alpaca, "DISCOVERY_PORT", s.getsockname()[1])
        monkeypatch.setattr(alpaca, "_broadcasts", lambda: {"127.0.0.1"})

        def reply():
            for answer in (b"n'importe quoi", b'{"AlpacaPort":%d}' % port):
                data, sender = s.recvfrom(100)
                assert data == b"alpacadiscovery1"
                s.sendto(answer, sender)

        threading.Thread(target=reply, daemon=True).start()
        found = rig.discover()
    assert found == [{"host": "127.0.0.1", "port": port, "name": shown, "devices": [
        {"type": "mount", "name": "Faux Telescope"}, {"type": "camera", "name": "Faux Camera"},
        {"type": "wheel", "name": "Faux FilterWheel"},
        {"type": "focuser", "name": "Faux Focuser"}]}]


# --- chien de garde


def test_watchdog(serve, rig, monkeypatch):
    monkeypatch.setattr(manager_module, "WATCH", 0.05)
    monkeypatch.setattr(manager_module, "SETTLE", 0.05)
    scope, port = serve()
    scope.alignment = 2  # équatoriale allemande
    rig.settings.update(place(-0.2))
    rig.connect("alpaca", "127.0.0.1", port)
    rig.goto("Sh2-124")
    wait(rig, idle)
    time.sleep(0.2)
    assert rig.status()["error"] is None and scope.tracking  # rien à signaler
    clock, offset = time.time, [0.0]
    monkeypatch.setattr(manager_module.time, "time", lambda: clock() + offset[0])
    offset[0] = 0.5 * 3600
    s = wait(rig, lambda s: s["error"] and not s["activity"])
    assert s["error"]["code"] == "meridian_reached" and not scope.tracking
    rig._stopping.thread.join(2)
    offset[0] = 0
    scope.tracking = True  # relancé à la raquette, puis la cible descend
    time.sleep(0.7)  # après une alerte, il laisse la monture tranquille un moment
    real = sky.altaz
    monkeypatch.setattr(sky, "altaz", lambda *a: (10.0, real(*a)[1]))
    s = wait(rig, lambda s: s["error"] and s["error"]["code"] == "target_too_low"
             and not s["activity"])
    assert not scope.tracking


def test_altaz_mount_may_cross_meridian(serve, rig, monkeypatch):
    monkeypatch.setattr(manager_module, "WATCH", 0.05)
    scope, port = serve()  # altazimutale, comme un télescope intelligent
    rig.settings.update(place(-0.2))
    rig.connect("alpaca", "127.0.0.1", port)
    rig.goto("Sh2-124")
    wait(rig, idle)
    clock = time.time
    monkeypatch.setattr(manager_module.time, "time", lambda: clock() + 1800)
    time.sleep(0.3)
    assert rig.status()["error"] is None and scope.tracking


def test_sun_on_path(rig, monkeypatch):
    t = 1_790_000_000.0
    v = sky._precession(t).T @ sky._sun_vector(t)
    ra, dec = float(np.degrees(np.arctan2(v[1], v[0]))), float(np.degrees(np.arcsin(v[2])))
    assert sky.sun_on_path(ra - 60, dec, ra + 60, dec, t) < 1  # en plein dessus
    assert sky.sun_on_path(ra - 60, 80, ra + 60, 80, t) > 50
    assert sky.sun_on_path(ra + 10, dec, ra + 90, dec, t) > 80  # on s'en éloigne : permis
    assert sky.sun_on_path(ra + 90, dec, ra + 30, dec, t) == pytest.approx(30, abs=2)
    monkeypatch.setattr(sky, "sun_on_path", lambda *a: 5.0)
    rig.connect("simulator")
    rig.goto("Sh2-124")  # la nuit, aucun trajet n'est interdit
    rig.stop()
    wait(rig, idle)
    monkeypatch.setattr(sky, "sun_altitude", lambda *a: 40.0)
    monkeypatch.setattr(sky, "sun_separation", lambda *a: 90.0)
    with pytest.raises(UserError) as e:
        rig.goto("Sh2-124")
    assert e.value.code == "sun_on_path"


@pytest.mark.parametrize(("label", "before", "after"), [
    ("Seestar S50 Pro_ab12 Telephoto", 0, 150), ("Seestar S50_ab12", 0, 80),
    ("Seestar S50 Pro_ab12 Telephoto", 200, 200), ("Autre", 0, 0)])
def test_gain_du_seestar(serve, rig, label, before, after):
    """Il démarre à 0, très bruité ; un gain déjà choisi est respecté."""
    scope, port = serve()
    scope.absent, scope.label, scope.gain = set(), label, before
    rig.connect("alpaca", "127.0.0.1", port)
    assert scope.gain == after


def test_position_opaque_de_la_roue(serve, rig, tmp_path, monkeypatch):
    """« Dark » bouche la caméra : jamais proposée, et quittée avant toute photo."""
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path))
    scope, port = serve()
    scope.names = ["Dark", "IR", "LP"]
    s = rig.connect("alpaca", "127.0.0.1", port)
    assert s["filters"] == ["IR", "LP"] and s["filter"] is None and s["mount"]["altaz"]
    with pytest.raises(UserError, match="unknown_filter"):
        rig.take_shot(0.05, "Dark")
    rig.take_shot(0.05)
    assert wait(rig, idle)["filter"] == "IR" and scope.wheel == 1
    rig.take_shot(0.05, "LP")
    assert wait(rig, idle)["filter"] == "LP" and scope.wheel == 2
    rig.take_shot(0.05)  # filtre utilisable : laissé en place
    assert wait(rig, idle)["filter"] == "LP"
    scope.wheel = 0
    wait(rig, lambda s: s["filter"] is None)
    rig.start_session(ProjectStore().create("dark"), "Sh2-124", [{"exposure": 0.05, "count": 1}])
    assert wait(rig, idle)["session"]["state"] == "done" and scope.wheel == 1


def test_arret_sans_perdre_la_mise_au_point(serve, rig):
    """« halt » sur un moteur immobile l'envoie en butée : seulement s'il bouge."""
    scope, port = serve()
    rig.connect("alpaca", "127.0.0.1", port)
    rig.stop()
    assert "halt" not in scope.calls and scope.focus == 1000
    scope.focusing = True
    rig.stop()
    assert "halt" in scope.calls
    scope.calls.clear()
    rig.disconnect()
    assert "halt" not in scope.calls and scope.focus == 1000
