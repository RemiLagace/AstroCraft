"""Prépare une release sur GitHub, en brouillon : c'est l'utilisateur qui la publie, à la main.

    uv run --no-project packaging/release.py draft    # le brouillon, au commit de main
    uv run --no-project packaging/release.py fetch    # les fichiers faits par GitHub Actions
    uv run --no-project packaging/release.py send     # ou bien : sur chaque système, après check.py
    uv run --no-project packaging/release.py finish   # une fois : tout vérifier, SHA256SUMS.txt

Chaque fichier doit venir du même commit, avec un rapport « RÉUSSI » de check.py qui porte son
empreinte. Mode d'emploi complet : docs/RELEASE.md.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = "check.yml"  # .github/workflows : fabrique les fichiers, sans jamais les publier
SYSTEMS = {"linux": "linux", "darwin": "macos", "win32": "windows"}
TEST_KEY = b"AstroCraft-essai"  # nom écrit dans la clé d'essai de android/build.sh


class Refused(Exception):
    """La release mélangerait des fichiers, ou en contiendrait un que personne n'a vérifié."""


def version(root: Path = ROOT) -> str:
    text = (root / "app" / "CMakeLists.txt").read_text(encoding="utf-8")
    return re.search(r"^project\(AstroCraft VERSION ([0-9.]+)", text, re.M)[1]


def names(number: str) -> dict[str, str]:
    """Les fichiers d'une release. Les trois premiers sont ceux que check.py vérifie."""
    return {"linux": f"AstroCraft-{number}-x86_64.AppImage",
            "macos": f"AstroCraft-{number}-macos-arm64.dmg",
            "windows": f"AstroCraft-{number}-windows-x86_64.zip",
            "installer": f"AstroCraft-{number}-windows-x86_64.msi",
            "android": f"AstroCraft-{number}-android-arm64_v8a.apk"}


def digest(path: Path) -> str:
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def fields(path: Path) -> dict[str, str]:
    """Lignes « Nom : valeur » d'un rapport."""
    if not path.is_file():
        raise Refused(f"{path.name} est introuvable")
    lines = (line.partition(":") for line in path.read_text(encoding="utf-8").splitlines())
    return {name.strip(): value.strip() for name, colon, value in lines if colon}


def check_report(report: Path, file: Path, commit: str) -> None:
    """`report` : rapport de check.py. Le fichier est-il celui qu'il a vérifié, à ce commit ?"""
    found = fields(report)
    if found.get("Résultat") != "RÉUSSI":
        raise Refused(f"{report.name} : le résultat n'est pas RÉUSSI")
    if found.get("Commit", "") != f"{commit[:7]} (identique à GitHub)":
        raise Refused(f"{report.name} porte sur un autre commit : {found.get('Commit')}")
    if not file.is_file() or found.get("Empreinte") != digest(file):
        raise Refused(f"{file.name} n'est pas le fichier vérifié par {report.name}")


def check_installer(note: Path, msi: Path, archive: Path) -> None:
    """Le .msi doit contenir le programme du .zip vérifié."""
    found = fields(note)
    if found.get("Empreinte") != digest(msi) or found.get("Fait avec") != digest(archive):
        raise Refused(f"{msi.name} n'a pas été fait avec {archive.name}")


def check_apk(apk: Path, commit: str) -> None:
    if not apk.is_file():
        raise Refused(f"{apk.name} est introuvable")
    if TEST_KEY in apk.read_bytes():
        raise Refused(f"{apk.name} est signé avec la clé d'essai : voir docs/RELEASE.md")
    with zipfile.ZipFile(apk) as inside:
        code = [n for n in inside.namelist()
                if re.fullmatch(r"lib/arm64-v8a/.*astrocraft.*\.so", n)]
        if not any(re.search(commit[:7].encode() + rb"(?!-dirty)", inside.read(n)) for n in code):
            raise Refused(f"{apk.name} ne vient pas du commit {commit[:7]}")


