"""Vérifie AstroCraft sur cet ordinateur : style, tests, application fabriquée, puis un rapport.

    uv run --no-project packaging/check.py            # la branche telle qu'elle est sur GitHub
    uv run --no-project packaging/check.py --local    # avant de pousser : simple essai

Le rapport d'un système ne se compare à celui d'un autre que s'ils portent sur le même commit : le
script refuse donc un dossier modifié, ou différent de GitHub. Il refuse aussi une branche en retard
sur la branche commune : une fois fusionnée, elle donnerait un mélange que personne n'a essayé.

Il faut `uv`, Rust et de quoi fabriquer l'application (Qt, CMake, Ninja...) : voir app/README.md.
Les tests en Python essaient le moteur Rust de l'extérieur, comme le fait l'application.

Il ne change ni branche ni fichier suivi par git ; tout se fait dans dist/cache/check. L'application
fabriquée remplace celle de dist/ : pour garder l'ancienne, travailler dans une copie à part.
"""

import argparse
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "dist" / "cache" / "check"
BASE = "main"  # la branche commune, où tout est fusionné
RUST = "1.100.1"  # la même version que dans linux/inside-qt.sh et macos/build-qt.sh
# Le Qt de chaque système dans $ASTROCRAFT_DEV/qt/6.…, et le script qui fabrique l'application
KIT = {"linux": "gcc_64", "darwin": "macos", "win32": "msvc*_64"}
SCRIPT = {"linux": "packaging/linux/build-qt.sh", "darwin": "packaging/macos/build-qt.sh",
          "win32": "packaging/windows/build-qt.ps1"}


class Refused(Exception):
    """La vérification ne voudrait rien dire."""


def git(*args: str, root: Path = ROOT) -> str:
    done = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True,
                          encoding="utf-8", errors="replace")
    if done.returncode:
        raise Refused(f"git {' '.join(args)} : {done.stderr.strip()}")
    return done.stdout.rstrip()


def state(root: Path = ROOT) -> tuple[str, str]:
    """Commit et modifications : les deux doivent rester les mêmes jusqu'à la fin."""
    return git("rev-parse", "HEAD", root=root), git("status", "--porcelain", root=root)


def same_as_github(root: Path = ROOT) -> str:
    """Nom de la branche, si le dossier est exactement ce que GitHub contient."""
    branch = git("branch", "--show-current", root=root)
    if not branch:
        raise Refused("aucune branche : git switch NOM")
    commit, changes = state(root)
    if changes:
        raise Refused(f"le dossier contient des modifications :\n{changes}")
    git("fetch", "--quiet", "origin", root=root)
    try:
        remote = git("rev-parse", "--verify", f"refs/remotes/origin/{branch}", root=root)
    except Refused:
        raise Refused(f"la branche {branch} n'est pas sur GitHub") from None
    if remote != commit:
        raise Refused(f"{branch} est à {commit[:7]} ici, mais à {remote[:7]} sur GitHub : "
                      "git pull --ff-only, ou git push")
    behind = git("rev-list", "--count", f"HEAD..refs/remotes/origin/{BASE}", root=root)
    if behind != "0":
        raise Refused(f"il manque à {branch} {behind} commit(s) de {BASE} : "
                      f"git merge origin/{BASE}, puis git push")
    return branch


def groups(tests: Path = ROOT / "tests") -> dict[str, list[str]]:
    """Tous les tests, en trois parts indépendantes : les plus longs à part."""
    names = sorted(p.name for p in tests.glob("test_*.py"))
    long = {"references": "test_rust_references.py", "rendu": "test_rust_look.py"}
    others = [name for name in names if name not in long.values()]
    return {**{part: [f"tests/{name}"] for part, name in long.items()},
            "autres": [f"tests/{name}" for name in others]}


def run(name: str, command: list, env: dict) -> bool:
    """Lance une commande ; tout ce qu'elle écrit va dans dist/cache/check/NOM.log."""
    with open(WORK / f"{name}.log", "w", encoding="utf-8") as log:
        code = subprocess.run([str(c) for c in command], cwd=ROOT, env=env, stdout=log,
                              stderr=subprocess.STDOUT).returncode
    if code:
        lines = (WORK / f"{name}.log").read_text(encoding="utf-8", errors="replace").splitlines()
        print(f"--- {name} : code {code}", *lines[-25:], sep="\n", flush=True)
    return code == 0


