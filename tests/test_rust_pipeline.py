"""Le moteur Rust ne refait que le nécessaire, et montre ce qu'il corrige.

Chaque correction automatique (pixels, traces, nuages) se voit et peut être refusée.
"""

import json

import cv2
import numpy as np
import pytest
import synth
import witness
from test_rust_engine import CROWD, SPARSE, light, veil

SIZE = {"width": 560, "height": 420}


@pytest.fixture
def read(tools):
    return lambda path: tools.image("read_fits", path=str(path))


# --------------------------------------------------------------- rien n'est refait pour rien

@pytest.fixture(scope="module")
def raw(tmp_path_factory):
    folder = tmp_path_factory.mktemp("deux-filtres")
    sky = synth.field(seed=21, count=200, **SIZE)
    synth.lights(folder, sky, 4, "Ha", **SIZE)
    synth.lights(folder, sky, 4, "OIII", start=10, **SIZE)
    return folder


@pytest.fixture
def project(rust, raw):
    """Projet Ha + OIII déjà empilé."""
    name = rust.project("Étapes", raw)
    rust.run(f"projects/{name}/build")
    return name


@pytest.fixture
def cache(rust, project):
    """Fichiers gardés, avec leur numéro sur le disque : un fichier réécrit en change.

    Pas leur date : le moteur la change aussi à un fichier qui vient de resservir.
    """
    def files(pattern):
        folder = rust.home / "projets" / project / "cache"
        return {p.name: p.stat().st_ino for p in folder.glob(pattern)}
    return files


def change(rust, project, **fields):
    """Change le projet, puis refait ce qu'il faut."""
    rust.call("PATCH", f"projects/{project}", fields)
    return rust.run(f"projects/{project}/build")


def test_deuxieme_passage_sans_calcul(rust, project, cache):
    """Rien n'a changé : aucun fichier réécrit, aucune pose réanalysée."""
    images, poses = cache("*.fit"), cache("poses/*")
    assert len(images) == 6 and len(poses) == 8
    result = rust.run(f"projects/{project}/build")
    assert sorted(result["reused"]) == ["Ha", "OIII"]
    assert (cache("*.fit"), cache("poses/*")) == (images, poses)


def test_ecarter_puis_reprendre_une_pose(rust, project, cache):
    """Seul OIII est empilé, sans analyser ses poses de nouveau ; annuler le choix retrouve
    l'ancien résultat. Les étoiles, elles, partent de nouveau des deux filtres : ils en décident
    ensemble.
    """
    before, images, poses = rust.built(project), cache("*.fit"), cache("poses/*")
    pose = next(f["id"] for f in rust.get(f"projects/{project}/frames") if f["filter"] == "OIII")
    rust.post(f"projects/{project}/frames", {"ids": [pose], "keep": False})
    result = rust.run(f"projects/{project}/build")
    assert result["reused"] == ["Ha"]
    after = rust.built(project)
    assert [b["count"] for b in after] == [4, 3]
    assert {**after[0], "starless": None} == {**before[0], "starless": None}
    assert cache("poses/*").items() >= poses.items()
    new = {name for name, number in cache("*.fit").items() if images.get(name) != number}
    assert new == {after[1][k].name for k in ("stack", "full", "starless")} | {
        after[0]["starless"].name}
    rust.post(f"projects/{project}/frames", {"ids": [pose], "keep": None})
    images = cache("*.fit")
    assert sorted(rust.run(f"projects/{project}/build")["reused"]) == ["Ha", "OIII"]
    assert rust.built(project) == before
    assert images.items() >= cache("*.fit").items()


def test_nettete_garde_les_piles(rust, project, cache):
    """Changer « optics » ne réempile rien."""
    before, images = rust.built(project), cache("*.fit")
    change(rust, project, recipe={"optics": 80})
    after = rust.built(project)
    for a, b in zip(before, after, strict=True):
        assert a["stack"] == b["stack"]
        assert a["full"] != b["full"] and a["starless"] != b["starless"]
    new = {name for name, number in cache("*.fit").items() if images.get(name) != number}
    assert new == {b[k].name for b in after for k in ("full", "starless")}
    images = cache("*.fit")
    change(rust, project, recipe={})
    assert rust.built(project) == before
    assert images.items() >= cache("*.fit").items()


