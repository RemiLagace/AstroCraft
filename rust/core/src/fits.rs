//! Fichiers FITS : en-tête, lecture par morceaux sans charger tout le fichier, écriture.

use crate::{Error, Plane, Result};
use astrocraft_native::decode::{decode, Kind};
use astrocraft_native::math;
use memmap2::Mmap;
use std::fs::File;
use std::io::Write;
use std::path::Path;

const BLOCK: usize = 2880;
const CARD: usize = 80;

#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(String),
}

impl Card {
    pub fn number(&self) -> Option<f64> {
        match self {
            Card::Int(v) => Some(*v as f64),
            Card::Real(v) => Some(*v),
            Card::Bool(v) => Some(*v as u8 as f64),
            Card::Text(t) => t.trim().parse().ok(),
        }
    }

    /// Comme `str(valeur)` en Python.
    pub fn text(&self) -> String {
        match self {
            Card::Bool(v) => if *v { "True" } else { "False" }.into(),
            Card::Int(v) => v.to_string(),
            Card::Real(v) => format!("{v:?}"),
            Card::Text(t) => t.clone(),
        }
    }

    /// Ce que Python considère comme vrai.
    pub fn truthy(&self) -> bool {
        match self {
            Card::Bool(v) => *v,
            Card::Int(v) => *v != 0,
            Card::Real(v) => *v != 0.0,
            Card::Text(t) => !t.is_empty(),
        }
    }
}

macro_rules! card_from {
    ($($t:ty => $v:ident as $e:expr),*) => {$(
        impl From<$t> for Card { fn from($v: $t) -> Card { $e } }
    )*};
}
card_from!(bool => v as Card::Bool(v), i64 => v as Card::Int(v), i32 => v as Card::Int(v as i64),
           usize => v as Card::Int(v as i64), f64 => v as Card::Real(v), &str => v as Card::Text(v.into()),
           String => v as Card::Text(v));

/// En-tête : mots-clés dans l'ordre du fichier.
#[derive(Clone, Debug, Default)]
pub struct Header {
    pub cards: Vec<(String, Card)>,
}

impl Header {
    pub fn get(&self, key: &str) -> Option<&Card> {
        self.cards.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.number()
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.number(key).map(|v| v as i64)
    }

    /// Texte du mot-clé, vide s'il manque.
    pub fn text(&self, key: &str) -> String {
        self.get(key).map(Card::text).unwrap_or_default()
    }

    pub fn truthy(&self, key: &str) -> bool {
        self.get(key).is_some_and(Card::truthy)
    }

    pub fn set(&mut self, key: &str, value: impl Into<Card>) {
        let value = value.into();
        match self.cards.iter_mut().find(|(k, _)| k == key) {
            Some(card) => card.1 = value,
            None => self.cards.push((key.into(), value)),
        }
    }

    /// Lit un en-tête ; rend aussi sa longueur en octets, blocs complets compris.
    pub fn parse(bytes: &[u8]) -> Result<(Header, usize)> {
        let mut header = Header::default();
        let mut long: Option<usize> = None; // texte qui continue sur la carte suivante
        for (n, card) in bytes.chunks_exact(CARD).enumerate() {
            let key = String::from_utf8_lossy(&card[..8]).trim_end().to_string();
            if key == "END" {
                return Ok((header, ((n + 1) * CARD).div_ceil(BLOCK) * BLOCK));
            }
            let rest = String::from_utf8_lossy(&card[8..]).to_string();
            if key == "CONTINUE" {
                if let (Some(at), Some(Card::Text(more))) = (long, value(&rest)) {
                    if let Card::Text(t) = &mut header.cards[at].1 {
                        t.pop();
                        t.push_str(&more);
                        long = t.ends_with('&').then_some(at);
                    }
                }
                continue;
            }
            long = None;
            let (key, field) = if key == "HIERARCH" {
                match rest.split_once('=') {
                    Some((k, v)) => (k.trim().to_string(), v.to_string()),
                    None => continue,
                }
            } else if let Some(field) = rest.strip_prefix("= ") {
                (key, field.to_string())
            } else {
                continue; // COMMENT, HISTORY ou carte vide
            };
            if let Some(v) = value(&field) {
                if matches!(&v, Card::Text(t) if t.ends_with('&')) {
                    long = Some(header.cards.len());
                }
                if header.get(&key).is_none() {
                    header.cards.push((key, v));
                }
            }
        }
        Err(Error::data("en-tête FITS sans fin"))
    }