def environment() -> dict:
    env = {**os.environ, "UV_PROJECT_ENVIRONMENT": str(WORK / "venv"), "PYTHONUTF8": "1",
           "ASTROCRAFT_HOME": str(WORK / "home")}
    env.pop("VIRTUAL_ENV", None)
    # Une vieille version de Rust par défaut ne sait pas compiler le moteur
    if "RUSTUP_TOOLCHAIN" not in env and shutil.which("rustup"):
        found = subprocess.run(["rustup", "toolchain", "list"], capture_output=True, text=True)
        if any(line.startswith(RUST) for line in found.stdout.splitlines()):
            env["RUSTUP_TOOLCHAIN"] = RUST
    return env


def prepare(env: dict) -> Path | None:
    """Environnement Python à part, avec les outils des tests."""
    if not run("installation", ["uv", "sync", "--frozen", "--python", "3.12"], env):
        return None
    return WORK / "venv" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")


def count(report: Path) -> dict[str, int]:
    """Résultats au format JUnit, de pytest ou de ctest."""
    root = ET.parse(report).getroot()
    suite = root if root.tag == "testsuite" else root.find("testsuite")
    total, failed, errors, skipped = (int(suite.get(k) or 0) for k in
                                      ("tests", "failures", "errors", "skipped"))
    return {"passed": total - failed - errors - skipped, "skipped": skipped,
            "failed": failed + errors}


def count_rust(log: str) -> dict[str, int]:
    """`cargo test` donne un résultat par bibliothèque et par fichier de tests."""
    found = re.findall(r"^test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored", log, re.M)
    return {k: sum(int(line[i]) for line in found)
            for i, k in enumerate(("passed", "failed", "skipped"))}


def test_python(python: Path, env: dict) -> tuple[bool, dict[str, int]]:
    env = {**env, "RAYON_NUM_THREADS": "2", "OMP_NUM_THREADS": "2"}
    for old in WORK.glob("*.xml"):
        old.unlink()

    def one(item):
        name, chosen = item
        return run(f"tests-{name}", [python, "-m", "pytest", "-q", "-p", "no:cacheprovider",
                                     f"--basetemp={WORK / 'tmp' / name}",
                                     f"--junitxml={WORK / name}.xml", *chosen], env)

    (WORK / "tmp").mkdir(exist_ok=True)
    parts = groups()
    with ThreadPoolExecutor(len(parts)) as pool:
        fine = all(list(pool.map(one, parts.items())))
    counts = [count(p) for p in WORK.glob("*.xml")]
    total = {k: sum(c[k] for c in counts) for k in ("passed", "skipped", "failed")}
    return fine and len(counts) == len(parts) and total["passed"] > 0, total


def test_rust(env: dict) -> tuple[bool, dict[str, int]]:
    """Le moteur, puis `native/`, qui n'en fait pas partie : là sont les empreintes des images."""
    env = {**env, "CARGO_TARGET_DIR": str(WORK / "cargo")}
    fine, total = True, {"passed": 0, "failed": 0, "skipped": 0}
    for name, chosen in {"rust": ["--workspace"], "native": ["--release"]}.items():
        done = run(f"tests-{name}", ["cargo", "test", "--locked", "--no-fail-fast",
                                     "--manifest-path", f"{name}/Cargo.toml", *chosen], env)
        log = (WORK / f"tests-{name}.log").read_text(encoding="utf-8", errors="replace")
        found = count_rust(log)
        fine = fine and done and found["passed"] > 0
        total = {k: total[k] + found[k] for k in total}
    return fine, total