def test_sans_nettete(rust, project):
    """À zéro, l'étape réutilise directement la pile."""
    change(rust, project, recipe={"optics": 0})
    assert all(b["full"] == b["stack"] for b in rust.built(project))


@pytest.mark.parametrize("step", ["stack.stack", "stars.remove"])
def test_interruption(rust, project, step):
    """Un calcul annulé laisse le résultat précédent utilisable."""
    for optics in range(60, 70):
        before = rust.built(project)
        preview = rust.ask("POST", f"projects/{project}/preview", {"recipe": {}})[1]
        rust.call("PATCH", f"projects/{project}", {
            "rejection": "strong" if optics % 2 else "soft", "recipe": {"optics": optics}})
        rust.post(f"projects/{project}/build")
        while (job := rust.get("job"))["state"] == "running" and job["step"]["code"] != step:
            pass
        rust.post("job/cancel")
        if (state := rust.wait()["state"]) == "cancelled":
            break
        assert state == "done"  # le calcul a fini avant la demande : on recommence
    assert state == "cancelled"
    assert rust.built(project) == before
    status, data, _ = rust.ask("POST", f"projects/{project}/preview", {"recipe": {}})
    assert (status, data) == (200, preview)
    rust.run(f"projects/{project}/build")
    assert rust.built(project) != before


def test_meme_image_avec_peu_de_memoire(rust, tmp_path, monkeypatch):
    """La mémoire libre change d'un moment à l'autre sur un téléphone : l'image, jamais."""
    photos, images = witness.photos(tmp_path), []
    for mega in ("4000", "1"):
        monkeypatch.setenv("ASTROCRAFT_MEMORY_MB", mega)
        name = rust.project(f"Mémoire {mega}", photos)
        rust.run(f"projects/{name}/build")
        images.append({(b["filter"], kind): b[kind].read_bytes() for b in rust.built(name)
                       for kind in ("stack", "full", "starless")})
    assert images[0].keys() == images[1].keys() and len(images[0]) == 6
    assert [k for k in images[0] if images[0][k] != images[1][k]] == []


def test_vitesse_d_abord(rust, project):
    """Éteinte au départ. Allumée, seule la netteté est à refaire, et la recette le dit."""
    route = f"projects/{project}"
    assert rust.get("settings")["fast"] is False
    before, plain = rust.built(project), rust.ask("GET", f"{route}/recipe")[1]
    assert "fast" not in json.loads(plain)["algorithms"]
    assert rust.refused("PUT", "settings", {"fast": "x"}) == "invalid"
    assert rust.call("PUT", "settings", {"fast": True})["fast"] is True
    assert not rust.get(route)["heavy"]["ready"]
    rust.run(f"{route}/build")
    assert [b["stack"] for b in rust.built(project)] == [b["stack"] for b in before]
    assert all(a["full"] != b["full"] for a, b in zip(rust.built(project), before, strict=True))
    marked = rust.ask("GET", f"{route}/recipe")[1]
    assert json.loads(marked)["algorithms"]["fast"] is True

    def exact(note):
        opened = rust.post("recipes/open", note)
        assert opened["fast"] is (not opened["same_algorithms"])
        return opened["same_algorithms"]

    assert not exact(plain) and not exact(marked)  # ici, rien ne se refait à l'identique
    rust.call("PUT", "settings", {"fast": False})
    assert rust.get(route)["heavy"]["ready"]  # l'ancien résultat est encore là
    assert exact(plain) and not exact(marked)


def test_photos_dans_la_sauvegarde(rust):
    """Éteint d'abord : des gigaoctets de photos empêcheraient toute sauvegarde iCloud."""
    assert rust.get("settings")["backup_photos"] is False
    assert rust.refused("PUT", "settings", {"backup_photos": 1}) == "invalid"
    assert rust.call("PUT", "settings", {"backup_photos": True})["backup_photos"] is True
    rust.call("PUT", "settings", {"backup_photos": False})


def test_options_experimentales(rust):
    """Éteintes tant que l'utilisateur ne les demande pas."""
    assert rust.get("settings")["experimental"] is False
    assert rust.refused("PUT", "settings", {"experimental": "x"}) == "invalid"
    assert rust.call("PUT", "settings", {"experimental": True})["experimental"] is True
    rust.call("PUT", "settings", {"experimental": False})