    /// Octets de l'en-tête, complétés par des espaces.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut push = |text: String| {
            let mut card: Vec<u8> = text.chars().map(|c| if (' '..='~').contains(&c) { c as u8 } else { b'?' }).collect();
            card.resize(CARD, b' ');
            out.extend_from_slice(&card);
        };
        for (key, value) in &self.cards {
            let head = if key.len() > 8 || key.contains(' ') { format!("HIERARCH {key} = ") } else { format!("{key:<8}= ") };
            push(match value {
                Card::Bool(v) => format!("{head}{:>20}", if *v { "T" } else { "F" }),
                Card::Int(v) => format!("{head}{v:>20}"),
                Card::Real(v) => {
                    let mut text = format!("{v:?}").replace('e', "E");
                    if !text.contains('.') && !text.contains('E') {
                        text.push_str(".0");
                    }
                    format!("{head}{text:>20}")
                }
                Card::Text(t) => {
                    let room = CARD - head.len() - 2;
                    let mut text = t.replace('\'', "''");
                    while text.chars().count() > room || text.chars().rev().take_while(|c| *c == '\'').count() % 2 == 1 {
                        text.pop();
                    }
                    format!("{head}'{text:<8}'")
                }
            });
        }
        push("END".into());
        out.resize(out.len().div_ceil(BLOCK) * BLOCK, b' ');
        out
    }
}

/// Valeur d'une carte, sans son commentaire.
fn value(field: &str) -> Option<Card> {
    let field = field.trim_start();
    if let Some(rest) = field.strip_prefix('\'') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() != Some(&'\'') {
                    break;
                }
                chars.next();
            }
            out.push(c);
        }
        return Some(Card::Text(out.trim_end().into()));
    }
    let text = field.split('/').next().unwrap_or("").trim();
    match text {
        "T" => Some(Card::Bool(true)),
        "F" => Some(Card::Bool(false)),
        "" => None,
        _ => match text.parse::<i64>() {
            Ok(v) => Some(Card::Int(v)),
            Err(_) => Some(text.replace(['D', 'd'], "E").parse().map_or_else(|_| Card::Text(text.into()), Card::Real)),
        },
    }
}

/// Octets de données annoncés par un en-tête.
fn data_size(h: &Header) -> usize {
    let axes = h.int("NAXIS").unwrap_or(0);
    if axes <= 0 {
        return 0;
    }
    let count: i64 = (1..=axes).map(|n| h.int(&format!("NAXIS{n}")).unwrap_or(0).max(0)).product();
    let count = (count + h.int("PCOUNT").unwrap_or(0).max(0)) * h.int("GCOUNT").unwrap_or(1).max(1);
    count as usize * (h.int("BITPIX").unwrap_or(8).unsigned_abs() as usize / 8)
}

/// Vrai si la première ligne du fichier est le bas de l'image.
pub fn bottom_up(h: &Header) -> bool {
    match h.text("ROWORDER").trim().to_uppercase().as_str() {
        "TOP-DOWN" => return false,
        "BOTTOM-UP" => return true,
        _ => {}
    }
    // Convention FITS sans mention contraire... que ces appareils ne suivent pas (vérifié en
    // comparant leurs images au ciel) : elles sortiraient en miroir.
    let maker = ["INSTRUME", "CREATOR", "TELESCOP", "ORIGIN", "OBSERVER"].map(|k| h.text(k)).join(" ").to_lowercase();
    !["seestar", "asiair", "dwarf", "telescope live", "telescopelive"].iter().any(|name| maker.contains(name))
}

