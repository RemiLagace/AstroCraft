from pathlib import Path

__version__ = "0.1.0"

_commit = Path(__file__).with_name("commit.txt")  # ajouté dans l'exécutable (astrocraft.spec)
COMMIT = (_commit.read_text(encoding="utf-8").strip() if _commit.is_file() else "") or None
# Écrit dans les images exportées
SOFTWARE = f"AstroCraft {__version__}" + (f" ({COMMIT})" if COMMIT else "")
