"""Chef d'orchestre du télescope : sécurité, pointage, photos d'essai et séances.

Le serveur n'appelle que `RigManager`. Aucune méthode ne bloque longtemps : pointages, poses et
séances tournent dans un fil à part, une seule opération à la fois. Toutes les règles de
sécurité sont ici, valables pour tous les pilotes.
"""

import copy
import errno
import logging
import math
import os
import re
import shutil
import threading
import time
import unicodedata
from collections.abc import Callable
from datetime import UTC, datetime
from pathlib import Path

import cv2
import numpy as np
from astropy.io import fits

from ..errors import UserError
from ..library import canonical_filter
from ..project import Project
from ..quality import autostretch, measure_array
from . import sky
from .alpaca import DEFAULT_PORT, AlpacaDriver, discover
from .base import Driver, Frame, Stopped
from .indi import IndiDriver
from .simulator import Simulator

log = logging.getLogger(__name__)

SUN_LIMIT = 20.0  # degrés : en deçà, le Soleil peut détruire la caméra et blesser un œil
MERIDIAN_LIMIT = 0.25  # heures après le méridien : au-delà, le tube peut toucher le trépied
EXPOSURE = (0.001, 3600.0)
COUNT = (1, 5000)  # 4 heures de poses de 10 s : 1440
OPAQUE = {"dark", "opaque"}  # position de la roue qui bouche la caméra
RETRIES = 2  # poses ratées de suite tolérées : une nuit ne s'arrête pas pour un raté
MIN_FREE = 500_000_000  # octets à laisser sur le disque
PREVIEW = 1600  # largeur maximale de l'aperçu
WATCH = 5.0  # secondes entre deux regards du chien de garde
# Ordre d'arrêt, en secondes : entre deux vérifications, avant d'avertir, avant d'abandonner
SETTLE, WARN, GIVE_UP = 1.0, 5.0, 30.0
MOVES = ("slew", "park", "unpark", "session")  # opérations qui font bouger la monture


class _Activity:
    def __init__(self, kind: str):
        self.kind = kind  # slew | park | unpark | focus | shot | session | watchdog
        self.cancel = threading.Event()
        self.finish = threading.Event()  # séance : s'arrêter après la pose en cours
        self.thread: threading.Thread | None = None


class _Stopping:
    """Un ordre d'arrêt qu'on répète jusqu'à ce que la monture le confirme."""

    def __init__(self):
        self.cancel = threading.Event()
        self.sure = threading.Event()  # la monture a dit qu'elle ne bouge plus
        self.thread: threading.Thread | None = None


