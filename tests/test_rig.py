"""Télescope simulé, règles de sécurité et astronomie de base."""

import io
import threading
import time

import cv2
import numpy as np
import pytest
from astropy.io import fits

from astrocraft import library, register
from astrocraft.errors import UserError
from astrocraft.project import ProjectStore
from astrocraft.quality import measure_array
from astrocraft.rig import manager as manager_module
from astrocraft.rig import simulator, sky
from astrocraft.rig.manager import RigManager
from astrocraft.rig.simulator import Simulator

TARGET = "Sh2-124"


def place_for(target: str, hours: float) -> dict:
    """Lieu d'où la cible est haute, à `hours` heures du méridien."""
    c = sky.catalogue()[target]
    lon = (c["ra"] + hours * 15 - sky.sidereal(time.time(), 0) + 180) % 360 - 180
    return {"latitude": c["dec"], "longitude": float(lon), "indi_host": None, "indi_port": None}


def wait(rig, test, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if test(s := rig.status()):
            return s
        time.sleep(0.01)
    raise AssertionError(f"délai dépassé : {rig.status()}")


def idle(s):
    return s["activity"] is None


def code(call, *args, **kwargs):
    with pytest.raises(UserError) as e:
        call(*args, **kwargs)
    return e.value.code


@pytest.fixture
def project(tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path))
    return ProjectStore().create("Essai été")


@pytest.fixture
def settings(monkeypatch):
    # Les tests tournent à toute heure : le Soleil est mis de côté, sauf dans son propre test
    monkeypatch.setattr(sky, "sun_altitude", lambda *a: -40.0)
    return place_for(TARGET, -2)


@pytest.fixture
def rig(settings, monkeypatch):
    monkeypatch.setattr(RigManager, "_make_simulator", lambda self: Simulator(speed=6000))
    r = RigManager(lambda: settings)
    r.connect("simulator")
    yield r
    r.disconnect()


# --- ciel

def test_sky_matches_astropy():
    import astropy.units as u
    from astropy.coordinates import AltAz, EarthLocation, SkyCoord, get_sun
    from astropy.time import Time
    from astropy.utils import iers

    iers.conf.auto_download = False
    t = 1_790_000_000.0
    where = EarthLocation(lat=45.5 * u.deg, lon=-73.6 * u.deg)
    c = SkyCoord(324.867, 50.703, unit="deg")
    real = c.transform_to(AltAz(obstime=Time(t, format="unix"), location=where))
    alt, az = sky.altaz(324.867, 50.703, t, 45.5, -73.6)
    assert alt == pytest.approx(real.alt.deg, abs=0.05)
    assert az == pytest.approx(real.az.deg, abs=0.1)
    sun = get_sun(Time(t, format="unix"))
    assert sky.sun_separation(sun.ra.deg, sun.dec.deg, t) < 0.5


def test_targets_catalogue():
    items = sky.catalogue()
    assert 35 <= len(items) <= 60
    # Garde-fou contre une faute de frappe : positions usuelles, en degrés
    for name, ra, dec in (("M31", 10.685, 41.269), ("M42", 83.822, -5.391),
                          ("M51", 202.470, 47.195), ("M101", 210.802, 54.349),
                          ("M57", 283.396, 33.029),
                          ("NGC5128", 201.365, -43.019), (TARGET, 324.867, 50.703)):
        assert sky.separation(items[name]["ra"], items[name]["dec"], ra, dec) < 0.05
    for c in items.values():
        assert 0 <= c["ra"] < 360 and -90 <= c["dec"] <= 90 and c["name"]["fr"] and c["name"]["en"]
        assert c["filters"] in ("narrow", "broad") and c["difficulty"] in (1, 2, 3)


