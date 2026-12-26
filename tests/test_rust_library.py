"""Inventaire des photos et lecture des fichiers FITS par le moteur Rust."""

import shutil
import sys
from urllib.parse import quote

import numpy as np
import pytest
import synth
from astropy.io import fits
from astropy.wcs import WCS
from rusttools import ToolError


def tiny(path, value=0.1, **header):
    return synth.write(path, np.full((32, 48), value, np.float32), **header)


@pytest.mark.parametrize(("header", "name", "folder", "kind"), [
    ({"IMAGETYP": "Light Frame"}, "a.fits", "", "light"),
    ({"IMAGETYP": "Dark Frame"}, "a.fits", "", "dark"),
    ({"IMAGETYP": "Flat Field"}, "a.fits", "", "flat"),
    ({"IMAGETYP": "Bias Frame"}, "a.fits", "", "bias"),
    ({"FRAME": "offset"}, "a.fits", "", "bias"),
    ({"IMAGETYP": "Dark Flat"}, "a.fits", "", "dark"),
    ({"IMAGETYP": "LIGHT"}, "dark_nebula_flat.fits", "", "light"),  # l'en-tête prime
    ({"IMAGETYP": "Light"}, "a.fits", "darks", "light"),
    ({}, "Dark_120s_001.fits", "", "dark"),  # sinon le nom
    ({}, "master-FLAT.fits", "", "flat"),
    ({}, "bias_01.fits", "", "bias"),
    ({}, "M31_001.fits", "nuit", "light"),
    ({}, "raw_10s_0_1.fits", "raw_darks_x", "dark"),  # sinon le dossier
    ({"STACKCNT": 20}, "a.fits", "", "stacked"),
    ({"NCOMBINE": 5, "IMAGETYP": "Light"}, "a.fits", "", "stacked"),
    ({"NAXIS": 3, "BAYERPAT": "RGGB"}, "a.fits", "", "stacked"),
    ({}, "stacked-16_NGC 869.fits", "", "stacked"),
])
def test_classement(tools, header, name, folder, kind):
    """Type d'image : en-tête d'abord, nom de fichier puis dossier en secours."""
    assert tools.value("classify", header=header, name=name, folder=folder) == kind


@pytest.mark.parametrize(("raw", "expected"), [
    ("Halpha", "Ha"), ("Ha 7nm", "Ha"), ("H-alpha", "Ha"), ("Ha_3.5nm", "Ha"),
    ("O3", "OIII"), ("OIII 3nm", "OIII"), ("S2", "SII"), ("SII 6.5nm", "SII"),
    ("Lum", "L"), ("Luminance", "L"), ("Red", "R"), ("vert", "G"), ("B", "B"),
    ("", "Mono"), ("UHC", "UHC"),
])
def test_noms_de_filtres(tools, raw, expected):
    """Les graphies courantes des filtres sont reconnues."""
    assert tools.value("canonical_filter", name=raw) == expected


def test_capteur_couleur(tools, tmp_path):
    """Une matrice de Bayer ou 3 plans donnent le « filtre » RGB."""
    tiny(tmp_path / "bayer.fits", BAYERPAT="RGGB", FILTER="L-Pro")
    synth.write(tmp_path / "planes.fits", np.zeros((3, 32, 48)), floating=True)
    bayer, planes = tools.photos(tmp_path / "bayer.fits", tmp_path / "planes.fits")
    assert (bayer["filter"], bayer["bayer"]) == ("RGB", True)
    assert (planes["filter"], planes["bayer"]) == ("RGB", False)


@pytest.mark.parametrize(("header", "flipped"), [
    ({}, True), ({"ROWORDER": "TOP-DOWN"}, False), ({"CREATOR": "ZWO Seestar S50"}, False),
    ({"CREATOR": "ZWO ASIAIR Plus"}, False), ({"ORIGIN": "DWARFLAB"}, False),
    ({"INSTRUME": "stellina-7ba7ce"}, True), ({"OBSERVER": "Jean Vivant"}, True),
    ({"OBSERVER": "Telescope Live"}, False), ({"OBSERVER": "TelescopeLive"}, False),
    ({"CREATOR": "ZWO Seestar S50", "ROWORDER": "BOTTOM-UP"}, True)])
def test_sens_des_lignes(tools, header, flipped):
    """Particularités relevées sur des fichiers publics."""
    assert tools.value("bottom_up", header=header) is flipped


def test_reglages_dans_le_nom_du_fichier(tools, tmp_path):
    """Les télescopes Dwarf ne mettent presque rien dans l'en-tête."""
    path = tmp_path / "dark_exp_30.000000_gain_60_bin_1_30C_stack_20.fits"
    fits.PrimaryHDU(np.ones((8, 8), np.uint16), fits.Header({"BAYERPAT": "RGGB"})).writeto(path)
    [info] = tools.photos(path)
    assert [info[k] for k in ("kind", "exposure", "gain", "temperature")] == ["dark", 30, 60, 30]


