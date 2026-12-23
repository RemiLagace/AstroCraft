"""Pilote ASCOM Alpaca : télescopes intelligents (Seestar, Dwarf par un pont) et matériel Alpaca.

Alpaca est du HTTP simple : `Api` envoie les requêtes et trie les erreurs, `AlpacaDriver` traduit
les gestes du télescope. Un fil interroge les appareils régulièrement, pour que `status` ne
dépende jamais du Wi-Fi. Référence : « ASCOM Alpaca API Reference », version 12, et
« Alpaca ImageBytes », version 1.0 (ascom-standards.org).
"""

import http.client
import ipaddress
import itertools
import json
import logging
import math
import os
import random
import re
import socket
import struct
import threading
import time
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from datetime import UTC, datetime
from urllib.parse import urlencode

import numpy as np
from astropy.coordinates import FK4, FK5, SkyCoord

from ..errors import UserError
from . import sky
from .base import Driver, Frame, Stopped
from .indi import to_j2000, to_jnow

log = logging.getLogger(__name__)

DEFAULT_PORT = 32323  # port Alpaca du Seestar et des simulateurs officiels
DISCOVERY_PORT = 32227
DISCOVERY_MESSAGE = b"alpacadiscovery1"

TIMEOUT = 5.0
INSIST = 2.0  # secondes : ordre d'arrêt répété, mieux vaut un nouvel essai qu'une longue attente
CONNECT_TIMEOUT = 4.0
DEVICE_TIMEOUT = 15.0
SLEW_TIMEOUT = 300.0
WHEEL_TIMEOUT = 60.0
FOCUS_TIMEOUT = 180.0
READOUT_TIMEOUT = 120.0  # de la fin de la pose à l'image prête
DOWNLOAD_TIMEOUT = 300.0
SILENCE = 20.0  # sans aucune réponse depuis ce temps, la connexion est perdue
REFUSED = 3.0  # refusée tout ce temps, elle l'est aussi : Windows met 2 s à dire chaque refus
MAX_JSON = 4_000_000
MAX_IMAGE = 2_000_000_000

NOT_IMPLEMENTED, NOT_CONNECTED = 0x400, 0x407
KINDS = {"telescope": "mount", "camera": "camera", "filterwheel": "wheel", "focuser": "focuser"}
# Version d'interface à partir de laquelle existe Connect(), qui ne bloque pas (Platform 7)
ASYNC_CONNECT = {"telescope": 4, "camera": 4, "focuser": 4, "filterwheel": 3}

# Gain donné à une caméra restée à zéro : là où son bruit de lecture chute. Le Seestar démarre à 0.
# S50 Pro : mesuré (4 fois moins de bruit à 150 qu'à 0, rien de gagné avant 120). Autres : 80,
# la valeur de leur application.
GAINS = (("seestar s50 pro", 150), ("seestar", 80))

# Codes de type d'ImageBytes
TYPES = {1: "<i2", 2: "<i4", 3: "<f8", 4: "<f4", 5: "<u8", 6: "u1", 7: "<i8", 8: "<u2", 9: "<u4"}
# Coin haut gauche de la matrice RGGB décalé de (BayerOffsetX, BayerOffsetY)
BAYER = {(0, 0): "RGGB", (1, 0): "GRBG", (0, 1): "GBRG", (1, 1): "BGGR"}


class AlpacaError(Exception):
    """L'appareil a répondu, mais refuse. `number` vaut 0 si l'erreur est du HTTP (`status`)."""

    def __init__(self, number: int, message: str, status: int = 200):
        super().__init__(f"0x{number:X} {message}")
        self.number, self.status = number, status


