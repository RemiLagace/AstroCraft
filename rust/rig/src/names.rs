//! Noms : filtres, et textes sans accents pour les fichiers et les en-têtes FITS.

use unicode_normalization::UnicodeNormalization;

/// Nom interne, puis graphies rencontrées (minuscules, sans séparateur) : voir `library.py`.
const FILTERS: [(&str, &[&str]); 7] = [
    ("Ha", &["ha", "halpha", "hα", "hydrogen", "hydrogenalpha", "h"]),
    ("OIII", &["oiii", "o3", "o", "oxygen"]),
    ("SII", &["sii", "s2", "s", "sulfur", "sulphur"]),
    ("L", &["l", "lum", "luminance", "clear"]),
    ("R", &["r", "red", "rouge"]),
    ("G", &["g", "green", "vert"]),
    ("B", &["b", "blue", "bleu"]),
];

/// Nom court d'un filtre ; `colour` : la photo vient d'un capteur couleur.
pub fn canonical_filter(raw: &str, colour: bool) -> String {
    if colour {
        return "RGB".into();
    }
    let key: String = raw.chars().filter(|c| !c.is_whitespace() && !"_-".contains(*c)).collect();
    let key = key.to_lowercase();
    let key = without_width(&key);
    if let Some((name, _)) = FILTERS.iter().find(|(_, spellings)| spellings.contains(&key)) {
        return (*name).into();
    }
    let short: String = raw.chars().filter(char::is_ascii_alphanumeric).take(12).collect();
    if short.is_empty() { "Mono".into() } else { short }
}

/// « ha7nm » -> « ha »
fn without_width(key: &str) -> &str {
    let digits = |s: &str| s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let Some(body) = key.strip_suffix("nm") else { return key };
    let n = digits(body);
    if n == 0 {
        return key;
    }
    let left = &body[..body.len() - n];
    if let Some(before) = left.strip_suffix('.') {
        let whole = digits(before);
        if whole > 0 {
            return &before[..before.len() - whole];
        }
    }
    left
}

pub(crate) fn plain(text: &str) -> String {
    text.nfkd().filter(char::is_ascii).collect()
}

/// Nom de dossier ou de fichier sans surprise.
pub(crate) fn safe(text: &str) -> String {
    let mut out = String::new();
    for c in plain(text).chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(40).collect();
    if out.is_empty() { "cible".into() } else { out }
}

/// Texte permis dans un en-tête FITS.
pub(crate) fn ascii(text: &str) -> String {
    let text: String = plain(text).chars().map(|c| if (' '..='~').contains(&c) { c } else { ' ' }).collect();
    text.trim().chars().take(60).collect()
}

/// Position de la roue qui bouche la caméra.
pub(crate) fn opaque(name: &str) -> bool {
    matches!(name.trim().to_lowercase().as_str(), "dark" | "opaque")
}
