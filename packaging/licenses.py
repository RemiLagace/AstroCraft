"""Rassemble les licences de tout ce que l'exécutable contient."""

import shutil
import sys
from importlib.metadata import distributions
from pathlib import Path

ROOT = Path(__file__).parent.parent
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
shutil.copy(ROOT / "LICENSE", out / "AstroCraft.txt")
shutil.copy(ROOT / "native" / "sep" / "LGPL_LICENSE.txt", out / "SEP.txt")
for dist in distributions():
    for file in dist.files or []:
        name = file.name.lower()
        if "dist-info" in str(file) and name.startswith(("licen", "copying", "notice", "author")):
            target = out / dist.metadata["Name"] / file.name
            target.parent.mkdir(exist_ok=True)
            shutil.copy(dist.locate_file(file), target)
base = Path(sys.base_prefix)  # sous Windows, la licence est à la racine
python = next((p for p in (base / "LICENSE.txt", *base.glob("lib/python3*/LICENSE.txt"))
               if p.is_file()), None)
if python is None:
    raise SystemExit("licence de Python introuvable")
shutil.copy(python, out / "Python.txt")
