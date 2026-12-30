"""« Embellir » par le moteur Rust : l'aperçu, la loupe et l'export montrent la même image."""

import cv2
import numpy as np
import pytest
import synth
from rusttools import Tools

FILTERS = ["Ha", "OIII", "SII", "L", "R", "G", "B", "RGB"]
W, H = 900, 700
STEPS = ["crop", "gradient", "palette", "light", "denoise", "detail", "colour", "tone", "stars"]
CAN_SKIP = ["gradient", "denoise", "detail", "colour", "tone", "stars"]
NARROW = ["SHO", "GOLD", "FORAXX", "BLUEGOLD", "HSO", "HOS", "OHS", "NATURAL", "HOO"]
BROAD = ["HALRGB", "LRGB", "HARGB", "RGB3"]
PALETTES = [*NARROW, *BROAD, "RGB", "DUO", "MONO"]


def stacks(folder, names, width, height, count) -> dict[str, dict]:
    """Piles synthétiques, sans passer par l'empilement."""
    sky = synth.field(seed=31, count=count, width=width, height=height)
    light = synth.add_stars(np.zeros((height, width)), sky)
    cloud, xx = synth.nebula(width, height, 0.12), np.arange(width)
    out = {}
    for name in names:
        i = FILTERS.index(name)
        planes = 3 if name == "RGB" else 1
        base = (0.03 + 0.01 * xx / width + cloud * (0.4 + 0.1 * i)
                + np.random.default_rng(i).normal(0, synth.NOISE, (planes, height, width)))
        entry = {"filter": name, "count": 4, "exposure": 480, "margin": 8}
        for kind, data in (("starless", base), ("full", base + light), ("stack", base + light)):
            entry[kind] = f"{kind}-{name}.fit"
            synth.write(folder / entry[kind], data if planes == 3 else data[0], floating=True)
        out[name] = entry
    return out


class Look:
    """Un projet empilé, ouvert à l'étape « Embellir ». Images : (h, w, 3), de 0 à 1."""

    def __init__(self, tools: Tools, folder, built):
        self.tools = tools
        about = tools.value("open", built=list(built), folder=str(folder))
        self.id, self.scale = about["id"], about["scale"]
        self.names = [b["filter"] for b in built]

    def ask(self, what, recipe, **more):
        value, images = self.tools.run(what, id=self.id, recipe=recipe, **more)
        return value, images[0].transpose(1, 2, 0) if images else None

    def preview(self, recipe, view=None):
        info, image = self.ask("preview", recipe, view=view)
        return image, info

    def loupe(self, recipe, x=0.5, y=0.5, width=10**6, height=10**6, view=None):
        return self.ask("loupe", recipe, x=x, y=y, width=width, height=height, view=view)[1]

    def full(self, recipe):
        return self.ask("full", recipe)[1]

    def recipe(self, raw):
        return self.ask("recipe", raw)[0]


@pytest.fixture(scope="module")
def look(tools, tmp_path_factory):
    """Ouvre des piles : `look("Ha", "OIII")`. `size` : normale, demi (aperçu réduit de moitié),
    longue (aperçu cinq fois plus petit)."""
    sizes = {"normale": (FILTERS, W, H, 250), "demi": (["Ha", "OIII"], 1800, 1400, 800),
             "longue": (["Ha", "OIII"], 6500, 420, 1100)}
    made, opened = {}, []

    def start(*names, size="normale"):
        if size not in made:
            folder = tmp_path_factory.mktemp(size)
            made[size] = folder, stacks(folder, *sizes[size])
        folder, built = made[size]
        opened.append(Look(tools, folder, [built[n] for n in names]))
        return opened[-1]

    yield start
    for one in opened:
        tools.run("close", id=one.id)


def shrunk(image, like) -> np.ndarray:
    return cv2.resize(image, like.shape[1::-1], interpolation=cv2.INTER_AREA)


# --------------------------------------------------------------- même image partout

def test_seul_le_necessaire_est_recalcule(look):
    """Changer le contraste ne recalcule que le contraste et les étoiles."""
    dev = look("Ha", "OIII")
    assert dev.preview({})[1]["computed"] == STEPS
    assert dev.preview({"contrast": 80})[1]["computed"] == ["tone", "stars"]
    assert dev.preview({"contrast": 80})[1]["computed"] == []
    assert dev.preview({})[1]["computed"] == []