def test_duree_stellina_en_millisecondes(tools, tmp_path):
    [info] = tools.photos(tiny(tmp_path / "a.fits", EXPOSURE=10000, INSTRUME="stellina-1"))
    assert info["exposure"] == 10


def test_scan(tools, tmp_path):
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
    found = tools.value("scan", folders=[str(photos)])
    assert len(found["frames"]) == 2
    assert found["ignored"] == {"unreadable": 2, "work": 1, "other_format": 1}
    info = next(f for f in found["frames"] if f["filter"] == "Ha")
    assert (info["width"], info["height"], info["exposure"]) == (48, 32, 300.0)


def test_piles_ignorees_s_il_y_a_des_photos(tools, tmp_path):
    synth.write(tmp_path / "a.fits", synth.frame(np.empty((0, 3)), seed=1), IMAGETYP="Light")
    synth.write(tmp_path / "b.fits", synth.frame(np.empty((0, 3)), seed=2), STACKCNT=9)
    kinds = [f["kind"] for f in tools.value("scan", folders=[str(tmp_path)])["frames"]]
    assert sorted(kinds) == ["light", "stacked"]


def test_dossier_absent(tools, tmp_path):
    """Un dossier disparu produit une erreur traduisible."""
    with pytest.raises(ToolError) as error:
        tools.value("scan", folders=[str(tmp_path / "rien")])
    assert error.value.code == "folder_missing"


def test_fichier_tronque(tools, tmp_path):
    """Un téléchargement interrompu est signalé « abîmé », sans faire planter l'analyse."""
    path = tmp_path / "t.fits"
    synth.write(path, synth.frame(synth.field()))
    path.write_bytes(path.read_bytes()[:100_000])
    frames = tools.value("scan", folders=[str(tmp_path)])["frames"]
    measures = tools.value("measure", photos=frames)
    assert [m.get("damaged") for m in measures.values()] == [True]


def test_empreinte_stable(tools, tmp_path):
    """Renommer ou déplacer ne change pas l'identité ; changer le contenu, oui."""
    a = tiny(tmp_path / "a.fits", 0.1)
    before = tools.photos(a)[0]["id"]
    (tmp_path / "ailleurs").mkdir()
    moved = shutil.move(a, tmp_path / "ailleurs" / "autre nom.fit")
    assert tools.photos(moved)[0]["id"] == before
    assert tools.photos(tiny(tmp_path / "c.fits", 0.2))[0]["id"] != before


# --------------------------------------------------------------- lecture FITS

@pytest.mark.parametrize("roworder", ["TOP-DOWN", "BOTTOM-UP", None])
@pytest.mark.parametrize("floating", [False, True])
def test_orientation_et_echelle(tools, tmp_path, roworder, floating):
    """Ligne 0 en haut quel que soit ROWORDER ; uint16 (BZERO) et flottant dans [0, 1]."""
    image, path = np.linspace(0, 1, 40 * 30, dtype=np.float32).reshape(30, 40), tmp_path / "a.fits"
    if roworder is None:  # convention FITS par défaut : stocké de bas en haut
        fits.PrimaryHDU(image[::-1] if floating else np.round(image[::-1] * 65535).astype(
            np.uint16)).writeto(path)
    else:
        synth.write(path, image, roworder, floating)
    np.testing.assert_allclose(tools.image("read_fits", path=str(path)), image, atol=2e-5)
    part = tools.image("read_part", path=str(path), y0=5, y1=20, x0=3, x1=33)
    np.testing.assert_allclose(part, image[5:20, 3:33], atol=2e-5)
    step = tools.image("read_step", path=str(path), step=3)
    np.testing.assert_allclose(step, image[::3, ::3], atol=2e-5)


def test_bscale_et_nan(tools, tmp_path):
    """BSCALE/BZERO appliqués aux entiers ; les NaN flottants deviennent 0."""
    hdu = fits.PrimaryHDU(np.full((8, 8), 100, np.int16))
    hdu.header["BSCALE"], hdu.header["BZERO"] = 2.0, 1000.0
    hdu.writeto(tmp_path / "s.fits")
    np.testing.assert_allclose(tools.image("read_fits", path=str(tmp_path / "s.fits")),
                               1200 / 65535, rtol=1e-6)
    path = synth.write(tmp_path / "n.fits", np.full((8, 8), np.nan, np.float32), floating=True)
    assert not tools.image("read_fits", path=path).any()


@pytest.mark.parametrize("roworder", ["TOP-DOWN", "BOTTOM-UP"])
def test_trois_plans(tools, tmp_path, roworder):
    """Cube couleur : chaque plan reste à sa place et à l'endroit."""
    ramp = np.linspace(0, 0.3, 20 * 24, dtype=np.float32).reshape(20, 24)
    cube = np.stack([ramp, ramp + 0.3, ramp + 0.6])
    path = synth.write(tmp_path / "c.fits", cube, roworder)
    np.testing.assert_allclose(tools.run("read_fits", path=path)[1][0], cube, atol=2e-5)


