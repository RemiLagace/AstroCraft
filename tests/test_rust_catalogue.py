"""Le catalogue d'étoiles dans un projet, par le moteur Rust, avec un faux ciel et sans Internet.

Le téléchargement lui-même est essayé dans `rust/archives/src/tests.rs`.
"""

import fakesky
import pytest
import synth
from astropy.io import fits

RA, DEC, SCALE = 40.0, 61.0, 3.0
W, H = 700, 520


def shoot(folder, known, **header):
    for path in synth.lights(folder, known[:, :3], 4, "Ha", width=W, height=H):
        with fits.open(path, mode="update") as hdus:
            hdus[0].header.update(header)
    return folder


@pytest.fixture(scope="module")
def sky():
    return fakesky.stars(RA, DEC, 1.2, 5000)


@pytest.fixture(scope="module")
def raw(sky, tmp_path_factory):
    """Photos dont l'en-tête dit où regardait le télescope."""
    seen = fakesky.seen(sky, RA, DEC, W, H, SCALE, 33)
    return shoot(tmp_path_factory.mktemp("ciel"), seen, RA=RA, DEC=DEC)


@pytest.fixture
def catalogue(rust, sky):
    """Le catalogue est là. `rust` l'efface en partant."""
    return fakesky.catalogue(sky, rust.home / "catalogue" / "g18.zip")


def build(rust, project) -> str:
    """Empile, et dit comment les étoiles ont été retirées."""
    rust.run(f"projects/{project}/build")
    return rust.get(f"projects/{project}")["built"][0]["stars"]


def written(rust, project) -> dict:
    return {p.name: p.stat().st_mtime_ns
            for p in (rust.home / "projets" / project / "cache").glob("*.fit")
            if not p.name.startswith("reduit-")}


def test_changer_de_methode_ne_refait_que_le_retrait(rust, raw, catalogue):
    project = rust.project("Méthode", raw)
    assert rust.get("catalogue")["method"] == "catalogue"  # sert d'emblée, dès qu'il est là
    assert build(rust, project) == "catalogue"
    before = written(rust, project)
    rust.call("PUT", "settings", {"star_method": "shape"})
    heavy = rust.get(f"projects/{project}")["heavy"]
    assert not heavy["ready"]
    assert [(f["stack"], f["optics"], f["starless"]) for f in heavy["filters"]] == [
        (True, True, False)]
    assert build(rust, project) == "shape"
    new = set(written(rust, project)) - set(before)
    assert len(new) == 1 and next(iter(new)).startswith("starless-")
    # Revenir retrouve l'ancien résultat, sans rien recalculer
    rust.call("PUT", "settings", {"star_method": "catalogue"})
    assert rust.get(f"projects/{project}")["heavy"]["ready"]
    assert build(rust, project) == "catalogue"
    assert set(written(rust, project)) == set(before) | new


def test_ajouter_un_filtre_ne_refait_que_le_retrait(rust, raw, sky, catalogue, tmp_path):
    """Les filtres décident ensemble de ce qui est une étoile, sans rien réempiler."""
    project = rust.project("Accord", raw)
    assert build(rust, project) == "catalogue"
    before = rust.built(project)[0]
    seen = fakesky.seen(sky, RA, DEC, W, H, SCALE, 33)
    for path in synth.lights(tmp_path, seen[:, :3], 4, "OIII", start=9, width=W, height=H):
        with fits.open(path, mode="update") as hdus:
            hdus[0].header.update(RA=RA, DEC=DEC)
    rust.run(f"projects/{project}/folders", {"path": str(tmp_path)})
    assert build(rust, project) == "catalogue"
    after = {b["filter"]: b for b in rust.built(project)}
    assert set(after) == {"Ha", "OIII"}
    assert (after["Ha"]["stack"], after["Ha"]["full"]) == (before["stack"], before["full"])
    assert after["Ha"]["starless"] != before["starless"]


def test_sans_catalogue_ou_sans_position(rust, raw, sky, tmp_path):
    """L'ancienne méthode prend la suite, et le projet le dit."""
    rust.call("PUT", "settings", {"star_method": "catalogue"})  # voulu, mais pas là
    assert rust.get("catalogue")["method"] == "shape"
    assert build(rust, rust.project("Sans catalogue", raw)) == "shape"
    fakesky.catalogue(sky, rust.home / "catalogue" / "g18.zip")
    seen = fakesky.seen(sky, RA, DEC, W, H, SCALE)
    lost = rust.project("Sans position", shoot(tmp_path / "raw", seen, OBJECT="inconnu"))
    assert build(rust, lost) == "unsolved"
    assert build(rust, lost) == "unsolved"  # relu dans le cache


def test_un_catalogue_abime_n_arrete_pas_le_calcul(rust, raw, catalogue):
    catalogue.write_bytes(catalogue.read_bytes()[:5000])
    assert build(rust, rust.project("Abîmé", raw)) == "unsolved"


def test_la_recette_dit_si_l_image_sera_la_meme(rust, raw, catalogue):
    """Une recette faite avec le catalogue donne une autre image sans lui, et inversement."""
    project, notes = rust.project("Note", raw), {}
    for method in ("catalogue", "shape"):
        rust.call("PUT", "settings", {"star_method": method})
        notes[method] = rust.ask("GET", f"projects/{project}/recipe")[1]
    for now in ("shape", "catalogue"):
        rust.call("PUT", "settings", {"star_method": now})
        same = {m: rust.post("recipes/open", n)["same_algorithms"] for m, n in notes.items()}
        assert same == {"catalogue": now == "catalogue", "shape": now == "shape"}


def test_etat_et_effacement(rust, catalogue):
    """Un téléchargement interrompu se voit, et l'effacer ne laisse rien sur le disque."""
    assert rust.get("catalogue")["ready"]
    gone = rust.call("DELETE", "catalogue")
    assert (gone["ready"], gone["received"], gone["method"]) == (False, 0, "shape")
    part = catalogue.with_suffix(".part")
    part.write_bytes(bytes(300_000))
    state = rust.get("catalogue")
    assert not state["ready"] and state["received"] == 300_000 < state["bytes"]
    assert rust.call("DELETE", "catalogue")["received"] == 0 and not part.exists()
    assert rust.refused("PUT", "settings", {"star_method": "x"}) == "invalid"