class Api:
    """Requêtes vers un serveur Alpaca. Une connexion par requête : lent d'une milliseconde,
    mais sans surprise avec les petits serveurs embarqués qui raccrochent."""

    def __init__(self, host: str, port: int):
        self.host, self.port = host, port
        self.last_answer = time.monotonic()
        self._client = random.randint(1, 65535)
        self._transactions = itertools.count(1)

    def request(self, method: str, path: str, params: dict | None = None,
                timeout: float = TIMEOUT, accept: str = "application/json",
                limit: int = MAX_JSON, cancel: threading.Event | None = None):
        """(statut, type de contenu, corps) ; OSError si le réseau ne suit pas."""
        fields = urlencode({**(params or {}), "ClientID": self._client,
                            "ClientTransactionID": next(self._transactions)})
        headers = {"Accept": accept, "Connection": "close"}
        body = None
        if method == "GET":
            path = f"{path}?{fields}"
        else:
            body = fields
            headers["Content-Type"] = "application/x-www-form-urlencoded"
        link = http.client.HTTPConnection(self.host, self.port, timeout=timeout)
        started = time.monotonic()
        try:
            link.request(method, path, body, headers)
            answer = link.getresponse()
            self.last_answer = time.monotonic()
            chunks, size = [], 0
            while chunk := answer.read(1 << 20):
                self.last_answer = time.monotonic()
                size += len(chunk)
                if size > limit:
                    raise OSError("réponse trop longue")
                if cancel is not None and cancel.is_set():
                    raise Stopped
                if self.last_answer - started > DOWNLOAD_TIMEOUT:
                    raise TimeoutError("transfert interminable")
                chunks.append(chunk)
            return answer.status, answer.getheader("Content-Type", ""), b"".join(chunks)
        except (http.client.HTTPException, UnicodeError) as e:
            raise OSError(f"réponse HTTP invalide : {e!r}") from e
        finally:
            link.close()

    def json(self, method: str, path: str, params: dict | None = None, timeout=TIMEOUT):
        status, _, body = self.request(method, path, params, timeout)
        return self.value(status, body)

    @staticmethod
    def value(status: int, body: bytes):
        if status != 200:  # 400 et 500 : le corps est une phrase, pas du JSON
            raise AlpacaError(0, f"HTTP {status} {body[:200].decode('utf-8', 'replace')}",
                              status)
        try:
            answer = json.loads(body)
        except ValueError as e:
            raise AlpacaError(0, "réponse illisible") from e
        if not isinstance(answer, dict):
            raise AlpacaError(0, "réponse illisible")
        if number := answer.get("ErrorNumber"):
            raise AlpacaError(int(number), str(answer.get("ErrorMessage", ""))[:200])
        return answer.get("Value")


class Device:
    def __init__(self, api: Api, kind: str, number: int, name: str):
        self.api, self.kind, self.name = api, kind, name
        self.path = f"/api/v1/{kind}/{number}"
        self._missing: set[str] = set()  # membres facultatifs absents : ne plus les demander

    def get(self, member: str, timeout: float = TIMEOUT):
        return self.api.json("GET", f"{self.path}/{member}", timeout=timeout)

    def put(self, member: str, timeout: float = TIMEOUT, **params) -> None:
        text = {k: str(v) for k, v in params.items()}  # booléens : True / False
        self.api.json("PUT", f"{self.path}/{member}", text, timeout)

    def optional(self, member: str, default=None):
        """Valeur d'un membre que l'appareil peut ne pas avoir."""
        if member in self._missing:
            return default
        try:
            value = self.get(member)
        except AlpacaError as e:
            # Une erreur 500 peut être passagère : elle ne condamne pas ce membre
            if e.number == NOT_IMPLEMENTED or e.status in (400, 404):
                self._missing.add(member)
            return default
        return default if value is None else value

    def number(self, member: str) -> float | None:
        value = self.optional(member)
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            return None
        return float(value) if math.isfinite(value) else None


def configured(api: Api, timeout: float = CONNECT_TIMEOUT) -> list[dict]:
    """Appareils annoncés par le serveur : {type, number, name, id}."""
    listing = api.json("GET", "/management/v1/configureddevices", timeout=timeout)
    out = []
    for d in listing if isinstance(listing, list) else []:
        try:
            out.append({"type": str(d["DeviceType"]).lower(), "number": int(d["DeviceNumber"]),
                        "name": str(d.get("DeviceName") or d["DeviceType"])[:80],
                        "id": str(d.get("UniqueID", ""))[:80]})
        except (KeyError, TypeError, ValueError):
            continue
    return out


# --- découverte


def _broadcasts() -> set[str]:
    """Adresses de diffusion de chaque carte réseau : 255.255.255.255 n'en sert qu'une seule."""
    out = {"255.255.255.255", "127.0.0.1"}  # et le serveur qui tourne sur cet ordinateur
    try:
        import fcntl

        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            for _, name in socket.if_nameindex():
                try:  # 0x8919 = SIOCGIFBRDADDR
                    raw = fcntl.ioctl(s.fileno(), 0x8919, struct.pack("256s", name.encode()[:15]))
                except OSError:
                    continue
                out.add(socket.inet_ntoa(raw[20:24]))
    except (ImportError, OSError, AttributeError):
        pass  # Windows et macOS : la diffusion générale suffit le plus souvent
    return out - {"0.0.0.0"}