def test_apercu_fidele_a_l_export(look):
    """L'aperçu ressemble à l'export réduit à la même échelle."""
    dev = look("Ha", "OIII", size="demi")
    assert dev.scale == 2
    preview, _ = dev.preview({})
    small = shrunk(dev.full({}), preview)
    difference = np.abs(small - preview)
    assert difference.mean() < 0.02
    assert np.percentile(difference, 99) < 0.10
    assert np.abs(small.mean(axis=(0, 1)) - preview.mean(axis=(0, 1))).max() < 0.01


def test_petites_etoiles_pas_plus_blanches_dans_l_apercu(look):
    """Une étoile plus petite qu'un pixel d'aperçu doit y garder l'éclat qu'elle a à l'export."""
    dev = look("Ha", "OIII", size="longue")
    assert dev.scale == 5
    preview, _ = dev.preview({})
    small = shrunk(dev.full({}), preview)
    # Les pixels à étoiles : ceux que l'image sans étoiles n'éclaire pas autant
    where = (small - dev.preview({"stars": 0})[0]).mean(axis=2) > 0.05
    assert where.sum() > 100
    extra = (preview - small)[where]
    assert abs(extra.mean()) < 0.02
    assert np.abs(extra).mean() < 0.04


@pytest.mark.parametrize("palette", ["HOO", "MONO"])
@pytest.mark.parametrize("view", ["stack", "optics"])
def test_etapes_lourdes_fideles_a_la_loupe(look, view, palette):
    """Pile brute et netteté optique : pas d'étoiles plus blanches que dans la loupe 1:1."""
    dev = look("Ha", "OIII", size="longue")
    preview, _ = dev.preview({"palette": palette}, view)
    small = shrunk(dev.loupe({"palette": palette}, view=view), preview)
    y = small.mean(axis=2)
    where = y > np.median(y) + 0.1
    assert where.sum() > 100
    extra = np.abs(preview - small)[where]
    assert extra.mean() < 0.005
    assert np.percentile(extra, 95) < 0.03


@pytest.mark.parametrize("view", ["stack", "optics"])
def test_etapes_lourdes_sans_etoile_trouee(tools, tmp_path, view):
    """Une étoile bien plus vive que la nébuleuse reste pleine : ni centre ni anneau noir."""
    sky = 0.03 + synth.nebula(400, 300, 0.05) + np.random.default_rng(1).normal(
        0, synth.NOISE, (300, 400))
    full = synth.add_stars(sky.copy(), np.array([[200.0, 150.0, 8.0]]), fwhm=6)
    for kind, data in (("starless", sky), ("full", full), ("stack", full)):
        synth.write(tmp_path / f"{kind}.fit", data, floating=True)
    dev = Look(tools, tmp_path, [{"filter": "Ha", "margin": 4, "starless": "starless.fit",
                                  "full": "full.fit", "stack": "stack.fit"}])
    recipe = {"palette": "MONO", "autocrop": 0}
    for image in (dev.preview(recipe, view)[0], dev.loupe(recipe, view=view)):
        assert image.shape == (292, 392, 3)  # quatre pixels de marge
        profile = image.mean(axis=2)[146, 196:210]
        assert profile[0] > 0.95
        assert np.diff(profile).max() < 0.05  # l'éclat ne remonte jamais en s'éloignant


def test_loupe_egale_export(look):
    """La loupe 1:1 montre exactement la zone correspondante de l'export."""
    dev = look("Ha", "OIII", size="demi")
    full, loupe = dev.full({}), dev.loupe({}, width=300, height=200)
    y, x = full.shape[0] // 2 - 100, full.shape[1] // 2 - 150
    difference = np.abs(full[y : y + 200, x : x + 300] - loupe)
    assert difference.max() < 0.01
    assert difference.mean() < 0.002  # la loupe arrondit à 1/255


# --------------------------------------------------------------- cadrage et rotation

