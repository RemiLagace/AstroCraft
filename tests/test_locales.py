"""Les traductions sont complètes : mêmes clés, mêmes paramètres, rien d'utilisé qui manque."""

import json
import re
from pathlib import Path

import pytest

from astrocraft import archives, develop, quality, stacking
from astrocraft.rig import gallery

ROOT = Path(__file__).parent.parent / "astrocraft"
WEB = ROOT / "web"
LOCALES = {p.stem: json.loads(p.read_text(encoding="utf-8"))
           for p in sorted((WEB / "locales").glob("*.json"))}
ENGLISH = LOCALES["en"]
SCRIPTS = "\n".join(p.read_text(encoding="utf-8") for p in sorted((WEB / "js").rglob("*.js")))
PLURALS = {"zero", "one", "two", "few", "many", "other"}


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


def test_keys_used_by_the_interface_exist():
    # t('clé'), tn('clé', …) et les choix t(x ? 'clé.a' : 'clé.b')
    used = set(re.findall(r"\btn?\(\s*'([\w.]+)'", SCRIPTS))
    for call in re.findall(r"\btn?\(([^()'`]*\?[^()`]*)\)", SCRIPTS):
        used |= set(re.findall(r"'([\w]+\.[\w.]+)'", call))
    assert len(used) > 150
    assert not sorted(k for k in used if not exists(k))


def test_key_families_exist():
    for prefix in set(re.findall(r"\btn?\(`([\w.]+)\.\$\{", SCRIPTS)):
        assert any(k.startswith(f"{prefix}.") for k in ENGLISH), prefix


def test_server_codes_are_translated():
    params = [p for step in develop.PARAMS.values() for p in step
              if p not in ("palette", "mix", "base")]
    # Les quatre bords du cadre se règlent sur l'image, sans étiquette
    params = [p for p in params if not p.startswith("crop_")]
    families = {
        "node": [*develop.STEPS, "photos", "stack", "optics", "starless"],
        "param": [*params, "optics"],
        "starmethod": ["shape", "catalogue"],
        "palette": [*develop.PALETTES, "CUSTOM", "MONO"],
        "palette.short": [*develop.PALETTES, "CUSTOM", "MONO"],
        "style": develop.STYLES,
        "format": [*develop.FORMATS, "recipe"],
        "picky": quality.LIMITS,
        "rejection": stacking.REJECTION,
        "problem": ["damaged", "nostars", "blur", "clouds", "sky", "trail"],
        "problem.long": ["damaged", "nostars", "blur", "clouds", "sky", "trail"],
        "ignored": ["unreadable", "work", "other_format"],
        "job": ["scan", "build", "export", "archives", "gallery", "catalogue"],
        "gallery.kind": gallery.KINDS,
        "browse": ["home", "pictures", "downloads", "captures"],
        "step": ["starting", "scan.read", "scan.measure", "archive.download",
                 "archive.prepare", "stack.calibrate", "stack.stars",
                 "stack.stack", "stars.optics", "stars.remove", "stars.locate",
                 "catalogue.download", "catalogue.check", "export.render", "export.write"],
        "source": [s["id"] for s in archives.SOURCES],
        "kind": {t["kind"] for t in json.loads(
            (ROOT / "rig" / "targets.json").read_text(encoding="utf-8"))},
    }
    missing = [f"{family}.{code}" for family, codes in families.items() for code in codes
               if not exists(f"{family}.{code}")]
    explained = ("node", "param", "palette", "style", "source", "gallery.kind",
                 "starmethod")
    missing += [f"{f}.{c}.help" for f in explained for c in families[f]
                if not exists(f"{f}.{c}.help")]
    assert not missing


def test_errors_are_translated():
    source = "\n".join(p.read_text(encoding="utf-8") for p in ROOT.rglob("*.py"))
    codes = set(re.findall(r"UserError\(\s*\"(\w+)\"", source))
    codes |= set(re.findall(r"\"code\": \"(\w+)\"", source))
    codes |= set(re.findall(r"\"((?:invalid|no)_\w+|\w+_(?:failed|lost|busy))\"", source))
    codes |= {"no_mount", "no_camera", "no_focuser", "offline", "unknown"}
    codes -= {"starting", "drive"}  # étape d'une tâche, raccourci de dossier : pas des erreurs
    assert not sorted(c for c in codes if f"err.{c}" not in ENGLISH)
