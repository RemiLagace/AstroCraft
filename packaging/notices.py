"""Rassemble dans app/licenses/ les licences montrées par l'application native (Réglages, Licences).

    python packaging/notices.py

À relancer quand rust/Cargo.lock (tests/test_licenses.py le rappelle) ou la version de Qt change.
Il faut Internet, `cargo` et Qt (voir app/README.md). Le résultat est gardé dans le dépôt : la
fabrication de l'application n'a donc pas besoin de ce script.
"""

import html
import json
import os
import re
import shutil
import subprocess
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "app" / "licenses"
DEV = Path(os.environ.get("ASTROCRAFT_DEV") or Path.home() / ".local/share/astrocraft-dev")
SPDX = "https://raw.githubusercontent.com/spdx/license-list-data/main/text/{}.txt"
# Déjà ailleurs dans le dépôt : app/CMakeLists.txt les ajoute aux textes
OURS, LGPL = "LICENSE", "LGPL_LICENSE.txt"
NAMES = ("LICEN", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT")
# Bibliothèques que la bibliothèque standard de Rust ajoute à un programme
STANDARD = {"cfg-if", "gimli", "hashbrown", "libc", "memchr", "rustc-demangle"}
# Dans l'inventaire de Qt, mais pas dans l'application : outils et tests
TOOLS = ("Test", "Bootstrap", "WaylandCompositor", "QSQLite")


class Texts:
    """Textes de licence, chacun gardé une seule fois."""

    def __init__(self):
        self.files, self.known = {}, {}

    def add(self, name: str, text: str) -> str:
        text = "\n".join(line.rstrip() for line in text.replace("\r", "").strip("\n").split("\n"))
        same = " ".join(text.split())
        if same not in self.known:
            stem, number = name, 2
            while f"{name}.txt" in self.files:
                name, number = f"{stem}-{number}", number + 1
            self.known[same] = f"{name}.txt"
            self.files[f"{name}.txt"] = text + "\n"
        return self.known[same]


def chosen(license: str, names: list[str]) -> list[str]:
    """Quand la bibliothèque laisse le choix, sa licence MIT suffit : la plus courte."""
    choice = re.search(r"\bMIT\b", license) and re.search(r"\bOR\b|/", license)
    if choice and any("MIT" in n.upper() for n in names):
        others = ("APACHE", "ZLIB", "0BSD", "UNLICENSE", "ISC")
        return [n for n in names if not any(o in n.upper() for o in others)]
    return names


def crates(texts: Texts) -> list[dict]:
    env = {**os.environ}
    if (DEV / "cargo").is_dir():
        env |= {"CARGO_HOME": str(DEV / "cargo"), "RUSTUP_HOME": str(DEV / "rustup"),
                "PATH": f"{DEV / 'cargo/bin'}{os.pathsep}{env['PATH']}"}
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    found = json.loads(subprocess.run(command, env=env, cwd=ROOT / "rust", check=True,
                                      stdout=subprocess.PIPE).stdout)
    out = []
    for p in found["packages"]:
        if not p["source"]:
            continue
        folder = Path(p["manifest_path"]).parent
        files = sorted(f.name for f in folder.iterdir()
                       if f.is_file() and f.name.upper().startswith(NAMES))
        if not files:
            raise SystemExit(f"{p['name']} : aucune licence dans {folder}")
        license = p["license"] or ""
        kept = [texts.add(p["name"], (folder / f).read_text(encoding="utf-8", errors="replace"))
                for f in chosen(license, files)]
        out.append({"name": p["name"], "version": p["version"], "license": license,
                    "url": p["repository"] or "", "notice": "", "texts": kept})
    return out


def standard(texts: Texts) -> dict:
    """Bibliothèque standard de Rust, d'après les avis livrés avec le compilateur."""
    page = sorted(DEV.glob("rustup/toolchains/*/share/doc/rust/COPYRIGHT-library.html"))[-1]
    parts = {}
    for part in re.split(r"<h3>📦 ", page.read_text(encoding="utf-8"))[1:]:
        name = part.split("</h3>")[0].rsplit("-", 1)[0]
        if name not in STANDARD:
            continue
        license = html.unescape(re.search(r"<b>License:</b>(.*?)</p>", part).group(1)).strip()
        notices = re.findall(r"<code>([^<]*)</code></summary>\s*<pre>(.*?)</pre>", part, re.S)
        files = {n: html.unescape(t) for n, t in notices}
        parts[name] = [texts.add(name, files[n]) for n in chosen(license, sorted(files))]
    if missing := STANDARD - parts.keys():
        raise SystemExit(f"plus dans la bibliothèque standard : {missing}")
    kept = [spdx(texts, "MIT"), spdx(texts, "Unicode-3.0"),
            *(t for name in sorted(parts) for t in parts[name])]
    return {"name": "Rust", "version": "", "license": "MIT OR Apache-2.0",
            "url": "https://www.rust-lang.org", "texts": kept,
            "notice": "Copyright (c) The Rust Project Developers\n"
                      "Copyright (c) 1991-2024 Unicode, Inc."}


def spdx(texts: Texts, code: str) -> str:
    if code not in spdx.cache:
        with urllib.request.urlopen(SPDX.format(code), timeout=30) as answer:
            spdx.cache[code] = answer.read().decode()
    # Le modèle laisse les noms à compléter : ils sont dans `notice`
    text = re.sub(r"^.*Copyright.*<(?:year|date).*\n+", "", spdx.cache[code], flags=re.M | re.I)
    text = re.sub("<(copyright holder|related entities)>", r"the \1", text)
    return texts.add(code, text)


spdx.cache = {}


def qt(texts: Texts) -> list[dict]:
    """Qt, puis les bibliothèques qu'il contient, d'après l'inventaire (SBOM) de chaque système."""
    version = max((DEV / "qt").glob("6.*"), key=lambda p: [int(n) for n in p.name.split(".")])
    out = [{"name": "Qt", "version": version.name, "license": "LGPL-3.0-only",
            "url": "https://www.qt.io", "texts": [LGPL],
            "notice": "Copyright (C) The Qt Company Ltd. and other contributors"}]
    seen, wanted = {}, []
    for file in sorted(version.glob("*/sbom/*.spdx.json")):
        if not file.name.startswith(("qtbase", "qtdeclarative", "qtsvg", "qtwayland")):
            continue
        data = json.loads(file.read_text(encoding="utf-8"))
        extra = {e["licenseId"]: e["extractedText"]
                 for e in data.get("hasExtractedLicensingInfos", [])}
        for p in data["packages"]:
            name = re.search(r"^ +Name: (.+)$", p.get("comment", ""), re.M)
            if not name or p["name"].startswith(TOOLS) or name[1] in seen:
                continue
            license, url, notice = p["licenseConcluded"], p["downloadLocation"], p["copyrightText"]
            number = p.get("versionInfo", "").replace("unknown", "")
            if re.fullmatch(r"[0-9a-f]{40}", number):
                number = number[:7]
            seen[name[1]] = {"name": name[1], "version": number, "license": license,
                             "url": url if url.startswith("http") else "",
                             "notice": "" if notice == "NOASSERTION" else notice}
            # « A OR B » : la première suffit. « A AND B » : les deux
            wanted.append((name[1], re.split(r" AND ", license.split(" OR ")[0]), extra))
    missing = {code for _, codes, extra in wanted for code in codes if code not in extra}
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda code: spdx(Texts(), code), missing))
    for name, codes, extra in wanted:
        seen[name]["texts"] = [texts.add(c.removeprefix("LicenseRef-"), extra[c]) if c in extra
                               else spdx(texts, c) for c in codes]
        seen[name]["license"] = seen[name]["license"].replace("LicenseRef-", "")
        out.append(seen[name])
    return out