class RigManager:
    def __init__(self, settings: Callable[[], dict]):
        self._settings = settings
        self._lock = threading.RLock()  # jamais tenu pendant une opération longue
        self._driver: Driver | None = None
        self._connecting = False
        self._activity: _Activity | None = None
        self._stopping: _Stopping | None = None
        self._error: dict | None = None
        self._session: dict | None = None
        self._exposing: tuple[float, float] | None = None  # (début, durée réelle)
        self._pointed: tuple | None = None  # dernier pointage réussi : ra, dec, instant
        self._watched: tuple | None = None  # idem, ou position constatée par le chien de garde
        self._filters: list[str] = []
        self._measure: dict | None = None  # {hfd, stars} de la dernière image
        self._shot = 0
        self._last: Frame | None = None
        self._jpeg: tuple[int, bytes] | None = None

    # --- état

    def _location(self) -> tuple[float, float] | None:
        s = self._settings()
        lat, lon = s.get("latitude"), s.get("longitude")
        return None if lat is None or lon is None else (float(lat), float(lon))

    def status(self) -> dict:
        with self._lock:
            driver, activity = self._driver, self._activity
            out = {
                "connected": bool(driver and driver.alive),
                "driver": None,
                "names": {"mount": None, "camera": None, "wheel": None, "focuser": None},
                "mount": None, "camera": None, "filters": [], "filter": None, "focuser": None,
                "session": copy.deepcopy(self._session),
                "shot": self._shot,
                "last": self._measure,
                "activity": activity.kind if activity else None,
                "error": self._error,
            }
            exposing, filters = self._exposing, list(self._filters)
        if not out["connected"]:
            if driver and not out["error"]:
                out["error"] = {"code": "rig_connection_lost", "params": {}}
            return out
        raw = driver.status()
        out.update(driver=driver.name, names=driver.names(),
                   filters=[f for f in filters if not _opaque(f)],
                   focuser=raw["focuser"])
        if raw["filter"] is not None and 0 <= raw["filter"] < len(filters):
            current = filters[raw["filter"]]
            out["filter"] = None if _opaque(current) else current
        if mount := raw["mount"]:
            place = self._location()
            altitude = azimuth = None
            if place:
                altitude, azimuth = sky.altaz(mount["ra"], mount["dec"], time.time(), *place)
                altitude, azimuth = round(altitude, 2), round(azimuth, 2)
            # Entre l'ordre et la réponse de la monture, l'interface doit déjà voir le mouvement
            moving = mount["slewing"] or bool(activity and activity.kind in ("slew", "park"))
            out["mount"] = {**mount, "ra": round(mount["ra"], 5), "dec": round(mount["dec"], 5),
                            "slewing": moving, "altitude": altitude, "azimuth": azimuth,
                            "altaz": not driver.meridian}
        if camera := raw["camera"]:
            left = 0.0
            if exposing:
                left = max(0.0, exposing[0] + exposing[1] - time.monotonic()) * driver.speed
            out["camera"] = {**camera, "exposing": exposing is not None,
                             "exposure_left": round(left, 1)}
        return out

    def targets(self, latitude: float | None, longitude: float | None) -> list[dict]:
        return sky.targets(latitude, longitude)

    # --- branchement

    def connect(self, driver: str, host: str | None = None, port: int | None = None) -> dict:
        if driver not in ("simulator", "indi", "alpaca"):
            raise UserError("unknown_driver")
        with self._lock:
            if self._connecting:
                raise UserError("rig_busy")
            self._connecting = True
        try:
            self.disconnect()
            if driver == "simulator":
                new: Driver = self._make_simulator()
            elif driver == "indi":
                s = self._settings()
                host, port = self._address(host or s.get("indi_host") or "localhost",
                                           port or s.get("indi_port") or 7624)
                new = IndiDriver(host, port, self._location())
            else:
                if not host:  # rien de choisi : s'il n'y a qu'un télescope, c'est lui
                    found = discover()
                    if len(found) != 1:
                        raise UserError("invalid_address")
                    host, port = found[0]["host"], found[0]["port"]
                new = AlpacaDriver(*self._address(host, port or DEFAULT_PORT), self._location())
            names = [canonical_filter(n, False) if n else f"F{i}"
                     for i, n in enumerate(new.filters(), 1)]
            # Deux filtres qui se simplifient pareil (« Ha 3nm », « Ha 7nm ») gardent leur nom
            raw = new.filters()
            names = [n if names.count(n) == 1 else (raw[i] or n) for i, n in enumerate(names)]
            with self._lock:
                self._driver, self._filters = new, names
                self._error, self._pointed, self._watched = None, None, None
            if new.real and new.names()["mount"]:
                threading.Thread(target=self._watch, args=(new,), name="rig-watchdog",
                                 daemon=True).start()
        finally:
            with self._lock:
                self._connecting = False
        return self.status()

    @staticmethod
    def _address(host, port) -> tuple[str, int]:
        host = re.sub(r"^https?://|/.*$", "", str(host).strip())  # adresse copiée d'un navigateur
        try:
            port = int(port)
        except (TypeError, ValueError):
            port = 0
        if not 0 < port < 65536 or not re.fullmatch(r"[\w.:%-]{1,253}", host):
            raise UserError("invalid_address")
        return host, port

    def _make_simulator(self) -> Driver:
        return Simulator()

    def discover(self) -> list[dict]:
        """Télescopes Alpaca du réseau local : [{host, port, name, devices: [{type, name}]}]."""
        return discover()

    def disconnect(self) -> dict:
        with self._lock:
            driver, activity = self._driver, self._activity
        if driver:
            try:
                self.stop()  # ne jamais abandonner une monture en mouvement
            except UserError:
                pass  # connexion déjà perdue
            if activity and activity.thread:
                activity.thread.join(3)
            if (stopping := self._stopping) and driver.alive:
                stopping.sure.wait(6)  # une fois débranché, plus rien ne peut l'arrêter
            if stopping:
                stopping.cancel.set()
            driver.close()
            with self._lock:
                if self._driver is driver:
                    self._driver, self._filters, self._pointed = None, [], None
        return self.status()

    # --- opérations en arrière-plan

    def _need(self, part: str | None = None) -> Driver:
        driver = self._driver
        if driver is None or not driver.alive:
            raise UserError("rig_not_connected")
        if part and not driver.names()[part]:
            raise UserError(f"no_{part}")
        return driver

    def _start(self, kind: str, work: Callable[[Driver, _Activity], None]) -> dict:
        with self._lock:
            driver = self._need()
            if self._activity or self._connecting:
                raise UserError("rig_busy")
            activity = self._activity = _Activity(kind)
            self._error = None
            stopping = self._stopping if kind in MOVES else None
            if stopping:
                stopping.cancel.set()  # un nouveau mouvement est voulu : ne pas l'arrêter
            activity.thread = threading.Thread(
                target=self._run, args=(driver, activity, work, stopping), name=f"rig-{kind}",
                daemon=True)
            activity.thread.start()
        return self.status()

    def _run(self, driver, activity, work, stopping=None) -> None:
        error = None
        try:
            if stopping:
                stopping.thread.join(10)  # son dernier ordre d'arrêt doit partir avant le nôtre
            work(driver, activity)
        except Stopped:
            pass
        except UserError as e:
            error = e.as_dict()
        except Exception as e:
            log.exception("télescope : %s", activity.kind)
            error = {"code": "unexpected", "params": {"detail": f"{type(e).__name__}: {e}"}}
        finally:
            with self._lock:
                self._activity = None
                self._exposing = None
                if error:
                    self._error = error

    def stop(self) -> dict:
        """Arrêt d'urgence : mouvement, suivi et pose, quoi qu'il se passe."""
        with self._lock:
            driver, activity = self._driver, self._activity
            if activity:
                activity.cancel.set()  # avant abort : l'opération ne pourra plus rien relancer
            self._pointed = None
        if driver and driver.alive:
            try:
                driver.abort()
            finally:
                self._insist(driver)
        return self.status()

    def _insist(self, driver: Driver) -> None:
        """Vérifie que la monture s'est arrêtée, et répète l'ordre sinon.

        Sur un Wi-Fi faible, l'ordre ou sa réponse peuvent se perdre.
        """
        if not driver.names()["mount"]:
            return
        with self._lock:
            if self._stopping:
                self._stopping.cancel.set()
            mine = self._stopping = _Stopping()
            mine.thread = threading.Thread(target=self._until_still, args=(driver, mine),
                                           name="rig-stop", daemon=True)
            mine.thread.start()

    def _until_still(self, driver: Driver, mine: _Stopping) -> None:
        def unsure(error) -> bool:
            return bool(error) and error["code"] == "stop_unconfirmed"

        began, calm, before, pause = time.monotonic(), 0, None, 0.2
        while not mine.cancel.wait(pause) and self._driver is driver:
            pause, waited = SETTLE, time.monotonic() - began
            try:
                still = driver.still()
                if still:
                    calm += 1  # deux fois : un mouvement arrêté peut rétablir le suivi
                    mine.sure.set()
                    if calm == 2:
                        break
                elif still is False or not calm:
                    calm = 0
                    mine.sure.clear()
                    if waited < GIVE_UP and not mine.cancel.is_set():
                        log.warning("arrêt non confirmé : on répète l'ordre")
                        driver.stop_mount()
            except Exception as e:
                log.warning("arrêt non confirmé : %s", e)
            with self._lock:
                if waited >= WARN and not calm and not mine.cancel.is_set() and not unsure(
                        self._error):
                    before = self._error
                    self._error = {"code": "stop_unconfirmed", "params": {}}
            if waited >= GIVE_UP:
                return
        with self._lock:
            if calm and unsure(self._error):
                self._error = before

    # --- sécurité

    def _check_sky(self, ra: float, dec: float, t: float) -> None:
        """Refuse une direction trop basse ou trop près du Soleil."""
        place = self._location()
        if place:
            altitude, _ = sky.altaz(ra, dec, t, *place)
            if altitude < sky.MIN_ALTITUDE:
                raise UserError("target_too_low", altitude=round(altitude),
                                minimum=round(sky.MIN_ALTITUDE))
        # -1° : réfraction et diamètre, le Soleil se voit encore quand il est tout juste couché.
        # Lieu inconnu : on ne sait pas s'il fait jour, donc on suppose que oui.
        if place is None or sky.sun_altitude(t, *place) > -1:
            distance = sky.sun_separation(ra, dec, t)
            if distance < SUN_LIMIT:
                raise UserError("too_close_to_sun", distance=round(distance),
                                minimum=round(SUN_LIMIT))

    def _check_path(self, driver: Driver, ra: float, dec: float, t: float) -> None:
        """Refuse un trajet qui balaierait le Soleil en plein jour."""
        mount, place = driver.status()["mount"], self._location()
        if mount and (place is None or sky.sun_altitude(t, *place) > -1):
            distance = sky.sun_on_path(mount["ra"], mount["dec"], ra, dec, t)
            if distance < SUN_LIMIT:
                raise UserError("sun_on_path", distance=round(distance), minimum=round(SUN_LIMIT))

    def _check_meridian(self, driver: Driver, pointed: tuple | None, t: float) -> None:
        """La monture a pointé avant le méridien : elle ne doit pas le dépasser de trop."""
        place = self._location()
        if place is None or pointed is None or not driver.meridian:
            return
        ra, dec, since = pointed
        start = sky.hour_angle(ra, dec, since, place[1])
        now = start + (t - since) / 3600 * sky.SIDEREAL  # sans repli à ±12 h
        if start < 0 and now > MERIDIAN_LIMIT:
            raise UserError("meridian_reached")

    def _watch(self, driver: Driver) -> None:
        """Chien de garde : hors séance, une monture qui suit toute seule doit savoir s'arrêter."""
        quiet_until = 0.0
        while self._driver is driver and driver.alive:
            time.sleep(WATCH)
            if self._driver is not driver or time.monotonic() < quiet_until:
                continue
            try:
                self._look(driver)
            except UserError as danger:
                log.warning("chien de garde : %s", danger)
                self._halt_tracking(driver, danger)
                quiet_until = time.monotonic() + 12 * WATCH  # la monture ne sait pas s'arrêter ?
            except Exception:
                log.exception("chien de garde")

    def _look(self, driver: Driver) -> None:
        """Lève une UserError si la monture suit là où elle ne devrait pas."""
        with self._lock:
            kind = self._activity.kind if self._activity else None
            watched = self._watched
        mount = driver.status()["mount"]
        if kind not in (None, "shot", "focus") or not mount or mount["slewing"]:
            return  # la séance se surveille elle-même ; un pointage est vérifié d'avance
        if not mount["tracking"]:
            return
        ra, dec, now = mount["ra"], mount["dec"], time.time()
        if watched is None or sky.separation(*watched[:2], ra, dec) > 1:
            # Déplacée sans nous (raquette, autre logiciel) : son côté du méridien se compte d'ici
            watched = (ra, dec, now)
            with self._lock:
                self._watched = watched
        self._check_sky(ra, dec, now)
        self._check_meridian(driver, watched, now)

    def _halt_tracking(self, driver: Driver, danger: UserError) -> None:
        def work(driver, activity):
            driver.stop_tracking()
            self._insist(driver)
            with self._lock:
                self._pointed = None
            raise danger  # affiché par status().error

        try:
            self._start("watchdog", work)  # occupe la place : aucun pointage ne peut commencer
        except UserError:  # photo d'essai ou mise au point en cours : la sécurité passe avant
            with self._lock:
                kind = self._activity.kind if self._activity else None
            if kind in (None, "shot", "focus"):
                driver.stop_tracking()
                self._insist(driver)
                with self._lock:
                    self._pointed, self._error = None, danger.as_dict()

    @staticmethod
    def _number(value, low: float, high: float, code: str, **params) -> float:
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not (
                math.isfinite(value) and low <= value <= high):
            raise UserError(code, **params)
        return float(value)

    def _exposure(self, driver: Driver, value) -> float:
        low, high = driver.exposure_limits()
        return self._number(value, max(EXPOSURE[0], low), min(EXPOSURE[1], high),
                            "invalid_exposure", minimum=max(EXPOSURE[0], low),
                            maximum=min(EXPOSURE[1], high))

    # --- gestes

    def _coordinates(self, target, ra, dec) -> tuple[float, float]:
        if target is not None:
            found = sky.catalogue().get(target) if isinstance(target, str) else None
            if not found:
                raise UserError("unknown_target", target=str(target)[:60])
            return found["ra"], found["dec"]
        return (self._number(ra, 0, 360, "invalid_coordinates") % 360,
                self._number(dec, -90, 90, "invalid_coordinates"))

    def _need_unparked(self, driver: Driver) -> None:
        mount = driver.status()["mount"]
        if mount and mount["parked"]:
            raise UserError("mount_parked")

    def goto(self, target: str | None = None, ra: float | None = None,
             dec: float | None = None) -> dict:
        ra, dec = self._coordinates(target, ra, dec)
        driver = self._need("mount")
        self._check_sky(ra, dec, time.time())
        self._need_unparked(driver)
        self._check_path(driver, ra, dec, time.time())
        return self._start("slew", lambda d, a: self._slew(d, a, ra, dec))

    def _slew(self, driver: Driver, activity: _Activity, ra: float, dec: float) -> None:
        with self._lock:
            self._pointed = self._watched = None
        self._check_sky(ra, dec, time.time())
        self._check_path(driver, ra, dec, time.time())
        since = time.time()
        driver.slew(ra, dec, activity.cancel)
        with self._lock:
            if not activity.cancel.is_set():
                self._pointed = self._watched = (ra, dec, since)

    def park(self) -> dict:
        self._need("mount")

        def work(driver, activity):
            with self._lock:
                self._pointed = None
            driver.park(activity.cancel)

        return self._start("park", work)

    def unpark(self) -> dict:
        self._need("mount")
        return self._start("unpark", lambda d, a: d.unpark(a.cancel))

    def focus(self, steps: int) -> dict:
        driver = self._need("focuser")
        steps = round(self._number(steps, -1_000_000, 1_000_000, "invalid_steps"))
        focuser = driver.status()["focuser"] or {}
        position, high = focuser.get("position"), focuser.get("max")
        goal = steps
        if position is not None:
            goal = position + steps
            if goal < 0 or (high is not None and goal > high):
                raise UserError("focus_out_of_range", position=position, maximum=high)
        if not steps:
            return self.status()
        return self._start("focus", lambda d, a: d.move_focus(goal, a.cancel))

    # --- photo

    def _filter_index(self, name) -> int | None:
        """Position dans la roue ; None = laisser le filtre en place."""
        if not self._filters:  # pas de roue : le filtre a été vissé à la main
            return None
        usable = [i for i, f in enumerate(self._filters) if not _opaque(f)]
        if not name:
            current = self._need().status()["filter"]
            blocked = current is not None and current not in usable
            return usable[0] if blocked and usable else None
        wanted = canonical_filter(str(name), False)
        for i in usable:
            if self._filters[i] == name:
                return i
        for i in usable:
            if canonical_filter(self._filters[i], False) == wanted:
                return i
        raise UserError("unknown_filter", filter=str(name)[:40])

    def _expose(self, driver, activity, seconds: float, index: int | None) -> Frame:
        if index is not None:
            driver.select_filter(index, activity.cancel)
        began = datetime.now(UTC)
        with self._lock:
            self._exposing = (time.monotonic(), seconds / driver.speed)
        try:
            frame = driver.expose(seconds, activity.cancel)
        finally:
            with self._lock:
                self._exposing = None
        if activity.cancel.is_set():
            raise Stopped
        frame.data = _as_uint16(frame.data)
        try:  # l'heure de la caméra est plus juste que la nôtre, si elle la donne
            datetime.fromisoformat(str(frame.header["DATE-OBS"]))
        except (KeyError, ValueError):
            frame.header["DATE-OBS"] = began.strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3]
        try:
            m = measure_array(_luminance(frame))
            measure = {"hfd": m["hfd"], "stars": m["stars"]}
        except Exception:  # une mesure ratée ne doit pas coûter la nuit
            log.exception("mesure impossible")
            measure = {"hfd": None, "stars": 0}
        with self._lock:
            self._last, self._measure = frame, measure
            self._shot += 1
        return frame

    def take_shot(self, exposure: float, filter: str | None = None) -> dict:
        driver = self._need("camera")
        seconds, index = self._exposure(driver, exposure), self._filter_index(filter)

        def work(driver, activity):
            self._expose(driver, activity, seconds, index)

        return self._start("shot", work)

    def shot_jpeg(self) -> bytes:
        with self._lock:
            frame, number = self._last, self._shot
            if frame is None:
                raise UserError("no_shot")
            if self._jpeg and self._jpeg[0] == number:
                return self._jpeg[1]
        a = _luminance(frame)
        if a.shape[1] > PREVIEW:
            a = cv2.resize(a, (PREVIEW, round(a.shape[0] * PREVIEW / a.shape[1])),
                           interpolation=cv2.INTER_AREA)
        if str(frame.header.get("ROWORDER", "")).upper() != "TOP-DOWN":
            a = a[::-1]  # même convention que FitsImage
        _, jpg = cv2.imencode(".jpg", autostretch(a), [cv2.IMWRITE_JPEG_QUALITY, 88])
        data = jpg.tobytes()
        with self._lock:
            if self._shot == number:
                self._jpeg = (number, data)
        return data

    # --- séance

    def start_session(self, project: Project, target: str | None, plan: list[dict]) -> dict:
        """`target` : identifiant du catalogue, ou None pour photographier là où on pointe."""
        driver = self._need("camera")
        if not isinstance(plan, list) or not 1 <= len(plan) <= 50:
            raise UserError("invalid_plan")
        steps, indexes = [], []
        for item in plan:
            if not isinstance(item, dict):
                raise UserError("invalid_plan")
            count = self._number(item.get("count"), *COUNT, "invalid_count",
                                 minimum=COUNT[0], maximum=COUNT[1])
            if count != int(count):
                raise UserError("invalid_count", minimum=COUNT[0], maximum=COUNT[1])
            indexes.append(self._filter_index(item.get("filter")))
            steps.append({"filter": item.get("filter") or None,
                          "exposure": self._exposure(driver, item.get("exposure")),
                          "count": int(count), "done": 0})
        if not self._filters and len({s["filter"] for s in steps}) > 1:
            raise UserError("no_wheel")
        mount = driver.status()["mount"]
        if target:
            ra, dec = self._coordinates(target, None, None)
        elif mount:
            ra, dec = mount["ra"], mount["dec"]
        else:
            ra = dec = None
        if ra is not None:
            self._check_sky(ra, dec, time.time())
        if mount:
            self._need_unparked(driver)
            if driver.real and self._location() is None:
                # Sans le lieu, impossible de surveiller l'horizon et le méridien
                raise UserError("location_required")
        session = {
            "state": "running", "target": target or None, "plan": steps, "frames": 0,
            "remaining": round(sum(s["exposure"] * s["count"] for s in steps), 3),
            "last": None, "error": None}
        with self._lock:
            previous, self._session = self._session, session
            try:
                self._start("session", lambda d, a: self._run_session(
                    d, a, session, project, ra, dec, indexes))
            except BaseException:
                self._session = previous
                raise
        return self.status()

    def stop_session(self) -> dict:
        """Finit la pose en cours, puis s'arrête."""
        with self._lock:
            if self._activity and self._activity.kind == "session":
                self._activity.finish.set()
        return self.status()

    def _run_session(self, driver, activity, session, project, ra, dec, indexes) -> None:
        state, error = "error", None
        try:
            state = self._capture(driver, activity, session, project, ra, dec, indexes)
        except Stopped:
            state = "stopped"
        except UserError as e:
            error = e.as_dict()
            if e.code in ("target_too_low", "too_close_to_sun", "sun_on_path", "meridian_reached"):
                state = "stopped"  # fin normale d'une nuit, pas une panne
        except OSError as e:
            log.exception("séance : écriture impossible")
            code = "disk_full" if e.errno == errno.ENOSPC else "save_failed"
            error = {"code": code, "params": self._disk_params(project) if code == "disk_full"
                     else {}}
        except Exception as e:
            log.exception("séance interrompue")
            error = {"code": "unexpected", "params": {"detail": f"{type(e).__name__}: {e}"}}
        # Personne ne surveille forcément : une vraie monture laissée en suivi finirait par
        # heurter son trépied. Seul un arrêt demandé par l'utilisateur garde le suivi.
        if driver.real and driver.names()["mount"] and not activity.finish.is_set():
            try:
                driver.stop_tracking()
            except UserError:
                pass
            self._insist(driver)
            with self._lock:
                self._pointed = None
        with self._lock:
            session["state"], session["error"] = state, error

    @staticmethod
    def _disk_params(project: Project, need: int = MIN_FREE) -> dict:
        free = shutil.disk_usage(project.path).free
        return {"need": round(need / 1e9, 1), "free": round(free / 1e9, 1)}

    def _on_target(self, driver, ra, dec) -> bool:
        mount, pointed = driver.status()["mount"], self._pointed
        return bool(mount and pointed and mount["tracking"]
                    and sky.separation(*pointed[:2], ra, dec) < 0.05
                    and sky.separation(mount["ra"], mount["dec"], ra, dec) < 0.3)

    def _capture(self, driver, activity, session, project, ra, dec, indexes) -> str:
        has_mount = bool(driver.names()["mount"])
        if has_mount and not self._on_target(driver, ra, dec):
            self._slew(driver, activity, ra, dec)
        # Pas d'accents dans un en-tête FITS ni de surprise dans un nom de dossier
        name = _safe(session["target"] or project.data.get("name") or project.id)
        for item, index in zip(session["plan"], indexes, strict=True):
            while item["done"] < item["count"]:
                if activity.finish.is_set():
                    return "stopped"
                frame = self._safe_exposure(driver, activity, item["exposure"], index, ra, dec,
                                            has_mount)
                filt = item["filter"]
                if self._filters:  # nom dans la roue ; sans choix, celui qui est en place
                    current = driver.status()["filter"] if index is None else index
                    filt = None if current is None else self._filters[current]
                position = (ra, dec) if ra is not None else None
                path = save_frame(project, frame, name, filt, item["exposure"], position)
                with self._lock:
                    item["done"] += 1
                    session["frames"] += 1
                    session["remaining"] = round(sum(
                        s["exposure"] * (s["count"] - s["done"]) for s in session["plan"]), 3)
                    session["last"] = {**self._measure, "name": path.name}
        return "done"

    def _safe_exposure(self, driver, activity, seconds, index, ra, dec, has_mount) -> Frame:
        for attempt in range(RETRIES + 1):
            # On regarde aussi la fin de la pose : elle peut durer une heure.
            for t in (time.time(), time.time() + seconds / driver.speed):
                if ra is not None:
                    self._check_sky(ra, dec, t)
                if has_mount and driver.real:
                    self._check_meridian(driver, self._pointed, t)
            try:
                return self._expose(driver, activity, seconds, index)
            except UserError as e:
                if e.code != "exposure_failed" or attempt == RETRIES:
                    raise
                log.warning("pose ratée, nouvel essai")
        raise AssertionError