def test_targets_tonight():
    start = time.perf_counter()
    items = sky.targets(45.5, -73.6)
    assert time.perf_counter() - start < 0.5
    by_id = {c["id"]: c for c in items}
    assert not by_id["NGC104"]["visible"] and by_id["NGC104"]["best"] is None
    assert [c["visible"] for c in items] == sorted((c["visible"] for c in items), reverse=True)
    assert all(c["altitude"] is None for c in sky.targets(None, None))
    # Nuit blanche : au 21 juin à 65° nord, il ne fait jamais noir
    assert all(c["best"] is None for c in sky.targets(65, 25, 1_782_000_000.0))


# --- images simulées

def test_frames_are_usable_and_repeatable():
    a = simulator.render(324.867, 50.703, "Ha", 120, 0)
    b = simulator.render(324.867, 50.703, "Ha", 120, 1)
    assert a.dtype == np.uint16 and a.shape == (1064, 1600)
    m = measure_array(a / 65535)
    assert m["stars"] > 300 and 2.5 <= m["hfd"] <= 4
    fa, fb = (np.clip(i.astype(np.float32), 0, 3000) for i in (a, b))
    shift, response = cv2.phaseCorrelate(fa - fa.mean(), fb - fb.mean())
    assert 0.2 < np.hypot(*shift) < 15 and response > 0.1  # mêmes étoiles, un peu décalées
    trailed = measure_array(simulator.render(324.867, 50.703, "Ha", 120, 12) / 65535)
    cloudy = measure_array(simulator.render(324.867, 50.703, "Ha", 120, 7) / 65535)
    assert trailed["round"] < 0.6 and cloudy["stars"] < 0.55 * m["stars"]
    blurred = measure_array(simulator.render(324.867, 50.703, "Ha", 120, 0, 3.0) / 65535)
    assert blurred["hfd"] > 1.3 * m["hfd"]


def test_frames_register():
    """Le vrai module d'alignement doit reconnaître les étoiles, même entre deux filtres."""
    stars = [register.find_stars(simulator.render(324.867, 50.703, f, 60, n) / 65535)
             for f, n in (("Ha", 0), ("Ha", 25), ("OIII", 60))]
    for other in stars[1:]:
        assert register.match(other, stars[0]) is not None


# --- gestes

def test_goto_focus_park(rig):
    assert rig.goto(TARGET)["mount"]["slewing"]
    s = wait(rig, idle)
    assert s["mount"]["tracking"] and s["mount"]["ra"] == pytest.approx(324.867, abs=1e-3)
    assert s["mount"]["altitude"] == pytest.approx(71, abs=5)
    before = s["focuser"]["position"]
    rig.focus(-250)
    assert wait(rig, idle)["focuser"]["position"] == before - 250
    assert code(rig.focus, 10**6) == "focus_out_of_range"
    rig.park()
    assert wait(rig, idle)["mount"]["parked"]
    assert code(rig.goto, TARGET) == "mount_parked"
    rig.unpark()
    assert not wait(rig, idle)["mount"]["parked"]


def test_shot(rig):
    assert code(rig.shot_jpeg) == "no_shot"
    rig.take_shot(5, "OIII")
    s = wait(rig, idle)
    assert s["shot"] == 1 and s["filter"] == "OIII" and s["error"] is None
    assert s["last"]["stars"] > 50 and 2 < s["last"]["hfd"] < 4  # aide à la mise au point
    assert rig.shot_jpeg()[:2] == b"\xff\xd8"


def test_bad_input(rig, project):
    for args in ((None, None, None), (None, 400, 0), (None, 10, float("nan")), (None, 10, 91),
                 (None, True, 0), (None, "10", 0)):
        assert code(rig.goto, *args) == "invalid_coordinates"
    assert code(rig.goto, "../etc") == "unknown_target"
    for bad in (0, -1, 3601, float("inf"), None, "5"):
        assert code(rig.take_shot, bad) == "invalid_exposure"
    assert code(rig.take_shot, 1, "Zut") == "unknown_filter"
    for count in (0, 5001, 1.5, None):
        plan = [{"filter": "Ha", "exposure": 60, "count": count}]
        assert code(rig.start_session, project, TARGET, plan) == "invalid_count"
    assert code(rig.start_session, project, TARGET, []) == "invalid_plan"
    assert code(rig.connect, "autre") == "unknown_driver"


