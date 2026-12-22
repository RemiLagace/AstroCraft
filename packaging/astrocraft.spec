# Recette PyInstaller : un dossier avec Python, les bibliothèques et AstroCraft.
import sys
from importlib.metadata import version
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
mac = sys.platform == "darwin"
windows = sys.platform == "win32"  # là, une console ouvrirait une fenêtre noire de plus
program = EXE(PYZ(found.pure), found.scripts, exclude_binaries=True, name="astrocraft",
              console=not (windows or mac), upx=False,
              icon=str(ROOT / "packaging" / "windows" / "astrocraft.ico") if windows else None)
folder = COLLECT(program, found.binaries, found.datas, name="astrocraft", upx=False)

if mac:
    MACOS = ROOT / "packaging" / "macos"
    number = version("astrocraft")
    reasons = ("LocalNetwork", "DesktopFolder", "DocumentsFolder", "DownloadsFolder",
               "RemovableVolumes", "NetworkVolumes")
    BUNDLE(folder, name="AstroCraft.app", icon=str(MACOS / "astrocraft.icns"), version=number,
           bundle_identifier="io.github.remilagace.astrocraft",
           info_plist={"CFBundleDisplayName": "AstroCraft", "CFBundleVersion": number,
                       "CFBundleDevelopmentRegion": "en",
                       "LSUIElement": True,  # l'interface est dans le navigateur : rien dans le Dock
                       # Les vraies phrases, en deux langues, sont dans InfoPlist.strings
                       **{f"NS{name}UsageDescription": "AstroCraft" for name in reasons}})