def visual_studio(env: dict) -> dict:
    """Sous Windows, le compilateur C++ se règle par un fichier .bat : on reprend ses variables."""
    where = Path(env["PROGRAMFILES(X86)"], "Microsoft Visual Studio", "Installer", "vswhere.exe")
    if not where.exists():
        return env
    folder = subprocess.run([where, "-latest", "-products", "*", "-utf8", "-requires",
                             "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property",
                             "installationPath"], capture_output=True, encoding="utf-8").stdout
    if not folder.strip():
        return env
    vs = Path(folder.strip())
    script = vs / "VC" / "Auxiliary" / "Build" / "vcvars64.bat"
    said = subprocess.run(f'"{env["COMSPEC"]}" /s /c ""{script}" >nul && set"', env=env,
                          capture_output=True, encoding="oem", errors="replace").stdout
    # Windows ne distingue pas « Path » de « PATH », un dictionnaire si
    found = dict(line.split("=", 1) for line in said.splitlines() if "=" in line[1:])
    env = {**env, **{name.upper(): value for name, value in found.items()}}
    cmake = vs / "Common7" / "IDE" / "CommonExtensions" / "Microsoft" / "CMake"
    env["PATH"] = os.pathsep.join([env["PATH"], str(cmake / "CMake" / "bin"),
                                   str(cmake / "Ninja")])
    return env


def find_qt(env: dict) -> Path | None:
    """Le même Qt que les scripts build-qt : le plus récent de $ASTROCRAFT_DEV, sinon du PATH."""
    dev = Path(env.get("ASTROCRAFT_DEV") or Path.home() / ".local" / "share" / "astrocraft-dev")
    found = [p for p in dev.glob(f"qt/6.*/{KIT[sys.platform]}") if p.is_dir()]
    if found:
        return max(found, key=lambda p: [int(n) for n in re.findall(r"\d+", p.parent.name)])
    tool = shutil.which("qtpaths6", path=env["PATH"])
    return Path(tool).parent.parent if tool else None


def other_qt(folder: Path, qt: Path) -> bool:
    """Dossier réglé avec un autre Qt ? CMake garderait celui-là sans rien dire."""
    cache = folder / "CMakeCache.txt"
    if not cache.exists():
        return False
    found = re.search(r"^Qt6_DIR:\w+=(.+)$", cache.read_text(encoding="utf-8"), re.M)
    return not found or not Path(found[1]).is_relative_to(qt)


def test_app(env: dict) -> tuple[bool, dict[str, int]]:
    """L'interface avec le moteur factice : logique, fils de calcul et écrans."""
    if sys.platform == "win32":
        env = visual_studio(env)
    qt = find_qt(env)
    # Sous Windows, un programme se cherche dans notre PATH, pas dans celui qu'on lui donne
    tools = {name: shutil.which(name, path=env["PATH"]) for name in ("cmake", "ctest", "ninja")}
    missing = [name for name, found in {"Qt": qt, **tools}.items() if not found]
    if missing:
        print(f"--- tests-qt : introuvable : {', '.join(missing)}. Voir app/README.md", flush=True)
        return False, {}
    env = {**env, "PATH": f"{qt / 'bin'}{os.pathsep}{env['PATH']}"}  # bibliothèques, sous Windows
    folder, report = WORK / "qt", WORK / "qt" / "resultat.xml"
    if other_qt(folder, qt):
        shutil.rmtree(folder)
    report.unlink(missing_ok=True)
    fine = (run("qt-reglages", [tools["cmake"], "-S", ROOT / "app", "-B", folder, "-G", "Ninja",
                                f"-DCMAKE_MAKE_PROGRAM={tools['ninja']}",
                                "-DCMAKE_BUILD_TYPE=Release", f"-DCMAKE_PREFIX_PATH={qt}",
                                "-DASTROCRAFT_ENGINE=OFF", "-DBUILD_TESTING=ON"], env)
            and run("qt-compilation", [tools["cmake"], "--build", folder], env)
            and run("tests-qt", [tools["ctest"], "--test-dir", folder, "--output-on-failure",
                                 "--output-junit", report], env))
    total = count(report) if report.exists() else {}
    # Selon les réglages, CMake peut laisser un test de côté sans rien dire
    listed = (ROOT / "app" / "tests" / "CMakeLists.txt").read_text(encoding="utf-8")
    return fine and total.get("passed") == len(re.findall(r"\badd_test\(", listed)), total