def test_not_connected(settings, project):
    r = RigManager(lambda: settings)
    s = r.status()
    assert not s["connected"] and s["driver"] is None and s["mount"] is None
    for call in (lambda: r.goto(TARGET), lambda: r.take_shot(1), r.park, lambda: r.focus(1)):
        assert code(call) == "rig_not_connected"
    r.stop()
    r.stop_session()


# --- sécurité

def test_refuses_low_target(rig, settings):
    settings.update(place_for(TARGET, 12), latitude=0.0)
    assert code(rig.goto, TARGET) == "target_too_low"


def test_refuses_sun(rig, settings, monkeypatch):
    t = time.time()
    v = sky._precession(t).T @ sky._sun_vector(t)
    ra, dec = float(np.degrees(np.arctan2(v[1], v[0])) % 360), float(np.degrees(np.arcsin(v[2])))
    settings.update(latitude=None, longitude=None)  # lieu inconnu : toujours refusé
    assert code(rig.goto, None, ra, dec) == "too_close_to_sun"
    assert code(rig.goto, None, ra, dec + (19 if dec < 0 else -19)) == "too_close_to_sun"
    monkeypatch.undo()  # vrai Soleil, lieu où il est presque au zénith
    lon = float((ra - sky.sidereal(t, 0) + 180) % 360 - 180)
    settings.update(latitude=dec, longitude=lon)
    assert code(rig.goto, None, ra, dec) == "too_close_to_sun"


def test_stop_during_slew_and_exposure(settings, monkeypatch):
    monkeypatch.setattr(RigManager, "_make_simulator", lambda self: Simulator(speed=1))
    r = RigManager(lambda: settings)
    r.connect("simulator")
    r.goto(TARGET)
    assert code(r.take_shot, 1) == "rig_busy"
    r.stop()
    s = wait(r, idle, 1)
    assert not s["mount"]["slewing"] and not s["mount"]["tracking"]
    assert abs(s["mount"]["dec"] - 50.703) > 1  # arrêté en route
    r.take_shot(600)
    s = wait(r, lambda s: s["camera"]["exposing"])
    assert 590 < s["camera"]["exposure_left"] <= 600
    time.sleep(0.2)
    began = time.monotonic()
    r.stop()
    assert wait(r, idle, 1)["shot"] == 0 and time.monotonic() - began < 0.5
    r.disconnect()


# --- séance

def test_session_saves_frames(rig, project, settings):
    plan = [{"filter": "Ha", "exposure": 60, "count": 2}, {"filter": "OIII", "exposure": 30,
                                                          "count": 1}]
    s = rig.start_session(project, TARGET, plan)["session"]
    assert s["state"] == "running" and s["remaining"] == 150
    assert code(rig.goto, TARGET) == "rig_busy"
    s = wait(rig, idle)["session"]
    assert s["state"] == "done" and s["frames"] == 3 and s["remaining"] == 0, s
    assert [p["done"] for p in s["plan"]] == [2, 1]
    assert s["last"]["stars"] > 200 and 2 < s["last"]["hfd"] < 5
    root = project.path / "captures" / TARGET
    files = sorted(root.rglob("*"))
    assert len(list((root / "Ha").iterdir())) == 2 and len(list((root / "OIII").iterdir())) == 1
    assert not [f for f in files if f.name.endswith(".tmp")]
    path = next((root / "Ha").iterdir())
    raw = path.read_bytes()[:11520].decode("ascii", "replace")
    assert "LAT" not in raw and "LONG" not in raw
    with fits.open(path) as h:
        head = h[0].header
        assert h[0].data.dtype == np.uint16
        assert (head["OBJECT"], head["FILTER"], head["EXPTIME"]) == (TARGET, "Ha", 60)
        assert head["IMAGETYP"] == "Light Frame" and head["RA"] == pytest.approx(324.867)
    frames = library.scan([str(root)])["frames"]
    assert len(frames) == 3 and {f["filter"] for f in frames} == {"Ha", "OIII"}
    assert all(f["kind"] == "light" and f["object"] == TARGET for f in frames)


