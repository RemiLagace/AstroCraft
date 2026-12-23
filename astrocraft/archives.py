"""Archives publiques : trouver des images FITS de vrais observatoires et les télécharger.

    nom ──► position ──► recherche par source ──► ensembles ──► téléchargement ──► FITS simples

Un « ensemble » est ce qu'un débutant veut vraiment : des fichiers qui vont ensemble (même
télescope, même caméra, même cadrage), pas une liste de fichiers épars.

Sources, toutes consultées sans compte (décembre 2026) :
- lco  : Las Cumbres Observatory, poses individuelles calibrées, à empiler. CC BY-NC 4.0.
- jwst, hst : archive MAST du STScI (NASA/ESA), images déjà empilées. Domaine public.
- sky  : Digitized Sky Survey 2 par le service hips2fits du CDS, tout le ciel. CC BY-NC-SA 4.0.
Écartées : SkyView (mêmes plaques que « sky »), l'archive de l'ESA (mêmes fichiers que MAST),
NOIRLab (nuits techniques, difficiles à trier pour un débutant), Pan-STARRS par hips2fits
(l'échelle des intensités y change d'un filtre à l'autre).

Vie privée : rien ne part sans un geste de l'utilisateur, et rien d'autre que l'objet cherché.
Sécurité : https seulement, vers les seuls hôtes de HOSTS (vérifiés à chaque redirection) ; les
adresses restent ici, l'interface ne manipule que des numéros d'ensembles déjà trouvés.
"""

import hashlib
import json
import math
import os
import re
import shutil
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import warnings
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import UTC, datetime
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np
from astropy.io import fits
from astropy.wcs import WCS

from . import __version__
from .errors import UserError
from .project import slugify

HOSTS = {
    "mast.stsci.edu",
    "archive-api.lco.global",
    "thumbnails.lco.global",
    "archive-lco-global.s3.us-west-2.amazonaws.com",
    "thumbnails-lco-global.s3.us-west-2.amazonaws.com",
    "alasky.cds.unistra.fr",
    "downloads.sourceforge.net",  # catalogue d'étoiles, voir catalogue.py
}
MIRRORS = ".dl.sourceforge.net"  # SourceForge envoie vers l'un de ses nombreux miroirs
MAST = "https://mast.stsci.edu/api/v0/invoke"
MAST_FILE = "https://mast.stsci.edu/api/v0.1/Download/file?uri="
LCO = "https://archive-api.lco.global/frames/"
LCO_THUMB = "https://thumbnails.lco.global/"
HIPS = "https://alasky.cds.unistra.fr/hips-image-services/hips2fits"

SOURCES = [
    {"id": "lco", "kind": "exposures", "license": "CC BY-NC 4.0",
     "url": "https://lco.global/observatory/acknowledgments/"},
    {"id": "jwst", "kind": "finished", "license": None,
     "url": "https://archive.stsci.edu/publishing/mission-acknowledgements"},
    {"id": "hst", "kind": "finished", "license": None,
     "url": "https://archive.stsci.edu/publishing/mission-acknowledgements"},
    {"id": "sky", "kind": "finished", "license": "CC BY-NC-SA 4.0",
     "url": "https://archive.stsci.edu/dss/copyright.html"},
]
# Cibles dont les ensembles ont été vérifiés : source à montrer en premier
SUGGESTIONS = ["M51", "M16", "M42", "NGC7293", "M83", "M1"]

MAX_FILE = 1_500_000_000  # octets, par fichier
MAX_TOTAL = 8_000_000_000  # octets, par téléchargement
MAX_ANSWER = 30_000_000  # une réponse de recherche
MAX_PREVIEW = 15_000_000
MAX_PIXELS = 250_000_000  # une image plus grande ne tiendrait pas en mémoire
MAX_SIDE = 40_000
FINISHED_PIXELS = 50_000_000  # une image finie plus grande est réduite
PER_FILTER = 12  # photos par filtre proposées d'emblée
MAX_PER_FILTER = 100
MAX_SETS = 8  # par source
MIN_COUNT = 3  # moins de poses que cela ne s'empile pas vraiment
CHUNK = 1 << 18
BLOCK = 2880  # un fichier FITS est fait de blocs de cette taille
CACHE_SECONDS = 3600

# Filtres dont le nom d'origine a un équivalent chez nous ; les autres gardent leur nom.
LINES = {"h-alpha": "Ha", "halpha": "Ha", "ha": "Ha", "o-iii": "OIII", "oiii": "OIII",
         "s-ii": "SII", "sii": "SII"}
LCO_BROAD = {"b": "B", "v": "G", "rp": "R", "r": "R", "w": "L", "clear": "L"}
LCO_FILTERS = {*LINES, *LCO_BROAD, "gp", "ip", "i", "zs", "up", "u", "h-beta", "y"}
HST_FILTERS = {"F656N": "Ha", "F657N": "Ha", "F658N": "Ha", "F502N": "OIII", "F673N": "SII",
               "F435W": "B", "F438W": "B", "F439W": "B", "F555W": "G", "F625W": "R",
               "F675W": "R"}
WAVES = {"B": 445, "V": 551, "up": 354, "gp": 475, "rp": 622, "ip": 755, "zs": 870}

APERTURES = {"0m4": "0.4 m", "1m0": "1 m", "2m0": "2 m"}


# --------------------------------------------------------------- réseau

def allowed(url: str) -> bool:
    try:
        parts = urllib.parse.urlsplit(url)
        known = parts.hostname in HOSTS or (parts.hostname or "").endswith(MIRRORS)
        return (parts.scheme == "https" and known
                and parts.port in (None, 443) and parts.username is None)
    except ValueError:
        return False


class _Redirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not allowed(newurl):
            raise UserError("archive_unreachable", source=req.host)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


_opener = urllib.request.build_opener(_Redirects)


