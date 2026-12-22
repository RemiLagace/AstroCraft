"""Inventaire des photos et lecture FITS."""

import shutil

import numpy as np
import pytest
import synth
from astropy.io import fits

from astrocraft import library, quality
from astrocraft.errors import UserError
from astrocraft.fitsio import FitsImage


def tiny(path, value=0.1, **header):
    image = np.full((32, 48), value, np.float32)
    return synth.write(path, image, **header)


@pytest.mark.parametrize(("header", "name", "kind"), [
    ({"IMAGETYP": "Light Frame"}, "a.fits", "light"),
    ({"IMAGETYP": "Dark Frame"}, "a.fits", "dark"),
    ({"IMAGETYP": "Flat Field"}, "a.fits", "flat"),
    ({"IMAGETYP": "Bias Frame"}, "a.fits", "bias"),
    ({"FRAME": "offset"}, "a.fits", "bias"),
    ({"IMAGETYP": "Dark Flat"}, "a.fits", "dark"),
    ({"IMAGETYP": "LIGHT"}, "dark_nebula_flat.fits", "light"),  # l'en-tête prime
    ({}, "Dark_120s_001.fits", "dark"),  # sinon le nom
    ({}, "master-FLAT.fits", "flat"),
    ({}, "bias_01.fits", "bias"),
    ({}, "M31_001.fits", "light"),
    ({"STACKCNT": 20}, "a.fits", "stacked"),
    ({"NCOMBINE": 5, "IMAGETYP": "Light"}, "a.fits", "stacked"),
])
def test_classification(header, name, kind):
    """Type d'image : en-tête d'abord, nom de fichier en secours."""
    assert library.classify(header, name) == kind


@pytest.mark.parametrize(("raw", "expected"), [
    ("Halpha", "Ha"), ("Ha 7nm", "Ha"), ("H-alpha", "Ha"), ("Ha_3.5nm", "Ha"),
    ("O3", "OIII"), ("OIII 3nm", "OIII"), ("S2", "SII"), ("SII 6.5nm", "SII"),
    ("Lum", "L"), ("Luminance", "L"), ("Red", "R"), ("vert", "G"), ("B", "B"),
    (None, "Mono"), ("", "Mono"), ("UHC", "UHC"),
])
def test_noms_de_filtres(raw, expected):
    """Les graphies courantes des filtres sont reconnues."""
    assert library.canonical_filter(raw, bayer=False) == expected


def test_capteur_couleur(tmp_path):
    """Une matrice de Bayer ou 3 plans donnent le « filtre » RGB."""
    tiny(tmp_path / "bayer.fits", BAYERPAT="RGGB", FILTER="L-Pro")
    synth.write(tmp_path / "planes.fits", np.zeros((3, 32, 48)), floating=True)
    for name in ("bayer.fits", "planes.fits"):
        assert library.read_info(tmp_path / name)["filter"] == "RGB"
    assert library.read_info(tmp_path / "bayer.fits")["bayer"]
    assert not library.read_info(tmp_path / "planes.fits")["bayer"]


def test_scan(tmp_path):
    """Dossiers Siril ignorés, doublons comptés une fois, fichiers abîmés comptés."""
    photos = tmp_path / "photos"
    a = tiny(photos / "a.fits", 0.1, FILTER="Ha", EXPTIME=300)
    tiny(photos / "b.fit", 0.2)
    shutil.copy(a, photos / "a - copie.fits")
    tiny(photos / "travail" / "r_0001.fits", 0.3)
    (photos / "travail" / "r_.seq").write_text("")
    (photos / "casse.fits").write_bytes(b"pas un fits" * 500)
    (photos / "vide.fits").write_bytes(b"")
    (photos / "image.cr2").write_bytes(b"x")
    found = library.scan([str(photos)])
    assert len(found["frames"]) == 2
    assert found["ignored"] == {"unreadable": 2, "work": 1, "other_format": 1}
    info = next(f for f in found["frames"] if f["filter"] == "Ha")
    assert (info["width"], info["height"], info["exposure"]) == (48, 32, 300.0)