def test_refus(rust, project):
    """Un code d'erreur pour chaque demande impossible, jamais un défaut du moteur."""
    route = f"projects/{project}"
    asked = [
        ("GET", "projects/rien", None, "project_not_found"),
        ("GET", f"{route}/frames/rien/image", None, "not_found"),
        ("GET", f"{route}/coverage/rien", None, "not_found"),
        ("GET", f"{route}/exports/..%2Fproject.json", None, "not_found"),
        ("PATCH", route, {"picky": "rien"}, "invalid"),
        ("POST", f"{route}/folders", {"path": "relatif"}, "folder_missing"),
        ("POST", f"{route}/export", {"formats": []}, "no_format"),
        # Un nombre qu'aucun JSON ne devrait contenir
        ("POST", f"{route}/preview", b'{"recipe": {"contrast": 1' + b"0" * 400 + b"}}", "invalid"),
        ("POST", f"{route}/preview", b'{"recipe": {"contrast": NaN}}', "invalid"),
        ("POST", "rig/goto", {"target": "M42"}, "rig_not_connected"),
        ("POST", "rig/session", {"project": "rien", "target": "M42", "plan": [{}]},
         "project_not_found")]
    assert [rust.refused(*a[:3]) for a in asked] == [a[3] for a in asked]


# --------------------------------------------------------------- pixels du capteur

def test_pixels_morts_et_autres_filtres(rust, tmp_path):
    """Ils se cherchent dans tous les filtres : une pile n'est refaite que s'ils ont changé."""
    sky, name, seen = synth.field(count=60), rust.project("Morts"), []
    for n, folder in enumerate(("Ha", "OIII", "SII")):
        for i in range(6):
            a = synth.frame(sky, synth.transform(dx=1.5 * i), seed=20 * n + i)
            a[120, 200] = 0.25  # mort partout
            if folder == "Ha":
                a[300, 400] = 0.25  # semble mort tant qu'il n'y a que ces photos
            synth.write(tmp_path / folder / f"{i}.fit", a, FILTER=folder, EXPTIME=60.0,
                        IMAGETYP="Light")
        rust.run(f"projects/{name}/folders", {"path": str(tmp_path / folder)})
        assert not rust.get(f"projects/{name}")["heavy"]["ready"]
        reused = rust.run(f"projects/{name}/build")["reused"]
        assert rust.get(f"projects/{name}")["heavy"]["ready"]
        seen.append((rust.get(f"projects/{name}/pixels")["total"]["dead"], reused))
    assert seen == [(2, []), (1, []), (1, ["Ha", "OIII"])]


COLUMN, HOT = 300, (200, 150)  # colonne morte ; pixel chaud (x, y)


def grey(data: bytes) -> np.ndarray:
    return cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_GRAYSCALE)


def test_defauts_montres_puis_refuses(rust, read, tmp_path):
    for i in range(6):
        a = synth.frame(SPARSE, synth.transform(0.4 * i, 0.0), seed=i)
        a[100:140, COLUMN] = 0
        a[HOT[1], HOT[0]] += 0.3
        light(tmp_path / f"{i}.fits", a)
    name = rust.project("Défauts", tmp_path)
    route = f"projects/{name}/pixels"
    found = rust.get(route)
    assert found["dead"][0] == {"box": [COLUMN, 100, COLUMN, 139], "count": 40, "kind": "dead"}
    assert {"box": [*HOT, *HOT], "count": 1, "kind": "hot"} in found["isolated"]
    assert found["total"]["dead"] == 40
    usual = {"dead": True, "isolated": True, "keep": []}
    assert found["choice"] == usual

    assert grey(rust.ask("GET", f"{route}/photo")[1]).shape == (500, 640)
    view = grey(rust.ask("GET", f"{route}/zoom?x={HOT[0]}&y={HOT[1]}")[1])
    side = (view.shape[1] - 12) // 2
    middle = np.s_[152:158, 152:158]
    assert view[:, :side][middle].min() > 240  # tel quel : le point chaud
    assert view[:, side + 12 :][middle].max() < 150  # corrigé
    for place in ("x=0&y=0", "x=1000000&y=1000000"):  # hors de l'image : ramené au bord
        assert rust.ask("GET", f"{route}/zoom?{place}")[0] == 200

    def value(choice):
        change(rust, name, pixels=choice)
        stack = rust.built(name)[0]["stack"]
        return read(stack)[HOT[1], HOT[0] : HOT[0] + 3].max(), stack

    # Refuser laisse le pixel dans la pile ; accepter redonne la pile d'avant
    fixed, stack = value(usual)
    assert fixed < 0.15
    for choice in ({"keep": [[*HOT, *HOT]]}, {"isolated": False}):
        kept, other = value(choice)
        assert kept > fixed + 0.02
        assert other != stack
    assert value({}) == (fixed, stack)


