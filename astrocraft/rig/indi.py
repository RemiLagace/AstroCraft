"""Pilote INDI : parle à du vrai matériel par le protocole XML d'INDI, sans dépendance.

`Client` ne connaît que le protocole (propriétés, envoi, images) ; `IndiDriver` traduit les
gestes du télescope en propriétés INDI standard.
"""

import base64
import binascii
import io
import logging
import math
import re
import socket
import threading
import time
import warnings
import zlib
from collections.abc import Callable
from dataclasses import dataclass, field
from xml.etree.ElementTree import ParseError, XMLPullParser
from xml.sax.saxutils import escape, quoteattr

import numpy as np
from astropy.coordinates import TETE, SkyCoord
from astropy.io import fits
from astropy.time import Time
from astropy.utils import iers

from ..errors import UserError
from . import sky
from .base import Driver, Frame, Stopped

log = logging.getLogger(__name__)

# Au bout d'un champ sans Internet, astropy ne doit pas attendre un téléchargement.
iers.conf.auto_download = False
iers.conf.auto_max_age = None

CONNECT_TIMEOUT = 4.0
DEVICE_TIMEOUT = 15.0
SLEW_TIMEOUT = 300.0
WHEEL_TIMEOUT = 60.0
FOCUS_TIMEOUT = 180.0
DOWNLOAD_TIMEOUT = 90.0  # après la fin de la pose : lecture du capteur et transfert

# Bits de DRIVER_INTERFACE
MOUNT, CAMERA, FOCUSER, WHEEL = 1, 2, 8, 16
# Propriété qui prouve qu'un appareil est prêt, et code de repli si l'interface est inconnue
KEY = {MOUNT: "EQUATORIAL_EOD_COORD", CAMERA: "CCD_EXPOSURE", WHEEL: "FILTER_SLOT",
       FOCUSER: "ABS_FOCUS_POSITION"}

# Mots-clés recopiés dans nos fichiers. SITELAT/SITELONG, OBSERVER… sont volontairement absents.
KEEP = ("BAYERPAT", "ROWORDER", "XBAYROFF", "YBAYROFF", "INSTRUME", "TELESCOP", "CCD-TEMP", "GAIN",
        "OFFSET", "XPIXSZ", "YPIXSZ", "XBINNING", "YBINNING", "FOCALLEN", "DATE-OBS")

_CONTROL = bytes(c for c in range(32) if c not in (9, 10, 13))  # interdits en XML


def to_jnow(ra: float, dec: float, t: float | None = None) -> tuple[float, float]:
    """J2000 -> position apparente de la date, attendue par les montures."""
    when = Time(time.time() if t is None else t, format="unix")
    c = SkyCoord(ra, dec, unit="deg").transform_to(TETE(obstime=when))
    return float(c.ra.deg), float(c.dec.deg)


def to_j2000(ra: float, dec: float, t: float | None = None) -> tuple[float, float]:
    when = Time(time.time() if t is None else t, format="unix")
    c = SkyCoord(ra, dec, unit="deg", frame=TETE(obstime=when)).icrs
    return float(c.ra.deg), float(c.dec.deg)


def parse_number(text: str | None) -> float:
    """Nombre INDI : « 12.5 » ou sexagésimal « -5:23:28 »."""
    parts = re.split(r"[:;\s]+", (text or "").strip())
    try:
        values = [abs(float(p)) for p in parts]
    except ValueError:
        return math.nan
    total = sum(v / 60**i for i, v in enumerate(values))
    return -total if parts[0].startswith("-") else total


@dataclass
class Vector:
    kind: str  # Number | Switch | Text | Light | BLOB
    state: str = "Idle"
    values: dict = field(default_factory=dict)
    limits: dict = field(default_factory=dict)  # nom -> (min, max)
    revision: int = 0  # augmente à chaque message : distingue une réponse d'un vieil état


