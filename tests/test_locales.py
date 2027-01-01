"""Les traductions sont complètes : mêmes clés, mêmes paramètres, rien d'utilisé qui manque."""

import json
import re
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent
LOCALES = {p.stem: json.loads(p.read_text(encoding="utf-8"))
           for p in sorted((ROOT / "app" / "locales").glob("*.json"))}
ENGLISH = LOCALES["en"]
PLURALS = {"zero", "one", "two", "few", "many", "other"}


def sources(folder: str, *ends: str) -> str:
    """Tout le code d'un dossier, sans les tests."""
    return "\n".join(p.read_text(encoding="utf-8").split("#[cfg(test)]\nmod")[0]
                     for p in sorted((ROOT / folder).rglob("*"))
                     if p.suffix in ends and not {"target", "tests", "examples"} & set(p.parts)
                     and p.name != "tests.rs")


INTERFACE = sources("app/qml", ".qml", ".js")
ENGINE = sources("rust", ".rs")


def base(key: str) -> str:
    """Une langue peut avoir plus de formes plurielles qu'une autre."""
    stem, _, last = key.rpartition(".")
    return f"{stem}.*" if last in PLURALS and f"{stem}.other" in ENGLISH else key


def placeholders(text: str) -> set[str]:
    return set(re.findall(r"\{(\w+)\}", text))


def exists(key: str) -> bool:
    return key in ENGLISH or f"{key}.other" in ENGLISH


@pytest.mark.parametrize("code", LOCALES)
def test_same_keys(code):
    assert {base(k) for k in LOCALES[code]} == {base(k) for k in ENGLISH}


@pytest.mark.parametrize("code", LOCALES)
def test_same_placeholders(code):
    different = {}
    for key, text in LOCALES[code].items():
        reference = ENGLISH.get(key) or ENGLISH[f"{key.rpartition('.')[0]}.other"]
        if placeholders(text) != placeholders(reference):
            different[key] = text
    assert not different


@pytest.mark.parametrize("code", LOCALES)
def test_values_are_plain_text(code):
    assert all(isinstance(v, str) and v.strip() for v in LOCALES[code].values())
    assert not [k for k, v in LOCALES[code].items() if re.search(r"</?\w+", v)]
    assert not [k for k in LOCALES[code] if k.endswith(".one")
                and f"{k.rpartition('.')[0]}.other" not in LOCALES[code]]


def calls() -> list[str]:
    """Ce qui est entre les parenthèses de chaque t(...) et tn(...)."""
    found = []
    for start in re.finditer(r"\btn?\(", INTERFACE):
        depth, end = 1, start.end()
        while depth:
            depth += {"(": 1, ")": -1}.get(INTERFACE[end], 0)
            end += 1
        found.append(INTERFACE[start.end() : end - 1])
    return found


def test_keys_used_by_the_interface_exist():
    """t("clé") et t(x ? "clé.a" : "clé.b") ; t("famille." + x) demande au moins un texte."""
    keys, families, endings = set(), set(), set()
    for call in calls():
        for text, more in re.findall(r'"([\w.]+)"(\s*\+)?', call):
            if more or text.endswith("."):
                families.add(text)
            elif text.startswith("."):  # t(topic + ".help")
                endings.add(text)
            elif "." in text:
                keys.add(text)
    assert len(keys) > 300 and len(families) > 25
    assert not sorted(k for k in keys if not exists(k))
    assert not sorted(f for f in families if not any(k.startswith(f) for k in ENGLISH))
    assert not sorted(e for e in endings if not any(k.endswith(e) for k in ENGLISH))
    labels = set(re.findall(r'\blabel\("([\w.]+)"', INTERFACE))
    assert labels
    assert not sorted(f for f in labels if not any(k.startswith(f"{f}.") for k in ENGLISH))


def listed(name: str) -> list[str]:
    """Premiers mots d'une liste constante du moteur : `const NAME: ... = [("mot", ...), ...]`."""
    text = re.search(rf"\bconst {name}: [^=]*=\s*(\[.*?\]);", ENGINE, re.S)[1]
    return re.findall(r'\(\s*"([\w.]+)"', text) or re.findall(r'"([\w.]+)"', text)


def test_engine_codes_are_translated(rust, tools):
    about = tools.value("describe")
    # Les quatre bords du cadre se règlent sur l'image, sans étiquette
    params = [p for step in about["steps"] for p in step["params"] if not p.startswith("crop_")]
    palettes = tools.value("available_palettes", filters=[
        "SII", "Ha", "OIII", "L", "R", "G", "B", "RGB"])
    problems = re.findall(r'\badd\(.*, "(\w+)"\)', ENGINE)
    steps = re.findall(r'"((?:scan|archive|catalogue|stack|stars|develop|export)\.[a-z]+)"', ENGINE)
    families = {
        "node": ["photos", *listed("HEAVY"), *(s["id"] for s in about["steps"])],
        "param": [*params, "optics"],
        "starmethod": ["shape", "catalogue"],
        "palette": palettes,
        "palette.short": palettes,
        "style": about["styles"],
        "format": [*listed("FORMATS"), "recipe"],
        "picky": ["tolerant", "normal", "strict"],
        "rejection": ["soft", "normal", "strong"],
        "problem": problems,
        "problem.long": problems,
        "ignored": ["unreadable", "work", "other_format"],
        "job": re.findall(r'jobs\.start\("(\w+)"', ENGINE),
        "gallery.kind": listed("KINDS"),
        "browse": ["home", "pictures", "downloads", "captures"],
        "step": ["starting", *steps],
        "source": [s["id"] for s in rust.get("archives/sources")["sources"]],
        "kind": {t["kind"] for t in rust.get("targets")},
    }
    assert min(len(codes) for codes in families.values()) >= 2
    assert {len(families[k]) for k in ("palette", "problem", "job", "format")} == {17, 6, 7}
    missing = [f"{family}.{code}" for family, codes in families.items() for code in codes
               if not exists(f"{family}.{code}")]
    explained = ("node", "param", "palette", "style", "source", "gallery.kind", "starmethod")
    missing += [f"{f}.{c}.help" for f in explained for c in families[f]
                if not exists(f"{f}.{c}.help")]
    assert not missing


def test_errors_are_translated():
    codes = set(re.findall(r'Error::(?:user|with)\(\s*"(\w+)"', ENGINE))
    codes |= set(re.findall(r'"((?:invalid|no)_\w+|\w+_(?:failed|lost|busy))"', ENGINE))
    codes |= {"unexpected", "stop_unconfirmed", "offline", "unknown"}
    assert len(codes) > 60
    assert not sorted(c for c in codes if f"err.{c}" not in ENGLISH)


def test_french_quotes_do_not_break():
    """Une espace ordinaire laisserait un guillemet seul au bout d'une ligne."""
    texts = json.dumps(LOCALES["fr"], ensure_ascii=False)
    assert not re.findall(r".{0,20}(?:« | »).{0,20}", texts)