# --------------------------------------------------------------- traces

def test_trace_montree_puis_refusee(rust, tmp_path):
    """Cinq photos, une trace pâle (1,5 fois le bruit) dans la dernière."""
    columns = np.arange(synth.W)
    for i in range(5):
        a = synth.frame(SPARSE, synth.transform(3.0 * i, -2.0 * i), seed=i)
        if i == 4:
            for k in range(5):
                a[(60 + 0.55 * columns).astype(int) + k, columns] += 1.5 * synth.NOISE
        light(tmp_path / f"{i}.fits", a)
    name = rust.project("Trace", tmp_path)
    rust.run(f"projects/{name}/build")
    first, route = rust.built(name)[0], f"projects/{name}/trails"
    found = rust.get(route)
    [trail] = found["trails"]
    assert found["photos"][trail["photo"]]["name"] == "4.fits"
    x0, y0, x1, y1 = trail["line"]
    assert (y1 - y0) / (x1 - x0) == pytest.approx(0.55, abs=0.02)
    assert rust.ask("GET", f"{route}/{trail['photo']}/photo")[1][:2] == b"\xff\xd8"

    strip = f"{route}/{trail['photo']}/zoom?x0={x0}&y0={y0}&x1={x1}&y1={y1}"

    def seen():
        view = grey(rust.ask("GET", strip)[1])
        return [float(v[40:50].mean() - v[:25].mean()) for v in (view[:90], view[98:])]

    photo, stacked = seen()
    assert photo > 20  # la trace ressort sur la photo
    assert abs(stacked) < photo / 6  # et a disparu de la pile
    for choice in ({"keep": [[trail["photo"], *trail["line"]]]}, {"mask": False}):
        change(rust, name, trails=choice)
        assert rust.built(name)[0]["stack"] != first["stack"]
        assert seen()[1] > photo / 12
        assert len(rust.get(route)["trails"]) == 1  # toujours proposée
    change(rust, name, trails={})
    assert rust.built(name)[0] == first


def test_garder_une_trace_ne_touche_que_son_filtre(rust, project):
    photo = next(f["id"] for f in rust.get(f"projects/{project}/frames") if f["filter"] == "Ha")
    rust.call("PATCH", f"projects/{project}", {"trails": {"keep": [[photo, 0, 0, 9, 9]]}})
    ready = {f["filter"]: f["stack"] for f in rust.get(f"projects/{project}")["heavy"]["filters"]}
    assert ready == {"Ha": False, "OIII": True}


# --------------------------------------------------------------- nuages

def test_nuage_montre_puis_garde(rust, read, tmp_path):
    for i in range(6):
        light(tmp_path / f"{i}.fits", veil(i) if i == 5 else synth.frame(
            CROWD, synth.transform(3.0 * i, -2.0 * i), seed=i))
    name = rust.project("Nuage", tmp_path)

    def build(choice):
        change(rust, name, clouds=choice)
        b = rust.built(name)[0]
        return b, read(b["stack"])

    first, clean = build({})
    route = f"projects/{name}/clouds"
    [cloud] = rust.get(route)["clouds"]
    assert cloud["name"] == "5.fits"
    zones = np.array([[int(c) for c in row] for row in cloud["zones"]])
    assert zones[:, :7].mean() > 0.9  # nuage : 8 colonnes sur 24
    assert zones[:, 13:].sum() == 0
    assert cloud["veil"] == pytest.approx(0.4, abs=0.1)
    assert grey(rust.ask("GET", f"{route}/{cloud['photo']}/zoom")[1]).shape == (300, 612)

    # La pile est dans le repère de la pose de référence, choisie par le moteur
    stored = json.loads((rust.home / "projets" / name / "project.json").read_text("utf-8"))
    [shift] = [int(f["name"][0]) for f in rust.get(f"projects/{name}/frames")
               if f["id"] == stored["reference"]]
    sky = CROWD - [3 * shift, -2 * shift, 0]
    # Sans couture : le fond est le même de part et d'autre du bord, et loin de lui
    mask = synth.empty_mask(sky, clean.shape, 9)
    columns = [np.median(clean[40:-40, x : x + 30][mask[40:-40, x : x + 30]])
               for x in range(40, 580, 30)]
    assert np.ptp(columns) < 0.5 * synth.NOISE

    def flux(left, right):
        return np.median([synth.aperture(clean - columns[5], x, y, 5) / peak for x, y, peak in sky
                          if left < x < right and 50 < y < 450 and peak > 0.1])

    assert flux(50, 170) == pytest.approx(flux(300, 600), rel=0.03)
    for choice in ({"keep": [cloud["photo"]]}, {"mask": False}):
        again, dirty = build(choice)
        assert again["stack"] != first["stack"]
        assert not np.array_equal(dirty, clean)
        assert len(rust.get(route)["clouds"]) == 1  # toujours proposé
    assert build({})[0] == first