class Client:
    """Connexion à un serveur INDI ; un fil de lecture tient `vectors` à jour."""

    def __init__(self, host: str, port: int):
        self.vectors: dict[tuple[str, str], Vector] = {}
        self.changed = threading.Condition()
        self.alive = True
        self._send_lock = threading.Lock()
        self._sock = socket.create_connection((host, port), timeout=CONNECT_TIMEOUT)
        self._sock.settimeout(5.0)
        self._sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        # Wi-Fi coupé : sans ces sondes, la connexion paraîtrait vivante pendant des heures.
        self._sock.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
        for name, value in (("TCP_KEEPIDLE", 10), ("TCP_KEEPINTVL", 5), ("TCP_KEEPCNT", 3),
                            ("TCP_USER_TIMEOUT", 20000)):
            if hasattr(socket, name):
                self._sock.setsockopt(socket.IPPROTO_TCP, getattr(socket, name), value)
        threading.Thread(target=self._read, name="indi", daemon=True).start()
        self.send('<getProperties version="1.7"/>')

    # --- réception

    def _read(self) -> None:
        # Le flux INDI n'a pas de racine : on en ajoute une. Latin-1 accepte tous les octets,
        # même ceux d'un pilote qui n'écrit pas en UTF-8 ; _text() rétablit les accents.
        parser = XMLPullParser(("start", "end"))
        parser.feed(b'<?xml version="1.0" encoding="ISO-8859-1"?><indi>')
        depth, root = 0, None
        try:
            while self.alive:
                try:
                    chunk = self._sock.recv(1 << 18)
                except TimeoutError:
                    continue
                if not chunk:
                    break
                parser.feed(chunk.translate(None, _CONTROL))
                if hasattr(parser, "flush"):  # expat récent : sinon il garde la fin pour plus tard
                    parser.flush()
                for event, element in parser.read_events():
                    depth += 1 if event == "start" else -1
                    if root is None:
                        root = element
                    elif event == "end" and depth == 1:
                        self._handle(element)
                        root.clear()  # sinon chaque image reçue resterait en mémoire
        except (OSError, ParseError) as e:
            if self.alive:
                log.warning("connexion INDI perdue : %s", e)
        finally:
            self.close()

    @staticmethod
    def _text(text: str | None) -> str:
        text = (text or "").strip()
        try:
            return text.encode("latin-1").decode("utf-8")
        except UnicodeError:
            return text

    def _handle(self, e) -> None:
        device, name = self._text(e.get("device")), self._text(e.get("name"))
        if e.tag == "message":
            log.debug("%s : %s", device, e.get("message"))
            return
        if e.tag == "delProperty":
            with self.changed:
                for key in [k for k in self.vectors if k[0] == device and name in ("", k[1])]:
                    del self.vectors[key]
                self.changed.notify_all()
            return
        match = re.fullmatch(r"(def|set)(Number|Switch|Text|Light|BLOB)Vector", e.tag)
        if not match:
            return
        action, kind = match.groups()
        values, limits = {}, {}
        for child in e:
            key = self._text(child.get("name"))
            if kind == "BLOB":
                if action == "set":
                    values[key] = self._blob(child)
            elif kind == "Number":
                values[key] = parse_number(child.text)
                if action == "def":
                    limits[key] = (parse_number(child.get("min")), parse_number(child.get("max")))
            elif kind == "Switch":
                values[key] = (child.text or "").strip() == "On"
            else:
                values[key] = self._text(child.text)
        with self.changed:
            vector = self.vectors.get((device, name))
            if action == "def":
                revision = vector.revision if vector else 0
                vector = self.vectors[device, name] = Vector(kind, limits=limits, revision=revision)
            elif vector is None:
                return
            vector.state = e.get("state", vector.state)
            vector.values.update(values)
            vector.revision += 1
            self.changed.notify_all()

    @staticmethod
    def _blob(child) -> tuple[float, str, bytes] | None:
        """(heure d'arrivée, format, contenu) ; None si l'image est abîmée."""
        form = child.get("format", "")
        try:
            data = base64.b64decode(child.text or "")
            if form.endswith(".z"):
                data, form = zlib.decompress(data), form[:-2]
        except (binascii.Error, ValueError, zlib.error) as e:
            log.warning("image INDI illisible : %s", e)
            return None
        return time.monotonic(), form, data

    # --- envoi

    def send(self, xml: str) -> None:
        try:
            with self._send_lock:
                self._sock.sendall(xml.encode())
        except OSError as e:
            self.close()
            raise UserError("rig_connection_lost") from e

    def set(self, device: str, name: str, **values) -> int:
        """Envoie une nouvelle valeur ; renvoie la révision d'avant, pour attendre la réponse."""
        with self.changed:
            vector = self.vectors.get((device, name))
            if vector is None:
                raise UserError("device_lost" if self.alive else "rig_connection_lost",
                                **({"device": device} if self.alive else {}))
            kind, revision = vector.kind, vector.revision
        items = []
        for key, value in values.items():
            text = ("On" if value else "Off") if kind == "Switch" else escape(
                repr(float(value)) if kind == "Number" else str(value))
            items.append(f"<one{kind} name={quoteattr(key)}>{text}</one{kind}>")
        self.send(f"<new{kind}Vector device={quoteattr(device)} name={quoteattr(name)}>"
                  f"{''.join(items)}</new{kind}Vector>")
        return revision

    def get(self, device: str | None, name: str) -> Vector | None:
        """Copie d'une propriété, à lire sans verrou."""
        with self.changed:
            v = self.vectors.get((device, name))
            return v and Vector(v.kind, v.state, dict(v.values), dict(v.limits), v.revision)

    def wait(self, ready: Callable[[], object], timeout: float,
             cancel: threading.Event | None = None):
        """Attend que `ready()` soit vrai et renvoie sa valeur, ou None après `timeout`."""
        end = time.monotonic() + timeout
        with self.changed:
            while True:
                if cancel is not None and cancel.is_set():
                    raise Stopped
                if not self.alive:
                    raise UserError("rig_connection_lost")
                if result := ready():
                    return result
                left = end - time.monotonic()
                if left <= 0:
                    return None
                self.changed.wait(min(left, 0.1))  # court : `cancel` ne réveille pas ce verrou

    def close(self) -> None:
        self.alive = False
        try:
            self._sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self._sock.close()
        with self.changed:
            self.changed.notify_all()