def test_session_stop_after_current_frame(settings, project, monkeypatch):
    monkeypatch.setattr(RigManager, "_make_simulator", lambda self: Simulator(speed=600))
    r = RigManager(lambda: settings)
    r.connect("simulator")
    r.start_session(project, TARGET, [{"filter": "L", "exposure": 120, "count": 50}])
    wait(r, lambda s: s["camera"]["exposing"])
    r.stop_session()
    s = wait(r, idle)["session"]
    assert s["state"] == "stopped" and s["frames"] == 1 and s["error"] is None
    r.start_session(project, TARGET, [{"filter": "L", "exposure": 3600, "count": 50}])
    wait(r, lambda s: s["camera"]["exposing"])
    r.stop()  # arrêt immédiat : la pose est perdue
    s = wait(r, idle, 1)["session"]
    assert s["state"] == "stopped" and s["frames"] == 0
    r.disconnect()


def test_session_stops_when_target_sets(rig, project, settings, monkeypatch):
    real, frames = sky.altaz, []
    save = manager_module.save_frame

    def counting(*args):
        frames.append(1)
        return save(*args)

    monkeypatch.setattr(manager_module, "save_frame", counting)
    monkeypatch.setattr(sky, "altaz", lambda *a: (14.0, 270.0) if frames else real(*a))
    rig.start_session(project, TARGET, [{"filter": "L", "exposure": 1, "count": 5}])
    s = wait(rig, idle)["session"]
    assert s["state"] == "stopped" and s["error"]["code"] == "target_too_low" and s["frames"] == 1


class RealSimulator(Simulator):
    real = True


def test_real_mount_stops_at_meridian(settings, project, monkeypatch):
    monkeypatch.setattr(RigManager, "_make_simulator", lambda self: RealSimulator(speed=6000))
    r = RigManager(lambda: settings)
    r.connect("simulator")
    plan = [{"filter": "L", "exposure": 1, "count": 2}]
    settings.update(place_for(TARGET, 0.5))  # pointée après le méridien : rien à craindre
    r.start_session(project, TARGET, plan)
    s = wait(r, idle)
    assert s["session"]["state"] == "done" and not s["mount"]["tracking"]
    settings.update(place_for(TARGET, -0.1))
    r.goto(TARGET)
    wait(r, idle)
    clock, offset = time.time, [0.0]
    monkeypatch.setattr(manager_module.time, "time", lambda: clock() + offset[0])
    offset[0] = 0.4 * 3600  # 24 minutes plus tard, sans nouveau pointage
    r.start_session(project, TARGET, plan)
    s = wait(r, idle)
    assert s["session"]["error"]["code"] == "meridian_reached" and s["session"]["frames"] == 0
    assert s["session"]["state"] == "stopped" and not s["mount"]["tracking"]
    settings.update(latitude=None, longitude=None)
    monkeypatch.setattr(sky, "sun_separation", lambda *a: 90.0)
    assert code(r.start_session, project, TARGET, plan) == "location_required"
    r.disconnect()


def test_save_never_overwrites_and_keeps_bayer(project):
    from astrocraft.rig.base import Frame

    head = {"DATE-OBS": "2026-01-01T00:00:00", "BAYERPAT": "RGGB", "ROWORDER": "TOP-DOWN",
            "INSTRUME": "Caméra été"}
    frame = Frame(np.ones((32, 32), np.uint16), head)
    paths = []

    def save():
        paths.append(manager_module.save_frame(project, frame, "M31", None, 1, None))

    threads = [threading.Thread(target=save) for _ in range(8)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    assert len(set(paths)) == 8 and all(p.parent.name == "RGB" for p in paths)
    h = fits.open(io.BytesIO(paths[0].read_bytes()))[0].header
    assert (h["BAYERPAT"], h["ROWORDER"], h["INSTRUME"]) == ("RGGB", "TOP-DOWN", "Camera ete")
    assert "FILTER" not in h and "RA" not in h