# --------------------------------------------------------------- choix absurdes

@pytest.mark.parametrize(("what", "given", "usual"), [
    *(("pixels", given, {"dead": True, "isolated": True, "keep": []}) for given in (
        {"keep": 3}, {"keep": [[1, 2]]}, {"keep": [["a", 0, 0, 0]]}, {"keep": [[-1, 0, 0, 0]]},
        {"keep": [[10**9, 0, 0, 0]]})),
    *(("trails", given, {"mask": True, "keep": []}) for given in (
        {"keep": [["a", 1, 2, 3]]}, {"keep": [[1, 1, 2, 3, 4]]}, {"keep": [["a", 1, 2, 3, 10**9]]},
        {"keep": [["a", 1, 2, 3, None]]})),
    *(("clouds", given, {"mask": True, "keep": []}) for given in (
        {"keep": "a"}, {"keep": [1, None, ["a"]]}))])
def test_choix_absurde(rust, project, what, given, usual):
    """Un choix peut venir d'une recette inconnue : seules les valeurs valides sont gardées."""
    assert rust.call("PATCH", f"projects/{project}", {what: given})[what] == usual


# --------------------------------------------------------------- photos disparues

@pytest.mark.parametrize("lost", ["dossier", "une photo"])
def test_photos_disparues(rust, tmp_path, lost):
    """Disque débranché ou fichier effacé : le dire, plutôt qu'un détail du système."""
    raw, away = tmp_path / "photos", tmp_path / "ailleurs"
    synth.lights(raw, synth.field(seed=22, count=200, **SIZE), 4, "Ha", **SIZE)
    name = rust.project("Débranché", raw)
    moved = raw if lost == "dossier" else sorted(raw.glob("*.fit*"))[2]
    moved.rename(away)
    rust.post(f"projects/{name}/build")
    job = rust.wait()
    assert job["state"] == "error"
    assert job["error"] == {"code": "photos_missing", "params": {"path": str(raw)}}

    away.rename(moved)  # rebranché
    assert rust.run(f"projects/{name}/build")["built"][0]["count"] == 4
    raw.rename(away)  # les piles sont prêtes : les photos ne servent plus
    done = change(rust, name, recipe={"optics": 30})
    assert done["reused"] == ["Ha"]


def test_reference_ecartee_puis_effacee(rust, tmp_path):
    """Écartée, elle ne fixe plus que le cadrage, déjà connu : son fichier ne manque à personne."""
    raw = tmp_path / "photos"
    synth.lights(raw, synth.field(seed=23, count=200, **SIZE), 4, "Ha", **SIZE)
    name = rust.project("Référence", raw)
    rust.run(f"projects/{name}/build")
    stored = json.loads((rust.home / "projets" / name / "project.json").read_text("utf-8"))
    frame = next(f for f in rust.get(f"projects/{name}/frames") if f["id"] == stored["reference"])
    rust.post(f"projects/{name}/frames", {"ids": [frame["id"]], "keep": False})
    rust.run(f"projects/{name}/build")
    (raw / frame["name"]).unlink()
    assert change(rust, name, rejection="strong")["built"][0]["count"] == 3