def connect(url: str, data: bytes | None = None, span: tuple | None = None, timeout=30):
    """Ouvre une adresse permise. Rien n'identifie l'utilisateur ni son projet."""
    host = urllib.parse.urlsplit(url).hostname or ""
    if not allowed(url):
        raise UserError("archive_unreachable", source=host)
    headers = {"User-Agent": f"AstroCraft/{__version__}", "Accept-Encoding": "identity"}
    if span:
        headers["Range"] = f"bytes={span[0]}-{span[1] - 1}"
    try:
        return _opener.open(urllib.request.Request(url, data, headers), timeout=timeout)
    except urllib.error.HTTPError as e:
        code = "archive_refused" if e.code in (403, 429) else "archive_unreachable"
        raise UserError(code, source=host) from e
    except (OSError, ValueError) as e:  # URLError et TimeoutError compris
        raise UserError("archive_unreachable", source=host) from e


def fetch(url: str, limit: int, data: bytes | None = None, span=None, timeout=30) -> bytes:
    try:
        with connect(url, data, span, timeout) as r:
            body = r.read(limit + 1)
    except (OSError, ValueError) as e:
        raise UserError("archive_unreachable",
                        source=urllib.parse.urlsplit(url).hostname or "") from e
    if len(body) > limit:
        raise UserError("file_too_big")
    return body


def fetch_json(url: str, data: bytes | None = None, timeout=30):
    try:
        return json.loads(fetch(url, MAX_ANSWER, data, timeout=timeout))
    except ValueError as e:
        raise UserError("archive_unreachable",
                        source=urllib.parse.urlsplit(url).hostname or "") from e


def mast(service: str, params: dict, **options) -> dict:
    request = {"service": service, "params": params, "format": "json", **options}
    if service == "Mast.Name.Lookup":  # ce service lit son format ailleurs que les autres
        request = {"service": service, "params": {**params, "format": "json"}}
    data = urllib.parse.urlencode({"request": json.dumps(request)}).encode()
    return fetch_json(MAST, data, timeout=75)


# --------------------------------------------------------------- mémoire des recherches

_lock = threading.Lock()
_sets: dict[str, dict] = {}  # numéro -> ensemble complet, adresses comprises
_answers: dict[tuple, tuple] = {}  # (source, ra, dec) -> (heure, numéros)
_previews: dict[str, bytes] = {}


def remember(found: list[dict]) -> None:
    with _lock:
        for s in found:
            _sets.pop(s["id"], None)
            _sets[s["id"]] = s
        while len(_sets) > 400:
            _sets.pop(next(iter(_sets)))


def known(set_id: str) -> dict:
    with _lock:
        found = _sets.get(set_id)
    if not found:
        raise UserError("archive_expired")
    return found


def public(s: dict) -> dict:
    """Ce que voit l'interface : aucune adresse."""
    out = {k: v for k, v in s.items() if not k.startswith("_")}
    out["filters"] = [{k: v for k, v in f.items() if not k.startswith("_")}
                      for f in s["filters"]]
    return out


def make_set(source: str, key: str, **fields) -> dict:
    """Complète un ensemble ; le même ensemble garde le même numéro d'une recherche à l'autre."""
    number = hashlib.sha256(f"{source}|{key}".encode()).hexdigest()[:16]
    filters = fields["filters"]
    chosen = suggest(filters)
    for f in filters:
        f["chosen"] = f["name"] in chosen
    sizes = [None if f["bytes"] is None else f["bytes"] * f["count"] for f in filters]
    return {"id": number, "source": source,
            "files": sum(f["count"] for f in filters),
            "bytes": None if None in sizes else sum(sizes),
            "license": next(s["license"] for s in SOURCES if s["id"] == source), **fields}


