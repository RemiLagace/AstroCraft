"""Photos gardées dans un télescope : lecture, choix, copie interrompue, noms hostiles."""

import time
from pathlib import Path

import pytest
from fakesmb import WHEN, FakeShare, telescope
from fastapi.testclient import TestClient

from astrocraft import server
from astrocraft.errors import UserError
from astrocraft.rig import gallery, smb
from astrocraft.rig.smb import Share, SmbError

SUB = "MyWorks\\M 31_sub"


@pytest.fixture
def scope(tmp_path, monkeypatch):
    monkeypatch.setattr(gallery, "RETRY_WAIT", 0)
    gallery._known.clear()
    fake = FakeShare(telescope(tmp_path / "modele"))
    yield fake
    assert not fake.writes, "le télescope ne doit être ouvert qu'en lecture"
    fake.close()


@pytest.fixture
def client():
    return TestClient(server.app, base_url="http://127.0.0.1")


def found(client, scope) -> dict:
    answer = client.post("/api/gallery", json={"host": scope.host})
    assert answer.status_code == 200, answer.text
    return {s["name"]: s for s in answer.json()["sets"]}


def run(client, project, **body) -> dict:
    answer = client.post(f"/api/projects/{project}/gallery", json=body)
    assert answer.status_code == 200, answer.text
    for _ in range(600):
        job = client.get("/api/job").json()
        if job["state"] != "running":
            return job
        time.sleep(0.02)
    raise AssertionError("tâche sans fin")


def test_ensembles(client, scope):
    sets = found(client, scope)
    assert set(sets) == {"M 31", "Solar_video"}
    m31 = sets["M 31"]
    assert [(k["name"], k["count"], k["chosen"]) for k in m31["kinds"]] == [
        ("stacked", 1, True), ("photos", 3, True), ("pictures", 1, True)]
    assert m31["kinds"][1]["bytes"] == sum(
        len(d) for p, d in scope.files.items() if "_sub" in p and p.endswith(".fit"))
    assert m31["date"] == time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(WHEN))
    # Seule sorte de l'ensemble : cochée malgré son poids
    assert [(k["name"], k["count"], k["chosen"]) for k in sets["Solar_video"]["kinds"]] == [
        ("videos", 1, True)]
    assert not sets["Solar_video"]["preview"]
    # La vignette de la pile, plutôt que celle d'une photo brute
    assert client.get(f"/api/gallery/preview/{m31['id']}").content == b"\xff\xd8\xff petite pile"
    assert "MyWorks" not in client.post("/api/gallery", json={"host": scope.host}).text


def test_photos_dans_un_projet(client, scope):
    project = client.post("/api/projects", json={"name": "Andromède"}).json()
    m31 = found(client, scope)["M 31"]
    job = run(client, project["id"], set=m31["id"])
    assert job["state"] == "done", job
    assert (job["result"]["files"], job["result"]["failed"]) == (5, 0)
    after = client.get(f"/api/projects/{project['id']}").json()
    assert after["counts"]["light"] == 3 and after["counts"]["stacked"] == 1
    folder = Path(project["path"]) / "telechargements" / "telescope-M-31"
    assert after["folders"] == [str(folder)] == [job["result"]["folder"]]
    for path, data in scope.files.items():
        copy = folder.joinpath(*path.split("\\")[1:])
        wanted = "M 31" in path and "_thn" not in path and ("_sub" not in path or ".fit" in path)
        assert copy.is_file() == wanted, path
        if wanted:
            assert copy.read_bytes() == data and copy.stat().st_mtime == pytest.approx(WHEN)
    # Une deuxième fois, seule la photo prise depuis est copiée
    scope.files[f"{SUB}\\Light_4.fit"] = scope.files[f"{SUB}\\Light_M 31_10.0s_IRCUT_20261220.fit"]
    found(client, scope)
    scope.reads.clear()
    assert run(client, project["id"], set=m31["id"], kinds=["photos"])["state"] == "done"
    assert set(scope.reads) == {f"{SUB}\\Light_4.fit"}


def test_annuler_garde_les_photos_completes(client, scope):
    project = client.post("/api/projects", json={"name": "Arrêt"}).json()
    m31 = found(client, scope)["M 31"]

    def cancel(_):
        if len(set(scope.reads)) == 2:
            server.jobs.current.cancel()

    scope.on_read = cancel
    assert run(client, project["id"], set=m31["id"], kinds=["photos"])["state"] == "cancelled"
    folder = Path(project["path"]) / "telechargements" / "telescope-M-31"
    assert [p.suffix for p in folder.rglob("*") if p.is_file()] == [".fit"]
    # Le projet connaît déjà ce dossier : les photos reçues ne sont pas perdues
    assert client.get(f"/api/projects/{project['id']}").json()["folders"] == [str(folder)]


