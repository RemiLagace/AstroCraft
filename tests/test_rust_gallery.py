"""Photos gardées dans un Seestar, vues et copiées par le moteur Rust, depuis un faux télescope.

Rien ne doit jamais y être écrit : chaque essai le vérifie en partant.
"""

import time
from pathlib import Path

import pytest
from fakesmb import WHEN, FakeShare, telescope

SUB = "MyWorks\\M 31_sub"
LIGHTS = [f"{SUB}\\Light_M 31_10.0s_IRCUT_2026122{i}.fit" for i in range(3)]


@pytest.fixture
def scope(tmp_path):
    fake = FakeShare(telescope(tmp_path / "modele"))
    yield fake
    fake.close()
    assert not fake.writes, "le télescope ne doit être ouvert qu'en lecture"


def found(rust, scope) -> dict:
    return {s["name"]: s for s in rust.post("gallery", {"host": scope.host})["sets"]}


def copy(rust, project, **body) -> dict:
    rust.post(f"projects/{project}/gallery", body)
    return rust.wait()


def folder_of(rust, project) -> Path:
    return Path(rust.get(f"projects/{project}")["path"]) / "telechargements" / "telescope-M-31"


def inside(folder: Path) -> set[str]:
    return {p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file()}


def test_ensembles(rust, scope):
    sets = found(rust, scope)
    assert set(sets) == {"M 31", "Solar_video"}
    m31 = sets["M 31"]
    assert [(k["name"], k["count"], k["chosen"]) for k in m31["kinds"]] == [
        ("stacked", 1, True), ("photos", 3, True), ("pictures", 1, True)]
    assert m31["kinds"][1]["bytes"] == sum(len(scope.files[p]) for p in LIGHTS)
    assert m31["date"] == time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(WHEN))
    # Seule sorte de l'ensemble : cochée malgré son poids
    assert [(k["name"], k["count"], k["chosen"]) for k in sets["Solar_video"]["kinds"]] == [
        ("videos", 1, True)]
    assert not sets["Solar_video"]["preview"]
    # La vignette de la pile, plutôt que celle d'une photo brute
    preview = rust.ask("GET", f"gallery/preview/{m31['id']}")
    assert preview[:2] == (200, b"\xff\xd8\xff petite pile")
    assert b"MyWorks" not in rust.ask("POST", "gallery", {"host": scope.host})[1]


def test_photos_dans_un_projet(rust, scope):
    project, m31 = rust.project("Andromède"), found(rust, scope)["M 31"]
    job = copy(rust, project, set=m31["id"])
    assert job["state"] == "done", job
    assert (job["result"]["files"], job["result"]["failed"]) == (5, 0)
    after, folder = rust.get(f"projects/{project}"), folder_of(rust, project)
    assert after["counts"]["light"] == 3 and after["counts"]["stacked"] == 1
    assert after["folders"] == [str(folder)] == [job["result"]["folder"]]
    for path, data in scope.files.items():
        here = folder.joinpath(*path.split("\\")[1:])
        wanted = "M 31" in path and "_thn" not in path and ("_sub" not in path or ".fit" in path)
        assert here.is_file() == wanted, path
        if wanted:
            assert here.read_bytes() == data and here.stat().st_mtime == pytest.approx(WHEN, abs=2)
    # Une deuxième fois, seule la photo prise depuis est copiée
    scope.files[f"{SUB}\\Light_4.fit"] = scope.files[LIGHTS[0]]
    found(rust, scope)
    scope.reads.clear()
    assert copy(rust, project, set=m31["id"], kinds=["photos"])["state"] == "done"
    assert set(scope.reads) == {f"{SUB}\\Light_4.fit"}


def test_annuler_garde_les_photos_completes(rust, scope):
    project, m31 = rust.project("Arrêt"), found(rust, scope)["M 31"]

    def cancel(_):
        if len(set(scope.reads)) == 2:
            rust.post("job/cancel")

    scope.on_read = cancel
    assert copy(rust, project, set=m31["id"], kinds=["photos"])["state"] == "cancelled"
    folder = folder_of(rust, project)
    kept = inside(folder)
    assert len(kept) == 1 and next(iter(kept)).endswith(".fit")  # ni « .part », ni photo entamée
    # Le projet connaît déjà ce dossier : les photos reçues ne sont pas perdues
    assert rust.get(f"projects/{project}")["folders"] == [str(folder)]