def build(env: dict) -> Path | None:
    """L'application de ce système, avec le script habituel, qui la lance aussi une fois."""
    command = ["sh", SCRIPT[sys.platform]]
    if sys.platform == "win32":
        command = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                   SCRIPT["win32"].replace("/", "\\")]
    env = {k: v for k, v in env.items() if k not in ("UV_PROJECT_ENVIRONMENT", "ASTROCRAFT_HOME")}
    started = time.time() - 2  # certains disques arrondissent l'heure
    if not run("application", command, env):
        return None
    return latest(ROOT / "dist", started)


def latest(folder: Path, started: float) -> Path | None:
    """L'application de ce système faite depuis `started` : ni l'APK, ni le .msi, faits à côté."""
    kind = {"darwin": ".dmg", "win32": ".zip"}.get(sys.platform, ".AppImage")
    made = [p for p in folder.glob(f"AstroCraft-*{kind}") if p.stat().st_mtime >= started]
    return max(made, key=lambda p: p.stat().st_mtime, default=None)


def windows(build: int, server: bool = False) -> str:
    """Windows 11 se dit encore version 10.0 : seul le numéro de build le distingue."""
    if server:  # les machines de GitHub
        return f"Windows Server (build {build})"
    return f"Windows {11 if build >= 22000 else 10} (build {build})"


def system() -> str:
    if sys.platform == "darwin":
        name = f"macOS {platform.mac_ver()[0]}"
    elif sys.platform == "linux":
        name = platform.freedesktop_os_release().get("PRETTY_NAME", "Linux")
    else:
        found = sys.getwindowsversion()
        name = windows(found.build, found.product_type == 3)
    return f"{name}, {platform.machine()}"


def main() -> int:
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description="Vérifie AstroCraft sur cet ordinateur.")
    parser.add_argument("--local", action="store_true",
                        help="accepte un dossier modifié ou pas encore poussé")
    local = parser.parse_args().local
    try:
        branch = git("branch", "--show-current") or "aucune" if local else same_as_github()
        before = state()
    except Refused as e:
        print(f"Vérification refusée : {e}", file=sys.stderr)
        return 2
    WORK.mkdir(parents=True, exist_ok=True)
    env, started = environment(), time.monotonic()
    print("Préparation...", flush=True)
    python = prepare(env)
    print("Style et tests...", flush=True)
    style = bool(python) and run("style", [python, "-m", "ruff", "check", "--no-cache", "."], env)
    # L'un après l'autre : certains tests mesurent des délais
    tests = {"Python": test_python(python, env) if python else (False, {}),
             "Rust": test_rust(env), "Qt": test_app(env)}
    print("Application...", flush=True)
    made = build(env)
    unchanged = state() == before

    def word(fine):
        return "réussi" if fine else "ÉCHEC"

    fine = bool(python and style and all(good for good, _ in tests.values())
                and made and unchanged)
    commit = before[0][:7] + (", dossier modifié" if before[1] else "")
    lines = [f"Système      : {system()}",
             f"Branche      : {branch}",
             f"Commit       : {commit}{'' if local else ' (identique à GitHub)'}",
             f"Outils       : {word(python)}",
             f"Style        : {word(style)}",
             *(f"{'Tests ' + name:<12} : {word(good)}" + (
                 f" (réussis : {total['passed']}, ignorés : {total['skipped']}, "
                 f"échecs : {total['failed']})" if total else "")
               for name, (good, total) in tests.items()),
             f"Application  : {word(made)}" + (
                 f" ({made.name}, {made.stat().st_size / 1e6:.0f} Mo)" if made else ""),
             f"Durée        : {time.monotonic() - started:.0f} s"]
    if made:  # lue par release.py : le fichier publié est bien celui qui a été vérifié
        lines.append(f"Empreinte    : {hashlib.sha256(made.read_bytes()).hexdigest()}")
    if not unchanged:
        lines.append("Attention : le dossier a changé pendant la vérification")
    if local:
        lines.append("Attention : essai local, à refaire une fois poussé")
    lines.append(f"Résultat     : {word(fine).upper()}")
    report = "\n".join(lines)
    (WORK / "rapport.txt").write_text(report + "\n", encoding="utf-8")
    print(f"\n{report}\n\nDétails : {WORK}")
    return 0 if fine else 1


if __name__ == "__main__":
    sys.exit(main())