def check_all(folder: Path, number: str, commit: str) -> list[Path]:
    """Tous les fichiers d'une release, ou un refus."""
    files = {key: folder / name for key, name in names(number).items()}
    for system in SYSTEMS.values():
        check_report(folder / f"rapport-{system}.txt", files[system], commit)
    note = folder / f"{files['installer'].name}.txt"
    if not files["installer"].is_file():
        raise Refused(f"{files['installer'].name} est introuvable")
    check_installer(note, files["installer"], files["windows"])
    check_apk(files["android"], commit)
    return list(files.values())


def sums(files: list[Path]) -> str:
    """Au format de `sha256sum -c`."""
    return "".join(f"{digest(f)}  {f.name}\n" for f in sorted(files, key=lambda f: f.name))


# --------------------------------------------------------------- GitHub

def tell(*command: str) -> str:
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if done.returncode:
        raise Refused(f"{' '.join(command[:3])} : {done.stderr.strip()}")
    return done.stdout.strip()


def current(tag: str) -> str:
    """Commit du brouillon. Une release déjà publiée ne change plus."""
    found = json.loads(tell("gh", "release", "view", tag, "--json", "isDraft,targetCommitish"))
    if not found["isDraft"]:
        raise Refused(f"{tag} est déjà publiée")
    return found["targetCommitish"]


def draft(tag: str) -> None:
    tell("git", "fetch", "--quiet", "origin")
    commit = tell("git", "rev-parse", "HEAD")
    if tell("git", "status", "--porcelain") or commit != tell("git", "rev-parse", "origin/main"):
        raise Refused("il faut être exactement sur main, comme sur GitHub")
    if tell("git", "ls-remote", "--tags", "origin", tag):
        raise Refused(f"{tag} existe déjà : augmenter la version dans app/CMakeLists.txt")
    known = json.loads(tell("gh", "release", "list", "--json", "tagName,isDraft"))
    if {"tagName": tag, "isDraft": True} in known:
        # Le même brouillon, au nouveau commit : ses explications restent, ses fichiers partent
        found = json.loads(tell("gh", "release", "view", tag, "--json", "assets"))
        for old in found["assets"]:
            tell("gh", "release", "delete-asset", tag, old["name"], "--yes")
        tell("gh", "release", "edit", tag, "--draft", "--target", commit)
        print(f"Brouillon {tag} vidé, et placé au commit {commit[:7]}")
        return
    tell("gh", "release", "create", tag, "--draft", "--prerelease", "--target", commit, "--title",
         f"AstroCraft {tag[1:]}", "--generate-notes")
    print(f"Brouillon {tag} créé, au commit {commit[:7]}")


def gather(folder: Path, system: str, number: str, commit: str, temporary: Path) -> list[Path]:
    """Ce que `folder`, le dossier dist/ d'un système, donne à la release, une fois vérifié."""
    files, checked = names(number), folder / "cache" / "check" / "rapport.txt"
    made, report = folder / files[system], temporary / f"rapport-{system}.txt"
    check_report(checked, made, commit)
    report.write_bytes(checked.read_bytes())
    if system != "windows":
        return [made, report]
    msi = folder / files["installer"]
    note = folder / f"{msi.name}.txt"
    check_installer(note, msi, made)
    return [made, report, msi, note]


def send(tag: str, folder: Path) -> None:
    commit, system = current(tag), SYSTEMS[sys.platform]
    with tempfile.TemporaryDirectory() as temporary:
        chosen = gather(folder, system, tag[1:], commit, Path(temporary))
        if system == "linux":  # le seul système qui fabrique l'APK
            apk = folder / names(tag[1:])["android"]
            check_apk(apk, commit)
            chosen.append(apk)
        tell("gh", "release", "upload", tag, "--clobber", *map(str, chosen))
    print("Envoyé :", ", ".join(f.name for f in chosen))