/// Première image du fichier : son en-tête et la place de ses données.
fn find_image(bytes: &[u8]) -> Result<(Header, usize)> {
    if !bytes.starts_with(b"SIMPLE") {
        return Err(Error::data("ce n'est pas un fichier FITS"));
    }
    let mut at = 0;
    while at < bytes.len() {
        let (header, size) = Header::parse(&bytes[at..])?;
        // Une table n'est pas une image, même si elle a deux axes
        let table = matches!(header.text("XTENSION").trim(), "BINTABLE" | "TABLE");
        if header.int("NAXIS").unwrap_or(0) >= 2 && !table {
            return Ok((header, at + size));
        }
        at += size + data_size(&header).div_ceil(BLOCK) * BLOCK;
    }
    Err(Error::data("aucune image dans ce fichier"))
}

pub fn read_header(path: &Path) -> Result<Header> {
    let file = File::open(path)?;
    // SAFETY : fichier seulement lu ; s'il change pendant la lecture, l'image est fausse, sans plus
    let map = unsafe { Mmap::map(&file)? };
    Ok(find_image(&map)?.0)
}

/// Image en nombres décimaux, orientée comme à l'écran (ligne 0 en haut).
pub struct FitsImage {
    pub header: Header,
    pub channels: usize,
    pub height: usize,
    pub width: usize,
    pub flip: bool,
    map: Mmap,
    start: usize,
    kind: Kind,
    scale: f64,
    zero: f64,
}

impl FitsImage {
    pub fn open(path: impl AsRef<Path>) -> Result<FitsImage> {
        let file = File::open(path)?;
        // SAFETY : voir `read_header`
        let map = unsafe { Mmap::map(&file)? };
        let (header, start) = find_image(&map)?;
        let side = |n: &str| header.int(n).unwrap_or(0).max(0) as usize;
        let (width, height) = (side("NAXIS1"), side("NAXIS2"));
        let channels = if header.int("NAXIS") == Some(2) { 1 } else { side("NAXIS3") };
        let bitpix = header.int("BITPIX").unwrap_or(0) as i32;
        let kind = Kind::from_bitpix(bitpix).ok_or_else(|| Error::data("BITPIX inconnu"))?;
        let size = width.checked_mul(height).and_then(|v| v.checked_mul(channels)).and_then(|v| v.checked_mul(kind.bytes()));
        if size.is_none_or(|s| s == 0 || start + s > map.len()) {
            return Err(Error::data("fichier FITS incomplet"));
        }
        let (scale, zero) = (header.number("BSCALE").unwrap_or(1.0), header.number("BZERO").unwrap_or(0.0));
        let flip = bottom_up(&header);
        let mut image = FitsImage { header, channels, height, width, flip, map, start, kind, scale, zero };
        let mut unit = if bitpix > 0 { 1.0 / (math::powi(2.0, bitpix) - 1.0) } else { 1.0 };
        if bitpix < 0 {
            // Décimaux : déjà entre 0 et 1, ou restés dans l'échelle 16 bits ?
            let mut some = image.read_step(0, 16)?.data;
            if crate::stats::percentile_mut(&mut some, 99.0) > 2.0 {
                unit = 1.0 / 65535.0;
            }
        }
        image.scale *= unit;
        image.zero *= unit;
        Ok(image)
    }

    /// Octets d'une ligne telle qu'affichée.
    pub fn raw_row(&self, channel: usize, y: usize) -> &[u8] {
        let y = if self.flip { self.height - 1 - y } else { y };
        let bytes = self.width * self.kind.bytes();
        let at = self.start + (channel * self.height + y) * bytes;
        &self.map[at..at + bytes]
    }

    pub fn pixel_bytes(&self) -> usize {
        self.kind.bytes()
    }

    pub fn read(&self, channel: usize) -> Result<Plane> {
        self.read_part(channel, 0, self.height, 0, self.width)
    }

    pub fn read_part(&self, channel: usize, y0: usize, y1: usize, x0: usize, x1: usize) -> Result<Plane> {
        let (y1, x1) = (y1.min(self.height), x1.min(self.width));
        if y0 >= y1 || x0 >= x1 || channel >= self.channels {
            return Err(Error::data("zone vide"));
        }
        let mut out = Plane::new(x1 - x0, y1 - y0);
        let n = self.kind.bytes();
        for (i, row) in out.data.chunks_mut(x1 - x0).enumerate() {
            let raw = &self.raw_row(channel, y0 + i)[x0 * n..x1 * n];
            let raw = ndarray::ArrayView2::from_shape((1, raw.len()), raw).expect("une ligne");
            decode(raw, self.kind, self.scale as f32, self.zero as f32, row);
        }
        Ok(out)
    }

