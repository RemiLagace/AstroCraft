"""Le télescope en Rust (`rust/rig`) calcule et enregistre comme la version Python.

Les règles de sécurité et les pilotes ont leurs propres essais : `cargo test -p astrocraft-rig`.
Ignoré sans `cargo`.
"""

import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
import pytest
from astropy.coordinates import FK4, FK5, TETE, SkyCoord
from astropy.io import fits
from astropy.time import Time
from astropy.utils import iers

from astrocraft import library
from astrocraft.project import ProjectStore
from astrocraft.rig import simulator, sky
from astrocraft.rig.manager import RigManager
from astrocraft.rig.simulator import Simulator

RUST = Path(__file__).parents[1] / "rust"
PLAN = [{"filter": "Ha", "exposure": 60, "count": 2}, {"filter": "L", "exposure": 10, "count": 1}]


@pytest.fixture(scope="module")
def check():
    """Petit programme d'essai : `rust/rig/examples/check.rs`."""
    if not shutil.which("cargo"):
        pytest.skip("cargo absent")
    done = subprocess.run(["cargo", "build", "-q", "-p", "astrocraft-rig", "--example", "check",
                           "--message-format", "json"], cwd=RUST, capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    built = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    program = next(b["executable"] for b in reversed(built) if b.get("executable"))

    def run(*args, given=None):
        return subprocess.run([program, *map(str, args)], input=given, capture_output=True,
                              check=True, timeout=100).stdout
    return run


def test_astronomy_matches_astropy(check):
    rng = np.random.default_rng(5)
    n = 3000
    ra, dec = rng.uniform(0, 360, n), np.degrees(np.arcsin(rng.uniform(-1, 1, n)))
    dec[:20], dec[20:40] = np.linspace(89.9, 90, 20), np.linspace(-90, -89.9, 20)
    t = rng.uniform(*Time(["2024-01-01", "2035-12-31"]).unix, n)
    lat, lon = rng.uniform(-90, 90, n), rng.uniform(-180, 180, n)
    rows = np.stack([ra, dec, t, lat, lon], 1).tolist()
    out = json.loads(check("sky", given=json.dumps(rows).encode()))
    with iers.conf.set_temp("auto_download", False), iers.conf.set_temp("auto_max_age", None):
        frames = {"date": TETE(obstime=Time(t, format="unix")), "j2050": FK5(equinox="J2050"),
                  "b1950": FK4(equinox="B1950")}
        for name, frame in frames.items():
            for way, ref in (("to", SkyCoord(ra, dec, unit="deg").transform_to(frame)),
                             ("from", SkyCoord(ra, dec, unit="deg", frame=frame).icrs)):
                a, d = np.array([o[f"{way}_{name}"] for o in out]).T
                far = SkyCoord(a, d, unit="deg").separation(
                    SkyCoord(ref.ra.deg, ref.dec.deg, unit="deg")).arcsec
                assert far.max() < 0.1, (way, name, far.max())
    # Mêmes formules que `sky.py`
    for o, (a, d, when, la, lo) in zip(out[:300], rows, strict=False):
        assert o["altaz"] == pytest.approx(sky.altaz(a, d, when, la, lo), abs=1e-6)
        assert o["hour_angle"] == pytest.approx(sky.hour_angle(a, d, when, lo), abs=1e-6)
        assert o["sun_altitude"] == pytest.approx(float(sky.sun_altitude(when, la, lo)), abs=1e-6)
        assert o["sun_separation"] == pytest.approx(sky.sun_separation(a, d, when), abs=1e-6)
        assert o["sun_on_path"] == pytest.approx(
            sky.sun_on_path(a, d, (a + 37 * la) % 360, d / 2 + la / 2, when), abs=1e-6)


def test_targets_match_python(check):
    for lat, lon, t in ((45.5, -73.6, 1.79e9), (-33.9, 151.2, 1.8e9), (65.0, 25.0, 1.782e9)):
        python = json.loads(json.dumps(sky.targets(lat, lon, t)))
        assert json.loads(check("targets", lat, lon, t)) == python


def test_simulated_frame_matches_python(check):
    for ra, dec, name, seconds, number, defocus in (
            (10.685, 41.269, "L", 30, 0, 0), (324.867, 50.703, "Ha", 300, 7, 0),
            (83.82, -5.39, "OIII", 60, 25, 2.5)):
        python = simulator.render(ra, dec, name, seconds, number, defocus)
        data = check("render", ra, dec, simulator.FILTERS.index(name), seconds, number, defocus)
        far = np.abs(np.frombuffer(data, "<u2").reshape(python.shape) - python.astype(int))
        assert far.max() <= 1 and (far != 0).mean() < 0.001


def shape(value):
    """Structure d'un état : les noms et les types, sans les valeurs."""
    if isinstance(value, dict):
        return {k: shape(v) for k, v in value.items()}
    if isinstance(value, list):
        return [shape(v) for v in value]
    return "nombre" if isinstance(value, (int, float)) and not isinstance(value, bool) else (
        type(value).__name__)


def python_session(project) -> list:
    """Le même parcours que `check session`."""
    c = sky.catalogue()["Sh2-124"]
    lon = (c["ra"] - 30 - sky.sidereal(time.time(), 0) + 180) % 360 - 180
    rig = RigManager(lambda: {"latitude": c["dec"], "longitude": float(lon)})
    states = []

    def wait(step):
        end = time.monotonic() + 60
        while (s := rig.status())["activity"]:
            assert time.monotonic() < end, s
            time.sleep(0.01)
        assert s["error"] is None, s
        states.append({"step": step, "state": json.loads(json.dumps(s))})

    for step, act in (("connect", lambda: rig.connect("simulator")),
                      ("goto", lambda: rig.goto(target="Sh2-124")),
                      ("focus", lambda: rig.focus(-250)),
                      ("shot", lambda: rig.take_shot(5, "OIII")),
                      ("session", lambda: rig.start_session(project, "Sh2-124", PLAN)),
                      ("park", rig.park)):
        act()
        wait(step)
    rig.disconnect()
    states.append({"step": "disconnect", "state": json.loads(json.dumps(rig.status()))})
    return states


def test_session_matches_python(check, tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_HOME", str(tmp_path / "home"))
    monkeypatch.setattr(sky, "sun_altitude", lambda *a: -40.0)
    monkeypatch.setattr(RigManager, "_make_simulator", lambda self: Simulator(speed=6000))
    lines = check("session", tmp_path / "rust").splitlines()
    rust = [json.loads(line) for line in lines]
    project = ProjectStore().create("Essai été")
    python = python_session(project)
    assert [r["step"] for r in rust] == [p["step"] for p in python]
    for r, p in zip(rust, python, strict=True):
        assert shape(r["state"]) == shape(p["state"]), r["step"]

    mine = sorted((tmp_path / "rust" / "captures").rglob("*.fits"))
    theirs = sorted(project.dir("captures").rglob("*.fits"))
    assert len(mine) == len(theirs) == 3
    scanned = library.scan([str(tmp_path / "rust" / "captures")])
    assert len(scanned["frames"]) == 3 and not any(scanned["ignored"].values())
    for a, b in zip(mine, theirs, strict=True):
        # Même rangement et même classement ; seules la cible et l'heure peuvent différer
        x, y = library.read_info(a), library.read_info(b)
        for key in ("kind", "filter", "bayer", "exposure", "gain", "offset", "temperature",
                    "width", "height", "calibrated", "size"):
            assert x[key] == y[key], key
        assert x["object"] == a.parts[-3] and a.parent.name == b.parent.name
        with fits.open(a) as h, fits.open(b) as g:
            h.verify("exception")
            assert h[0].data.dtype == g[0].data.dtype == np.uint16
            assert set(h[0].header) == set(g[0].header)  # donc ni lieu, ni observateur
            for key in ("BITPIX", "BZERO", "IMAGETYP", "ROWORDER", "SWCREATE", "INSTRUME"):
                assert h[0].header[key] == g[0].header[key]
