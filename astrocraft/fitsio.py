"""Lecture d'images FITS par morceaux, sans charger tout le fichier en mémoire."""

import re
import warnings
from pathlib import Path

import numpy as np
from astropy.io import fits

from .engine import native
from .library import image_hdu


def bottom_up(header) -> bool:
    """Vrai si la première ligne du fichier est le bas de l'image."""
    order = str(header.get("ROWORDER", "")).strip().upper()
    if order in ("TOP-DOWN", "BOTTOM-UP"):
        return order == "BOTTOM-UP"
    # Convention FITS sans mention contraire... que ces appareils ne suivent pas (vérifié en
    # comparant leurs images au ciel) : elles sortiraient en miroir.
    maker = " ".join(str(header.get(k, "")) for k in ("INSTRUME", "CREATOR", "TELESCOP", "ORIGIN",
                                                      "OBSERVER"))
    return not re.search(r"seestar|asiair|dwarf|telescope ?live", maker, re.IGNORECASE)


class FitsImage:
    """Image en virgule flottante, orientée comme à l'écran (ligne 0 en haut)."""

    def __init__(self, path: str | Path):
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            self._hdus = fits.open(path, memmap=True, do_not_scale_image_data=True)
        _, hdu = image_hdu(self._hdus)
        if hdu is None:
            raise ValueError(f"aucune image dans {path}")
        self.header = hdu.header
        data = hdu.data
        self._data = data if data.ndim == 3 else data[None]
        self.channels, self.height, self.width = self._data.shape
        self._scale = float(self.header.get("BSCALE", 1))
        self._zero = float(self.header.get("BZERO", 0))
        bitpix = int(self.header["BITPIX"])
        self._unit = 1.0 / (2.0**bitpix - 1) if bitpix > 0 else 1.0
        if bitpix < 0:  # décimaux : déjà entre 0 et 1, ou restés dans l'échelle 16 bits ?
            sample = self._data[0, ::16, ::16] * self._scale + self._zero
            if np.nanpercentile(sample, 99) > 2:
                self._unit = 1.0 / 65535
        self._flip = bottom_up(self.header)

    def read(self, channel=0, y0=0, y1=None, x0=0, x1=None, step=1) -> np.ndarray:
        y1 = self.height if y1 is None else y1
        x1 = self.width if x1 is None else x1
        plane = self._data[channel]
        if self._flip:
            plane = plane[::-1]
        if native and step == 1:
            part = plane[y0:y1, x0:x1]
            if part.size and part.strides[1] == part.itemsize:
                kind = part.dtype
                part = part.astype(kind.newbyteorder(">"), copy=False)
                bits = kind.itemsize * (-8 if kind.kind == "f" else 8)
                if kind.kind in "if" or kind == np.uint8:
                    return native.decode(part.view(np.uint8), bits, self._scale * self._unit,
                                         self._zero * self._unit)
        out = np.array(plane[y0:y1:step, x0:x1:step], dtype=np.float32)  # copie native
        out *= self._scale * self._unit
        out += self._zero * self._unit
        return np.nan_to_num(out, copy=False)

    def close(self) -> None:
        self._data = None
        self._hdus.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