def others(texts: Texts) -> list[dict]:
    """Ce qu'aucun inventaire ne donne : SEP, et ce que chaque système ajoute au programme."""
    authors = (ROOT / "native/sep/AUTHORS.md").read_text(encoding="utf-8").strip()
    apache, llvm = spdx(texts, "Apache-2.0"), spdx(texts, "LLVM-exception")
    return [
        {"name": "SEP", "version": "1.4.1", "license": "LGPL-3.0-or-later AND MIT",
         "url": "https://github.com/sep-developers/sep", "texts": [LGPL, spdx(texts, "MIT")],
         "notice": "Copyright 1993-2011 Emmanuel Bertin -- IAP/CNRS/UPMC\n"
                   "Copyright 2014 SEP developers\n\n" + re.sub(r"\(\S+@\S+\) ", "", authors)},
        {"name": "AndroidX", "version": "", "license": "Apache-2.0", "texts": [apache],
         "url": "https://developer.android.com/jetpack/androidx",
         "notice": "Copyright (C) The Android Open Source Project"},
        {"name": "Kotlin", "version": "", "license": "Apache-2.0", "texts": [apache],
         "url": "https://kotlinlang.org",
         "notice": "Copyright JetBrains s.r.o. and Kotlin contributors"},
        {"name": "LLVM libc++", "version": "", "license": "Apache-2.0 WITH LLVM-exception",
         "url": "https://libcxx.llvm.org", "notice": "Copyright (c) LLVM Project contributors",
         "texts": [apache, llvm]},
        {"name": "ICU", "version": "", "license": "Unicode-3.0", "url": "https://icu.unicode.org",
         "notice": "Copyright (c) Unicode, Inc.", "texts": [spdx(texts, "Unicode-3.0")]},
    ]


def main() -> None:
    texts = Texts()
    first = {"name": "AstroCraft", "version": "", "license": "AGPL-3.0-or-later", "texts": [OURS],
             "url": "https://github.com/RemiLagace/AstroCraft", "notice": ""}
    # Les textes courants d'abord : ils gardent ainsi leur propre nom
    rest = [*qt(texts), *others(texts), standard(texts), *crates(texts)]
    main = ("Qt", "Rust", "SEP")
    rest.sort(key=lambda c: (c["name"] not in main, c["name"].casefold(), c["version"]))
    for c in rest:
        c["texts"] = list(dict.fromkeys(c["texts"]))
    shutil.rmtree(OUT / "texts", ignore_errors=True)
    (OUT / "texts").mkdir(parents=True)
    for name, text in texts.files.items():
        (OUT / "texts" / name).write_text(text, encoding="utf-8", newline="\n")
    (OUT / "list.json").write_text(json.dumps([first, *rest], ensure_ascii=False, indent=1) + "\n",
                                   encoding="utf-8", newline="\n")
    print(f"{len(rest) + 1} logiciels, {len(texts.files)} textes")


if __name__ == "__main__":
    main()
