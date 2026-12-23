//! Inventaire des photos : lit les en-têtes FITS et classe chaque fichier tout seul.

use crate::fits::{read_header, Header};
use crate::{Error, Result};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const FITS_SUFFIXES: [&str; 3] = ["fits", "fit", "fts"];
const OTHER_PHOTOS: [&str; 12] = ["cr2", "cr3", "nef", "arw", "dng", "raf", "orf", "xisf", "tif", "tiff", "ser", "fz"];
pub const MAX_FILES: usize = 20000;

/// Nom interne -> graphies rencontrées dans les en-têtes (minuscules, sans séparateur)
const FILTERS: [(&str, &[&str]); 7] = [
    ("Ha", &["ha", "halpha", "hα", "hydrogen", "hydrogenalpha", "h"]),
    ("OIII", &["oiii", "o3", "o", "oxygen"]),
    ("SII", &["sii", "s2", "s", "sulfur", "sulphur"]),
    ("L", &["l", "lum", "luminance", "clear"]),
    ("R", &["r", "red", "rouge"]),
    ("G", &["g", "green", "vert"]),
    ("B", &["b", "blue", "bleu"]),
];
pub const COLOUR: &str = "RGB"; // capteur couleur (matrice de Bayer)
pub const MONO: &str = "Mono"; // capteur monochrome, filtre inconnu

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Photo {
    pub id: String,
    pub path: String,
    pub name: String,
    /// light | dark | flat | bias | stacked
    pub kind: String,
    pub filter: String,
    pub bayer: bool,
    pub exposure: f64,
    pub gain: Option<f64>,
    pub offset: Option<f64>,
    pub temperature: Option<f64>,
    pub date: String,
    pub object: String,
    pub width: usize,
    pub height: usize,
    pub calibrated: bool,
    pub size: u64,
    pub mtime: f64,
    /// Image déjà empilée, prise telle quelle
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finished: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Ignored {
    pub unreadable: usize,
    pub work: usize,
    pub other_format: usize,
}

pub fn canonical_filter(raw: &str, colour: bool) -> String {
    if colour {
        return COLOUR.into();
    }
    let key: String = raw.chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect::<String>().to_lowercase();
    let key = Regex::new(r"\d+(\.\d+)?nm$").unwrap().replace(&key, "").into_owned(); // « Ha 7nm » -> « ha »
    if let Some((name, _)) = FILTERS.iter().find(|(_, names)| names.contains(&key.as_str())) {
        return name.to_string();
    }
    let plain: String = raw.chars().filter(char::is_ascii_alphanumeric).take(12).collect();
    if plain.is_empty() { MONO.into() } else { plain }
}

pub fn classify(h: &Header, name: &str, folder: &str) -> String {
    if h.truthy("STACKCNT") || h.truthy("NCOMBINE") || name.to_lowercase().starts_with("stacked") {
        return "stacked".into();
    }
    if h.int("NAXIS") == Some(3) && h.truthy("BAYERPAT") {
        return "stacked".into(); // déjà en couleurs malgré un capteur à motif : empilée par le télescope
    }
    // On regarde d'abord l'en-tête, puis le nom du fichier, puis celui de son dossier.
    let said = ["IMAGETYP", "FRAME"].into_iter().find(|k| h.truthy(k)).map(|k| h.text(k)).unwrap_or_default();
    let words = Regex::new("dark|flat|bias|offset|light").unwrap();
    for (n, text) in [said.as_str(), name, folder].into_iter().enumerate() {
        let lower = text.to_lowercase();
        let found: Vec<&str> = words.find_iter(&lower).map(|m| m.as_str()).collect();
        if found.contains(&"dark") {
            return "dark".into(); // y compris « dark flat »
        }
        if let Some(word) = found.first() {
            return if *word == "offset" { "bias" } else { word }.into();
        }
        if n == 0 && !text.is_empty() {
            return "light".into(); // l'en-tête dit autre chose : une photo
        }
    }
    "light".into()
}

/// Réglage écrit dans le nom du fichier, quand l'en-tête ne le dit pas.
fn named(name: &str, pattern: &str) -> Option<f64> {
    Regex::new(&format!("(?i){pattern}")).unwrap().captures(name)?.get(1)?.as_str().parse().ok()
}

fn exposure_of(h: &Header, name: &str) -> f64 {
    let card = h.get("EXPTIME").or_else(|| h.get("EXPOSURE"));
    match card.and_then(|c| c.number()) {
        None => named(name, r"exp_(\d+(?:\.\d+)?)").filter(|v| *v != 0.0)
            .or_else(|| named(name, r"_(\d+(?:\.\d+)?)s\d*_")).unwrap_or(0.0),
        // Écrite en millisecondes
        Some(v) if h.get("EXPTIME").is_none() && h.text("INSTRUME").to_lowercase().starts_with("stellina") => v / 1000.0,
        Some(v) => v,
    }
}

/// Réglage de la caméra, ou None si le fichier ne le dit pas.
fn setting(h: &Header, names: &[&str]) -> Option<f64> {
    names.iter().find_map(|n| h.number(n).filter(|v| v.is_finite()))
}

pub fn read_photo(path: &Path) -> Result<Photo> {
    let h = read_header(path)?;
    let text = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = text(path.file_name());
    let folder = text(path.parent().and_then(Path::file_name));
    let colour3 = h.int("NAXIS") == Some(3) && h.int("NAXIS3") == Some(3);
    let bayer = h.truthy("BAYERPAT") && !colour3;
    let about = std::fs::metadata(path)?;
    let side = |k: &str| h.int(k).filter(|v| *v > 0).map(|v| v as usize).ok_or_else(|| Error::data("image vide"));
    Ok(Photo {
        id: fingerprint(path, about.len())?,
        path: path.to_string_lossy().into_owned(),
        kind: classify(&h, &name, &folder),
        filter: canonical_filter(&h.text("FILTER"), bayer || colour3),
        bayer,
        exposure: exposure_of(&h, &name),
        gain: setting(&h, &["GAIN"]).or_else(|| named(&name, r"gain_(\d+)")),
        offset: setting(&h, &["OFFSET", "BLKLEVEL"]),
        temperature: setting(&h, &["CCD-TEMP", "SET-TEMP", "DET-TEMP"]).or_else(|| named(&name, r"_(-?\d+)C(?:_|\.)")),
        date: h.text("DATE-OBS"),
        object: h.text("OBJECT").trim().into(),
        width: side("NAXIS1")?,
        height: side("NAXIS2")?,
        calibrated: !h.text("CALSTAT").is_empty() || text(path.file_stem()).ends_with("_cal"),
        size: about.len(),
        mtime: about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64()),
        finished: false,
        name,
    })
}