def discover(timeout: float = 1.5, port: int | None = None) -> list[dict]:
    """Serveurs Alpaca du réseau local : [{host, port, name, devices: [{type, name}]}]."""
    port = port or DISCOVERY_PORT
    found: set[tuple[str, int]] = set()
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        s.bind(("", 0))
        end = time.monotonic() + timeout
        for attempt in range(2):  # l'UDP se perd facilement en Wi-Fi : on demande deux fois
            for address in _broadcasts():
                try:
                    s.sendto(DISCOVERY_MESSAGE, (address, port))
                except OSError:
                    continue
            until = end if attempt else time.monotonic() + timeout / 3
            while (left := until - time.monotonic()) > 0 and len(found) < 32:
                s.settimeout(left)
                try:
                    data, sender = s.recvfrom(1024)
                    answer = int(json.loads(data)["AlpacaPort"])
                except (OSError, ValueError, TypeError, KeyError):
                    continue
                if 0 < answer < 65536:
                    found.add((sender[0], answer))
    if not found:
        return []

    def describe(place):
        api = Api(*place)
        try:
            devices = configured(api, 2.0)
        except (OSError, AlpacaError):
            return None
        try:
            name = str(api.json("GET", "/management/v1/description", timeout=2.0)["ServerName"])
        except (OSError, AlpacaError, KeyError, TypeError):
            name = ""
        return place, name[:80], devices

    with ThreadPoolExecutor(8) as pool:
        # L'adresse locale d'abord : elle reste valable quand le réseau change
        ordered = sorted(found, key=lambda p: (not ipaddress.ip_address(p[0]).is_loopback, p))
        answers = [a for a in pool.map(describe, ordered) if a]
    out, seen = [], set()
    for (host, number), name, devices in answers:
        same = (number, *sorted(d["id"] for d in devices)) if any(d["id"] for d in devices) else (
            host, number)
        if "alpaca" in name.lower():  # nom passe-partout (Seestar) : le début commun des appareils
            name = os.path.commonprefix([d["name"] for d in devices]).strip(" -_") or name
        useful = [{"type": KINDS[d["type"]], "name": d["name"]} for d in devices
                  if d["type"] in KINDS]
        if same in seen or not useful:  # même serveur vu par deux cartes réseau
            continue
        seen.add(same)
        out.append({"host": host, "port": number, "name": name or useful[0]["name"],
                    "devices": useful})
    return out


# --- images


def decode_bytes(blob: bytes) -> np.ndarray:
    """ImageBytes -> tableau [x][y] ou [x][y][plan]."""
    if len(blob) < 44:
        raise ValueError("ImageBytes tronqué")
    head = struct.unpack("<iiIIiiiiiii", blob[:44])
    version, error, _, _, start, _, sent, rank, *size = head
    if error:
        raise AlpacaError(error, blob[start:][:200].decode("utf-8", "replace"))
    if version != 1 or sent not in TYPES or rank not in (2, 3) or start < 44:
        raise ValueError(f"ImageBytes inconnu : {head}")
    shape = size[:rank]
    if min(shape) <= 0:
        raise ValueError("image vide")
    count = math.prod(shape)
    return np.frombuffer(blob, TYPES[sent], count, start).reshape(shape)


def decode_json(blob: bytes) -> np.ndarray:
    """ImageArray en JSON -> tableau [x][y] ou [x][y][plan].

    `json.loads` fabriquerait un objet Python par pixel (1 Go pour 24 Mpx) : numpy lit le texte.
    """
    begin = re.search(rb'"Value"\s*:\s*(?=\[)', blob)
    outside = blob if begin is None else blob[: begin.end()] + b"null" + blob[
        blob.rindex(b"]") + 1 :]
    Api.value(200, outside)  # erreur Alpaca éventuelle
    if begin is None:
        raise ValueError("aucune image")
    text = re.sub(rb"\s+", b"", blob[begin.end() : blob.rindex(b"]") + 1])
    rank = len(text) - len(text.lstrip(b"["))
    if rank not in (2, 3):
        raise ValueError(f"image à {rank} dimensions")
    inner = text[: text.index(b"]")].count(b",") + 1
    shape = (-1, inner) if rank == 2 else (-1, text[: text.index(b"]]")].count(b"]") + 1, inner)
    return np.fromstring(text.translate(None, b"[]").decode("ascii"), dtype=np.float64,
                         sep=",").reshape(shape)


def to_rows(a: np.ndarray) -> np.ndarray:
    """[x][y] d'ASCOM -> [ligne][colonne] ; [x][y][plan] -> [plan][ligne][colonne]."""
    return np.ascontiguousarray(a.T)


# --- pilote


