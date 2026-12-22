# Recette PyInstaller : un dossier avec Python, les bibliothèques et AstroCraft.
import sys
from pathlib import Path

from PyInstaller.utils.hooks import collect_submodules

ROOT = Path(SPECPATH).parent
PACKAGE = ROOT / "astrocraft"

found = Analysis(
    [str(ROOT / "packaging" / "start.py")],
    pathex=[str(ROOT)],
    datas=[(str(PACKAGE / "web"), "astrocraft/web"),
           (str(PACKAGE / "rig" / "targets.json"), "astrocraft/rig")],
    # SciPy charge ces modules par leur nom : PyInstaller ne les voit pas
    hiddenimports=["astrocraft_native", *collect_submodules("scipy._external.array_api_compat")],
    excludes=["tkinter", "matplotlib", "IPython", "pytest", "PIL", "pandas"],
)
windows = sys.platform == "win32"  # là, une console ouvrirait une fenêtre noire de plus
program = EXE(PYZ(found.pure), found.scripts, exclude_binaries=True, name="astrocraft",
              console=not windows, upx=False,
              icon=str(ROOT / "packaging" / "windows" / "astrocraft.ico") if windows else None)
COLLECT(program, found.binaries, found.datas, name="astrocraft", upx=False)
