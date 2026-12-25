"""Recette : tout ce qu'il faut pour refaire l'image finale à partir des photos brutes.

C'est un JSON lisible, enregistré à côté des exports ET dans les métadonnées de chaque image.
Il ne contient ni chemin de dossier ni position GPS : l'image est faite pour être partagée.
Les photos sont reconnues par leur empreinte, même renommées ou déplacées.
"""

import json
import re
import struct
import time
import zlib

from . import SOFTWARE, catalogue, develop, pipeline, skymap, stacking
from .errors import UserError
from .project import Project, read_settings

FORMAT = "astrocraft-recipe"
FORMAT_VERSION = 1
MAX_SIZE = 32 * 2**20
KEYWORD = b"AstroCraft"


def algorithms() -> dict:
    # « sky » seulement avec le catalogue : l'autre méthode donne une image différente
    sky = {"sky": skymap.VERSION} if catalogue.method() == "catalogue" else {}
    fast = {"fast": True} if read_settings()["fast"] else {}  # ne se refait pas à l'identique
    return {"stack": stacking.VERSION, "optics": pipeline.OPTICS_VERSION,
            "starless": pipeline.STARLESS_VERSION, **sky, **fast, "develop": develop.VERSION}


def build(project: Project, recipe: dict | None = None) -> dict:
    data = project.data
    frames = pipeline.graded(project)
    reference = next((f for f in frames if f["id"] == data["reference"]), None)
    inputs = [{"id": f["id"], "name": f["name"], "kind": f["kind"], "filter": f["filter"],
               "exposure": f["exposure"], "date": f["date"], "size": f["size"], "used": f["keep"]}
              for f in frames if f["kind"] != "stacked"]
    return {
        "format": FORMAT,
        "format_version": FORMAT_VERSION,
        "software": SOFTWARE,
        "algorithms": algorithms(),
        "saved": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "name": data["name"],
        "stack": {"rejection": data["rejection"], "reference": reference and reference["id"],
                  "pixels": data["pixels"], "trails": data["trails"],
                  "clouds": data["clouds"]},
        "develop": recipe if recipe is not None else data["recipe"],
        "result": [{k: b[k] for k in ("filter", "count", "exposure")} for b in data["built"]],
        "inputs": inputs,
    }


def dumps(recipe: dict) -> bytes:
    return json.dumps(recipe, ensure_ascii=True, separators=(",", ":")).encode("ascii")


# --------------------------------------------------------------- dans une image

# Chaque format a aussi un champ standard, « Software », que montrent les autres logiciels.

def _exif() -> bytes:
    """Segment EXIF avec une seule étiquette, « Software » (305)."""
    text = SOFTWARE.encode("ascii") + b"\0"
    body = b"Exif\0\0MM\0*" + struct.pack(">IHHHIII", 8, 1, 305, 2, len(text), 26, 0) + text
    return b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body


def embed_jpeg(jpeg: bytes, recipe: bytes) -> bytes:
    """Segments « commentaire » (COM), limités à 64 Ko chacun."""
    size = 65000
    parts = [recipe[i : i + size] for i in range(0, len(recipe), size)]
    out = _exif()
    for i, part in enumerate(parts, 1):
        body = KEYWORD + b" %d/%d\n" % (i, len(parts)) + part
        out += b"\xff\xfe" + struct.pack(">H", len(body) + 2) + body
    at = 2
    while jpeg[at : at + 1] == b"\xff" and 0xE0 <= jpeg[at + 1] <= 0xEF:  # après JFIF/EXIF
        at += 2 + struct.unpack(">H", jpeg[at + 2 : at + 4])[0]
    return jpeg[:at] + out + jpeg[at:]


def embed_png(png: bytes, recipe: bytes) -> bytes:
    out = b""
    for body in (b"tEXtSoftware\0" + SOFTWARE.encode("ascii"),
                 b"iTXt" + KEYWORD + b"\0\0\0\0\0" + recipe):
        out += struct.pack(">I", len(body) - 4) + body + struct.pack(">I", zlib.crc32(body))
    end = 8 + 12 + 13  # juste après l'en-tête IHDR
    return png[:end] + out + png[end:]


