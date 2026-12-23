"""Fabrique les fichiers de ce dossier avec astropy, la référence des essais Rust.

    PYTHONPATH=. .venv/bin/python rust/archives/src/data/fabriquer.py [dossier de vrais FITS]

Avec un dossier, la position des vraies photos est ajoutée à `wcs.json` (mots-clés WCS seulement).
"""

import io
import json
import re
import sys
import warnings
from pathlib import Path
from types import SimpleNamespace

import numpy as np
from astropy.io import fits
from astropy.wcs import WCS

from astrocraft import archives

warnings.simplefilter("ignore")
HERE = Path(__file__).parent

# ------------------------- poses compressées, chacune suivie de ses pixels décompressés
rng = np.random.default_rng(7)
sky = rng.normal(100, 5, (64, 70)).astype(np.float32)
sky[10, 10], sky[20:24, 5:9], sky[30, 30] = np.nan, 0, 5e4
flat = sky.copy()
flat[40] = np.float32(1e-30) * np.arange(70)  # ligne que l'arrondi abîmerait : gzip sans perte
whole = np.nan_to_num(sky).astype(np.int16)
CASES = {
    "rice-1": (sky, dict(compression_type="RICE_1", quantize_method=1, dither_seed=42)),
    "rice-2": (sky, dict(compression_type="RICE_1", quantize_method=2, dither_seed=9990)),
    "rice-0": (flat, dict(compression_type="RICE_1")),
    "rice-i2": (whole, dict(compression_type="RICE_1", tile_shape=(16, 32))),
    "rice-u1": (whole.astype(np.uint8), dict(compression_type="RICE_1")),
    "gzip-1": (sky, dict(compression_type="GZIP_1", quantize_method=1, dither_seed=3)),
    "gzip-2": (sky, dict(compression_type="GZIP_2", quantize_level=0)),
    "gzip-2i": (whole.astype(np.int32), dict(compression_type="GZIP_2")),
}
for name, (a, options) in CASES.items():
    header = fits.Header(
        {
            "FILTER": "rp",
            "EXPTIME": 60.0,
            "DATE-OBS": "2026-01-02",
            "OBJECT": "../../M51",
            "GAIN": 1.0,
            "TELESCOP": "0m4-36",
        }
    )
    header.comments["FILTER"] = "Filter used"
    header["LONG"] = (
        "Un texte bien trop long pour une seule carte de quatre-vingts "
        "caracteres, avec l'apostrophe",
        "et une note",
    )
    header["HISTORY"] = "une ligne d'histoire"
    out = io.BytesIO()
    fits.HDUList(
        [
            fits.PrimaryHDU(),
            fits.CompImageHDU(a, header, name="SCI", **options),
            fits.CompImageHDU(np.zeros((64, 64), np.uint8), name="BPM"),
        ]
    ).writeto(out)
    (HERE / f"{name}.fits.fz").write_bytes(out.getvalue())
    with fits.open(io.BytesIO(out.getvalue())) as hdus:
        np.asarray(hdus["SCI"].data, ">f4").tofile(HERE / f"{name}.f32")

# ------------------------- fichiers complets, convertis par la version Python
mosaic = np.zeros((80, 90), np.float32)
mosaic[10:70, 5:85] = rng.normal(3, 0.1, (60, 80))
mosaic[20, 30] = np.nan
science = fits.ImageHDU(mosaic, name="SCI")
science.header.update(
    {
        "CTYPE1": "RA---TAN",
        "CTYPE2": "DEC--TAN",
        "CRVAL1": 202.47,
        "CRVAL2": 47.2,
        "CRPIX1": 40.0,
        "CRPIX2": 40.0,
        "CD1_1": -1 / 3600,
        "CD2_2": 1 / 3600,
        "BUNIT": "MJy/sr",
        "RADESYS": "ICRS",
        "DATE-BEG": "2023-06-14T19:13:20.374",
    }
)
science.header.update({f"KEY{i}": i for i in range(80)})  # en-tête de plusieurs blocs
primary = fits.PrimaryHDU(header=fits.Header({"TELESCOP": "JWST", "INSTRUME": "NIRCAM"}))
fits.HDUList([primary, science, *(fits.ImageHDU(mosaic, name=n) for n in ("ERR", "WHT"))]).writeto(
    HERE / "mosaique.fits", overwrite=True
)

credit = (
    "Images taken with the 0.4 m telescopes operated by Las Cumbres Observatory, "
    "program L'essai. CC BY-NC 4.0"
)
s = {
    "credit": credit,
    "title": "M51",
    "source": "jwst",
    "telescope": "Webb",
    "instrument": "NIRCAM",
    "date": "2023-06-08",
}
archives.write_exposure(
    HERE / "rice-1.fits.fz",
    {"filter": "R", "original": "rp", "path": HERE / "rice-1-attendu.fits"},
    s,
)
with fits.open(HERE / "mosaique.fits") as hdus:
    at = hdus["SCI"].fileinfo()
part = HERE / "mosaique.part"
part.write_bytes((HERE / "mosaique.fits").read_bytes()[at["hdrLoc"] : at["datLoc"] + 80 * 90 * 4])
t = {
    "filter": "F187N",
    "original": "F187N",
    "exposure": 773.0,
    "path": HERE / "mosaique-attendu.fits",
    "place": {"primary": primary.header},
}
quiet = SimpleNamespace(job=SimpleNamespace(report=lambda *a, **k: None))
archives.finish([t], [part], s, quiet, [])

part.write_bytes((HERE / "mosaique.fits").read_bytes()[at["hdrLoc"] : at["datLoc"] + 80 * 90 * 4])
archives.FINISHED_PIXELS = 1000
archives.finish([{**t, "path": HERE / "mosaique-reduite.fits"}], [part], s, quiet, [])

