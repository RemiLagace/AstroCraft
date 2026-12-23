//! En-tête FITS gardé carte par carte : ce qu'on ne change pas reste identique à l'original,
//! commentaires compris (Las Cumbres demande de garder l'en-tête de ses photos).

use astrocraft_core::fits::{Card, Header};
use astrocraft_core::{Error, Result};

pub const BLOCK: usize = 2880;
const WIDTH: usize = 80;

/// Une carte et ses suites (`CONTINUE`).
#[derive(Clone)]
struct Entry {
    key: String,
    text: String,
}

#[derive(Clone, Default)]
pub struct Cards(Vec<Entry>);

/// Vrai si ce bloc contient la carte de fin.
pub fn has_end(block: &[u8]) -> bool {
    block.chunks_exact(WIDTH).any(|c| c.starts_with(b"END") && c[3..].iter().all(|b| *b == b' '))
}

fn pad(text: &str) -> String {
    let cut: String = text.chars().take(WIDTH).collect();
    format!("{cut:<WIDTH$}")
}

/// Coupe un long texte entre deux mots, au plus `width` caractères par morceau.
fn pieces(text: &str, width: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() >= width {
        let at = rest[..width].rfind(' ').map_or(width, |i| i + 1);
        out.push(&rest[..at]);
        rest = &rest[at..];
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// Une carte écrite comme le fait astropy ; un texte trop long continue sur les cartes suivantes.
fn write(key: &str, value: &Card, comment: &str) -> String {
    let head = format!("{key:<8}= ");
    let value = match value {
        Card::Bool(v) => format!("{:>20}", if *v { "T" } else { "F" }),
        Card::Int(v) => format!("{v:>20}"),
        Card::Real(v) => format!("{:>20}", format!("{v:?}").replace('e', "E")),
        Card::Text(t) => {
            let plain: String = t.chars().map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect();
            let quoted = plain.replace('\'', "''");
            if quoted.len() + 2 > WIDTH - head.len() {
                let parts = pieces(&quoted, 67);
                let mut out = String::new();
                for (i, p) in parts.iter().enumerate() {
                    let more = if i + 1 < parts.len() || !comment.is_empty() { "&" } else { "" };
                    out += &pad(&format!("{}'{p}{more}'", if i == 0 { &head } else { "CONTINUE  " }));
                }
                let notes = if comment.is_empty() { vec![] } else { pieces(comment, 64) };
                for (i, p) in notes.iter().enumerate() {
                    out += &pad(&format!("CONTINUE  '{}' / {p}", if i + 1 < notes.len() { "&" } else { "" }));
                }
                return out;
            }
            format!("{:<20}", if t.is_empty() { "''".into() } else { format!("'{quoted:<8}'") })
        }
    };
    let comment = if comment.is_empty() { String::new() } else { format!(" / {comment}") };
    pad(&format!("{head}{value}{comment}"))
}

/// Commentaire d'une carte : ce qui suit la barre, hors du texte entre apostrophes.
fn comment(text: &str) -> &str {
    let mut quoted = false;
    let start = text.char_indices().skip(10).find(|(_, c)| {
        quoted ^= *c == '\'';
        *c == '/' && !quoted
    });
    start.map_or("", |(i, _)| text[i + 1..].trim())
}

impl Cards {
    /// Lit les cartes jusqu'à `END`.
    pub fn parse(bytes: &[u8]) -> Result<Cards> {
        let mut out = Cards::default();
        for card in bytes.chunks_exact(WIDTH) {
            // Un octet, un caractère : la largeur des cartes ne doit pas changer
            let text: String = card.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
            let key = text[..8].trim_end();
            match key {
                "END" => return Ok(out),
                "CONTINUE" if !out.0.is_empty() => out.0.last_mut().expect("carte").text += &text,
                "HIERARCH" => {
                    let key = text[8..].split('=').next().unwrap_or("").trim().to_string();
                    out.0.push(Entry { key, text });
                }
                _ => out.0.push(Entry { key: key.into(), text }),
            }
        }
        Err(Error::data("en-tête FITS sans fin"))
    }

    pub fn remove(&mut self, unwanted: impl Fn(&str) -> bool) {
        self.0.retain(|e| !unwanted(&e.key));
    }

    /// Ajoute une carte avant l'historique et les commentaires de la fin, comme astropy.
    fn add(&mut self, entry: Entry) {
        let last = self.0.iter().rposition(|e| !matches!(e.key.as_str(), "" | "COMMENT" | "HISTORY"));
        self.0.insert(last.map_or(0, |i| i + 1), entry);
    }

    /// Change une valeur à sa place, ou l'ajoute à la fin. Sans `comment`, l'ancien reste.
    pub fn set(&mut self, key: &str, value: impl Into<Card>, comment_: &str) {
        let value = value.into();
        match self.0.iter_mut().find(|e| e.key == key) {
            Some(e) => {
                let old = comment(&e.text).to_string();
                e.text = write(key, &value, if comment_.is_empty() { &old } else { comment_ });
            }
            None => self.add(Entry { key: key.into(), text: write(key, &value, comment_) }),
        }
    }

    /// Ajoute une carte déjà écrite, sauf si le mot-clé existe déjà : sa valeur est alors changée.
    pub fn merge(&mut self, key: &str, value: impl Into<Card>, comment: &str, text: &str) {
        if self.0.iter().any(|e| e.key == key) {
            self.set(key, value, comment);
        } else {
            self.add(Entry { key: key.into(), text: pad(text) });
        }
    }

    /// En-tête complet d'une image seule en décimaux, blocs compris.
    pub fn image(&self, width: usize, height: usize) -> Vec<u8> {
        let mut out = write("SIMPLE", &true.into(), "conforms to FITS standard")
            + &write("BITPIX", &(-32).into(), "array data type")
            + &write("NAXIS", &2.into(), "number of array dimensions")
            + &write("NAXIS1", &width.into(), "")
            + &write("NAXIS2", &height.into(), "");
        self.0.iter().for_each(|e| out += &e.text);
        out += &pad("END");
        let mut out = out.into_bytes();
        out.resize(out.len().next_multiple_of(BLOCK), b' ');
        out
    }
}

/// Octets de données annoncés par un en-tête ; erreur si un axe manque.
pub fn data_size(h: &Header) -> Result<u64> {
    let need = |k: &str| h.int(k).ok_or_else(|| Error::data(format!("{k} absent")));
    let axes = h.int("NAXIS").unwrap_or(0);
    let mut pixels = 1i64;
    for i in 1..=axes.clamp(0, 999) {
        let side = need(&format!("NAXIS{i}"))?;
        pixels = pixels.checked_mul(side.max(0)).ok_or_else(|| Error::data("image démesurée"))?;
        if side < 0 {
            return Ok(0);
        }
    }
    if axes <= 0 {
        return Ok(0);
    }
    let big = || Error::data("image démesurée");
    let count = pixels.checked_add(h.int("PCOUNT").unwrap_or(0)).ok_or_else(big)?;
    let bits = count.checked_mul(need("BITPIX")?.saturating_abs()).ok_or_else(big)?;
    let size = (bits / 8).checked_mul(h.int("GCOUNT").unwrap_or(1)).ok_or_else(big)?;
    u64::try_from(size).map_err(|_| big())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_texte_long_se_relit_entier() {
        let long = "Images taken with the 0.4 m telescopes operated by Las Cumbres Observatory, program L'ete. CC BY-NC 4.0";
        for note in ["", "une note"] {
            let mut cards = Cards::default();
            cards.set("CREDIT", long, note);
            cards.set("GAIN", 1.0, "gain");
            cards.set("GAIN", 2.5, "");
            let bytes = cards.image(3, 2);
            assert_eq!(bytes.len(), BLOCK);
            let (h, _) = Header::parse(&bytes).unwrap();
            assert_eq!(h.text("CREDIT"), long);
            assert_eq!((h.number("GAIN"), h.int("NAXIS2")), (Some(2.5), Some(2)));
            assert!(String::from_utf8(bytes).unwrap().contains("2.5 / gain"));
        }
    }

    #[test]
    fn une_taille_demesuree_est_une_erreur() {
        let mut h = Header::default();
        ["NAXIS1", "NAXIS2", "NAXIS3"].iter().for_each(|k| h.set(k, i64::MAX / 2));
        h.set("NAXIS", 3);
        h.set("BITPIX", -64);
        assert!(data_size(&h).is_err());
    }
}
