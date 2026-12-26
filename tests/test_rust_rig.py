"""Les changements d'époque du télescope (`rust/rig`) sont ceux d'astropy.

Les règles de sécurité et les pilotes ont leurs propres essais : `cargo test -p astrocraft-rig`.
Ignoré sans `cargo`.
"""

import json
import subprocess

import numpy as np
import pytest
from astropy.coordinates import FK4, FK5, TETE, SkyCoord
from astropy.time import Time
from astropy.utils import iers
from conftest import rust_example


@pytest.fixture(scope="module")
def check():
    """Petit programme d'essai : `rust/rig/examples/check.rs`."""
    program = rust_example("astrocraft-rig", "check")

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