def _from_jpeg(data: bytes) -> bytes | None:
    at, parts = 2, {}
    while at + 4 <= len(data) and data[at] == 0xFF and data[at + 1] != 0xDA:
        size = struct.unpack(">H", data[at + 2 : at + 4])[0]
        body = data[at + 4 : at + 2 + size]
        if data[at + 1] == 0xFE:
            m = re.match(rb"AstroCraft (\d+)/(\d+)\n", body)
            if m:
                parts[int(m[1])] = body[m.end() :]
        at += 2 + size
    return b"".join(parts[k] for k in sorted(parts)) or None


def _from_png(data: bytes) -> bytes | None:
    at = 8
    while at + 12 <= len(data):
        size = struct.unpack(">I", data[at : at + 4])[0]
        kind, body = data[at + 4 : at + 8], data[at + 8 : at + 8 + size]
        if kind == b"iTXt" and body.startswith(KEYWORD + b"\0\0\0\0\0"):
            return body[len(KEYWORD) + 5 :]
        at += 12 + size
    return None


def _from_tiff(data: bytes) -> bytes | None:
    import io

    import tifffile

    with tifffile.TiffFile(io.BytesIO(data)) as t:
        text = t.pages[0].description
    return text.encode() if text else None


def load(data: bytes) -> dict:
    """Lit une recette depuis un .json, .jpg, .png ou .tif."""
    try:
        if data[:2] == b"\xff\xd8":
            raw = _from_jpeg(data)
        elif data[:8] == b"\x89PNG\r\n\x1a\n":
            raw = _from_png(data)
        elif data[:4] in (b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"):
            raw = _from_tiff(data)
        else:
            raw = data
        recipe = json.loads(raw) if raw else None
    except Exception as e:  # fichier quelconque ou abîmé
        raise UserError("not_a_recipe") from e
    if not isinstance(recipe, dict) or recipe.get("format") != FORMAT:
        raise UserError("not_a_recipe")
    if not isinstance(recipe.get("format_version"), int) or \
            recipe["format_version"] > FORMAT_VERSION:
        raise UserError("recipe_too_new")
    try:
        return check(recipe)
    except (TypeError, ValueError, AttributeError) as e:
        raise UserError("not_a_recipe") from e


def check(recipe: dict) -> dict:
    """Ne garde que ce qu'on comprend : une recette peut venir de n'importe qui."""
    stack = recipe.get("stack") if isinstance(recipe.get("stack"), dict) else {}
    develop_ = recipe.get("develop") if isinstance(recipe.get("develop"), dict) else {}
    inputs = []
    for f in recipe.get("inputs") or []:
        if isinstance(f, dict) and isinstance(f.get("id"), str):
            inputs.append({"id": f["id"][:64], "name": str(f.get("name", ""))[:200],
                           "used": bool(f.get("used"))})
    rejection = str(stack.get("rejection"))
    here, made = algorithms(), recipe.get("algorithms")
    return {
        "name": str(recipe.get("name") or "")[:80],
        "rejection": rejection if rejection in stacking.REJECTION else "normal",
        "pixels": stacking.clean_fixes(stack.get("pixels")),
        "trails": stacking.clean_trails(stack.get("trails")),
        "clouds": stacking.clean_clouds(stack.get("clouds")),
        "reference": str(stack.get("reference") or "")[:64] or None,
        "develop": develop_,
        "inputs": inputs,
        "same_algorithms": recipe.get("algorithms") == here and not here.get("fast"),
        "fast": bool(here.get("fast") or isinstance(made, dict) and made.get("fast") is True),
    }


def apply(project: Project, recipe: dict) -> None:
    project.update(
        rejection=recipe["rejection"],
        reference=recipe["reference"],
        pixels=recipe["pixels"],
        trails=recipe["trails"],
        clouds=recipe["clouds"],
        recipe=develop.sanitize(recipe["develop"]),
        overrides={f["id"]: f["used"] for f in recipe["inputs"]},
        wanted=[{"id": f["id"], "name": f["name"], "used": f["used"]}
                for f in recipe["inputs"]],
    )