class IndiDriver(Driver):
    name = "indi"

    def __init__(self, host: str, port: int, location: tuple[float, float] | None = None):
        try:
            self.client = Client(host, port)
        except (OSError, UnicodeError) as e:
            raise UserError("indi_unreachable", host=host, port=port) from e
        try:
            self._discover()
            self._prepare(location)
        except BaseException:
            self.client.close()
            raise

    @property
    def alive(self):
        return self.client.alive

    # --- branchement

    def _discover(self) -> None:
        c = self.client
        seen, since, start = -1, time.monotonic(), time.monotonic()
        # Le serveur n'annonce jamais « c'est tout » : on attend que la liste se stabilise.
        while time.monotonic() - start < 5:
            with c.changed:
                count = len(c.vectors)
                if count != seen:
                    seen, since = count, time.monotonic()
                quiet = time.monotonic() - since
                if not c.alive or (count and quiet > 0.6):
                    break
                c.changed.wait(0.1)
        with c.changed:
            interfaces = {}
            for (device, name), v in c.vectors.items():
                if name == "CONNECTION":
                    interfaces.setdefault(device, 0)
                elif name == "DRIVER_INFO":
                    interfaces[device] = int(v.values.get("DRIVER_INTERFACE") or 0)
        useful = [d for d, bits in interfaces.items()
                  if not bits or bits & (MOUNT | CAMERA | FOCUSER | WHEEL)]
        if not useful:
            raise UserError("indi_no_device" if c.alive else "rig_connection_lost")
        for device in useful:
            v = c.get(device, "CONNECTION")
            if v and not v.values.get("CONNECT"):
                c.set(device, "CONNECTION", CONNECT=True)

        def key_of(device, bit):
            if bit == FOCUSER and (device, "REL_FOCUS_POSITION") in c.vectors:
                return True
            return (device, KEY[bit]) in c.vectors

        def settled():
            for device in useful:
                v = c.vectors.get((device, "CONNECTION"))
                if v is None or v.state == "Alert":
                    continue  # appareil débranché : on fait sans lui
                bits = interfaces[device]
                expected = [MOUNT, CAMERA, FOCUSER] + ([] if bits & CAMERA else [WHEEL])
                if not v.values.get("CONNECT") or any(
                        bits & b and not key_of(device, b) for b in expected):
                    return False
            return True

        c.wait(settled, DEVICE_TIMEOUT)
        if not all(interfaces[d] for d in useful):
            time.sleep(0.5)  # pilote qui ne dit pas son métier : lui laisser le temps de se décrire
        with c.changed:
            def pick(bit):
                found = [d for d in useful if key_of(d, bit)
                         and c.vectors[d, "CONNECTION"].values.get("CONNECT")]
                # Une caméra annonce parfois une roue qu'elle ne fait que refléter : on préfère
                # l'appareil dont c'est le seul métier.
                found.sort(key=lambda d: (not interfaces[d] & bit, interfaces[d].bit_count()))
                return found[0] if found else None

            self.mount, self.camera = pick(MOUNT), pick(CAMERA)
            self.wheel, self.focuser = pick(WHEEL), pick(FOCUSER)
        if not self.mount and not self.camera:
            raise UserError("indi_no_device")

    def _prepare(self, location) -> None:
        c = self.client
        if self.mount and location:
            # Beaucoup de montures n'ont ni GPS ni horloge : sans cela, elles visent à côté.
            if c.get(self.mount, "TIME_UTC"):
                offset = time.localtime().tm_gmtoff / 3600
                c.set(self.mount, "TIME_UTC", OFFSET=f"{offset:.2f}",
                      UTC=time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()))
            if v := c.get(self.mount, "GEOGRAPHIC_COORD"):
                c.set(self.mount, "GEOGRAPHIC_COORD", LAT=location[0], LONG=location[1] % 360,
                      ELEV=v.values.get("ELEV", 0) or 0)
        if self.camera:
            c.send(f"<enableBLOB device={quoteattr(self.camera)}>Also</enableBLOB>")
            for name, value in (("UPLOAD_MODE", "UPLOAD_CLIENT"),
                                ("CCD_TRANSFER_FORMAT", "FORMAT_FITS"),
                                ("CCD_FRAME_TYPE", "FRAME_LIGHT"),
                                ("CCD_COMPRESSION", "INDI_DISABLED")):
                v = c.get(self.camera, name)
                if v and value in v.values and not v.values[value]:
                    c.set(self.camera, name, **{value: True})

    def names(self):
        return {"mount": self.mount, "camera": self.camera, "wheel": self.wheel,
                "focuser": self.focuser}

    def filters(self):
        slot = self.client.get(self.wheel, "FILTER_SLOT")
        if slot is None:
            return []
        low, high = slot.limits.get("FILTER_SLOT_VALUE", (1, 0))
        names = self.client.get(self.wheel, "FILTER_NAME")
        labels = list(names.values.values()) if names else []
        count = len(labels) or (int(high - low) + 1 if math.isfinite(high - low) else 0)
        return [labels[i] if i < len(labels) else "" for i in range(count)]

    def _first_slot(self) -> int:
        slot = self.client.get(self.wheel, "FILTER_SLOT")
        low = slot.limits.get("FILTER_SLOT_VALUE", (1, 0))[0] if slot else 1
        return int(low) if math.isfinite(low) else 1

    # --- état

    def _position(self) -> tuple[float, float] | None:
        v = self.client.get(self.mount, "EQUATORIAL_EOD_COORD")
        if v is None or not (math.isfinite(v.values.get("RA", math.nan))
                             and math.isfinite(v.values.get("DEC", math.nan))):
            return None
        return to_j2000(v.values["RA"] * 15, v.values["DEC"])

    def _on(self, device, name, switch) -> bool:
        v = self.client.get(device, name)
        return bool(v and v.values.get(switch))

    def _focus_position(self) -> tuple[int | None, int | None]:
        v = self.client.get(self.focuser, "ABS_FOCUS_POSITION")
        if v is None:
            return None, None
        high = v.limits.get("FOCUS_ABSOLUTE_POSITION", (0, math.nan))[1]
        if top := self.client.get(self.focuser, "FOCUS_MAX"):
            high = top.values.get("FOCUS_MAX_VALUE", high)
        position = v.values.get("FOCUS_ABSOLUTE_POSITION", math.nan)
        return (round(position) if math.isfinite(position) else None,
                round(high) if math.isfinite(high) and high > 0 else None)

    def status(self):
        c = self.client
        out = {"mount": None, "camera": None, "filter": None, "focuser": None}
        if self.mount and (position := self._position()):
            coord, park = c.get(self.mount, "EQUATORIAL_EOD_COORD"), c.get(
                self.mount, "TELESCOPE_PARK")
            slewing = bool(coord and coord.state == "Busy") or bool(park and park.state == "Busy")
            track = c.get(self.mount, "TELESCOPE_TRACK_STATE")
            out["mount"] = {
                "ra": position[0], "dec": position[1], "slewing": slewing,
                # Sans cette propriété, on ne sait pas : la plupart suivent après un pointage
                "tracking": bool(track.values.get("TRACK_ON")) if track else not slewing,
                "parked": self._on(self.mount, "TELESCOPE_PARK", "PARK") and not slewing}
        if self.camera:
            info, temp = c.get(self.camera, "CCD_INFO"), c.get(self.camera, "CCD_TEMPERATURE")

            def size(key):
                value = info.values.get(key, math.nan) if info else math.nan
                return int(value) if math.isfinite(value) else None

            t = temp.values.get("CCD_TEMPERATURE_VALUE", math.nan) if temp else math.nan
            out["camera"] = {"width": size("CCD_MAX_X"), "height": size("CCD_MAX_Y"),
                             "temperature": round(t, 1) if math.isfinite(t) else None}
        if self.wheel and (v := c.get(self.wheel, "FILTER_SLOT")):
            slot = v.values.get("FILTER_SLOT_VALUE", math.nan)
            if math.isfinite(slot) and v.state != "Busy":
                out["filter"] = int(slot) - self._first_slot()
        if self.focuser:
            position, high = self._focus_position()
            v = c.get(self.focuser, "ABS_FOCUS_POSITION") or c.get(
                self.focuser, "REL_FOCUS_POSITION")
            out["focuser"] = {"position": position, "max": high,
                              "moving": bool(v and v.state == "Busy")}
        return out

    def exposure_limits(self):
        v = self.client.get(self.camera, "CCD_EXPOSURE")
        low, high = v.limits.get("CCD_EXPOSURE_VALUE", (0, 0)) if v else (0, 0)
        if not (math.isfinite(low) and math.isfinite(high) and high > low):
            return super().exposure_limits()
        return max(0.001, low), min(3600.0, high)

    # --- gestes

    def _try(self, device, name, **values) -> None:
        """Envoie si l'appareil connaît cette propriété."""
        if device and self.client.get(device, name):
            self.client.set(device, name, **values)

    def abort(self):
        if not self.alive:
            return
        self._try(self.mount, "TELESCOPE_ABORT_MOTION", ABORT=True)
        self._try(self.camera, "CCD_ABORT_EXPOSURE", ABORT=True)
        self._try(self.focuser, "FOCUS_ABORT_MOTION", ABORT=True)
        self.stop_tracking()

    def stop_mount(self):
        if self.alive:
            self._try(self.mount, "TELESCOPE_ABORT_MOTION", ABORT=True)
            self.stop_tracking()

    def still(self):
        # Le serveur annonce lui-même chaque changement : ces valeurs viennent toujours de lui
        if not self.alive:
            return None
        busy = any(v and v.state == "Busy" for v in (
            self.client.get(self.mount, name) for name in ("EQUATORIAL_EOD_COORD",
                                                           "TELESCOPE_PARK")))
        return not (busy or self._on(self.mount, "TELESCOPE_TRACK_STATE", "TRACK_ON"))

    def stop_tracking(self):
        if self.alive:
            self._try(self.mount, "TELESCOPE_TRACK_STATE", TRACK_OFF=True)

    def _finish(self, device: str, name: str, revision: int, timeout: float,
                cancel: threading.Event, done: Callable[[Vector], object], code: str) -> Vector:
        """Attend la fin d'une commande : réponse reçue, plus « Busy », et résultat atteint."""
        c = self.client

        def ready():
            v = c.vectors.get((device, name))
            connection = c.vectors.get((device, "CONNECTION"))
            if v is None or (connection and not connection.values.get("CONNECT", True)):
                raise UserError("device_lost", device=device)
            if v.revision == revision:
                return None
            if v.state == "Alert":
                raise UserError(code)
            return v if v.state != "Busy" and done(v) else None

        try:
            result = c.wait(ready, timeout, cancel)
        except Stopped:
            # `stop()` a pu passer juste avant notre envoi : on répète l'arrêt.
            self.abort()
            raise
        if result is None:
            self.abort()
            raise UserError(code)
        return result

    def slew(self, ra, dec, cancel):
        self._approach(ra, dec, cancel)
        # Le suivi était peut-être coupé pendant le trajet : le ciel a tourné entre-temps.
        # Une seconde approche, très courte, rattrape l'écart.
        position = self._position()
        if position and sky.separation(*position, ra, dec) > 0.01:
            self._approach(ra, dec, cancel)

    def _approach(self, ra, dec, cancel) -> None:
        c = self.client
        if cancel.is_set():
            raise Stopped
        self._try(self.mount, "ON_COORD_SET", TRACK=True)
        now_ra, now_dec = to_jnow(ra, dec)
        revision = c.set(self.mount, "EQUATORIAL_EOD_COORD", RA=now_ra / 15, DEC=now_dec)

        def arrived(v):  # la position est diffusée sans cesse : seule l'arrivée fait foi
            return sky.separation(v.values["RA"] * 15, v.values["DEC"], now_ra, now_dec) < 0.5

        self._finish(self.mount, "EQUATORIAL_EOD_COORD", revision, SLEW_TIMEOUT, cancel, arrived,
                     "slew_failed")
        track = c.get(self.mount, "TELESCOPE_TRACK_STATE")
        if track and not track.values.get("TRACK_ON") and not cancel.is_set():
            c.set(self.mount, "TELESCOPE_TRACK_STATE", TRACK_ON=True)
        if cancel.is_set():
            self.abort()
            raise Stopped

    def _set_park(self, switch: str, cancel) -> None:
        if not self.client.get(self.mount, "TELESCOPE_PARK"):
            raise UserError("park_unsupported")
        if self._on(self.mount, "TELESCOPE_PARK", switch):
            return
        revision = self.client.set(self.mount, "TELESCOPE_PARK", **{switch: True})
        self._finish(self.mount, "TELESCOPE_PARK", revision, SLEW_TIMEOUT, cancel,
                     lambda v: v.values.get(switch), "park_failed")

    def park(self, cancel):
        self._set_park("PARK", cancel)

    def unpark(self, cancel):
        self._set_park("UNPARK", cancel)

    def move_focus(self, position, cancel):
        if self.client.get(self.focuser, "ABS_FOCUS_POSITION"):
            revision = self.client.set(self.focuser, "ABS_FOCUS_POSITION",
                                       FOCUS_ABSOLUTE_POSITION=position)
            self._finish(self.focuser, "ABS_FOCUS_POSITION", revision, FOCUS_TIMEOUT, cancel,
                         lambda v: abs(v.values["FOCUS_ABSOLUTE_POSITION"] - position) <= 2,
                         "focus_failed")
            return
        # Moteur sans position connue : `position` est alors un déplacement
        way = "FOCUS_OUTWARD" if position > 0 else "FOCUS_INWARD"
        self._try(self.focuser, "FOCUS_MOTION", **{way: True})
        revision = self.client.set(self.focuser, "REL_FOCUS_POSITION",
                                   FOCUS_RELATIVE_POSITION=abs(position))
        self._finish(self.focuser, "REL_FOCUS_POSITION", revision, FOCUS_TIMEOUT, cancel,
                     lambda v: True, "focus_failed")

    def select_filter(self, index, cancel):
        slot = index + self._first_slot()
        v = self.client.get(self.wheel, "FILTER_SLOT")
        if v and v.state != "Busy" and v.values.get("FILTER_SLOT_VALUE") == slot:
            return
        revision = self.client.set(self.wheel, "FILTER_SLOT", FILTER_SLOT_VALUE=slot)
        self._finish(self.wheel, "FILTER_SLOT", revision, WHEEL_TIMEOUT, cancel,
                     lambda v: v.values.get("FILTER_SLOT_VALUE") == slot, "filter_failed")

    def _image(self):
        """Dernière image de la caméra ; appelé avec le verrou du client."""
        for name in ("CCD1", "CCD"):
            if v := self.client.vectors.get((self.camera, name)):
                return next((b for b in v.values.values() if b), None)
        return None

    def expose(self, seconds, cancel):
        c = self.client
        # Une pose interrompue peut encore être en train de se terminer
        c.wait(lambda: c.vectors.get((self.camera, "CCD_EXPOSURE"), Vector("")).state != "Busy",
               5, cancel)
        began = time.monotonic()
        revision = c.set(self.camera, "CCD_EXPOSURE", CCD_EXPOSURE_VALUE=seconds)

        def ready():
            v = c.vectors.get((self.camera, "CCD_EXPOSURE"))
            connection = c.vectors.get((self.camera, "CONNECTION"))
            if v is None or (connection and not connection.values.get("CONNECT", True)):
                raise UserError("device_lost", device=self.camera)
            if v.state == "Alert" and v.revision != revision:
                raise UserError("exposure_failed")
            # Une image arrivée trop tôt est celle d'une pose précédente interrompue
            image = self._image()
            return image if image and image[0] >= began + 0.9 * seconds else None

        try:
            image = c.wait(ready, seconds + DOWNLOAD_TIMEOUT, cancel)
        except Stopped:
            self.abort()
            raise
        if image is None:
            self._try(self.camera, "CCD_ABORT_EXPOSURE", ABORT=True)
            raise UserError("exposure_failed")
        with c.changed:  # libère l'image : un gros capteur donne plus de 100 Mo
            for name in ("CCD1", "CCD"):
                if v := c.vectors.get((self.camera, name)):
                    v.values.clear()
        return self._decode(image[2])

    def _decode(self, blob: bytes) -> Frame:
        try:
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                with fits.open(io.BytesIO(blob), memmap=False) as hdus:
                    hdu = next(h for h in hdus if h.header.get("NAXIS", 0) >= 2)
                    data, header = np.array(hdu.data), hdu.header
                    kept = {k: header[k] for k in KEEP if k in header}
        except (OSError, ValueError, TypeError, StopIteration) as e:
            log.warning("image de la caméra illisible : %s", e)
            raise UserError("exposure_failed") from e
        kept.setdefault("INSTRUME", self.camera)
        if self.mount:
            kept.setdefault("TELESCOP", self.mount)
        temp = self.client.get(self.camera, "CCD_TEMPERATURE")
        if temp and math.isfinite(t := temp.values.get("CCD_TEMPERATURE_VALUE", math.nan)):
            kept.setdefault("CCD-TEMP", round(t, 2))
        gain = self.client.get(self.camera, "CCD_GAIN")
        if gain and math.isfinite(g := gain.values.get("GAIN", math.nan)):
            kept.setdefault("GAIN", g)
        return Frame(data, kept)

    def close(self):
        self.client.close()
