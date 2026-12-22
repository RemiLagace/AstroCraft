"""Vérifie AstroCraft sur cet ordinateur : style, tests, programme fabriqué, puis un court rapport.

    uv run --no-project packaging/check.py            # la branche telle qu'elle est sur GitHub
    uv run --no-project packaging/check.py --local    # avant de pousser : simple essai

Le rapport d'un système ne se compare à celui d'un autre que s'ils portent sur le même commit : le
script refuse donc un dossier modifié, ou différent de GitHub. Il refuse aussi une branche en retard
sur la branche commune : une fois fusionnée, elle donnerait un mélange que personne n'a essayé.

Il ne change ni branche ni fichier suivi par git ; tout se fait dans dist/cache/check. Le programme
fabriqué remplace celui de dist/ : pour garder l'ancien, travailler dans une copie à part.
"""

import argparse
import os
import platform
import shutil
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "dist" / "cache" / "check"
BASE = "essai-rust"  # la branche commune, où tout est fusionné
RUST = "1.100.1"  # la même version que dans linux/inside.sh et macos/build.sh
NETWORK = ["test_alpaca.py", "test_devices.py", "test_indi.py", "test_rig.py", "test_start.py"]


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
    """Tous les tests, en quatre parts à peu près égales et indépendantes."""
    apart = {"test_pipeline.py", *NETWORK}
    others = sorted(p.name for p in tests.glob("test_*.py") if p.name not in apart)
    return {"melange": ["tests/test_pipeline.py", "-k", "melange"],
            "rendu": ["tests/test_pipeline.py", "-k", "not melange"],
            "reseau": [f"tests/{name}" for name in NETWORK],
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
    env.pop("ASTROCRAFT_NATIVE", None)
    env.pop("VIRTUAL_ENV", None)
    # Une vieille version de Rust par défaut ne sait pas compiler le moteur
    if "RUSTUP_TOOLCHAIN" not in env and shutil.which("rustup"):
        found = subprocess.run(["rustup", "toolchain", "list"], capture_output=True, text=True)
        if any(line.startswith(RUST) for line in found.stdout.splitlines()):
            env["RUSTUP_TOOLCHAIN"] = RUST
    return env


def prepare(env: dict) -> Path | None:
    """Environnement Python à part, avec le moteur Rust."""
    python = WORK / "venv" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    shutil.rmtree(WORK / "wheels", ignore_errors=True)
    if not run("installation", ["uv", "sync", "--frozen", "--python", "3.12"], env):
        return None
    if not run("moteur", ["uvx", "maturin==1.16.0", "build", "--release", "--locked", "-m",
                          "native/Cargo.toml", "-i", python, "-o", WORK / "wheels"],
               {**env, "CARGO_TARGET_DIR": str(WORK / "target")}):
        return None
    wheel = next((WORK / "wheels").glob("*.whl"))
    if not run("installation-moteur", ["uv", "pip", "install", "--python", python,
                                       "--reinstall", wheel], env):
        return None
    # Sans le moteur, ses tests seraient ignorés en silence
    if not run("essai-moteur", [python, "-c", "import astrocraft_native"], env):
        return None
    return python


def count(report: Path) -> dict[str, int]:
    suite = ET.parse(report).getroot().find("testsuite")
    total, failed, errors, skipped = (int(suite.get(k)) for k in
                                      ("tests", "failures", "errors", "skipped"))
    return {"passed": total - failed - errors - skipped, "skipped": skipped,
            "failed": failed + errors}


def test(python: Path, env: dict) -> tuple[bool, dict[str, int]]:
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


def build(env: dict) -> Path | None:
    """Le programme de ce système, avec le script habituel, qui le lance aussi une fois."""
    command = {"linux": ["sh", "packaging/linux/build.sh"],
               "darwin": ["sh", "packaging/macos/build.sh"],
               "win32": ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                         r"packaging\windows\build.ps1"]}[sys.platform]
    env = {k: v for k, v in env.items() if k not in ("UV_PROJECT_ENVIRONMENT", "ASTROCRAFT_HOME")}
    started = time.time() - 2  # certains disques arrondissent l'heure
    if not run("programme", command, env):
        return None
    made = [p for p in (ROOT / "dist").glob("AstroCraft-*") if p.stat().st_mtime >= started]
    return max(made, key=lambda p: p.stat().st_mtime, default=None)


def windows(build: int) -> str:
    """Windows 11 se dit encore version 10.0 : seul le numéro de build le distingue."""
    return f"Windows {11 if build >= 22000 else 10} (build {build})"


def system() -> str:
    if sys.platform == "darwin":
        name = f"macOS {platform.mac_ver()[0]}"
    elif sys.platform == "linux":
        name = platform.freedesktop_os_release().get("PRETTY_NAME", "Linux")
    else:
        name = windows(sys.getwindowsversion().build)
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
    style = tested = False
    total, made = {}, None
    if python:
        print("Style et tests...", flush=True)
        style = run("style", [python, "-m", "ruff", "check", "--no-cache", "."], env)
        tested, total = test(python, env)
        print("Programme...", flush=True)  # après : les tests mesurent aussi des délais
        made = build(env)
    unchanged = state() == before

    def word(fine):
        return "réussi" if fine else "ÉCHEC"

    fine = bool(python and style and tested and made and unchanged)
    commit = before[0][:7] + (", dossier modifié" if before[1] else "")
    lines = [f"Système   : {system()}",
             f"Branche   : {branch}",
             f"Commit    : {commit}{'' if local else ' (identique à GitHub)'}",
             f"Moteur    : {word(python)}",
             f"Style     : {word(style)}",
             f"Tests     : {word(tested)}" + (
                 f" (réussis : {total['passed']}, ignorés : {total['skipped']}, "
                 f"échecs : {total['failed']})" if total else ""),
             f"Programme : {word(made)}" + (
                 f" ({made.name}, {made.stat().st_size / 1e6:.0f} Mo)" if made else ""),
             f"Durée     : {time.monotonic() - started:.0f} s"]
    if not unchanged:
        lines.append("Attention : le dossier a changé pendant la vérification")
    if local:
        lines.append("Attention : essai local, à refaire une fois poussé")
    lines.append(f"Résultat  : {word(fine).upper()}")
    report = "\n".join(lines)
    (WORK / "rapport.txt").write_text(report + "\n", encoding="utf-8")
    print(f"\n{report}\n\nDétails : {WORK}")
    return 0 if fine else 1


if __name__ == "__main__":
    sys.exit(main())