def made_by_github(commit: str) -> int:
    """La dernière exécution réussie, à ce commit, qui a gardé ses fichiers."""
    runs = json.loads(tell("gh", "run", "list", "--workflow", WORKFLOW, "--commit", commit,
                           "--event", "workflow_dispatch", "--status", "success",
                           "--json", "databaseId"))
    for run in runs:
        kept = json.loads(tell("gh", "api", "repos/{owner}/{repo}/actions/runs/"
                                            f"{run['databaseId']}/artifacts"))
        if any(a["name"] == "release-android" and not a["expired"] for a in kept["artifacts"]):
            return run["databaseId"]
    raise Refused(f"GitHub n'a pas de fichiers pour {commit[:7]} : gh workflow run {WORKFLOW} "
                  "--ref main -f release=true")


def check_origin(file: Path, repository: str, commit: str) -> None:
    """L'attestation de GitHub : fabriqué par notre fichier check.yml, à partir de ce commit."""
    tell("gh", "attestation", "verify", str(file), "--repo", repository, "--source-digest", commit,
         "--signer-workflow", f"{repository}/.github/workflows/{WORKFLOW}",
         "--deny-self-hosted-runners")


def collect(number: str, commit: str, folder: Path) -> list[Path]:
    """Télécharge et vérifie les fichiers faits par GitHub, puis signe l'APK sur cet ordinateur."""
    if not (os.environ.get("ASTROCRAFT_KEYSTORE") and os.environ.get("ASTROCRAFT_KEYSTORE_PASS")):
        raise Refused("ASTROCRAFT_KEYSTORE et ASTROCRAFT_KEYSTORE_PASS : voir docs/RELEASE.md")
    run = str(made_by_github(commit))
    repository = tell("gh", "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner")
    tell("gh", "run", "download", run, "--dir", str(folder), "--pattern", "release-*")
    apk = folder / names(number)["android"]
    unsigned = folder / "release-android" / f"{apk.stem}-unsigned.apk"
    chosen = [file for system in SYSTEMS.values()
              for file in gather(folder / f"release-{system}", system, number, commit, folder)]
    for file in [*chosen, unsigned]:
        if file.suffix != ".txt":
            check_origin(file, repository, commit)
    tell("sh", "packaging/android/sign.sh", str(unsigned), str(apk))
    check_apk(apk, commit)
    return [*chosen, apk]


def fetch(tag: str) -> None:
    commit = current(tag)
    (ROOT / "dist").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "dist") as temporary:  # /tmp est souvent petit
        chosen = collect(tag[1:], commit, Path(temporary))
        tell("gh", "release", "upload", tag, "--clobber", *map(str, chosen))
    print("Envoyé :", ", ".join(f.name for f in chosen))


def finish(tag: str) -> None:
    commit = current(tag)
    with tempfile.TemporaryDirectory() as temporary:
        folder = Path(temporary)
        tell("gh", "release", "download", tag, "--dir", str(folder))
        files = check_all(folder, tag[1:], commit)
        listed = folder / "SHA256SUMS.txt"
        listed.write_text(sums(files), encoding="utf-8", newline="\n")
        tell("gh", "release", "upload", tag, "--clobber", str(listed))
        for extra in {f.name for f in folder.iterdir()} - {f.name for f in [*files, listed]}:
            tell("gh", "release", "delete-asset", tag, extra, "--yes")
        print(listed.read_text(encoding="utf-8"), end="")
    print(f"{tag} est prête. Relire le brouillon sur GitHub, puis le publier à la main.")


def main() -> int:
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description="Prépare une release d'AstroCraft, en brouillon.")
    parser.add_argument("step", choices=["draft", "fetch", "send", "finish"])
    parser.add_argument("--folder", type=Path, default=ROOT / "dist",
                        help="où sont les fichiers à envoyer (dist)")
    chosen, tag = parser.parse_args(), f"v{version()}"
    try:
        {"draft": lambda: draft(tag), "fetch": lambda: fetch(tag),
         "send": lambda: send(tag, chosen.folder.resolve()),
         "finish": lambda: finish(tag)}[chosen.step]()
    except Refused as e:
        print(f"Refusé : {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