# ------------------------- positions
BASE = {
    "CTYPE1": "RA---TAN",
    "CTYPE2": "DEC--TAN",
    "CRPIX1": 500.5,
    "CRPIX2": 400.25,
    "CRVAL1": 202.47,
    "CRVAL2": 47.2,
    "CDELT1": -2.8e-4,
    "CDELT2": 2.8e-4,
}
CD = {
    "CDELT1": None,
    "CDELT2": None,
    "CD1_1": -2e-4,
    "CD1_2": 3e-5,
    "CD2_1": 2.9e-5,
    "CD2_2": 2.1e-4,
}
SIP = {
    "CTYPE1": "RA---TAN-SIP",
    "CTYPE2": "DEC--TAN-SIP",
    "A_ORDER": 3,
    "B_ORDER": 2,
    "A_2_0": 1.2e-5,
    "A_1_1": -4e-6,
    "A_0_2": 3e-6,
    "A_3_0": 1e-9,
    "B_2_0": -5e-6,
    "B_1_1": 7e-6,
    "B_0_2": 2e-6,
}
TPV = {
    "PV1_1": 1.01,
    "PV1_2": 0.002,
    "PV1_4": 0.03,
    "PV1_6": -0.02,
    "PV1_7": 0.4,
    "PV2_1": 0.99,
    "PV2_2": -0.001,
    "PV2_4": 0.01,
    "PV2_5": 0.02,
    "PV2_10": -0.3,
    "PV2_11": 0.1,
}
HEADERS = {
    "cdelt": {},
    "cd": CD,
    "sip": {**CD, **SIP},
    "cd partiel": {"CDELT1": None, "CDELT2": None, "CD1_1": -2e-4, "CD2_2": 2e-4},
    "pc": {"PC1_1": 0.8, "PC1_2": 0.6, "PC2_1": -0.6, "PC2_2": 0.8},
    "crota": {"CROTA2": 33.0, "CDELT2": 3.1e-4},
    "lonpole": {"LONPOLE": 170.0},
    "pole nord": {"CRVAL2": 90.0},
    "pres du pole": {"CRVAL2": -89.95},
    "autour de zero": {"CRVAL1": 0.01},
    "axes echanges": {
        "CTYPE1": "DEC--TAN",
        "CTYPE2": "RA---TAN",
        "CRVAL1": 47.2,
        "CRVAL2": 202.47,
        "CROTA1": 20.0,
    },
    "galactique": {"CTYPE1": "GLON-TAN", "CTYPE2": "GLAT-TAN"},
    "secondes": {
        "CUNIT1": "arcsec",
        "CUNIT2": "arcsec",
        "CDELT1": -1.0,
        "CDELT2": 1.0,
        "CRVAL1": 36000.0,
        "CRVAL2": 3600.0,
    },
    "tpv": {**CD, **TPV, "CTYPE1": "RA---TPV", "CTYPE2": "DEC--TPV"},
    "scamp": {**CD, **TPV},
    "cube": {"NAXIS": 3, "NAXIS3": 3, "CTYPE3": "", "CRPIX3": 1.0},
    "fk5": {"EQUINOX": 2000.0, "DATE-OBS": "2020-01-02T03:04:05"},
    "fk4": {"EQUINOX": 1950.0},
}
KEYS = re.compile(
    r"NAXIS\d?|CTYPE\d|CUNIT\d|CR(PIX|VAL|OTA|DER)\d|CDELT\d|(CD|PC|PV|PC0*)\d_\d+|(A|B|AP|BP)_(ORDER|\d_\d)"
    r"|LONPOLE|LATPOLE|RADE(SYS|CSYS)|EQUINOX|WCSNAME|(DATE|MJD)-(OBS|BEG|AVG|END)|MJDREF|TIMESYS"
    r"|XPOSURE|TELAPSE|VELOSYS|OBSGEO-[XYZ]|SPECSYS|SSYSOBS"
)
cases = []


def add(name, header, bins=(1, 3)):
    w = WCS(header, naxis=2)
    width, height = header["NAXIS1"], header["NAXIS2"]
    x, y = (
        v.ravel() for v in np.meshgrid(np.linspace(0, width - 1, 7), np.linspace(0, height - 1, 7))
    )
    lon, lat = w.all_pix2world(x, y, 0)
    u, v = w.all_world2pix(lon, lat, 0, tolerance=1e-9, maxiter=100, quiet=True)
    if (
        w.wcs.lng == 1
    ):  # astropy suit l'ordre des axes ; nos points sont toujours (longitude, latitude)
        lon, lat = lat, lon
    cards = {k: header[k] for k in header if KEYS.fullmatch(k)}
    # Ni distorsion TPV ni cube parmi les images que nous réécrivons : seule leur lecture compte
    bins = () if "PV1_1" in header or header["NAXIS"] == 3 else bins
    written = {str(n): repr(w[::n, ::n][5:, 7:].to_header()).split("\n") for n in bins}
    cases.append(
        {
            "name": name,
            "header": cards,
            "written": written,
            "points": np.column_stack([x, y, lon, lat, u, v]).tolist(),
        }
    )


for name, change in HEADERS.items():
    header = fits.Header({"NAXIS": 2, "NAXIS1": 1000, "NAXIS2": 800})
    header.update({k: v for k, v in {**BASE, **change}.items() if v is not None})
    add(name, header)
if len(sys.argv) > 1:
    for path in sorted(Path(sys.argv[1]).rglob("*.fits")):
        header = fits.getheader(path)
        add(path.name, header)
(HERE / "wcs.json").write_text("[\n" + ",\n".join(json.dumps(c) for c in cases) + "\n]\n")
print(len(cases), "positions")