def test_tourner_ou_recadrer_ne_recalcule_rien(look):
    """L'angle et le cadre n'agissent qu'à la sortie."""
    dev = look("Ha", "OIII")
    dev.preview({})
    for change in ({"angle": 13}, {"angle": 90}, {"mirror": 1},
                   {"crop_left": 10, "crop_bottom": 20}):
        assert dev.preview(change)[1]["computed"] == [], change


@pytest.mark.parametrize("angle", [90, 180, -180, -90, 270])
def test_quarts_de_tour_exacts(look, angle):
    """Un quart de tour ne rééchantillonne aucun pixel (270 équivaut à -90)."""
    dev = look("Ha", "OIII")
    np.testing.assert_array_equal(dev.full({"angle": angle}),
                                  np.rot90(dev.full({}), -round(angle / 90)))


@pytest.mark.parametrize("angle", [0, 90, 180])
def test_miroir_exact(look, angle):
    """Le miroir inverse la gauche et la droite avant la rotation, sans toucher aux pixels."""
    dev = look("Ha", "OIII")
    np.testing.assert_array_equal(dev.full({"mirror": 1, "angle": angle}),
                                  np.rot90(dev.full({})[:, ::-1], -(angle // 90)))


@pytest.mark.parametrize("angle", [-137, -90, -45, -3.5, 0.2, 17, 45, 89, 91, 179])
def test_angle_libre_sans_coin_vide(look, angle):
    """Le cadre tourné reste entièrement dans la zone utile."""
    info = look("Ha", "OIII").preview({"angle": angle, "autocrop": 0})[1]
    a, b, c, d, e, f, _ = info["place"]  # part du cadre -> part de l'image d'origine
    corners = np.array([[(a * x + b * y + c) * W, (d * x + e * y + f) * H]
                        for x in (0, 1) for y in (0, 1)])
    margin = 8 - 0.01
    assert corners.min() >= margin
    assert corners[:, 0].max() <= W - margin and corners[:, 1].max() <= H - margin
    width, height = info["size"]
    assert width * height > 0.3 * (W - 16) * (H - 16)


def test_recadrage_manuel(look):
    """Recadrer retire les pourcentages demandés, sans décaler le reste."""
    dev = look("Ha", "OIII")
    whole, part = dev.full({}), dev.full({"crop_left": 10, "crop_right": 20, "crop_top": 5})
    h, w = whole.shape[:2]
    left, right, top = round(w * 0.10), round(w * 0.20), round(h * 0.05)
    assert part.shape == (h - top, w - left - right, 3)
    assert np.abs(part - whole[top:, left : w - right]).max() < 0.005


@pytest.mark.parametrize("recipe", [
    {"angle": 17, "crop_left": 10, "crop_top": 5}, {"angle": 90, "crop_right": 15},
    {"angle": -101.5}, {"mirror": 1, "angle": 17, "crop_left": 10}],
    ids=["libre", "quart", "grand_angle", "miroir"])
def test_loupe_et_apercu_tournes_egalent_l_export(look, recipe):
    """Tournés et recadrés, la loupe et l'aperçu montrent la même zone que l'export."""
    dev = look("Ha", "OIII", size="demi")
    full, loupe = dev.full(recipe), dev.loupe(recipe, 0.4, 0.6, 240, 160)
    h, w = full.shape[:2]
    x, y = int(np.clip(0.4 * w - 120, 0, w - 240)), int(np.clip(0.6 * h - 80, 0, h - 160))
    difference = np.abs(full[y : y + 160, x : x + 240] - loupe)
    assert difference.max() < 0.01
    assert difference.mean() < 0.002
    preview, _ = dev.preview(recipe)
    assert preview.shape[:2] == pytest.approx((h / 2, w / 2), abs=1)
    assert np.abs(shrunk(full, preview) - preview).mean() < 0.02


def test_miroir_incline(look):
    """Retourner l'image telle qu'on la voit : angle opposé, marges échangées."""
    dev = look("Ha", "OIII")
    flipped = dev.full({"mirror": 1, "angle": 17, "crop_left": 10})
    plain = dev.full({"angle": -17, "crop_right": 10})
    assert np.abs(plain[:, ::-1] - flipped).mean() < 0.005


@pytest.mark.parametrize("recipe", [
    {}, {"angle": 90}, {"angle": 12.3, "crop_left": 10, "crop_top": 7.35},
    {"crop_right": 33.33, "crop_bottom": 45, "autocrop": 0}])
def test_taille_annoncee(look, recipe):
    """La taille annoncée est celle du fichier exporté."""
    dev = look("Ha", "OIII")
    width, height = dev.preview(recipe)[1]["size"]
    assert dev.full(recipe).shape == (height, width, 3)


# --------------------------------------------------------------- palettes et réglages

def of(palette) -> list[str]:
    """Des piles qui permettent cette palette."""
    return ["RGB"] if palette in ("RGB", "DUO") else FILTERS[:-1]


@pytest.mark.parametrize("palette", PALETTES)
def test_melange_part_de_la_palette(look, tools, palette):
    """« Mon mélange » commence par la même image ; un petit écart la change peu."""
    dev = look(*of(palette))
    assert palette in tools.value("available_palettes", filters=dev.names)
    named, _ = dev.preview({"palette": palette})
    assert named.std() > 0.01
    names = ["RGB.r", "RGB.g", "RGB.b"] if dev.names == ["RGB"] else dev.names
    mix = tools.value("palette_mix", palette=palette, names=names)
    assert set(mix) == set(names)
    base = {"palette": "CUSTOM", "base": palette if palette != "MONO" else None}
    same, _ = dev.preview({**base, "mix": mix})
    np.testing.assert_array_equal(same, named)
    first = next(n for n in names if any(mix[n]))
    moved = {**mix, first: [mix[first][0] - 0.1, *mix[first][1:]]}
    difference = np.abs(dev.preview({**base, "mix": moved})[0] - same)
    assert difference.max() > 0.002 and difference.mean() < 0.06


@pytest.mark.parametrize("colour", [0, 1, 2], ids=["rouge", "vert", "bleu"])
def test_chaque_couleur_a_sa_place(look, colour):
    """Une pile mise dans une seule couleur n'éclaire que celle-là, partout."""
    dev, mix = look("Ha"), [0, 0, 0]
    mix[colour] = 1
    recipe = {"palette": "CUSTOM", "mix": {"Ha": mix}, "degreen": 0}
    for image in (dev.preview(recipe)[0], dev.loupe(recipe), dev.full(recipe)):
        mean = image.mean(axis=(0, 1))
        assert mean[colour] > 5 * np.delete(mean, colour).max()


def test_base_absente_du_projet(look, tools):
    dev = look("Ha", "OIII")
    absent = dev.recipe({"palette": "CUSTOM", "base": "SHO", "mix": {"Ha": [1, 0, 0]}})
    assert absent["base"] is None
    kept = dev.recipe({"palette": "CUSTOM", "base": "HOO", "mix": {"Ha": [0.9, 0.2, 0]}})
    assert kept["mix"] == {"Ha": [0.9, 0.2, 0], "OIII": [0, 0.8, 1]}
    assert dev.recipe({"palette": "HOO", "base": "HOO"})["base"] is None
    assert tools.value("sanitize", recipe={"base": ["x"]})["base"] is None


@pytest.mark.parametrize(("names", "red", "blue"), [
    (["F435W", "F160W", "F814W"], "F160W", "F435W"),
    (["F770W", "F1280W", "F182M", "F444W"], "F1280W", "F182M"),
    (["B", "L", "G", "R"], "R", "B"), (["Ha", "OIII"], "Ha", "OIII")])
def test_melange_de_depart(tools, names, red, blue):
    """Du bleu au rouge dans l'ordre des longueurs d'onde, même pour Hubble et Webb."""
    mix = tools.value("start_mix", names=names)
    assert mix[red][0] == max(v[0] for v in mix.values())
    assert mix[blue][2] == max(v[2] for v in mix.values())
    assert np.allclose(np.sum(list(mix.values()), axis=0), 1, atol=0.02)


def test_un_seul_filtre_reste_en_noir_et_blanc(tools):
    assert tools.value("available_palettes", filters=["R"])[0] == "MONO"
    assert tools.value("available_palettes", filters=["RGB"])[0] != "MONO"


def test_styles_et_etapes(look, tools):
    """Chaque style donne une image différente ; chaque étape peut aussi être sautée."""
    about = tools.value("describe")
    assert [s["id"] for s in about["steps"]] == STEPS
    assert [s["id"] for s in about["steps"] if s["can_skip"]] == CAN_SKIP
    dev, seen = look("Ha", "OIII"), []
    for style in about["styles"].values():
        seen.append(dev.preview(style)[0])
        off = dev.preview({**style, "off": CAN_SKIP})[0]
        assert off.std() > 0.01 and np.abs(off - seen[-1]).mean() > 0.002
    assert len(seen) == 4
    assert all(np.abs(a - b).mean() > 0.002 for i, a in enumerate(seen) for b in seen[:i])


def test_saturation_seulement_dans_mon_melange(look):
    """Sans effet ailleurs, et seules les étapes d'après sont refaites."""
    dev = look("Ha", "OIII")
    assert dev.recipe({"palette": "HOO", "vivid": {"red": 50}})["vivid"] == {}
    dev.preview({"palette": "CUSTOM"})
    done = dev.preview({"palette": "CUSTOM", "vivid": {"red": 50}})[1]["computed"]
    assert done == ["colour", "tone", "stars"]


@pytest.fixture(scope="module")
def limits(tools) -> dict[str, list]:
    return {k: v for s in tools.value("describe")["steps"] for k, v in s["params"].items()}


@pytest.mark.parametrize("bad", [
    None, "abc", "nan", "inf", -1e30, 1e300, [1], {"a": 1}, True], ids=str)
def test_reglage_absurde(look, tools, limits, bad):
    """N'importe quelle valeur devient un réglage valide et rendable."""
    raw = {"off": bad, "zones": bad, "mix": bad, "vivid": bad, "base": bad, "optics": bad,
           "inconnu": bad, **dict.fromkeys(limits, bad)}
    clean = tools.value("sanitize", recipe=raw)
    for key, (low, high, usual) in limits.items():
        assert low <= clean[key] <= high, key
        if bad is None or isinstance(bad, (str, list, dict)) and bad != "inf":
            assert clean[key] == usual, key
    assert 0 <= clean["optics"] <= 100 and clean["off"] == [] and "inconnu" not in clean
    assert look("Ha", "OIII").preview(raw)[0].std() > 0


def test_champs_nettoyes(tools):
    clean = tools.value("sanitize", recipe={
        "off": [None, 3, "crop", "tone"], "palette": "BEAUCOUP_TROP_LONGUE",
        "zones": [[0.5, 0.4, 0.2], [2, 0, 1], "a", [0.1, None, 1]],
        "mix": {"Ha": [1, 0, -9]}, "vivid": {"blue": 500, "red": "x", "pink": 5}})
    assert clean["off"] == ["tone"] and clean["zones"] == [[0.5, 0.4, 0.2]]
    assert clean["mix"] == {"Ha": [1, 0, -4]} and clean["vivid"] == {"blue": 100}
    assert clean["palette"] is None or len(clean["palette"]) <= 12


# --------------------------------------------------------------- fond du ciel

def test_cercles_dans_la_recette(look):
    dev = look("Ha")
    dev.preview({"gradient": 4, "zones": [[0.5, 0.5, 0.2]]})
    moved = dev.preview({"gradient": 4, "zones": [[0.4, 0.5, 0.2]]})[1]
    assert moved["computed"][0] == "gradient"
    dev.preview({"gradient": 1})
    unused = dev.preview({"gradient": 1, "zones": [[0.4, 0.5, 0.2]]})[1]
    assert unused["computed"] == []  # sans effet hors du mode sur mesure
    # Le milieu de l'aperçu est le milieu de la zone utile, même tourné
    for angle in (0, 90, 30):
        a, b, c, d, e, f, wide = dev.preview({"angle": angle, "autocrop": 0})[1]["place"]
        assert (a + b) / 2 + c == pytest.approx(0.5, abs=0.01)
        assert (d + e) / 2 + f == pytest.approx(0.5, abs=0.01)
        assert wide >= 1


def test_auto_dans_la_recette(look, tools):
    dev = look("Ha", "OIII")
    auto = dev.preview({"gradient": 5})[1]["auto"]
    assert auto["doubt"] in (False, True)
    zones = [auto["circle"]]
    assert tools.value("sanitize", recipe={"zones": zones})["zones"] == zones
    for other in ({"gradient": 1}, {"gradient": 5, "off": ["gradient"]}):
        assert dev.preview(other)[1]["auto"] is None
    dev.preview({"gradient": 5})
    assert dev.preview({"gradient": 5, "zones": [[0.1, 0.1, 0.1]]})[1]["computed"] == []


@pytest.mark.parametrize("level", [1, 4, 5])
def test_lueur_enlevee(look, level):
    """La vue montre la lueur seule, sans nébuleuse ni grain, avec l'éclat du ciel comme repère."""
    dev = look("Ha", "OIII", size="demi")
    recipe = {"gradient": level, "zones": [[0.5, 0.5, 0.25]]}
    dev.preview(recipe)
    image, info = dev.preview(recipe, "glow")
    assert info["computed"] == []  # rien de ce qui est déjà fait n'est refait
    assert image.min() == pytest.approx(0.05 + 0.22 / 2, abs=0.02)  # ciel à « clarté » 50
    across = image.mean(axis=(0, 2))  # la lueur de ces piles monte vers la droite
    assert across[-1] > across[0] + 0.02
    assert np.abs(np.diff(image, axis=1)).max() < 0.01
    # À la loupe, tout a la même couleur qu'en réduit
    zoom = dev.loupe(recipe, view="glow")
    assert np.abs(shrunk(zoom, image) - image).max() < 0.01


@pytest.mark.parametrize("recipe", [{"gradient": 0}, {"gradient": 3, "off": ["gradient"]}])
def test_aucune_lueur_enlevee(look, recipe):
    image, _ = look("Ha", "OIII").preview(recipe, "glow")
    assert np.ptp(image) == 0


def core(folder, light) -> list[dict]:
    """Un objet au cœur `light` fois plus vif que son halo, et une étoile saturée loin de lui."""
    yy, xx = np.mgrid[:H, :W]
    far = (xx - 300) ** 2 + (yy - 350) ** 2
    noise = np.random.default_rng(3).normal(0, synth.NOISE, (H, W))
    sky = 0.03 + noise + 0.02 * np.exp(-far / 20000) * (1 + light * np.exp(-far / 1500))
    star = np.exp(-((xx - 700) ** 2 + (yy - 150) ** 2) / 300)
    for kind, data in (("starless", sky), ("full", sky + star), ("stack", sky + star)):
        synth.write(folder / f"{kind}.fit", data, floating=True)
    return [{"filter": "Ha", "count": 4, "exposure": 480, "margin": 8, "stack": "stack.fit",
             "full": "full.fit", "starless": "starless.fit"}]


@pytest.fixture
def bright(tools, tmp_path):
    dev = Look(tools, tmp_path, core(tmp_path, 60))
    yield dev
    tools.run("close", id=dev.id)


STRONG = {"brightness": 60, "contrast": 90, "autocrop": 0}


def test_coeur_tout_blanc_signale(bright):
    assert bright.ask("burnt", STRONG)[0] == ["light", "core"]  # le protéger d'abord
    assert bright.ask("burnt", {**STRONG, "core": 50})[0] in (None, ["light", "core"])
    assert bright.ask("burnt", {**STRONG, "contrast": 0, "brightness": 0})[0] is None
    faded = bright.ask("burnt", {**STRONG, "core": 95, "contrast": 100, "brightness": 100})[0]
    assert faded is None or faded[1] != "core"  # déjà à fond : un autre réglage, ou plus rien
    # Le cœur coupé par le cadre ne gêne plus
    assert bright.ask("burnt", {**STRONG, "crop_left": 45})[0] is None


def test_objet_pale_ou_etoile_saturee_sans_alerte(tools, tmp_path):
    dev = Look(tools, tmp_path, core(tmp_path, 0))
    assert dev.preview({**STRONG, "stars": 100})[0].max() > 0.99  # l'étoile, elle, est bien blanche
    assert dev.ask("burnt", STRONG)[0] is None
    tools.run("close", id=dev.id)


def test_vue_des_zones_toutes_blanches(bright):
    """L'orange couvre le cœur, jamais l'étoile, en réduit comme à la loupe."""
    for image in (bright.preview(STRONG, "burnt")[0], bright.loupe(STRONG, view="burnt")):
        orange = (image[..., 0] > 0.9) & (image[..., 2] < 0.1)
        dy, dx = (H - image.shape[0]) // 2, (W - image.shape[1]) // 2
        assert orange[350 - dy, 300 - dx] and not orange[150 - dy, 700 - dx]
        assert 100 < orange.sum() < 0.05 * orange.size
        grey = image[~orange]
        assert np.abs(grey - grey.mean(axis=1, keepdims=True)).max() < 0.02
    assert bright.preview({**STRONG, "brightness": 0, "contrast": 0}, "burnt")[1]["computed"]


def test_histogramme_et_vue_disent_la_meme_chose(bright):
    """Les deux dernières barres comptent les pixels montrés en orange ; l'étoile n'y est pas."""
    image, info = bright.preview(STRONG, "burnt")
    bars = info["histogram"]
    orange = (image[..., 0] > 0.9) & (image[..., 2] < 0.1)
    assert len(bars) == 64 and sum(bars) == orange.size
    assert sum(bars[-2:]) == pytest.approx(orange.sum(), abs=3)
    assert bright.preview(STRONG)[1]["histogram"] == bars
    assert sum(bright.preview({**STRONG, "contrast": 0, "brightness": 0})[1]["histogram"][-2:]) == 0
    assert bright.preview(STRONG, "glow")[1]["histogram"] == []


def test_proteger_le_coeur(bright):
    """Moins de blanc, le cœur reste le plus clair ; le ciel et l'étoile ne changent pas."""
    recipe = {**STRONG, "stars": 100, "contrast": 35, "detail": 0, "denoise": 0}
    made = [bright.preview({**recipe, "core": c}) for c in (0, 50, 100)]
    whites = [sum(info["histogram"][-2:]) for _, info in made]
    assert whites[0] > 2 * whites[1] > 0 and whites[2] < whites[1]
    images = [image.mean(axis=2) for image, _ in made]
    h, w = images[0].shape
    y, x = 350 - (H - h) // 2, 300 - (W - w) // 2
    for image in images:
        row = cv2.GaussianBlur(image, (0, 0), 3)[y, x : x + 90]
        assert np.diff(row).max() < 0.004  # toujours plus sombre vers le bord : ni anneau ni tache
    yy, xx = np.mgrid[:h, :w]
    away = np.hypot(yy - y, xx - x) > 200
    assert np.array_equal(images[0][away], images[2][away])


def test_proteger_un_objet_pale_ne_change_rien(tools, tmp_path):
    dev = Look(tools, tmp_path, core(tmp_path, 0))
    assert np.array_equal(dev.preview({"core": 0})[0], dev.preview({"core": 100})[0])
    tools.run("close", id=dev.id)


def test_coeur_protege_fidele_a_l_export(tools, tmp_path):
    """Plusieurs tuiles et un aperçu réduit : les nuages ressortent, sans couture."""
    yy, xx = np.mgrid[:1500, :1900]
    far = (xx - 1020) ** 2 + (yy - 1020) ** 2  # au coin commun de quatre tuiles
    cloud = 1 + 0.3 * np.sin(xx / 21) * np.sin(yy / 17)
    noise = np.random.default_rng(5).normal(0, synth.NOISE, yy.shape)
    sky = 0.03 + noise + 1.2 * cloud * np.exp(-far / 9000)
    built = {"filter": "Ha", "count": 4, "exposure": 480, "margin": 0}
    for key in ("stack", "full", "starless"):
        built[key] = f"{key}.fit"
        synth.write(tmp_path / built[key], sky, floating=True)
    dev = Look(tools, tmp_path, [built])
    recipe = {"core": 100, "autocrop": 0, "contrast": 35}
    full, (preview, _) = dev.full(recipe), dev.preview(recipe)
    assert np.abs(shrunk(full, preview) - preview).mean() < 0.01
    loupe = dev.loupe(recipe, x=1020 / 1900, y=1020 / 1500, width=600, height=600)
    assert np.abs(full[720:1320, 720:1320] - loupe).max() < 0.004  # arrondie à 1/255
    middle = [a[960:1080, 960:1080].mean(axis=2) for a in (dev.full({**recipe, "core": 0}), full)]
    relief = [(a - cv2.GaussianBlur(a, (0, 0), 25)).std() for a in middle]
    assert relief[1] > 1.5 * relief[0], relief
    tools.run("close", id=dev.id)


def test_pas_de_points_sombres_dans_un_ciel_lisse(tools, tmp_path):
    """Un grain plus fort que les autres ne reste pas seul ; un filament fin, lui, reste."""
    yy, xx = np.mgrid[:700, :900]
    thread = 0.0022 * np.exp(-((yy - 350 - 12 * np.sin(xx / 60)) ** 2) / 4.5)
    sky = 0.03 + thread + np.random.default_rng(8).normal(0, 4e-4, yy.shape)
    spots = [(40 + 70 * i, 460 + 50 * j) for i in range(12) for j in range(4)]  # très faibles
    for x, y in spots:
        sky += 0.0014 * np.exp(-((xx - x) ** 2 + (yy - y) ** 2) / 2)
    built = {"filter": "Ha", "count": 4, "exposure": 480, "margin": 0}
    for key in ("stack", "full", "starless"):
        built[key] = f"{key}.fit"
        synth.write(tmp_path / built[key], sky, floating=True)
    dev = Look(tools, tmp_path, [built])
    raw, done = (dev.full({"autocrop": 0, "gradient": 0, "off": off}).mean(axis=2)
                 for off in (["denoise", "detail", "tone"], []))
    calm = done[20:280, 20:880]
    gap = calm - cv2.medianBlur(calm.astype(np.float32), 5)
    assert (gap < -8 / 255).sum() < 100  # 1800 quand chaque grain est jugé seul
    assert (gap > 8 / 255).sum() < 400
    seen = [done[y - 1 : y + 2, x - 1 : x + 2].max()
            - np.median(done[y - 9 : y + 10, x - 9 : x + 10]) > 12 / 255 for x, y in spots]
    assert np.mean(seen) > 0.8
    line = [np.median([a[350 + round(12 * np.sin(x / 60)), x] - np.median(a[:280, x])
                       for x in range(50, 850)]) for a in (raw, done)]
    assert line[1] > 0.85 * line[0]
    tools.run("close", id=dev.id)


def test_etoile_vue_dans_une_seule_couleur(tools, tmp_path):
    """Trop faible, elle devient grise, sans disparaître ; une vraie étoile rouge le reste."""
    yy, xx = np.mgrid[:500, :600]
    sky = 0.03 + np.random.default_rng(4).normal(0, 4e-4, (3, 500, 600))

    def spot(x, y, light):
        return light * np.exp(-((xx - x) ** 2 + (yy - y) ** 2) / 2.5)

    full = sky.copy()
    lonely = [(60 + 60 * i, 80 + 60 * i % 180, i % 3) for i in range(9)]
    for x, y, colour in lonely:
        full[colour] += spot(x, y, 0.0036)
    for colour, light in enumerate((0.040, 0.012, 0.006)):
        full[colour] += spot(300, 400, light)
    built = {"filter": "RGB", "count": 4, "exposure": 480, "margin": 0}
    for key, data in (("stack", full), ("full", full), ("starless", sky)):
        built[key] = f"{key}.fit"
        synth.write(tmp_path / built[key], data, floating=True)
    dev = Look(tools, tmp_path, [built])
    recipe = {"palette": "RGB", "autocrop": 0, "gradient": 0, "stars": 100}
    for image in (dev.full(recipe), dev.loupe(recipe), dev.preview(recipe)[0]):
        assert image.shape[:2] == (500, 600)
        around = np.median(image, axis=(0, 1))
        for x, y, _ in lonely:
            point = image[y, x] - around
            assert np.ptp(point) < 0.12 and point.mean() > 0.04, (x, y, point)
        assert np.ptp(image[398:403, 297:304].reshape(-1, 3), axis=1).max() > 0.12
    tools.run("close", id=dev.id)