def _opaque(name: str) -> bool:
    return name.strip().lower() in OPAQUE


def _as_uint16(a: np.ndarray) -> np.ndarray:
    if a.dtype == np.uint8:  # caméra 8 bits : étalée sur toute l'échelle
        return a.astype(np.uint16) * 257
    if a.dtype.kind == "u" and a.dtype.itemsize == 2:
        return a.astype(np.uint16)
    return np.clip(np.nan_to_num(a), 0, 65535).astype(np.uint16)


def _luminance(frame: Frame) -> np.ndarray:
    """Image mono 0..1 ; la grille de Bayer est effacée par groupes de 2x2."""
    a = frame.data[min(1, len(frame.data) - 1)] if frame.data.ndim == 3 else frame.data
    a = a.astype(np.float32) / 65535
    if frame.header.get("BAYERPAT") and frame.data.ndim == 2:
        a = a[: a.shape[0] // 2 * 2, : a.shape[1] // 2 * 2]
        a = (a[::2, ::2] + a[1::2, ::2] + a[::2, 1::2] + a[1::2, 1::2]) / 4
    return a


def _safe(text: str) -> str:
    text = unicodedata.normalize("NFKD", str(text)).encode("ascii", "ignore").decode()
    return re.sub(r"[^A-Za-z0-9]+", "-", text).strip("-")[:40] or "cible"


def _ascii(value):
    if not isinstance(value, str):
        return value
    text = unicodedata.normalize("NFKD", value).encode("ascii", "ignore").decode()
    return re.sub(r"[^ -~]", " ", text).strip()[:60]


def save_frame(project: Project, frame: Frame, target: str, filt: str | None, seconds: float,
               position: tuple[float, float] | None) -> Path:
    """Écrit la pose d'un seul coup, sans jamais remplacer un fichier existant."""
    colour = bool(frame.header.get("BAYERPAT")) or frame.data.ndim == 3
    label = canonical_filter(filt, colour)
    if filt and not colour and label != filt:
        label = _safe(filt)  # deux filtres proches gardent chacun leur dossier
    folder = project.dir("captures") / target / label
    folder.mkdir(parents=True, exist_ok=True)
    if shutil.disk_usage(folder).free < frame.data.nbytes + MIN_FREE:
        raise UserError("disk_full", **RigManager._disk_params(project))
    header = fits.Header()
    header["OBJECT"] = _ascii(target)
    if filt:
        header["FILTER"] = _ascii(filt)
    header["EXPTIME"] = (seconds, "[s]")
    header["IMAGETYP"] = "Light Frame"
    if position:
        header["RA"] = (round(position[0], 6), "[deg] J2000")
        header["DEC"] = (round(position[1], 6), "[deg] J2000")
    # Liste blanche côté pilote : jamais la latitude ni la longitude de l'observateur.
    for key, value in frame.header.items():
        header[key] = _ascii(value)
    header["SWCREATE"] = "AstroCraft"
    stamp = re.sub(r"[^0-9T]", "-", str(frame.header["DATE-OBS"])[:19])
    base = f"{target}_{label}_{seconds:g}s_{stamp}"
    tmp = folder / f".{base}.{threading.get_ident()}.tmp"
    try:
        with open(tmp, "wb") as f:
            fits.PrimaryHDU(frame.data, header).writeto(f)
            f.flush()
            os.fsync(f.fileno())
        for n in range(1, 10000):
            path = folder / (f"{base}.fits" if n == 1 else f"{base}_{n}.fits")
            try:
                os.link(tmp, path)  # échoue si le nom est pris, contrairement à replace
                return path
            except FileExistsError:
                continue
            except OSError:  # exFAT et certains partages : pas de liens
                if not path.exists():
                    os.rename(tmp, path)
                    return path
        raise OSError(errno.EEXIST, "trop de fichiers du même nom")
    finally:
        tmp.unlink(missing_ok=True)
