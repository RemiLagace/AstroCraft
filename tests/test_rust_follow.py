"""Suivi d'une capture : les photos arrivent une à une d'un faux télescope, et l'image se refait."""

import time
from pathlib import Path

import pytest
import synth
from fakesmb import FakeShare, telescope

SUB = "MyWorks\\M 31_sub"


@pytest.fixture
def scope(tmp_path, rust, monkeypatch):
    monkeypatch.setenv("ASTROCRAFT_FOLLOW_MS", "60")
    fake = FakeShare(telescope(tmp_path / "modele"))
    yield fake
    rust.post("follow/stop")
    fake.close()
    assert not fake.writes, "le télescope ne doit être ouvert qu'en lecture"


def light(tmp_path, i: int) -> bytes:
    """Une photo de plus du même ciel."""
    path = tmp_path / f"{i}.fit"
    synth.write(path, synth.frame(synth.field(count=120), synth.transform(dx=1.5 * i), seed=i),
                EXPTIME=10.0, IMAGETYP="Light", OBJECT="M 31", FILTER="IRCUT")
    return path.read_bytes()


def name(i: int) -> str:
    return f"{SUB}\\Light_M 31_10.0s_IRCUT_2026122{i}.fit"


def until(rust, **wanted) -> dict:
    """Attend que le suivi en soit là."""
    for _ in range(1000):
        state = rust.get("follow")
        if state and all(state[k] == v for k, v in wanted.items()):
            return state
        time.sleep(0.01)
    raise AssertionError((wanted, state))


def follow(rust, scope, project: str) -> str:
    sets = rust.post("gallery", {"host": scope.host})["sets"]
    found = next(s["id"] for s in sets if s["name"] == "M 31")
    started = rust.post(f"projects/{project}/follow", {"set": found})
    assert (started["project"], started["name"], started["set"]) == (project, "M 31", found)
    return found


def stacks(rust, project: str) -> set[str]:
    cache = Path(rust.get(f"projects/{project}")["path"]) / "cache"
    return {p.name for p in cache.glob("st*.fit")}


def test_chaque_photo_refait_l_image(rust, scope, tmp_path):
    project = rust.project("Suivi")
    follow(rust, scope, project)
    until(rust, state="waiting", received=3, total=3)
    first = rust.run(f"projects/{project}/follow/stack")
    assert [b["count"] for b in first["built"]] == [3]
    # Rien de neuf : l'image n'est pas refaite
    assert rust.run(f"projects/{project}/follow/stack") == {"built": None}

    scope.reads.clear()
    scope.files[name(5)] = light(tmp_path, 5)
    until(rust, state="waiting", received=4, total=4)
    assert set(scope.reads) == {name(5)}
    after = rust.run(f"projects/{project}/follow/stack")
    assert [b["count"] for b in after["built"]] == [4]
    state = rust.get(f"projects/{project}")
    assert state["heavy"]["ready"] and state["counts"]["light"] == 4 == state["counts"]["kept"]

    # La même image qu'en empilant les mêmes photos d'un coup, sur la même référence
    other = rust.project("D'un coup", *state["folders"])
    rust.run(f"projects/{other}/build")
    for a, b in zip(rust.built(project), rust.built(other), strict=True):
        assert a["stack"].name == b["stack"].name
        assert a["starless"].read_bytes() == b["starless"].read_bytes()


def test_photo_en_train_de_s_ecrire(rust, scope, tmp_path):
    """Elle grandit à chaque regard : elle n'est copiée qu'une fois entière."""
    project, whole, sizes = rust.project("Écriture"), light(tmp_path, 5), []

    def grow(folder):
        if folder == SUB and sizes:
            sizes.append(min(len(whole), sizes[-1] + len(whole) // 5))
            scope.files[name(5)] = whole[:sizes[-1]]

    early = []
    scope.on_list = grow
    scope.on_read = lambda path: early.append(sizes[-1]) if path == name(5) else None
    follow(rust, scope, project)
    until(rust, received=3, total=3)
    sizes.append(len(whole) // 5)
    until(rust, state="waiting", received=4, total=4)
    assert early and set(early) == {len(whole)}


def test_telescope_hors_de_portee_puis_de_retour(rust, scope, tmp_path):
    project = rust.project("Loin")
    follow(rust, scope, project)
    until(rust, state="waiting", received=3)
    scope.share = "Autre"
    assert until(rust, state="lost")["received"] == 3
    scope.files[name(5)] = light(tmp_path, 5)
    scope.share = "EMMC Images"
    until(rust, state="waiting", received=4, total=4)


def test_une_seule_photo_attend_la_suivante(rust, scope, tmp_path):
    project = rust.project("Début")
    del scope.files[name(1)], scope.files[name(2)]
    follow(rust, scope, project)
    until(rust, state="waiting", received=1)
    assert rust.run(f"projects/{project}/follow/stack") == {"built": None}
    assert rust.get(f"projects/{project}")["counts"]["light"] == 1


def test_les_vieilles_images_du_suivi_s_effacent(rust, scope, tmp_path):
    """Seulement les siennes : une image demandée par l'utilisateur reste."""
    project = rust.project("Ménage")
    follow(rust, scope, project)
    until(rust, received=3)
    rust.run(f"projects/{project}/folders", {"path": None})
    rust.run(f"projects/{project}/build")
    mine, rounds = stacks(rust, project), []
    for i in range(4, 8):
        scope.files[name(i)] = light(tmp_path, i)
        until(rust, state="waiting", received=i)
        before = stacks(rust, project)
        assert rust.run(f"projects/{project}/follow/stack")["built"]
        rounds.append(stacks(rust, project) - before)
        used = [b[k] for b in rust.built(project) for k in ("stack", "full", "starless")]
        assert all(path.is_file() for path in used)
    assert all(rounds)
    assert stacks(rust, project) == mine | rounds[-1] | rounds[-2]
    assert rust.ask("POST", f"projects/{project}/preview", {"recipe": {}})[0] == 200


def test_arreter_et_supprimer(rust, scope, tmp_path):
    project = rust.project("Arrêt")
    found = follow(rust, scope, project)
    until(rust, received=3)
    # Deux copies écriraient les mêmes fichiers
    assert rust.refused("POST", f"projects/{project}/gallery", {"set": found}) == "busy"
    assert rust.post("follow/stop") is None is rust.get("follow")
    scope.reads.clear()
    scope.files[name(5)] = light(tmp_path, 5)
    time.sleep(0.3)
    assert not scope.reads

    follow(rust, scope, project)
    path = Path(rust.get(f"projects/{project}")["path"])
    rust.call("DELETE", f"projects/{project}")
    time.sleep(0.2)
    assert rust.get("follow") is None and not path.exists()


def test_refus(rust, scope):
    project = rust.project("Refus")
    assert rust.refused("POST", f"projects/{project}/follow", {}) == "invalid"
    assert rust.refused("POST", f"projects/{project}/follow", {"set": "x"}) == "gallery_expired"