def test_dossier_absent(tmp_path):
    """Un dossier disparu produit une erreur traduisible."""
    with pytest.raises(UserError) as error:
        library.scan([str(tmp_path / "rien")])
    assert error.value.code == "folder_missing"


def test_fichier_tronque(tmp_path):
    """Un téléchargement interrompu est signalé « abîmé », sans faire planter l'analyse."""
    path = tmp_path / "t.fits"
    synth.write(path, synth.frame(synth.field()))
    path.write_bytes(path.read_bytes()[:100_000])
    frames = library.scan([str(tmp_path)])["frames"]
    measures = quality.measure_all(frames, {}, lambda *a: None)
    assert [m.get("damaged") for m in measures.values()] == [True]


def test_empreinte_stable(tmp_path):
    """Renommer ou déplacer ne change pas l'identité ; changer le contenu, oui."""
    a = tiny(tmp_path / "a.fits", 0.1)
    before = library.read_info(tmp_path / "a.fits")["id"]
    (tmp_path / "ailleurs").mkdir()
    moved = tmp_path / "ailleurs" / "autre nom.fit"
    shutil.move(a, moved)
    assert library.read_info(moved)["id"] == before
    tiny(tmp_path / "c.fits", 0.2)
    assert library.read_info(tmp_path / "c.fits")["id"] != before


@pytest.mark.parametrize("roworder", ["TOP-DOWN", "BOTTOM-UP", None])
@pytest.mark.parametrize("floating", [False, True])
def test_fits_orientation_et_echelle(tmp_path, roworder, floating):
    """Ligne 0 en haut quel que soit ROWORDER ; uint16 (BZERO) et flottant dans [0, 1]."""
    image = np.linspace(0, 1, 40 * 30, dtype=np.float32).reshape(30, 40)
    if roworder is None:  # convention FITS par défaut : stocké de bas en haut
        hdu = fits.PrimaryHDU(image[::-1] if floating
                              else np.round(image[::-1] * 65535).astype(np.uint16))
        hdu.writeto(tmp_path / "a.fits")
    else:
        synth.write(tmp_path / "a.fits", image, roworder, floating)
    with FitsImage(tmp_path / "a.fits") as im:
        assert (im.channels, im.height, im.width) == (1, 30, 40)
        np.testing.assert_allclose(im.read(), image, atol=2e-5)
        np.testing.assert_allclose(im.read(0, 5, 20, 3, 33, step=3), image[5:20:3, 3:33:3],
                                   atol=2e-5)


def test_fits_bscale_et_nan(tmp_path):
    """BSCALE/BZERO appliqués aux entiers ; les NaN flottants deviennent 0."""
    hdu = fits.PrimaryHDU(np.full((8, 8), 100, np.int16))
    hdu.header["BSCALE"], hdu.header["BZERO"] = 2.0, 1000.0
    hdu.writeto(tmp_path / "s.fits")
    with FitsImage(tmp_path / "s.fits") as im:
        np.testing.assert_allclose(im.read(), 1200 / 65535, rtol=1e-6)
    synth.write(tmp_path / "n.fits", np.full((8, 8), np.nan, np.float32), floating=True)
    with FitsImage(tmp_path / "n.fits") as im:
        assert not im.read().any()


@pytest.mark.parametrize("roworder", ["TOP-DOWN", "BOTTOM-UP"])
def test_fits_trois_plans(tmp_path, roworder):
    """Cube couleur : chaque plan reste à sa place et à l'endroit."""
    ramp = np.linspace(0, 0.3, 20 * 24, dtype=np.float32).reshape(20, 24)
    cube = np.stack([ramp, ramp + 0.3, ramp + 0.6])
    synth.write(tmp_path / "c.fits", cube, roworder)
    with FitsImage(tmp_path / "c.fits") as im:
        assert im.channels == 3
        for c in range(3):
            np.testing.assert_allclose(im.read(c), cube[c], atol=2e-5)
