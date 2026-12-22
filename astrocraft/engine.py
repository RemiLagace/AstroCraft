"""Moteur compilé (dossier `native/`), facultatif.

Sans lui, `native` vaut None et le même calcul se fait avec NumPy et OpenCV, plus lentement.
`ASTROCRAFT_NATIVE=0` force ce choix.
"""

import os

try:
    import astrocraft_native as native
except ImportError:
    native = None
if os.environ.get("ASTROCRAFT_NATIVE") == "0":
    native = None