def test_connexion_coupee_puis_reprise(client, scope, tmp_path):
    found(client, scope)
    wanted = next(s for s in gallery._known.values() if s.name == "M 31")
    files = gallery.choose(wanted, ["photos"])
    scope.cut_after = 1
    done = gallery.download(wanted, files, tmp_path / "ici", server.Job("gallery", "p"))
    assert (done["files"], done["failed"]) == (3, 0)
    assert all((tmp_path / "ici" / f.local).read_bytes() == scope.files[f.path] for f in files)
    # Télescope éteint : la première photo reste
    (tmp_path / "ici" / files[1].local).unlink()
    scope.close()
    with pytest.raises(UserError, match="gallery_lost"):
        gallery.download(wanted, files, tmp_path / "ici", server.Job("gallery", "p"))
    assert (tmp_path / "ici" / files[0].local).is_file()


def test_photo_refusee_n_arrete_pas_les_autres(client, scope, tmp_path):
    found(client, scope)
    wanted = next(s for s in gallery._known.values() if s.name == "M 31")
    files = gallery.choose(wanted, ["photos"])
    scope.denied.add(files[0].path)
    del scope.files[files[1].path]
    done = gallery.download(wanted, files, tmp_path / "ici", server.Job("gallery", "p"))
    assert (done["files"], done["failed"]) == (1, 2)


def test_nom_hostile(client, scope, tmp_path):
    scope.names = {"Solar_video": "..\\..\\dehors",
                   "Light_M 31_10.0s_IRCUT_20261220.fit": "../x.fit",
                   "Light_M 31_10.0s_IRCUT_20261221.fit": "a:b?.fit"}
    sets = found(client, scope)
    assert set(sets) == {"M 31"}
    files = gallery.known(sets["M 31"]["id"]).files
    names = {str(f.local) for f in files if f.kind == "photos"}
    assert names == {"M 31_sub/a_b_.fit", "M 31_sub/Light_M 31_10.0s_IRCUT_20261222.fit"}


def test_noms_permis_partout():
    assert [gallery.safe(n) for n in ("..", "a/b\\c", "CON.fit", "nul", "fin. ", "M 31")] == [
        "_", "a_b_c", "_CON.fit", "_nul", "fin", "M 31"]


def test_adresses():
    assert gallery.address(" http://192.168.1.20/x ") == ("192.168.1.20", 445)
    assert gallery.address("seestar.local:4450") == ("seestar.local", 4450)
    for bad in ("", "a b", "hôte", "x:0", "x:70000", "-;rm"):
        with pytest.raises(UserError, match="invalid_address"):
            gallery.address(bad)


def test_recherche_sur_le_reseau(client, scope, monkeypatch):
    monkeypatch.setattr(gallery, "LOCAL_NAME", "127.0.0.1:1")
    monkeypatch.setattr(gallery, "discover", lambda: [{"host": "127.0.0.1:1"},
                                                      {"host": scope.host}])
    assert client.post("/api/gallery", json={}).json()["host"] == scope.host
    monkeypatch.setattr(gallery, "discover", lambda: [])
    assert client.post("/api/gallery", json={}).json()["error"]["code"] == "gallery_not_found"


def test_refus(client, scope):
    def code(answer):
        return answer.json()["error"]["code"]

    assert code(client.post("/api/gallery", json={"host": "127.0.0.1:1"})) == "gallery_unreachable"
    assert code(client.get("/api/gallery/preview/rien")) == "gallery_expired"
    project = client.post("/api/projects", json={"name": "x"}).json()["id"]
    m31 = found(client, scope)["M 31"]["id"]
    for body, wanted in (({"set": "rien"}, "gallery_expired"),
                         ({"set": m31, "kinds": []}, "invalid"),
                         ({"set": m31, "kinds": ["videos"]}, "invalid")):
        assert code(client.post(f"/api/projects/{project}/gallery", json=body)) == wanted
    # Une page étrangère ne fait visiter aucune adresse : GET refusé
    assert client.get("/api/gallery").status_code in (404, 405)


def test_telescope_vide(client, scope):
    scope.files.clear()
    assert found(client, scope) == {}


def test_grand_fichier_et_reponses_illisibles(scope, monkeypatch):
    big = bytes(range(256)) * 12_000  # trois lectures
    scope.files["MyWorks\\x\\gros.bin"] = big
    with Share("127.0.0.1", "EMMC Images", scope.port) as share:
        assert b"".join(share.read("MyWorks\\x\\gros.bin")) == big
        assert len(scope.reads) == 3
        with pytest.raises(SmbError) as refused:
            list(share.read("MyWorks\\absent"))
        assert refused.value.status in gallery.MISSING
    with pytest.raises(SmbError):
        Share("127.0.0.1", "Autre", scope.port)
    monkeypatch.setattr(smb, "MAX_REPLY", 100)
    with pytest.raises(SmbError):
        Share("127.0.0.1", "EMMC Images", scope.port)