/// Identité d'un fichier, indépendante de son nom et de son dossier : taille et trois extraits.
pub fn fingerprint(path: &Path, size: u64) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(size.to_string());
    let mut file = std::fs::File::open(path)?;
    for at in [0, size / 2, size.saturating_sub(65536)] {
        file.seek(SeekFrom::Start(at))?;
        let mut part = Vec::with_capacity(65536);
        (&mut file).take(65536).read_to_end(&mut part)?;
        digest.update(&part);
    }
    Ok(digest.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()[..20].into())
}

pub fn has_suffix(name: &str, suffixes: &[&str]) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, s)| !stem.is_empty() && suffixes.contains(&s.to_lowercase().as_str()))
}

fn collect(folder: &Path, out: &mut Vec<PathBuf>, ignored: &mut Ignored) -> Result<()> {
    let (mut folders, mut names) = (Vec::new(), Vec::new());
    // Un dossier interdit ou débranché en cours de route est sauté, comme en Python
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let link = entry.file_type().is_ok_and(|t| t.is_symlink());
        if entry.path().is_dir() {
            if !name.starts_with('.') && !link {
                folders.push(entry.path());
            }
        } else {
            names.push(name);
        }
    }
    ignored.other_format += names.iter().filter(|n| has_suffix(n, &OTHER_PHOTOS)).count();
    // Un dossier contenant un .seq est un dossier de travail de Siril, pas des originaux
    let work = names.iter().any(|n| n.to_lowercase().ends_with(".seq"));
    names.retain(|n| has_suffix(n, &FITS_SUFFIXES));
    names.sort();
    if work {
        ignored.work += names.len();
    } else {
        out.extend(names.iter().map(|n| folder.join(n)));
    }
    if out.len() > MAX_FILES {
        return Err(Error::with("too_many_files", json!({"limit": MAX_FILES})));
    }
    folders.sort();
    folders.iter().try_for_each(|f| collect(f, out, ignored))
}

/// `report(fait, total)` peut arrêter la lecture en rendant une erreur.
pub fn scan(folders: &[String], report: &dyn Fn(usize, usize) -> Result<()>) -> Result<(Vec<Photo>, Ignored)> {
    let mut ignored = Ignored::default();
    let mut paths = Vec::new();
    for folder in folders {
        if !Path::new(folder).is_dir() {
            return Err(Error::with("folder_missing", json!({"path": folder})));
        }
        collect(Path::new(folder), &mut paths, &mut ignored)?;
    }
    let mut seen = HashSet::new();
    let mut photos = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        report(i, paths.len())?;
        match read_photo(path) {
            // La même photo copiée deux fois ne compte qu'une fois
            Ok(photo) => if seen.insert(photo.id.clone()) { photos.push(photo) },
            Err(_) => ignored.unreadable += 1,
        }
    }
    if !photos.iter().any(|p| p.kind == "light") {
        // Rien que des images déjà empilées (Hubble, Webb, pile d'un télescope intelligent...) :
        // elles servent de départ, telles quelles
        for p in photos.iter_mut().filter(|p| p.kind == "stacked") {
            p.kind = "light".into();
            p.finished = true;
            p.calibrated = true;
        }
    }
    Ok((photos, ignored))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_filtres_se_reconnaissent() {
        for (raw, name) in [("H-Alpha", "Ha"), ("Ha 7nm", "Ha"), ("O III", "OIII"), ("Lum", "L"), ("", "Mono"), ("Baader UHC", "BaaderUHC")] {
            assert_eq!(canonical_filter(raw, false), name, "{raw}");
        }
        assert_eq!(canonical_filter("L", true), "RGB");
    }

    #[test]
    fn le_genre_vient_de_l_entete_puis_du_nom() {
        let mut h = Header::default();
        assert_eq!(classify(&h, "a.fit", "Darks"), "dark");
        assert_eq!(classify(&h, "offset_1.fit", ""), "bias");
        h.set("IMAGETYP", "Object");
        assert_eq!(classify(&h, "a.fit", "Darks"), "light");
        h.set("STACKCNT", 12);
        assert_eq!(classify(&h, "a.fit", ""), "stacked");
    }

    #[test]
    fn la_duree_peut_etre_dans_le_nom() {
        let h = Header::default();
        assert_eq!(exposure_of(&h, "M31_60.0s80_x.fit"), 60.0);
        assert_eq!(exposure_of(&h, "exp_15.000000_gain_60.fit"), 15.0);
    }
}