class AlpacaDriver(Driver):
    name = "alpaca"

    def __init__(self, host: str, port: int, location: tuple[float, float] | None = None):
        self.api = Api(host, port)
        try:
            listing = configured(self.api)
        except (OSError, AlpacaError) as e:
            raise UserError("alpaca_unreachable", host=host, port=port) from e
        self._closed = threading.Event()
        self._lock = threading.Lock()
        self._polling = threading.Lock()  # une seule interrogation à la fois
        self._refusals = 0
        self._refused_at = 0.0  # début du premier refus de la série
        self._silence = SILENCE
        self._opened: list[Device] = []  # branchés par nous : à débrancher en partant
        self.mount = self.camera = self.wheel = self.focuser = None
        for d in sorted(listing, key=lambda d: d["number"]):
            role = KINDS.get(d["type"])
            if role and getattr(self, role) is None:
                device = Device(self.api, d["type"], d["number"], d["name"])
                if self._open(device):
                    setattr(self, role, device)
        if not self.mount and not self.camera:
            raise UserError("alpaca_no_device")
        try:
            self._describe(location)
            self._status = self._read(full=True)
        except OSError as e:
            raise UserError("alpaca_unreachable", host=host, port=port) from e
        threading.Thread(target=self._poll, name="alpaca", daemon=True).start()

    def _open(self, device: Device) -> bool:
        """Branche un appareil ; un appareil en panne est laissé de côté."""
        try:
            if device.optional("connected") is True:
                return True
            version = device.number("interfaceversion") or 1
            if version >= ASYNC_CONNECT[device.kind]:
                try:
                    device.put("connect")
                except AlpacaError:
                    device.put("connected", DEVICE_TIMEOUT, Connected=True)
            else:
                device.put("connected", DEVICE_TIMEOUT, Connected=True)
            end = time.monotonic() + DEVICE_TIMEOUT
            while device.get("connected") is not True:
                if time.monotonic() > end:
                    return False
                time.sleep(0.2)
            self._opened.append(device)
            return True
        except (OSError, AlpacaError) as e:
            log.warning("%s ne se branche pas : %s", device.name, e)
            return False

    def _describe(self, location) -> None:
        """Lit une fois ce qui ne change pas."""
        self._filters: list[str] = []
        if self.wheel:
            names = self.wheel.optional("names", [])
            self._filters = [str(n or "")[:40] for n in names] if isinstance(names, list) else []
        self._absolute, self._max_step, self._max_move = True, None, None
        if self.focuser:
            self._absolute = self.focuser.optional("absolute", True) is not False
            self._max_step = self.focuser.number("maxstep")
            self._max_move = self.focuser.number("maxincrement")
        self._system = 1
        if self.mount:
            self._system = int(self.mount.number("equatorialsystem") or 1)  # « autre » : date
            # Une monture altazimutale passe le méridien sans rien heurter
            self.meridian = self.mount.optional("alignmentmode") != 0
            if location:
                self._locate(location)
        if self.camera:
            self._describe_camera()

    def _describe_camera(self) -> None:
        c = self.camera
        self._size = tuple(int(c.number(m) or 0) for m in ("cameraxsize", "cameraysize"))
        low, high = c.number("exposuremin"), c.number("exposuremax")
        self._limits = (max(0.001, low or 0), min(3600.0, high or 3600))
        if self._limits[0] >= self._limits[1]:
            self._limits = super().exposure_limits()
        self._full_scale = c.number("maxadu")
        # Pleine image, sans regroupement ; les télescopes intelligents refusent parfois
        for member, name, value in (("binx", "BinX", 1), ("biny", "BinY", 1),
                                    ("startx", "StartX", 0), ("starty", "StartY", 0),
                                    ("numx", "NumX", self._size[0]),
                                    ("numy", "NumY", self._size[1])):
            if name.startswith("Num") and not value or c.optional(member) == value:
                continue
            try:
                c.put(member, **{name: value})
            except AlpacaError as e:
                log.info("%s refusé : %s", name, e)
        self._set_gain()
        self._header = {"INSTRUME": c.name, "ROWORDER": "TOP-DOWN"}
        if self.mount:
            self._header["TELESCOP"] = self.mount.name
        sensor = c.number("sensortype")
        if sensor == 2:
            x, y = c.number("bayeroffsetx") or 0, c.number("bayeroffsety") or 0
            self._header["BAYERPAT"] = BAYER[int(x) % 2, int(y) % 2]
        elif sensor is not None and sensor > 2:
            log.warning("matrice de couleurs non gérée (SensorType %d)", sensor)
        for member, key in (("pixelsizex", "XPIXSZ"), ("pixelsizey", "YPIXSZ")):
            if value := c.number(member):
                self._header[key] = value
        # Mètres dans ASCOM, millimètres dans les en-têtes FITS
        if self.mount and (focal := self.mount.number("focallength")):
            self._header["FOCALLEN"] = round(focal * 1000, 1)

    def _set_gain(self) -> None:
        """Règle le gain d'une caméra connue, sauf si quelqu'un l'a déjà choisi."""
        c = self.camera
        gain = next((g for name, g in GAINS if name in c.name.lower()), None)
        if gain is None or c.number("gain") != 0 or c.optional("gains"):
            return
        try:
            c.put("gain", Gain=gain)
        except AlpacaError as e:
            log.info("gain refusé : %s", e)

    def _locate(self, location) -> None:
        """Donne lieu et heure à la monture, seulement si elle se trompe.

        On ne réécrit jamais une bonne valeur : certains micrologiciels lisent mal l'heure reçue.
        """
        m = self.mount
        for member, name, value in (("sitelatitude", "SiteLatitude", location[0]),
                                    ("sitelongitude", "SiteLongitude", location[1])):
            known = m.number(member)
            if known is None or abs((known - value + 180) % 360 - 180) < 0.1:
                continue
            try:
                m.put(member, **{name: value})
            except AlpacaError as e:
                log.info("%s refusé : %s", name, e)
        clock = _utc(m.optional("utcdate"))
        if clock is not None and abs(clock - time.time()) > 60:
            now = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"
            try:
                m.put("utcdate", UTCDate=now)
            except AlpacaError as e:
                log.info("heure refusée : %s", e)

    # --- état

    @property
    def alive(self):
        return not self._closed.is_set()

    def _poll(self) -> None:
        turn = 0
        while not self._closed.wait(0.3 if self._moving() else 1.0):
            turn += 1
            asked = time.monotonic()
            try:
                status = self._read(full=turn % 10 == 0)
                self._refusals = 0
                with self._lock:
                    self._status = status
            except ConnectionRefusedError:
                if not self._refusals:
                    self._refused_at = asked
                self._refusals += 1
            except OSError as e:
                log.debug("Alpaca ne répond pas : %s", e)
            except Exception:  # une réponse farfelue ne doit pas tuer la surveillance
                log.exception("état Alpaca illisible")
            # Refus répétés : le serveur est arrêté. Silence : Wi-Fi coupé, ou gros transfert,
            # pendant lequel chaque morceau reçu compte comme une réponse.
            now = time.monotonic()
            refused = self._refusals >= 4 or (
                self._refusals >= 2 and now - self._refused_at >= REFUSED)
            if refused or now - self.api.last_answer > self._silence:
                log.warning("connexion Alpaca perdue")
                self._closed.set()

    def _moving(self) -> bool:
        with self._lock:
            mount, focuser = self._status["mount"], self._status["focuser"]
        return bool((mount and mount["slewing"]) or (focuser and focuser["moving"]))

    def _refresh(self) -> None:
        """Après une commande : l'état affiché doit déjà en tenir compte."""
        if not self.alive:
            return  # perdu ou fermé : chaque essai coûterait un délai de plus
        try:
            status = self._read(full=False)
        except OSError:
            return
        with self._lock:
            self._status = status

    def _read(self, full: bool) -> dict:
        with self._polling:
            old = getattr(self, "_status", None) or {}
            out = {"mount": None, "camera": None, "filter": None, "focuser": None}
            if m := self.mount:
                ra, dec = m.number("rightascension"), m.number("declination")
                if ra is not None and dec is not None:
                    ra, dec = self._from_mount(ra * 15, dec)
                    out["mount"] = {"ra": ra, "dec": dec,
                                    "tracking": m.optional("tracking") is True,
                                    "slewing": m.optional("slewing") is True,
                                    "parked": m.optional("atpark") is True}
            if c := self.camera:
                before = (old.get("camera") or {}).get("temperature")
                t = c.number("ccdtemperature") if full else before
                out["camera"] = {"width": self._size[0] or None, "height": self._size[1] or None,
                                 "temperature": None if t is None else round(t, 1)}
            if self.wheel:
                position = self.wheel.number("position")
                if position is not None and position >= 0:  # -1 : la roue tourne
                    out["filter"] = int(position)
            if f := self.focuser:
                position = f.number("position") if self._absolute else None
                out["focuser"] = {"position": None if position is None else round(position),
                                  "max": None if self._max_step is None else int(self._max_step),
                                  "moving": f.optional("ismoving") is True}
            return out

    def status(self):
        with self._lock:
            return {k: dict(v) if isinstance(v, dict) else v for k, v in self._status.items()}

    def names(self):
        return {role: d.name if d else None for role, d in (
            ("mount", self.mount), ("camera", self.camera), ("wheel", self.wheel),
            ("focuser", self.focuser))}

    def filters(self):
        return list(self._filters)

    def exposure_limits(self):
        return self._limits

    # --- coordonnées : EquatorialSystem dit dans quel repère la monture parle

    def _frame(self):
        return {3: FK5(equinox="J2050"), 4: FK4(equinox="B1950")}.get(self._system)

    def _to_mount(self, ra: float, dec: float) -> tuple[float, float]:
        if self._system == 2:
            return ra, dec
        if frame := self._frame():
            c = SkyCoord(ra, dec, unit="deg").transform_to(frame)
            return float(c.ra.deg), float(c.dec.deg)
        return to_jnow(ra, dec)

    def _from_mount(self, ra: float, dec: float) -> tuple[float, float]:
        dec = max(-90.0, min(90.0, dec))
        if self._system == 2:
            return ra % 360, dec
        if frame := self._frame():
            c = SkyCoord(ra, dec, unit="deg", frame=frame).icrs
            return float(c.ra.deg), float(c.dec.deg)
        return to_j2000(ra, dec)

    # --- gestes

    def _order(self, device: Device, member: str, code: str, **params) -> None:
        """Commande en route ; un appareil lent à répondre peut très bien l'avoir reçue."""
        try:
            device.put(member, **params)
        except TimeoutError:
            log.info("%s : pas de réponse, on surveille le résultat", member)
        except OSError as e:
            raise UserError("rig_connection_lost") from e
        except AlpacaError as e:
            raise self._refused(device, e, code) from e

    @staticmethod
    def _refused(device: Device, e: AlpacaError, code: str) -> UserError:
        log.warning("%s : %s", device.name, e)
        if e.number == NOT_CONNECTED:
            return UserError("device_lost", device=device.name)
        return UserError(code)

    def _until(self, device: Device, done: Callable[[], bool], timeout: float,
               cancel: threading.Event, code: str, pause: float = 0.25) -> None:
        """Interroge jusqu'à `done()` ; un raté du réseau n'est pas une panne."""
        end = time.monotonic() + timeout
        while True:
            if cancel.is_set():
                raise Stopped
            if not self.alive:
                raise UserError("rig_connection_lost")
            try:
                if done():
                    return
            except AlpacaError as e:
                raise self._refused(device, e, code) from e
            except OSError as e:
                log.debug("nouvel essai : %s", e)
            if time.monotonic() > end:
                raise UserError(code)
            cancel.wait(pause)

    def _guarded(self, work: Callable[[], None], cancel: threading.Event,
                 clean: Callable[[], None] | None = None) -> None:
        """Fait `work`, et répète l'arrêt si `stop()` est passé juste avant notre commande.

        `clean` remet en ordre après un échec ; par défaut, tout arrêter.
        """
        if cancel.is_set():
            raise Stopped
        try:
            work()
        except Stopped:
            self.abort()
            raise
        except UserError:
            if self.alive:
                (clean or self.abort)()
            raise
        finally:
            self._refresh()

    def _abort_exposure(self) -> None:
        """Seulement la caméra : couper le suivi gâcherait les poses suivantes."""
        for member in ("abortexposure", "stopexposure"):
            try:
                self.camera.put(member)
                return
            except AlpacaError as e:
                log.debug("%s : %s", member, e)  # rien à arrêter, ou pas prévu
            except OSError as e:
                log.warning("%s : %s", member, e)
                return

    @staticmethod
    def _quiet(device: Device, member: str, timeout: float = TIMEOUT) -> None:
        try:
            device.put(member, timeout)
        except (AlpacaError, OSError) as e:
            log.debug("%s : %s", member, e)

    def stop_mount(self, timeout: float = INSIST):
        if self.mount:
            self._quiet(self.mount, "abortslew", timeout)
            self.stop_tracking(timeout)  # après : l'arrêt d'un mouvement peut rétablir le suivi

    def still(self):
        for member in ("slewing", "tracking") if self.mount else ():
            try:
                if self.mount.get(member, INSIST) is True:
                    return False
            except AlpacaError as e:
                if e.number != NOT_IMPLEMENTED:
                    return None
            except OSError:
                return None
        return True

    def abort(self):
        def freeze():
            # « halt » lance le moteur immobile d'un Seestar jusqu'en butée : la mise au point
            # serait perdue à chaque arrêt. Dans le doute (pas de réponse), on arrête.
            try:
                if self.focuser.optional("ismoving", True) is False:
                    return
            except OSError as e:
                log.debug("ismoving : %s", e)
            self._quiet(self.focuser, "halt")

        orders = []
        if self.mount:
            orders.append(lambda: self.stop_mount(TIMEOUT))
        if self.camera:
            orders.append(self._abort_exposure)
        if self.focuser:
            orders.append(freeze)
        # En parallèle : un appareil muet ne doit pas retarder l'arrêt des autres
        threads = [threading.Thread(target=o, daemon=True) for o in orders]
        for t in threads:
            t.start()
        end = time.monotonic() + 3
        for t in threads:
            t.join(max(0.0, end - time.monotonic()))

    def stop_tracking(self, timeout: float = TIMEOUT):
        if not self.mount:
            return
        try:
            self.mount.put("tracking", timeout, Tracking=False)
        except (AlpacaError, OSError) as e:
            log.warning("suivi non coupé : %s", e)
        with self._lock:
            if mount := self._status["mount"]:
                mount["tracking"] = False  # la prochaine lecture dira la vérité

    def slew(self, ra, dec, cancel):
        def work():
            m = self.mount
            if m.optional("canslewasync") is False:
                raise UserError("slew_failed")
            # Un pointage équatorial exige que le suivi soit déjà en marche
            if m.optional("tracking") is not True:
                try:
                    m.put("tracking", Tracking=True)
                except AlpacaError as e:
                    log.info("suivi refusé : %s", e)
                except OSError as e:
                    raise UserError("rig_connection_lost") from e
            if cancel.is_set():
                raise Stopped
            target_ra, target_dec = self._to_mount(ra, dec)
            self._order(m, "slewtocoordinatesasync", "slew_failed",
                        RightAscension=target_ra / 15, Declination=target_dec)
            last, still = None, 0

            def arrived():
                nonlocal last, still
                if m.get("slewing"):
                    last, still = None, 0
                    return False
                before, last = last, (m.get("rightascension") * 15, m.get("declination"))
                # Certains serveurs annoncent la fin trop tôt : la position doit aussi se figer
                if before is None or sky.separation(*before, *last) > 0.02:
                    still = 0
                    return False
                if sky.separation(*last, target_ra, target_dec) < 1.0:
                    return True
                still += 1  # immobile mais ailleurs : laisser quelques secondes de retard
                if still > 40:
                    raise UserError("slew_failed")
                return False

            self._until(m, arrived, SLEW_TIMEOUT, cancel, "slew_failed")
            if m.optional("tracking") is False and not cancel.is_set():
                self._order(m, "tracking", "slew_failed", Tracking=True)
            if cancel.is_set():
                raise Stopped

        self._guarded(work, cancel)

    def park(self, cancel):
        m = self.mount
        if m.optional("canpark") is False:
            raise UserError("park_unsupported")

        def work():
            if m.optional("atpark") is True:
                return
            self._order(m, "park", "park_failed")
            self._until(m, lambda: m.get("atpark") and not m.get("slewing"), SLEW_TIMEOUT, cancel,
                        "park_failed")

        self._guarded(work, cancel)

    def unpark(self, cancel):
        m = self.mount

        def work():
            if m.optional("atpark") is not True:
                return
            self._order(m, "unpark", "park_failed")
            self._until(m, lambda: not m.get("atpark") and not m.get("slewing"), SLEW_TIMEOUT,
                        cancel, "park_failed")

        self._guarded(work, cancel)

    def move_focus(self, position, cancel):
        f = self.focuser
        limit = int(self._max_move or 0) or abs(position) + 10**9

        def move(value):
            self._order(f, "move", "focus_failed", Position=int(value))
            self._until(f, lambda: not f.get("ismoving"), FOCUS_TIMEOUT, cancel, "focus_failed",
                        0.1)

        def work():
            if not self._absolute:  # `position` est alors un déplacement
                left = position
                while left:
                    step = max(-limit, min(limit, left))
                    move(step)
                    left -= step
                return
            for _ in range(1000):  # MaxIncrement borne chaque mouvement, même absolu
                here = round(f.get("position"))
                step = max(-limit, min(limit, position - here))
                move(here + step)
                if here + step == position:
                    break
            if abs(f.get("position") - position) > 2:
                raise UserError("focus_failed")

        try:
            self._guarded(work, cancel)
        except AlpacaError as e:
            raise self._refused(f, e, "focus_failed") from e
        except OSError as e:
            raise UserError("rig_connection_lost") from e

    def select_filter(self, index, cancel):
        w = self.wheel

        def work():
            if w.number("position") == index:
                return
            self._order(w, "position", "filter_failed", Position=index)
            self._until(w, lambda: w.get("position") == index, WHEEL_TIMEOUT, cancel,
                        "filter_failed")

        self._guarded(work, cancel, lambda: None)

    # --- photo

    def expose(self, seconds, cancel):
        frame = []

        def work():
            c = self.camera
            # Une pose interrompue peut encore se terminer (0 = au repos, 5 = en erreur)
            end = time.monotonic() + 10
            self._until(c, lambda: c.optional("camerastate", 0) in (0, 5)
                        or time.monotonic() > end, 20, cancel, "exposure_failed")
            began = time.monotonic()
            self._order(c, "startexposure", "exposure_failed", Duration=f"{seconds:.6f}",
                        Light=True)

            def ready():
                # Avant l'heure, « prête » ne peut désigner que l'image précédente
                if time.monotonic() - began < 0.9 * seconds:
                    return False
                if c.optional("camerastate") == 5:
                    raise UserError("exposure_failed")
                return c.get("imageready") is True

            pause = min(0.5, max(0.05, seconds / 20))
            self._until(c, ready, seconds + READOUT_TIMEOUT, cancel, "exposure_failed", pause)
            # Un petit serveur peut rester muet pendant qu'il prépare une grosse image
            self._silence = READOUT_TIMEOUT
            try:
                frame.append(self._download(seconds, cancel))
            finally:
                self.api.last_answer = time.monotonic()
                self._silence = SILENCE

        self._guarded(work, cancel, self._abort_exposure)
        return frame[0]

    def _download(self, seconds: float, cancel: threading.Event) -> Frame:
        c = self.camera
        for attempt in range(3):  # l'image reste sur la caméra : on peut la redemander
            try:
                status, kind, blob = self.api.request(
                    "GET", f"{c.path}/imagearray", timeout=60, limit=MAX_IMAGE, cancel=cancel,
                    accept="application/imagebytes, application/json;q=0.5")
                if status != 200:
                    Api.value(status, blob)
                a = decode_bytes(blob) if "imagebytes" in kind.lower() else decode_json(blob)
                break
            except (OSError, ValueError) as e:
                log.warning("image non reçue : %s", e)
                if cancel.is_set():
                    raise Stopped from e
                if not self.alive:
                    raise UserError("rig_connection_lost") from e
                if attempt == 2:
                    raise UserError("exposure_failed") from e
            except AlpacaError as e:
                raise self._refused(c, e, "exposure_failed") from e
        data = to_rows(a)
        if self._full_scale and self._full_scale > 65535:  # plus de 16 bits : ramener à l'échelle
            data = data * (65535 / self._full_scale)
        if data.dtype != np.uint16:
            # float32 est exact jusqu'à 16 millions, et bien plus léger que float64
            data = np.nan_to_num(data.astype(np.float32))
            data = np.clip(np.rint(data), 0, 65535).astype(np.uint16)
        header = dict(self._header)
        try:
            if (t := c.number("ccdtemperature")) is not None:
                header["CCD-TEMP"] = round(t, 2)
            # Si « gains » existe, « gain » n'est qu'un rang dans cette liste
            if (gain := c.number("gain")) is not None:
                gains = c.optional("gains")
                if isinstance(gains, list) and gains:
                    header["GAIN"] = str(gains[int(gain)]) if 0 <= gain < len(gains) else gain
                else:
                    header["GAIN"] = gain
            text = c.optional("lastexposurestarttime")
            started = _utc(text)
            # L'horloge d'un télescope intelligent est parfois fausse : la croire si plausible
            if started is not None and abs(time.time() - seconds - started) < 300:
                header["DATE-OBS"] = datetime.fromtimestamp(started, UTC).strftime(
                    "%Y-%m-%dT%H:%M:%S.%f")[:-3]
        except OSError:
            pass  # l'image est là, c'est l'essentiel
        return Frame(data, header)

    def close(self):
        already = self._closed.is_set()
        self._closed.set()
        if already:
            return
        for device in self._opened:
            try:
                device.put("connected", 2.0, Connected=False)
            except (OSError, AlpacaError) as e:
                log.debug("%s : %s", device.name, e)


def _utc(text) -> float | None:
    """Date ISO 8601 en UTC, avec ou sans « Z », avec un nombre quelconque de décimales."""
    match = re.match(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(\.\d+)?", str(text or ""))
    if not match:
        return None
    try:
        whole = datetime.fromisoformat(match[1]).replace(tzinfo=UTC).timestamp()
    except ValueError:
        return None
    return whole + float(match[2] or 0)