    /// Un pixel sur `step` dans chaque sens, sans moyenne.
    pub fn read_step(&self, channel: usize, step: usize) -> Result<Plane> {
        if channel >= self.channels {
            return Err(Error::data("couleur absente"));
        }
        let mut line = vec![0.0f32; self.width];
        let mut out = Vec::new();
        for y in (0..self.height).step_by(step) {
            let raw = self.raw_row(channel, y);
            let raw = ndarray::ArrayView2::from_shape((1, raw.len()), raw).expect("une ligne");
            decode(raw, self.kind, self.scale as f32, self.zero as f32, &mut line);
            out.extend(line.iter().step_by(step));
        }
        Ok(Plane::from_vec(self.width.div_ceil(step), self.height.div_ceil(step), out))
    }
}

/// Mots-clés obligatoires d'une image, à compléter puis à écrire avec `Header::bytes`.
pub fn image_header(bitpix: i32, width: usize, height: usize, channels: usize) -> Header {
    let mut h = Header::default();
    h.set("SIMPLE", true);
    h.set("BITPIX", bitpix);
    h.set("NAXIS", if channels > 1 { 3 } else { 2 });
    h.set("NAXIS1", width);
    h.set("NAXIS2", height);
    if channels > 1 {
        h.set("NAXIS3", channels);
    }
    h.set("EXTEND", true);
    h
}

/// Écrit une image en décimaux. Le fichier n'apparaît sous son nom qu'une fois complet.
pub fn write(path: &Path, planes: &[Plane], keys: &[(&str, Card)]) -> Result<()> {
    let first = planes.first().ok_or_else(|| Error::data("aucune image"))?;
    let mut header = image_header(-32, first.width, first.height, planes.len());
    keys.iter().for_each(|(k, v)| header.set(k, v.clone()));
    header.set("ROWORDER", "BOTTOM-UP");
    header.set("CREATOR", "AstroCraft");
    let partial = path.with_extension("tmp");
    let mut file = std::io::BufWriter::with_capacity(1 << 20, File::create(&partial)?);
    file.write_all(&header.bytes())?;
    for plane in planes {
        for y in (0..plane.height).rev() {
            let line: Vec<u8> = plane.row(y).iter().flat_map(|v| v.to_be_bytes()).collect();
            file.write_all(&line)?;
        }
    }
    let size = planes.len() * first.data.len() * 4;
    file.write_all(&vec![0; size.next_multiple_of(BLOCK) - size])?;
    file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_entete_relu_est_le_meme() {
        let mut h = image_header(16, 10, 4, 1);
        h.set("OBJECT", "L'oeil");
        h.set("EXPTIME", 12.5);
        h.set("GAIN", 80);
        let (back, size) = Header::parse(&h.bytes()).unwrap();
        assert_eq!(size, BLOCK);
        assert_eq!(back.cards, h.cards);
    }

    #[test]
    fn valeurs_courantes() {
        assert_eq!(value(" 1.5D2 / x"), Some(Card::Real(150.0)));
        assert_eq!(value(" 'a/b   ' / x"), Some(Card::Text("a/b".into())));
        assert_eq!(value("   T"), Some(Card::Bool(true)));
        assert_eq!(value("   / vide"), None);
    }

    #[test]
    fn une_image_ecrite_se_relit_dans_le_meme_sens() {
        let path = std::env::temp_dir().join(format!("astrocraft-{}.fit", std::process::id()));
        let a = Plane::from_fn(7, 5, |x, y| (x + 10 * y) as f32 / 100.0);
        write(&path, &[a.clone()], &[("FILTER", "Ha".into())]).unwrap();
        let im = FitsImage::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(im.read(0).unwrap(), a);
        assert_eq!(im.read_part(0, 1, 3, 2, 5).unwrap(), a.cut(1, 3, 2, 5));
        assert_eq!(im.header.text("FILTER"), "Ha");
    }
}
