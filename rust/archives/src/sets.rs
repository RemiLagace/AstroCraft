//! Un ensemble : des fichiers qui vont ensemble (même télescope, même caméra, même cadrage).

use crate::text::{date, round, short, slugify};
use astrocraft_core::fits::Header;
use astrocraft_core::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const PER_FILTER: usize = 12; // photos par filtre proposées d'emblée

/// Position cherchée ; `size` = grandeur apparente en degrés.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub ra: f64,
    pub dec: f64,
    pub size: Option<f64>,
}

impl Target {
    pub fn value(&self) -> Value {
        json!({"name": self.name, "ra": self.ra, "dec": self.dec, "size": self.size})
    }
}

/// Place de l'image dans un fichier distant.
#[derive(Debug)]
pub struct Place {
    pub start: u64,
    pub header: u64,
    pub data: u64,
    /// En-tête principal du fichier, qui nomme le télescope
    pub primary: Header,
}

#[derive(Clone, Debug, Default)]
pub struct FileRef {
    pub url: String,
    pub name: String,
    pub id: i64,
    pub place: Option<Arc<Place>>,
}

#[derive(Clone, Debug)]
pub struct Filter {
    pub name: String,
    pub original: String,
    pub wavelength: Option<i64>,
    pub exposure: f64,
    /// Taille d'UN fichier
    pub bytes: Option<u64>,
    pub chosen: bool,
    pub files: Vec<FileRef>,
}

#[derive(Clone, Debug, Default)]
pub struct Set {
    pub id: String,
    pub source: &'static str,
    pub kind: &'static str,
    pub title: String,
    pub place: Option<String>,
    pub telescope: String,
    pub instrument: String,
    pub date: Option<String>,
    pub date_end: Option<String>,
    pub field: Option<f64>,
    pub filters: Vec<Filter>,
    pub credit: String,
    pub license: Option<&'static str>,
    /// Adresses des aperçus, par ordre de préférence ; jamais montrées à l'interface
    pub previews: Vec<String>,
}

impl Set {
    /// Complète un ensemble ; le même ensemble garde le même numéro d'une recherche à l'autre.
    pub fn finish(mut self, key: &str) -> Set {
        let digest = Sha256::digest(format!("{}|{key}", self.source));
        self.id = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        let chosen = suggest(&self.filters);
        self.filters.iter_mut().zip(chosen).for_each(|(f, c)| f.chosen = c);
        self
    }

    pub fn files(&self) -> usize {
        self.filters.iter().map(|f| f.files.len()).sum()
    }

    /// Ce que voit l'interface : aucune adresse.
    pub fn value(&self) -> Value {
        let filters: Vec<Value> = self.filters.iter().map(|f| {
            // Un relevé du ciel n'a pas de durée de pose : zéro entier, comme la version Python
            let exposure = if self.source == "sky" { json!(0) } else { json!(f.exposure) };
            json!({"name": f.name, "original": f.original, "wavelength": f.wavelength, "count": f.files.len(),
                   "exposure": exposure, "bytes": f.bytes, "chosen": f.chosen})
        }).collect();
        let bytes: Option<u64> = self.filters.iter().map(|f| f.bytes.map(|b| b * f.files.len() as u64)).sum();
        let mut out = json!({"id": self.id, "source": self.source, "files": self.files(), "bytes": bytes,
                             "license": self.license, "title": self.title});
        if let Some(place) = &self.place {
            out["place"] = json!(place);
        }
        let rest = json!({"kind": self.kind, "telescope": self.telescope, "instrument": self.instrument,
                          "date": self.date, "date_end": self.date_end, "field": self.field, "filters": filters,
                          "preview": !self.previews.is_empty(), "credit": self.credit});
        for (key, value) in rest.as_object().into_iter().flatten() {
            out[key] = value.clone();
        }
        out
    }

    pub fn folder_name(&self) -> String {
        format!("{}-{}-{}", short(&slugify(&self.title), 30), self.source, &self.id[..6])
    }
}

/// Filtres cochés d'emblée : de quoi faire une image en couleurs, sans tout télécharger.
fn suggest(filters: &[Filter]) -> Vec<bool> {
    if filters.len() <= 3 {
        return vec![true; filters.len()];
    }
    let count = |name: &str| filters.iter().find(|f| f.name == name).map(|f| f.files.len());
    let mut best: Option<(usize, [&str; 3])> = None;
    for trio in [["SII", "Ha", "OIII"], ["R", "G", "B"]] {
        let least = trio.iter().map(|n| count(n)).collect::<Option<Vec<_>>>().and_then(|v| v.into_iter().min());
        if let Some(least) = least.filter(|n| best.is_none_or(|b| *n > b.0)) {
            best = Some((least, trio));
        }
    }
    if let Some((_, trio)) = best {
        return filters.iter().map(|f| trio.contains(&f.name.as_str())).collect();
    }
    let mut order: Vec<usize> = (0..filters.len()).collect();
    order.sort_by_key(|i| filters[*i].wavelength.filter(|w| *w != 0).unwrap_or(600));
    let chosen = [order[0], order[order.len() / 2], order[order.len() - 1]].map(|i| &filters[i].name);
    filters.iter().map(|f| chosen.contains(&&f.name)).collect()
}

/// Écart en degrés, exact pour les petits angles.
pub fn separation(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let dra = (ra1 - ra2 + 180.0).rem_euclid(360.0) - 180.0;
    (dra * ((dec1 + dec2) / 2.0).to_radians().cos()).hypot(dec1 - dec2)
}

/// Date d'un jour julien modifié ; None s'il manque.
pub fn day(mjd: f64) -> Option<String> {
    (mjd != 0.0 && mjd.abs() < 3e6).then(|| date((mjd - 40587.0).floor() as i64))
}

pub fn rounded(v: f64) -> f64 {
    round(v, 1)
}