def test_connexion_coupee_puis_reprise(rust, scope):
    project, m31 = rust.project("Coupure"), found(rust, scope)["M 31"]
    scope.cut_after = 1
    job = copy(rust, project, set=m31["id"], kinds=["photos"])
    assert (job["state"], job["result"]["files"], job["result"]["failed"]) == ("done", 3, 0)
    folder = folder_of(rust, project)
    copies = [folder.joinpath(*p.split("\\")[1:]) for p in LIGHTS]
    assert [p.read_bytes() for p in copies] == [scope.files[p] for p in LIGHTS]
    # Télescope éteint : on le dit, et les photos déjà là restent
    copies[1].unlink()
    scope.close()
    job = copy(rust, project, set=m31["id"], kinds=["photos"])
    assert (job["state"], job["error"]["code"]) == ("error", "gallery_lost")
    assert [p.is_file() for p in copies] == [True, False, True] and len(inside(folder)) == 2


def test_photo_refusee_n_arrete_pas_les_autres(rust, scope):
    project, m31 = rust.project("Refus"), found(rust, scope)["M 31"]
    scope.denied.add(LIGHTS[0])
    del scope.files[LIGHTS[1]]
    job = copy(rust, project, set=m31["id"], kinds=["photos"])
    assert (job["result"]["files"], job["result"]["failed"]) == (1, 2)


def test_nom_hostile(rust, scope):
    """Un nom de fichier ne fait jamais sortir du dossier du projet."""
    scope.names = {"Solar_video": "..\\..\\dehors", LIGHTS[0].split("\\")[-1]: "../x.fit",
                   LIGHTS[1].split("\\")[-1]: "CON.fit"}
    sets = found(rust, scope)
    assert set(sets) == {"M 31"}
    assert {k["name"]: k["count"] for k in sets["M 31"]["kinds"]}["photos"] == 2
    project = rust.project("Hostile")
    # Le faux télescope ne connaît « CON.fit » que sous son vrai nom
    scope.files[f"{SUB}\\CON.fit"] = scope.files[LIGHTS[1]]
    job = copy(rust, project, set=sets["M 31"]["id"], kinds=["photos"])
    assert job["result"]["failed"] == 0
    assert inside(folder_of(rust, project)) == {
        "M 31_sub/_CON.fit", "M 31_sub/" + LIGHTS[2].split("\\")[-1]}


def test_refus(rust, scope):
    for bad in ("a b", "hôte", "x:0", "x:70000", "-;rm"):
        assert rust.refused("POST", "gallery", {"host": bad}) == "invalid_address"
    assert rust.refused("POST", "gallery", {"host": "127.0.0.1:1"}) == "gallery_unreachable"
    assert rust.refused("GET", "gallery/preview/rien") == "gallery_expired"
    project, m31 = rust.project("x"), found(rust, scope)["M 31"]["id"]
    for body, wanted in (({"set": "rien"}, "gallery_expired"),
                         ({"set": m31, "kinds": []}, "invalid"),
                         ({"set": m31, "kinds": ["videos"]}, "invalid")):
        assert rust.refused("POST", f"projects/{project}/gallery", body) == wanted
    # Regarder un télescope est un geste : jamais une simple lecture de page
    assert rust.refused("GET", "gallery") == "not_found"


def test_telescope_vide_ou_autre_partage(rust, scope):
    scope.share = "Autre"
    assert rust.refused("POST", "gallery", {"host": scope.host}) == "gallery_unreachable"
    scope.share = "EMMC Images"
    scope.files.clear()
    assert found(rust, scope) == {}


def test_grand_fichier(rust, scope):
    big = bytes(range(256)) * 12_000  # trois lectures
    scope.files["MyWorks\\Lune\\gros.ser"] = big
    project, moon = rust.project("Lune"), found(rust, scope)["Lune"]
    scope.reads.clear()
    job = copy(rust, project, set=moon["id"])
    assert (Path(job["result"]["folder"]) / "Lune" / "gros.ser").read_bytes() == big
    assert len(scope.reads) == 3
