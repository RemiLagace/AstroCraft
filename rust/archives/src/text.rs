//! Petits outils de texte et de nombres, avec les arrondis et l'écriture de Python.

use astrocraft_core::Value;
use unicode_normalization::UnicodeNormalization;

/// Seulement des lettres, des chiffres et des tirets, sans accents.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    for c in text.nfkd().filter(char::is_ascii) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = short(out.trim_end_matches('-'), 60);
    if out.is_empty() { "projet".into() } else { out }
}

/// Pour comparer deux noms sans tenir compte des accents, des espaces et des majuscules.
pub fn simple(text: &str) -> String {
    slugify(text).replace('-', "").to_lowercase()
}

pub fn short(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Espaces réunis, comme `" ".join(text.split())`.
pub fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Texte tel qu'un en-tête FITS l'accepte.
pub fn ascii_only(text: &str) -> String {
    text.chars().take(200).map(|c| if (' '..='~').contains(&c) { c } else { ' ' }).collect()
}

/// Caractères qui ne se voient pas : contrôles, marques de sens d'écriture, zones privées.
pub fn invisible(c: char) -> bool {
    c.is_control() || c.is_whitespace() || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{180e}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{e000}'..='\u{f8ff}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{10ffff}')
}

/// Arrondi décimal exact, comme `round(v, digits)`.
pub fn round(v: f64, digits: usize) -> f64 {
    format!("{v:.digits$}").parse().unwrap_or(v)
}

/// Nombre d'une réponse, écrit en chiffres ou en texte ; 0 s'il manque.
pub fn number(v: Option<&Value>) -> f64 {
    float(v).filter(|v| v.is_finite()).unwrap_or(0.0)
}

pub fn float(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::String(t) => t.trim().parse().ok(),
        Value::Bool(b) => Some(*b as u8 as f64),
        other => other.as_f64(),
    }
}

/// Comme `str(v or "")` : le texte d'une valeur, vide si elle est nulle.
pub fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(t)) => t.clone(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "True".into(),
        Some(v) if v.as_f64() == Some(0.0) => String::new(),
        Some(v) => v.to_string(),
    }
}

/// Jours depuis le 1er janvier 1970 (algorithme de Howard Hinnant).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year = y.rem_euclid(400);
    let day = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + year * 365 + year / 4 - year / 100 + day - 719468
}

/// Date « AAAA-MM-JJ » d'un nombre de jours depuis 1970.
pub fn date(days: i64) -> String {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textes_comme_en_python() {
        assert_eq!(slugify("Nébuleuse de l’Aigle"), "Nebuleuse-de-lAigle");
        assert_eq!(slugify("../../x"), "x");
        assert_eq!(slugify("/etc/passwd\0"), "etc-passwd");
        assert_eq!(slugify("天"), "projet");
        assert_eq!((round(0.25, 1), round(0.35, 1), round(2.675, 2)), (0.2, 0.3, 2.67));
        assert_eq!(date(days_from_civil(2024, 2, 29)), "2024-02-29");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(days_from_civil(1858, 11, 17), -40587);
    }
}
