"""Les calculs du moteur Rust, appelés un par un (`rust/develop/examples/outils.rs`).

Pour ce que les routes ne montrent pas : la justesse d'un alignement, d'une pile ou d'un retrait
d'étoiles, comparée à une vérité connue. Rien ici ne dépend de la version Python.
"""

import ctypes
import json
import shutil
import struct
from pathlib import Path

import numpy as np
from rustengine import compiled


class ToolError(Exception):
    """Une erreur du moteur. `code` est celui que recevrait l'interface."""

    def __init__(self, error: dict):
        super().__init__(json.dumps(error, ensure_ascii=False))
        self.code = error["code"]


class Tools:
    def __init__(self, folder: Path):
        # Une copie : sous Windows, une bibliothèque chargée ne peut plus être recompilée
        path = shutil.copy(compiled("-p", "astrocraft-develop", "--example", "outils"), folder)
        self.lib = ctypes.CDLL(str(path))
        self.lib.outil_run.restype = ctypes.c_void_p
        self.lib.outil_run.argtypes = [ctypes.c_char_p, ctypes.c_size_t,
                                       ctypes.POINTER(ctypes.c_size_t)]
        self.lib.outil_free.argtypes = [ctypes.c_void_p, ctypes.c_size_t]

    def run(self, what: str, /, *images, **args):
        """Valeur et images rendues par un calcul. Une image : (h, w) ou (couleurs, h, w)."""
        given = [np.ascontiguousarray(a if a.ndim == 3 else a[None],
                                      np.float32) for a in map(np.asarray, images)]
        head = json.dumps({"name": what, "args": args, "images": [a.shape for a in given]},
                          default=lambda v: v.tolist()).encode()
        data = struct.pack("<I", len(head)) + head + b"".join(a.tobytes() for a in given)
        length = ctypes.c_size_t()
        raw = self.lib.outil_run(data, len(data), ctypes.byref(length))
        out = ctypes.string_at(raw, length.value)
        self.lib.outil_free(raw, length)
        at = 4 + struct.unpack_from("<I", out)[0]
        answer, made = json.loads(out[4:at]), []
        for shape in answer["images"]:
            count = int(np.prod(shape))
            made.append(np.frombuffer(out, np.float32, count, at).reshape(shape))
            at += 4 * count
        if "error" in answer:
            raise ToolError(answer["error"])
        return answer["value"], made

    def value(self, what: str, /, *images, **args):
        """Calcul qui rend une valeur."""
        return self.run(what, *images, **args)[0]

    def image(self, what: str, /, *images, **args) -> np.ndarray:
        """Calcul qui rend une image d'une seule couleur."""
        return self.run(what, *images, **args)[1][0][0]

    def photos(self, *paths) -> list[dict]:
        """Ce que dit l'en-tête de chaque photo."""
        return [self.value("read_photo", path=str(p)) for p in paths]

    def stack(self, paths, files=(), rejection="normal", reference=0, stuck=()):
        """Analyse et empile : (pile en couleurs, description, poses utilisées par pixel).

        La pose `reference` fixe le cadrage ; `files` : les darks, flats et bias du dossier.
        """
        about, (data, used) = self.run(
            "stack", lights=self.photos(*paths), files=list(files), rejection=rejection,
            reference=reference, stuck=stuck)
        return data, about, used[0]
