"""La licence est la même partout, et l'application montre celles de tout ce qu'elle contient."""

import json
import tomllib
from pathlib import Path

ROOT = Path(__file__).parent.parent
FOLDER = ROOT / "app" / "licenses"
LIST = json.loads((FOLDER / "list.json").read_text(encoding="utf-8"))
ELSEWHERE = {"LICENSE": ROOT / "LICENSE",
             "LGPL_LICENSE.txt": ROOT / "native" / "sep" / "LGPL_LICENSE.txt"}


def test_agpl_partout():
    assert "GNU AFFERO GENERAL PUBLIC LICENSE" in (ROOT / "LICENSE").read_text(encoding="utf-8")
    found = {}
    for path in ("pyproject.toml", "native/pyproject.toml", "native/Cargo.toml", "rust/Cargo.toml"):
        data = tomllib.loads((ROOT / path).read_text(encoding="utf-8"))
        table = data.get("project") or data.get("package") or data["workspace"]["package"]
        found[path] = table["license"]
    assert set(found.values()) == {"AGPL-3.0-or-later"}, found
    assert LIST[0]["name"] == "AstroCraft" and LIST[0]["license"] == "AGPL-3.0-or-later"


def test_la_gpl_accompagne_la_lgpl():
    """La LGPL complète la GPL et demande de joindre les deux : LICENSE n'est plus la GPL."""
    text = ELSEWHERE["LGPL_LICENSE.txt"].read_text(encoding="utf-8")
    assert "GNU LESSER GENERAL PUBLIC LICENSE" in text
    assert "                    GNU GENERAL PUBLIC LICENSE\n" in text


def test_chaque_bibliotheque_rust_est_dans_la_liste():
    lock = tomllib.loads((ROOT / "rust" / "Cargo.lock").read_text(encoding="utf-8"))
    wanted = {(p["name"], p["version"]) for p in lock["package"] if "source" in p}
    missing = wanted - {(c["name"], c["version"]) for c in LIST}
    assert not missing, "relancer : python packaging/notices.py"


def test_chaque_logiciel_a_son_texte():
    assert not [c["name"] for c in LIST if not c["texts"] or not c["license"]]
    used = {t for c in LIST for t in c["texts"]}
    assert used - ELSEWHERE.keys() == {p.name for p in (FOLDER / "texts").iterdir()}
    assert {"Qt", "SEP", "Rust"} <= {c["name"] for c in LIST}