@pytest.mark.parametrize("shape", [(1, 37, 53), (3, 300, 41), (1, 720, 1)])
def test_fits_ecrit_comme_astropy(tools, tmp_path, shape):
    """Même fichier que celui de la bibliothèque astropy, qui met en plus des commentaires."""
    data = np.random.default_rng(1).normal(0, 1, shape).astype(np.float32)
    tools.run("write_fits", data, path=str(tmp_path / "a.fit"),
              header={"FILTER": "Ha", "LIVETIME": 12.5})
    with fits.open(tmp_path / "a.fit") as hdus:
        hdus.verify("exception")
        header, flipped = hdus[0].header, data[:, ::-1]
        np.testing.assert_array_equal(hdus[0].data, flipped[0] if len(data) == 1 else flipped)
        fits.PrimaryHDU(hdus[0].data, header).writeto(tmp_path / "b.fit")
        size = data.nbytes + -data.nbytes % 2880
    mine, theirs = ((tmp_path / name).read_bytes() for name in ("a.fit", "b.fit"))
    assert len(mine) == len(theirs) and mine[-size:] == theirs[-size:]
    assert dict(header) == {**fits.getheader(tmp_path / "b.fit"), "EXTEND": True}
    assert (header["FILTER"], header["LIVETIME"], header["CREATOR"]) == ("Ha", 12.5, "AstroCraft")
    assert not list(tmp_path.glob("*.tmp"))


# --------------------------------------------------------------- images déjà empilées

def mosaic(path, name, scale, angle, shape, stars):
    """Mosaïque avec coordonnées célestes, dans l'unité et l'échelle d'un autre observatoire."""
    w = WCS(naxis=2)
    w.wcs.ctype, w.wcs.crval = ["RA---TAN", "DEC--TAN"], [202.47, 47.2]
    w.wcs.crpix, w.wcs.cdelt = [shape[1] / 2, shape[0] / 2], [-scale / 3600, scale / 3600]
    c, s = np.cos(np.radians(angle)), np.sin(np.radians(angle))
    w.wcs.pc = [[c, -s], [s, c]]
    y, x = np.mgrid[: shape[0], : shape[1]]
    a = np.random.default_rng(1).normal(3, 0.05, shape)
    for (px, py), light in zip(np.array(w.all_world2pix(stars[:, :2], 0)), stars[:, 2],
                               strict=True):
        a += light * np.exp(-((x - px) ** 2 + (y - py) ** 2) / 2 / 1.5**2)
    header = w.to_header()
    header["FILTER"], header["STACKCNT"], header["EXPTIME"] = name, 1, 500.0
    fits.PrimaryHDU(a.astype(np.float32), header).writeto(path)


def test_filtres_alignes_par_les_coordonnees(tools, tmp_path):
    """Échelle, angle et taille différents : les étoiles se superposent à moins de 0,2 pixel."""
    r = np.random.default_rng(2)
    stars = np.column_stack([202.47 + r.uniform(-0.006, 0.006, 25),
                             47.2 + r.uniform(-0.004, 0.004, 25), r.uniform(20, 90, 25)])
    mosaic(tmp_path / "a.fits", "F182M", 0.08, 0, (600, 640), stars)
    mosaic(tmp_path / "b.fits", "F444W", 0.13, 35, (420, 400), stars)
    frames = tools.value("scan", folders=[str(tmp_path)])["frames"]
    assert {(f["kind"], f["finished"]) for f in frames} == {("light", True)}
    about, images = tools.run("adopt", photos=frames)
    assert about["reference"] == "F182M"
    images = dict(zip(about["filters"], (a[0] for a in images), strict=True))
    first, second = images["F182M"], images["F444W"]
    assert first.shape == second.shape == (600, 640)
    a, b = (tools.value("find_stars", image) for image in (first, second))
    found = tools.value("match", stars=b, reference=a)
    assert found["error"] < 0.2
    assert np.abs(np.reshape(found["matrix"], (3, 3))[:2, 2]).max() < 0.5


# --------------------------------------------------------------- choix d'un dossier

def test_choisir_un_dossier(rust, tmp_path):
    """Dossiers visibles, nombre de photos, raccourcis ; une aide pour les clés USB sous Linux."""
    for name in ("b", "A", ".cache"):
        (tmp_path / name).mkdir()
    tiny(tmp_path / "1.fits")
    (tmp_path / "note.txt").write_text("x")
    found = rust.get(f"browse?path={quote(str(tmp_path))}")
    assert [f["name"] for f in found["folders"]] == ["A", "b"]
    assert (found["fits"], found["parent"]) == (1, str(tmp_path.parent))
    # Là seulement, une clé branchée n'est pas toujours montée d'elle-même
    assert found["mount_first"] is (sys.platform == "linux")
    assert rust.get("browse")["path"] == found["shortcuts"][0]["path"]
    assert found["shortcuts"][0]["code"] == "home"
    codes = [s["code"] == "drive" for s in found["shortcuts"]]
    assert codes == sorted(codes)  # les disques à la fin
    for bad in ("relatif", str(tmp_path / "rien"), str(tmp_path / "note.txt")):
        assert rust.refused("GET", f"browse?path={quote(bad)}") == "folder_missing"
