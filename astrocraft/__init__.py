from pathlib import Path

__version__ = "0.1.0"
COMMIT = None  # seule l'application native est encore fabriquée, et connaît le sien
SOFTWARE = f"AstroCraft {__version__}"  # écrit dans les images exportées

# Partagés avec l'application native, qui les garde : cette version ne marche que dans le dépôt
APP = Path(__file__).parents[1] / "app"  # textes et icône
TARGETS = Path(__file__).parents[1] / "rust" / "rig" / "src" / "targets.json"