def suggest(filters: list[dict]) -> set[str]:
    """Filtres cochés d'emblée : de quoi faire une image en couleurs, sans tout télécharger."""
    names = [f["name"] for f in filters]
    if len(names) <= 3:
        return set(names)
    trios = [t for t in (("SII", "Ha", "OIII"), ("R", "G", "B")) if set(t) <= set(names)]
    if trios:
        count = {f["name"]: f["count"] for f in filters}
        return set(max(trios, key=lambda t: min(count[n] for n in t)))
    order = [f["name"] for f in sorted(filters, key=lambda f: f["wavelength"] or 600)]
    return {order[0], order[len(order) // 2], order[-1]}


# --------------------------------------------------------------- nom -> position

@lru_cache(maxsize=1)
def catalogue() -> list[dict]:
    path = Path(__file__).parent / "rig" / "targets.json"
    return json.loads(path.read_text(encoding="utf-8"))


def suggestions() -> list[dict]:
    by_id = {t["id"]: t for t in catalogue()}
    return [{"id": i, "name": by_id[i]["name"]} for i in SUGGESTIONS if i in by_id]


def simple(text: str) -> str:
    return slugify(str(text)).replace("-", "").lower()


def coordinates(text: str) -> tuple[float, float] | None:
    """« 202.47 47.2 » en degrés, ou « 13:29:52 +47:11:43 » en heures puis degrés."""
    number = r"(\d+(?:\.\d+)?)"
    found = re.fullmatch(rf"{number}[\s,;]+([+-]?){number}", text)
    if found:
        ra, dec = float(found[1]), float(found[3])
        sign = found[2]
    else:
        part = r"(\d{1,3})[\s:hd°]+(\d{1,2})[\s:m'′]+(\d{1,2}(?:\.\d+)?)[s\"″]?"
        found = re.fullmatch(rf"{part}[\s,;]+([+−-]?)\s*{part}", text)
        if not found:
            return None
        g = found.groups()
        ra = 15 * (int(g[0]) + int(g[1]) / 60 + float(g[2]) / 3600)
        dec, sign = int(g[4]) + int(g[5]) / 60 + float(g[6]) / 3600, g[3]
    dec = -dec if sign in ("-", "−") else dec
    if not (0 <= ra < 360 and -90 <= dec <= 90):
        raise UserError("invalid_coordinates")
    return ra, dec


def resolve(text: str) -> dict:
    """{name, ra, dec, size} ; size = grandeur apparente en degrés, ou None."""
    text = " ".join("".join(c if c.isprintable() else " " for c in text).split())[:80]
    if not text:
        raise UserError("archive_not_found", name="")
    position = coordinates(text)
    if position:
        return {"name": text, "ra": position[0], "dec": position[1], "size": None}
    wanted = simple(text)
    for t in catalogue():  # les cibles connues se passent du réseau, en français comme en anglais
        names = (t["id"], *t["name"].values())
        if wanted in {simple(n) for n in names}:
            return {"name": t["id"], "ra": t["ra"], "dec": t["dec"], "size": t["size"] / 60}
    return _resolve_online(text)


@lru_cache(maxsize=200)
def _resolve_online(text: str) -> dict:
    answer = mast("Mast.Name.Lookup", {"input": text})
    try:
        found = answer["resolvedCoordinate"][0]
        ra, dec = float(found["ra"]), float(found["decl"])
    except (KeyError, IndexError, TypeError, ValueError) as e:
        raise UserError("archive_not_found", name=text) from e
    size = 2 * number(found.get("radius"))
    name = " ".join(str(found.get("canonicalName") or text).split())[:60]
    return {"name": name, "ra": ra, "dec": dec, "size": size if 0 < size < 10 else None}


def number(value, default=0.0) -> float:
    try:
        value = float(value)
    except (TypeError, ValueError):
        return default
    return value if math.isfinite(value) else default


# --------------------------------------------------------------- recherche

def search(target: dict, source: str) -> list[dict]:
    """Ensembles d'une source autour de la cible, les plus utiles d'abord."""
    finders = {"lco": search_lco, "jwst": search_space, "hst": search_space, "sky": search_sky}
    if source not in finders:
        raise UserError("invalid", field="source")
    key = (source, round(target["ra"], 3), round(target["dec"], 3))
    with _lock:
        when, ids = _answers.get(key, (0, []))
        found = [_sets.get(i) for i in ids]
    if time.time() - when < CACHE_SECONDS and None not in found:
        return found
    found = finders[source](target, source)
    remember(found)
    with _lock:
        _answers[key] = (time.time(), [s["id"] for s in found])
        while len(_answers) > 200:
            _answers.pop(next(iter(_answers)))
    return found


def separation(ra1, dec1, ra2, dec2) -> float:
    """Écart en degrés, exact pour les petits angles."""
    dra = (ra1 - ra2 + 180) % 360 - 180
    return math.hypot(dra * math.cos(math.radians((dec1 + dec2) / 2)), dec1 - dec2)


# ------------------------- Las Cumbres : des poses à empiler

def lco_names(originals: set[str]) -> dict[str, str]:
    """Nom chez nous de chaque filtre d'un ensemble LCO.

    B, V et R ont un équivalent direct. Les filtres Sloan g', r', i' sont décalés vers le
    rouge : sans B ni V, l'usage est i' en rouge, r' en vert et g' en bleu.
    """
    low = {o: o.lower() for o in originals}
    sloan = {"gp", "rp", "ip"} <= set(low.values()) and not {"b", "v"} & set(low.values())
    table = {**LINES, **LCO_BROAD}
    if sloan:
        table |= {"ip": "R", "rp": "G", "gp": "B"}
    elif "v" not in low.values():
        table["gp"] = "G"
    out, used = {}, set()
    for o in sorted(originals):
        name = table.get(low[o], re.sub(r"[^A-Za-z0-9]", "", o)[:12])
        out[o] = name if name not in used else re.sub(r"[^A-Za-z0-9]", "", o)[:12]
        used.add(out[o])
    return out


def footprint(area) -> tuple[float, float, float] | None:
    """Centre et hauteur du champ, en degrés."""
    try:
        points = [(float(x), float(y)) for x, y in area["coordinates"][0]]
    except (KeyError, IndexError, TypeError, ValueError):
        return None
    ra0 = points[0][0]
    ras = [(x - ra0 + 180) % 360 - 180 for x, _ in points]
    decs = [y for _, y in points]
    return ((ra0 + (min(ras) + max(ras)) / 2) % 360, (min(decs) + max(decs)) / 2,
            max(decs) - min(decs))


def lco_page(target: dict, offset: int, element: str | None) -> list[dict]:
    query = {"public": "true", "reduction_level": 91, "configuration_type": "EXPOSE",
             "covers": f"POINT({target['ra']:.5f} {target['dec']:.5f})",
             "limit": 100, "offset": offset}  # 100 : maximum sans compte
    if element:
        query["primary_optical_element"] = element
    answer = fetch_json(f"{LCO}?{urllib.parse.urlencode(query)}", timeout=45)
    frames = answer.get("results") if isinstance(answer, dict) else None
    return frames if isinstance(frames, list) else []


def search_lco(target: dict, source: str) -> list[dict]:
    # Sans compte : 1000 demandes par jour. Une recherche en coûte sept.
    pages = [(0, None), (100, None), (200, None), (300, None),
             (0, "H-Alpha"), (0, "OIII"), (0, "SII")]
    with ThreadPoolExecutor(4) as pool:
        answers = list(pool.map(lambda p: lco_page(target, *p), pages))
    frames = {f["id"]: f for page in answers for f in page
              if isinstance(f, dict) and isinstance(f.get("id"), int)}
    groups = group_lco(target, list(frames.values()))[:MAX_SETS]
    with ThreadPoolExecutor(8) as pool:
        sizes = list(pool.map(lambda g: remote_size(g["filters"][0]["_files"][0]["url"]), groups))
    out = []
    for g, size in zip(groups, sizes, strict=True):
        for f in g["filters"]:
            f["bytes"] = size
        if size is None or size <= MAX_FILE:
            out.append(make_set("lco", g.pop("key"), **g))
    return out


def group_lco(target: dict, frames: list[dict]) -> list[dict]:
    """Regroupe les poses par télescope, caméra, programme et champ, puis par filtre."""
    groups: dict[tuple, list] = {}
    for f in frames:
        place = footprint(f.get("area"))
        original = str(f.get("primary_optical_element") or "")
        exposure = number(f.get("exposure_time"))
        if (not place or original.lower() not in LCO_FILTERS or exposure <= 0
                or not allowed(str(f.get("url")))):
            continue
        ra, dec, field = place
        item = {"id": f["id"], "name": str(f.get("basename") or f["id"]), "url": f["url"],
                "original": original, "exposure": exposure, "ra": ra, "dec": dec,
                "field": field, "date": str(f.get("observation_date") or "")[:19],
                "camera": str(f.get("instrument_id") or "")[:12]}
        base = (str(f.get("telescope_id") or "")[:3].lower(), item["camera"][:2],
                str(f.get("proposal_id") or "")[:30], round(field, 1))
        # Même programme mais cadrage différent (mosaïque) : ensembles différents
        for n in range(6):
            group = groups.setdefault((*base, n), [])
            if not group or separation(ra, dec, group[0]["ra"], group[0]["dec"]) < field * 0.2:
                group.append(item)
                break
    out = []
    for key, items in groups.items():
        chosen = [c for c in (same_exposure(v) for v in by_filter(items).values()) if c]
        if not chosen:
            continue
        names = lco_names({c[0]["original"] for c in chosen})
        used = [i for c in chosen for i in c]
        telescope, _, programme, field, _ = key
        filters = [{"name": names[c[0]["original"]], "original": c[0]["original"],
                    "wavelength": WAVES.get(c[0]["original"]), "count": len(c),
                    "exposure": round(c[0]["exposure"], 1), "bytes": None, "_files": c}
                   for c in chosen]
        filters.sort(key=lambda f: rank(f["name"]))
        dates = sorted(i["date"] for i in used)
        aperture = APERTURES.get(telescope, telescope)
        usable = sum(min(len(c), PER_FILTER) for c in chosen)
        offset = separation(target["ra"], target["dec"], used[0]["ra"], used[0]["dec"])
        # Une couleur demande trois filtres ; un champ bien plus petit que l'objet déçoit
        score = usable * (1 + min(len(chosen), 3)) * (0.6 + 0.4 * (offset < field / 4))
        score *= min(1.0, field / (target["size"] or field)) ** 0.5
        score *= 0.1 if field > 1 else 1  # 140 Mo par photo
        # Dix fois plus de lumière compte, mais moins que la variété des filtres
        score *= sum(min(len(c), PER_FILTER) * c[0]["exposure"] for c in chosen) ** 0.3
        colours = {i["original"].lower() for i in used}
        out.append({
            # Un même programme photographie plusieurs objets : la position fait partie de la clé
            "key": "|".join(map(str, (*key, round(target["ra"], 2), round(target["dec"], 2)))),
            "title": target["name"], "kind": "exposures",
            "telescope": f"Las Cumbres Observatory {aperture}",
            "instrument": "/".join(sorted({i["camera"] for i in used})[:4]),
            "date": dates[0][:10], "date_end": dates[-1][:10], "field": round(field, 2),
            "filters": filters, "preview": True,
            "credit": f"Images taken with the {aperture} telescopes operated by Las Cumbres "
                      f"Observatory, program {programme}. CC BY-NC 4.0",
            "_preview": lco_thumbnails(used, {"b", "v", "rp"} <= colours), "_score": score})
    return sorted(out, key=lambda g: -g["_score"])


def by_filter(items: list[dict]) -> dict[str, list]:
    out: dict[str, list] = {}
    for i in items:
        out.setdefault(i["original"], []).append(i)
    return out


def same_exposure(items: list[dict]) -> list[dict] | None:
    """Les poses de même durée (à 5 % près) qui donnent le plus de lumière en tout."""
    best = None
    for start in {round(i["exposure"], 1) for i in items}:
        same = [i for i in items if abs(i["exposure"] - start) <= 0.05 * start]
        if len(same) >= MIN_COUNT:
            light = min(len(same), PER_FILTER) * start
            if best is None or light > best[0]:
                best = (light, same)
    return sorted(best[1], key=lambda i: i["date"], reverse=True) if best else None


def rank(name: str) -> int:
    order = ("L", "R", "G", "B", "Ha", "OIII", "SII")
    return order.index(name) if name in order else len(order)


def lco_thumbnails(items: list[dict], colour: bool) -> list[str]:
    first = items[0]["id"]
    urls = [f"{LCO_THUMB}{int(first)}/?width=480"]
    return [f"{urls[0]}&color=true", *urls] if colour else urls


def remote_size(url: str) -> int | None:
    """Taille d'un fichier distant, en ne demandant que son premier octet."""
    try:
        with connect(url, span=(0, 1), timeout=20) as r:
            return total_size(r)
    except (UserError, OSError, ValueError):
        return None


def total_size(response) -> int | None:
    found = re.search(r"/(\d+)$", (response.headers.get("Content-Range") or "").strip())
    return int(found[1]) if found else None


# ------------------------- Webb et Hubble : des images déjà empilées

SPACE = {
    "jwst": {"collection": "JWST", "telescope": "James Webb Space Telescope",
             "agencies": "NASA, ESA, CSA, STScI"},
    "hst": {"collection": "HST", "telescope": "Hubble Space Telescope",
            "agencies": "NASA, ESA, STScI"},
}
COLUMNS = ("obs_collection,provenance_name,instrument_name,filters,target_name,obs_id,"
           "proposal_id,t_exptime,t_min,dataURL,jpegURL,s_ra,s_dec,dataRights")


def search_space(target: dict, source: str) -> list[dict]:
    criteria = [("obs_collection", [SPACE[source]["collection"]]),
                ("dataproduct_type", ["image"]), ("calib_level", [3]), ("dataRights", ["PUBLIC"])]
    if source == "hst":  # mosaïques « Hubble Advanced Products » : filtres déjà superposés
        criteria.append(("project", ["HAP"]))
    answer = mast("Mast.Caom.Filtered.Position", {
        "columns": COLUMNS, "position": f"{target['ra']:.5f}, {target['dec']:.5f}, 0.05",
        "filters": [{"paramName": k, "values": v} for k, v in criteria]},
        pagesize=2000, page=1)
    rows = answer.get("data") if isinstance(answer, dict) else None
    if not isinstance(rows, list) or answer.get("status") not in ("COMPLETE", "EXECUTING"):
        raise UserError("archive_unreachable", source="mast.stsci.edu")
    groups = group_space(target, rows, source)
    files = [f for g in groups for f in g["filters"]]
    with ThreadPoolExecutor(8) as pool:
        places = list(pool.map(lambda f: locate_quietly(f["_files"][0]["url"]), files))
    for f, place in zip(files, places, strict=True):
        f["_files"][0]["place"] = place
        f["bytes"] = place and place["header"] + place["data"]
    out = []
    for g in groups:
        g["filters"] = [f for f in g["filters"] if f["bytes"] and f["bytes"] <= MAX_FILE]
        if g["filters"]:
            out.append(make_set(source, g.pop("key"), **g))
    return out


def space_filter(raw: str, tens: bool) -> tuple[str, int | None] | None:
    """Nom et longueur d'onde (nm) d'un filtre spatial ; « F444W;F470N » -> F470N.

    Le nombre est en nanomètres, sauf dans l'infrarouge où il est en dizaines (`tens`).
    """
    parts = [p for p in re.split(r"[;,/ ]+", raw.upper()) if re.fullmatch(r"F\d{3,4}[A-Z]+\d?", p)]
    if not parts:
        return None  # images combinées, prismes, filtres couvrant un quart du champ
    # Deux filtres l'un derrière l'autre : c'est le plus étroit des deux qui décide
    name = min(parts, key=lambda p: "NMW".find(p.lstrip("F0123456789")[0]) % 9)
    wave = int(re.match(r"F(\d+)", name)[1])
    return name, wave * 10 if tens else wave


def group_space(target: dict, rows: list[dict], source: str) -> list[dict]:
    groups: dict[str, dict] = {}
    for r in rows:
        obs, uri = str(r.get("obs_id") or ""), str(r.get("dataURL") or "")
        if source == "jwst":
            found = re.fullmatch(r"(jw\d{5}-[a-z]\d+_t\d+_(?:nircam|miri|niriss))_.+", obs)
            good = uri.startswith("mast:JWST/product/") and uri.endswith("_i2d.fits")
        else:
            found = re.fullmatch(r"(hst_\d+_\w+?_(?:acs|wfc3|wfpc2)_[a-z0-9]+)_.+", obs)
            good = uri.startswith("mast:HST/product/") and re.search(r"_dr[cz]\.fits$", uri)
        if not found or not good or r.get("dataRights") != "PUBLIC":
            continue
        g = groups.setdefault(found[1], {"rows": {}, "colour": None, "first": r})
        jpeg = str(r.get("jpegURL") or "")
        if jpeg.endswith("_color.jpg"):
            g["colour"] = jpeg
        tens = source == "jwst" or bool(re.search(r"/IR|NIC", str(r.get("instrument_name"))))
        named = space_filter(str(r.get("filters") or ""), tens)
        if named:
            old = g["rows"].get(named[0])
            if not old or number(r.get("t_exptime")) > number(old[0].get("t_exptime")):
                g["rows"][named[0]] = (r, named[1])
    out, seen = [], {}
    for key, g in groups.items():
        # Les poses d'essai, bien plus courtes que les autres, n'apportent que du bruit
        longest = max((number(r.get("t_exptime")) for r, _ in g["rows"].values()), default=0)
        g["rows"] = {k: v for k, v in g["rows"].items()
                     if number(v[0].get("t_exptime")) >= 0.05 * longest}
        if not g["rows"]:
            continue
        first = g["first"]
        offset = separation(target["ra"], target["dec"], number(first.get("s_ra")),
                            number(first.get("s_dec")))
        filters, used = [], set()
        for original, (r, wave) in sorted(g["rows"].items(), key=lambda kv: (kv[1][1], kv[0])):
            name = HST_FILTERS.get(original, original) if source == "hst" else original
            name = original if name in used else name
            used.add(name)
            filters.append({"name": name, "original": original, "wavelength": wave, "count": 1,
                            "exposure": round(number(r.get("t_exptime")), 1), "bytes": None,
                            "_files": [{"url": MAST_FILE + urllib.parse.quote(r["dataURL"],
                                                                              safe=":/"),
                                        "name": original}]})
        lines = {"Ha", "OIII", "SII"} <= used or {"R", "G", "B"} <= used
        previews = [g["colour"], *(str(r.get("jpegURL")) for r, _ in g["rows"].values())]
        previews = [MAST_FILE + urllib.parse.quote(p, safe=":/") for p in previews
                    if p and re.match(r"mast:(HST|JWST)/product/", p)]
        day = number(first.get("t_min"))
        date = day and datetime.fromtimestamp((day - 40587) * 86400, UTC).strftime("%Y-%m-%d")
        programme = str(first.get("proposal_id") or "")[:12]
        space = SPACE[source]
        out.append({
            "key": key, "title": target["name"],
            "place": " ".join(str(first.get("target_name") or "").split())[:60],
            "kind": "finished", "telescope": space["telescope"],
            "instrument": str(first.get("instrument_name") or "").removesuffix("/IMAGE")[:24],
            "date": date or None, "date_end": None, "field": None, "filters": filters,
            "preview": bool(previews),
            "credit": f"{space['agencies']}; {space['telescope']}, program {programme}, "
                      "data from the MAST archive",
            "_preview": previews[:3], "_programme": (programme, first.get("instrument_name")),
            "_score": min(len(filters), 6) + 3 * lines - 40 * offset})
    kept = []
    for g in sorted(out, key=lambda g: -g["_score"]):  # au plus deux cadrages par programme
        seen[g["_programme"]] = seen.get(g["_programme"], 0) + 1
        if seen[g["_programme"]] <= 2:
            kept.append(g)
    return kept[:MAX_SETS]


def locate_quietly(url: str) -> dict | None:
    try:
        return locate_science(url)
    except (UserError, OSError, ValueError, KeyError, TypeError):
        return None


def locate_science(url: str) -> dict:
    """Où se trouve l'image dans un fichier distant, sans le télécharger.

    Un fichier Webb contient aussi l'erreur, le poids et la variance de chaque pixel : l'image
    n'en est qu'une petite partie, et c'est la seule que nous demandons.
    """
    at, primary = 0, None
    for _ in range(12):
        header, length = remote_header(url, at)
        size = data_size(header)
        if primary is None:
            primary = header
        name = str(header.get("EXTNAME", "")).strip().upper()
        if header.get("NAXIS", 0) == 2 and (name == "SCI" or (at == 0 and size)):
            check_image(header)
            return {"start": at, "header": length, "data": size, "primary": primary}
        at += length + -(-size // BLOCK) * BLOCK
    raise ValueError("aucune image")


def remote_header(url: str, at: int) -> tuple[fits.Header, int]:
    data = b""
    while len(data) < 1_500_000:
        step = 100 * BLOCK if data else 24 * BLOCK
        with connect(url, span=(at + len(data), at + len(data) + step), timeout=30) as r:
            if at + len(data) and r.status != 206:
                raise ValueError("le serveur n'envoie pas de morceaux")
            piece = r.read(step)
        data += piece
        for end in range(0, len(data) - BLOCK + 1, BLOCK):
            block = data[end:end + BLOCK]
            if has_end(block):
                text = data[:end + BLOCK].decode("ascii", "replace")
                with warnings.catch_warnings():
                    warnings.simplefilter("ignore")
                    return fits.Header.fromstring(text), end + BLOCK
        if len(piece) < step:
            break
    raise ValueError("en-tête FITS incomplet")


def has_end(block: bytes) -> bool:
    return any(block[i:i + 80] == b"END".ljust(80) for i in range(0, len(block), 80))


def data_size(header) -> int:
    axes = [int(header[f"NAXIS{i + 1}"]) for i in range(int(header.get("NAXIS", 0)))]
    if not axes or min(axes) < 0:
        return 0
    pixels = math.prod(axes) + int(header.get("PCOUNT", 0))
    return pixels * abs(int(header["BITPIX"])) // 8 * int(header.get("GCOUNT", 1))


def check_image(header) -> None:
    """Refuse une image démesurée avant de lui réserver de la mémoire."""
    w, h = int(header["NAXIS1"]), int(header["NAXIS2"])
    if not (16 <= w <= MAX_SIDE and 16 <= h <= MAX_SIDE and w * h <= MAX_PIXELS):
        raise ValueError(f"dimensions refusées : {w} x {h}")


# ------------------------- tout le ciel

SKY = [("NIR", "R", 810), ("red", "G", 650), ("blue", "B", 460)]


def search_sky(target: dict, source: str) -> list[dict]:
    """Relevé photographique DSS2 : proche infrarouge, rouge et bleu, couvrant tout le ciel."""
    field = min(max((target["size"] or 0.5) * 1.6, 0.35), 4.0)
    width = round(min(max(field * 3600, 1200), 2400))  # 1 seconde d'arc par pixel au mieux
    height = width * 3 // 4
    place = {"ra": f"{target['ra']:.5f}", "dec": f"{target['dec']:.5f}", "fov": f"{field:.4f}",
             "projection": "TAN"}

    def link(survey, w, h, form):
        return f"{HIPS}?" + urllib.parse.urlencode(
            {"hips": f"CDS/P/DSS2/{survey}", "width": w, "height": h, "format": form, **place})

    filters = [{"name": name, "original": f"DSS2 {survey}", "wavelength": wave, "count": 1,
                "exposure": 0, "bytes": width * height * 2 + 4 * BLOCK,
                "_files": [{"url": link(survey, width, height, "fits"), "name": survey}]}
               for survey, name, wave in SKY]
    return [make_set(
        "sky", "|".join(place.values()), title=target["name"], kind="finished",
        telescope="Digitized Sky Survey 2", instrument="Palomar / UK Schmidt",
        date=None, date_end=None, field=round(field, 2), filters=filters, preview=True,
        credit="Digitized Sky Survey (STScI/NASA, AURA, Caltech, UKSTU/AAO), "
               "provided by CDS hips2fits. CC BY-NC-SA 4.0",
        _preview=[link("color", 480, 360, "jpg")])]


# --------------------------------------------------------------- aperçu

def preview(set_id: str) -> bytes:
    """Petite image JPEG d'un ensemble déjà trouvé ; jamais une adresse venue du navigateur."""
    s = known(set_id)
    with _lock:
        if set_id in _previews:
            return _previews[set_id]
    for url in s["_preview"]:
        try:
            if url.startswith(LCO_THUMB):
                url = str(fetch_json(url, timeout=30).get("url"))
            data = shrink(fetch(url, MAX_PREVIEW, timeout=40))
        except (UserError, ValueError, AttributeError):
            continue
        with _lock:
            _previews[set_id] = data
            while len(_previews) > 200:
                _previews.pop(next(iter(_previews)))
        return data
    raise UserError("not_found")


def shrink(data: bytes, width=640) -> bytes:
    """Relit et réécrit l'image : ce qui part au navigateur vient de nous."""
    if data[:3] != b"\xff\xd8\xff":
        raise ValueError("pas un JPEG")
    try:
        image = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_COLOR)
        if image is None:
            raise ValueError("JPEG illisible")
        scale = width / max(image.shape[:2])
        if scale < 1:
            image = cv2.resize(image, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
        return cv2.imencode(".jpg", image, [cv2.IMWRITE_JPEG_QUALITY, 88])[1].tobytes()
    except cv2.error as e:
        raise ValueError("JPEG illisible") from e


# --------------------------------------------------------------- téléchargement

def folder_name(s: dict) -> str:
    return f"{slugify(s['title'])[:30]}-{s['source']}-{s['id'][:6]}"


def plan(s: dict, filters: list[str] | None, limit: int) -> list[dict]:
    """Fichiers à prendre : les plus récents de chaque filtre choisi."""
    limit = min(max(int(limit), 1), MAX_PER_FILTER)
    todo = []
    for f in s["filters"]:
        if filters is None or f["name"] in filters:
            todo += [{**file, "filter": f["name"], "original": f["original"],
                      "exposure": f["exposure"], "bytes": f["bytes"]}
                     for file in f["_files"][:limit]]
    if not todo:
        raise UserError("invalid", field="filters")
    return todo


def download(s: dict, filters: list[str] | None, limit: int, folder: Path, job) -> dict:
    """Télécharge un ensemble dans `folder` sous forme de FITS simples.

    Annulé ou raté, il ne laisse aucun fichier incomplet, ni rien de ce qu'il a commencé.
    """
    todo = plan(s, filters, limit)
    if s["kind"] == "exposures":
        for t in todo:
            t["path"] = folder / file_name(t["filter"], t["name"])
        missing = [t for t in todo if not t["path"].is_file()]
    else:
        for t in todo:
            t["path"] = folder / file_name(t["filter"], s["title"])
        missing = [t for t in todo if not t["path"].is_file()]
    total = sum(t["bytes"] or 0 for t in missing)
    if total > MAX_TOTAL:
        raise UserError("archive_too_big", size=round(total / 1e9, 1),
                        limit=round(MAX_TOTAL / 1e9))
    fresh = not folder.exists()
    folder.mkdir(parents=True, exist_ok=True)
    check_disk(folder, total)
    progress = Progress(job, len(missing), total)
    written: list[Path] = []
    before = {t["path"] for t in todo if t["path"].is_file()}
    try:
        failed = []
        if missing and s["kind"] == "exposures":
            failed = download_exposures(missing, s, folder, progress, written)
        elif missing:
            download_finished(missing, s, folder, progress, written)
    except BaseException:
        for path in written:
            if path not in before:
                path.unlink(missing_ok=True)
        for path in folder.glob("*.part"):
            path.unlink(missing_ok=True)
        if fresh:
            shutil.rmtree(folder, ignore_errors=True)
        raise
    return {"files": len(written), "failed": len(failed), "folder": str(folder)}


def file_name(filter_name: str, name: str) -> str:
    """Nom local : seulement des lettres, des chiffres et des tirets, quel que soit l'original."""
    return f"{slugify(filter_name)[:12]}_{slugify(name)}.fits"


def check_disk(folder: Path, total: int) -> None:
    need = total * 2.6 + 100_000_000  # copie décompressée, et fichiers provisoires
    free = shutil.disk_usage(folder).free
    if need > free:
        raise UserError("disk_full", need=round(need / 1e9, 1), free=round(free / 1e9, 1))


class Progress:
    """Avancement partagé par les téléchargements simultanés."""

    def __init__(self, job, files: int, total: int):
        self.job, self.files, self.total = job, files, total
        self.lock = threading.Lock()
        self.done = self.received = 0

    def tell(self) -> None:
        part = self.received / self.total if self.total else self.done / max(self.files, 1)
        self.job.report(min(part, 1) * 0.98, "archive.download", done=self.done,
                        total=self.files, size=round(self.received / 1e6))

    def add(self, count: int) -> None:
        with self.lock:
            self.received += count
            if self.received > max(self.total * 1.5, self.total + 200_000_000, 200_000_000):
                raise UserError("file_too_big")  # bien plus que ce qui était annoncé
            self.tell()

    def finished(self) -> None:
        with self.lock:
            self.done += 1
            self.tell()


def receive(url: str, path: Path, progress: Progress, span: tuple | None = None) -> None:
    """Un fichier ou un morceau de fichier ; deux nouveaux essais si la connexion tombe."""
    for attempt in range(3):
        got = 0
        try:
            with connect(url, span=span, timeout=120) as r, open(path, "wb") as out:
                if span and r.status != 206:
                    raise ValueError("le serveur n'envoie pas de morceaux")
                length = r.headers.get("Content-Length", "")
                expected = int(length) if length.isdigit() else None
                if (expected or 0) > MAX_FILE:
                    raise UserError("file_too_big")
                while piece := r.read(CHUNK):
                    got += len(piece)
                    if got > MAX_FILE or (span and got > span[1] - span[0]):
                        raise UserError("file_too_big")
                    out.write(piece)
                    progress.add(len(piece))
            if expected is not None and got != expected or not got:
                raise ValueError("transfert incomplet")
            return
        except (UserError, OSError, ValueError) as e:
            with progress.lock:
                progress.received -= got
            progress.job.check()
            if isinstance(e, UserError) and e.code != "archive_unreachable" or attempt == 2:
                if isinstance(e, UserError):
                    raise
                if isinstance(e, OSError) and e.errno == 28:  # disque plein
                    raise UserError("save_failed") from e
                raise UserError("archive_unreachable",
                                source=urllib.parse.urlsplit(url).hostname) from e
            time.sleep(1 + attempt)


# ------------------------- poses

def download_exposures(todo, s, folder, progress, written) -> list[str]:
    failed, last = [], None

    def work(t):
        progress.job.check()
        part = t["path"].with_suffix(".fz.part")
        try:
            receive(lco_url(t), part, progress)
            write_exposure(part, t, s)
            written.append(t["path"])
        finally:
            part.unlink(missing_ok=True)
        progress.finished()

    with ThreadPoolExecutor(3) as pool:
        futures = {pool.submit(work, t): t for t in todo}
        try:
            for future in as_completed(futures):
                try:
                    future.result()
                except (UserError, OSError, ValueError, KeyError, TypeError) as e:
                    # Une photo perdue n'empêche pas d'empiler les autres
                    if isinstance(e, UserError) and e.code in ("file_too_big", "save_failed"):
                        raise
                    failed.append(futures[future]["name"])
                    last = e
        except BaseException:
            progress.job.cancel()  # arrête aussi les autres au prochain morceau
            pool.shutdown(cancel_futures=True)
            raise
    if len(failed) == len(todo):
        if isinstance(last, UserError):
            raise last
        raise UserError("archive_unreadable") from last
    return failed


def lco_url(t: dict) -> str:
    """L'adresse signée expire après deux jours : on en redemande une si elle est vieille."""
    query = urllib.parse.parse_qs(urllib.parse.urlsplit(t["url"]).query)
    try:
        signed = datetime.strptime(query["X-Amz-Date"][0], "%Y%m%dT%H%M%SZ").replace(tzinfo=UTC)
        left = int(query["X-Amz-Expires"][0]) - (datetime.now(UTC) - signed).total_seconds()
    except (KeyError, ValueError):
        left = 0
    if left > 3600:
        return t["url"]
    return str(fetch_json(f"{LCO}{int(t['id'])}/").get("url"))


def write_exposure(source: Path, t: dict, s: dict) -> None:
    """Pose LCO compressée -> FITS simple. L'en-tête d'origine est gardé, comme LCO le demande."""
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        with fits.open(source, memmap=True) as hdus:
            hdu = next(h for h in hdus if h.header.get("NAXIS", 0) == 2
                       and str(h.name).upper() in ("SCI", "PRIMARY", ""))
            check_image(hdu.header)
            data = np.asarray(hdu.data, np.float32)
            header = hdu.header.copy(strip=True)
    for key in ("EXTNAME", "EXTVER", "CHECKSUM", "DATASUM", "BSCALE", "BZERO"):
        header.remove(key, ignore_missing=True, remove_all=True)
    header["IMAGETYP"] = "Light"
    header["CALSTAT"] = ("BDF", "Bias, dark, flat already applied by LCO")
    stamp(header, t, s)
    save(t["path"], data, header)


def stamp(header, t: dict, s: dict) -> None:
    header["FILTER"] = t["filter"]
    header["ORIGFILT"] = (ascii_only(t["original"]), "Filter name used by the observatory")
    header["CREDIT"] = ascii_only(s["credit"])


def ascii_only(text) -> str:
    return re.sub(r"[^\x20-\x7e]", " ", str(text))[:200]


def save(path: Path, data: np.ndarray, header) -> None:
    part = path.with_suffix(".fits.part")
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            fits.PrimaryHDU(data, header).writeto(part, overwrite=True,
                                                  output_verify="silentfix+ignore")
        os.replace(part, path)
    except OSError as e:
        part.unlink(missing_ok=True)
        raise UserError("save_failed") from e


# ------------------------- images déjà empilées

def download_finished(todo, s, folder, progress, written) -> None:
    raw = [t["path"].with_suffix(".sci.part") for t in todo]

    def work(t, part):
        if s["source"] == "sky":
            receive(t["url"], part, progress)
        else:
            place = t["place"]
            end = place["start"] + place["header"] + place["data"]
            receive(t["url"], part, progress, span=(place["start"], end))
        progress.finished()

    # Trois à la fois pour les gros fichiers ; le service du CDS calcule chaque image
    with ThreadPoolExecutor(3) as pool:
        futures = [pool.submit(work, t, p) for t, p in zip(todo, raw, strict=True)]
        try:
            for future in as_completed(futures):
                future.result()
        except BaseException:
            progress.job.cancel()
            pool.shutdown(cancel_futures=True)
            raise
    try:
        finish(todo, raw, s, progress, written)
    except (ValueError, KeyError, TypeError, OSError) as e:
        raise UserError("archive_unreadable") from e


def open_part(path: Path):
    """En-tête et pixels d'un morceau de fichier (une extension seule, ou un FITS entier)."""
    with open(path, "rb") as f:
        text = b""
        while block := f.read(BLOCK):
            text += block
            if has_end(block):
                break
            if len(text) > 3_000_000:
                raise ValueError("en-tête FITS sans fin")
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        header = fits.Header.fromstring(text.decode("ascii", "replace"))
    check_image(header)
    kind = {16: ">i2", 32: ">i4", -32: ">f4", -64: ">f8"}[int(header["BITPIX"])]
    shape = int(header["NAXIS2"]), int(header["NAXIS1"])
    return header, np.memmap(path, kind, "r", len(text), shape)


def plain_wcs(header) -> WCS:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        wcs = WCS(header, naxis=2)
    if not wcs.has_celestial:
        raise ValueError("position dans le ciel absente")
    return wcs


def bin_mean(data, n: int) -> np.ndarray:
    """Moyenne par blocs de n x n, en ignorant les pixels vides, bande par bande."""
    h, w = data.shape[0] // n, data.shape[1] // n
    out = np.empty((h, w), np.float32)
    rows = max(1, 1024 // n)
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)  # bloc entièrement vide
        for y in range(0, h, rows):
            band = np.asarray(data[y * n:min(y + rows, h) * n, :w * n], np.float32)
            out[y:y + rows] = np.nanmean(band.reshape(-1, n, w, n), axis=(1, 3))
    return out


def reduce(header, data) -> tuple[np.ndarray, fits.Header]:
    """Image rognée à ce qui a été vu, réduite si elle est immense, avec sa position céleste.

    L'alignement des filtres se fait plus tard, à l'empilement, d'après cette position.
    """
    wcs = plain_wcs(header)
    n = max(1, math.ceil(math.sqrt(data.shape[0] * data.shape[1] / FINISHED_PIXELS)))
    if n > 1:
        image, wcs = bin_mean(data, n), wcs[::n, ::n]
    else:
        image = np.array(data, np.float32)
    np.nan_to_num(image, copy=False, posinf=0, neginf=0)  # zéro = rien vu, comme dans l'original
    seen = image != 0
    rows, cols = np.flatnonzero(seen.any(1)), np.flatnonzero(seen.any(0))
    if len(rows) < 16 or len(cols) < 16 or image.min() == image.max():
        raise ValueError("image vide")
    y0, y1, x0, x1 = rows[0], rows[-1] + 1, cols[0], cols[-1] + 1
    return image[y0:y1, x0:x1], wcs[y0:y1, x0:x1].to_header()


def finish(todo, raw, s, progress, written) -> None:
    for i, (t, part) in enumerate(zip(todo, raw, strict=True)):
        progress.job.report(0.98 + 0.02 * i / len(todo), "archive.prepare", filter=t["filter"])
        header, data = open_part(part)
        image, where = reduce(header, data)
        save(t["path"], image, finished_header(t, s, header, where))
        written.append(t["path"])
        del data
        part.unlink(missing_ok=True)


def finished_header(t, s, header, where) -> fits.Header:
    """En-tête neuf : un FITS de Webb en a des centaines, dont peu nous servent."""
    primary = (t.get("place") or {}).get("primary") or header
    out = fits.Header()
    out["OBJECT"] = ascii_only(s["title"])
    out["TELESCOP"] = ascii_only(primary.get("TELESCOP") or s["telescope"])[:68]
    out["INSTRUME"] = ascii_only(primary.get("INSTRUME") or s["instrument"])[:68]
    out["ORIGIN"] = {"sky": "CDS hips2fits"}.get(s["source"], "STScI MAST")
    if s["date"]:
        out["DATE-OBS"] = s["date"]
    if t["exposure"]:
        out["EXPTIME"] = (t["exposure"], "[s] Total exposure")
        out["LIVETIME"] = t["exposure"]
    out["STACKCNT"] = (1, "Already stacked by the observatory")
    out["CALSTAT"] = "BDF"
    if header.get("BUNIT"):
        out["BUNIT"] = ascii_only(header["BUNIT"])[:60]
    stamp(out, t, s)
    out.update(where)
    return out
