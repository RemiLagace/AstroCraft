"""Un calcul qui touche à l'image ne se sert jamais des fonctions mathématiques du système.

Chaque système arrondit leur dernier chiffre à sa façon : avec les mêmes photos, Linux ne donnait
pas la même pile que Windows, macOS et Android.
"""

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent
# Méthodes de f32 et f64 qui appellent la bibliothèque du système ; `sqrt`, non. `powi` aussi sous
# Windows, sauf si l'exposant est écrit en dur : le compilateur en fait alors des multiplications
SYSTEM = re.compile(r"(?:\.|\bf(?:32|64)::)(?:hypot|exp|exp2|exp_m1|ln|ln_1p|log|log2|log10|powf"
                    r"|cbrt|sin|cos|tan|sin_cos|asin|acos|atan|atan2|sinh|cosh|tanh|asinh|acosh|atanh"
                    r"|mul_add)\b(?=\s*[(),])"
                    r"|(?:\.|\bf(?:32|64)::)powi\b(?!\(-?\d+\))")
# Le C de SEP passe par `sepcore.h`, qui remplace celles-ci
REPLACED = {"atan2", "expf", "log", "pow"}
C_SYSTEM = re.compile(r"\b((?:hypot|exp|exp2|expm1|log|log2|log10|log1p|pow|cbrt|sin|cos|tan"
                      r"|asin|acos|atan|atan2|sinh|cosh|tanh|fma)[fl]?)\s*\(")
SOURCES = [p for folder in ("native/src", "rust/core/src", "rust/develop/src")
           for p in sorted((ROOT / folder).rglob("*.rs"))]


def code(path: Path) -> str:
    """Sans les tests, à la fin du fichier, ni les commentaires."""
    text = path.read_text(encoding="utf-8").split("#[cfg(test)]")[0]
    return re.sub(r"//.*", "", text)


def test_aucune_fonction_du_systeme_en_rust():
    assert len(SOURCES) > 40
    found = [f"{p.relative_to(ROOT)} : {m[0]}" for p in SOURCES for m in SYSTEM.finditer(code(p))]
    assert not found, f"prendre celles de native/src/math.rs : {found}"


def test_aucune_fonction_du_systeme_en_c():
    header = (ROOT / "native" / "sep" / "sepcore.h").read_text(encoding="utf-8")
    assert all(f"#define {name}(" in header for name in REPLACED)
    found = []
    for path in sorted((ROOT / "native" / "sep").glob("*.c")):
        text = re.sub(r"/\*.*?\*/|//[^\n]*", "", path.read_text(encoding="utf-8"), flags=re.S)
        if used := {m[1] for m in C_SYSTEM.finditer(text)}:
            assert '#include "sepcore.h"' in text, path.name
            found += [f"{path.name} : {name}" for name in used - REPLACED]
    assert not found, f"à remplacer dans sepcore.h : {found}"


@pytest.mark.parametrize("text, seen", [
    ("dx.hypot(dy)", True), ("(a + b).powf(0.5)", True), (".map(f64::ln)", True),
    ("math::hypot(dx, dy)", False), ("math::sin(a)", False), ("x.sqrt()", False),
    ("x.powi(2)", False), ("x.powi(-3)", False), ("x.powi(n)", True), ("x.powi(2 * n)", True),
    ("math::powi(x, n)", False), ("v.log(", True)])
def test_le_garde_fou_voit_bien(text, seen):
    assert bool(SYSTEM.search(text)) == seen
