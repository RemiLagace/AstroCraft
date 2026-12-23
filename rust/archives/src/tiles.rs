//! Images FITS compressées par carreaux (« fpack », fichiers .fz) : Rice, gzip ou sans compression,
//! avec les décimaux arrondis et tramés de la norme. PLIO et HCOMPRESS, que nos sources n'emploient
//! pas, sont refusés.

use astrocraft_core::fits::{Card, Header};
use astrocraft_core::{Error, Result};
use std::io::Read;

const RANDOMS: usize = 10_000;
/// Valeur réservée par `SUBTRACTIVE_DITHER_2` aux pixels exactement nuls
const ZERO: i64 = -2147483646;

fn bad(text: &str) -> Error {
    Error::data(text)
}

/// Suite pseudo-aléatoire imposée par la norme FITS (la 10 000e graine doit être 1043618065).
fn randoms() -> Vec<f32> {
    let mut seed = 1u64;
    (0..RANDOMS)
        .map(|_| {
            seed = seed * 16807 % 2147483647;
            (seed as f64 / 2147483647.0) as f32
        })
        .collect()
}

/// Lit des bits, du plus fort au plus faible.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self, n: u32) -> Result<()> {
        while self.count < n {
            let byte = *self.bytes.get(self.at).ok_or_else(|| bad("carreau Rice incomplet"))?;
            self.at += 1;
            self.held = self.held << 8 | byte as u64;
            self.count += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32> {
        self.fill(n)?;
        self.count -= n;
        Ok((self.held >> self.count & ((1 << n) - 1)) as u32)
    }

    /// Nombre de zéros avant le prochain 1, qui est avalé.
    fn zeros(&mut self) -> Result<u32> {
        let mut n = 0;
        loop {
            self.fill(1)?;
            let left = self.held & ((1 << self.count) - 1);
            if left != 0 {
                let lead = left.leading_zeros() - (64 - self.count);
                self.count -= lead + 1;
                return Ok(n + lead);
            }
            n += self.count;
            self.count = 0;
        }
    }
}

/// Décompression de Rice, comme `fits_rdecomp` de cfitsio ; `size` = octets par nombre (1, 2 ou 4).
fn rice(bytes: &[u8], count: usize, block: usize, size: usize) -> Result<Vec<i64>> {
    let (width, most) = match size {
        1 => (3, 6),
        2 => (4, 14),
        4 => (5, 25),
        _ => return Err(bad("BYTEPIX inconnu")),
    };
    if block == 0 || bytes.len() < size {
        return Err(bad("carreau Rice vide"));
    }
    let bits = 8 * size as u32;
    let mut last = bytes[..size].iter().fold(0u32, |v, b| v << 8 | *b as u32);
    let mut from = Bits { bytes: &bytes[size..], at: 0, held: 0, count: 0 };
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let kind = from.take(width)? as i32 - 1;
        for _ in 0..block.min(count - out.len()) {
            let step = match kind {
                -1 => 0,
                k if k == most => from.take(bits)?,
                k => {
                    let high = from.zeros()?;
                    high.wrapping_shl(k as u32) | from.take(k as u32)?
                }
            };
            // Écart plié : 0, -1, 1, -2, 2...
            let step = if step & 1 == 0 { step >> 1 } else { !(step >> 1) };
            last = last.wrapping_add(step);
            out.push(match size {
                1 => last as u8 as i64,
                2 => last as i16 as i64,
                _ => last as i32 as i64,
            });
        }
    }
    Ok(out)
}

/// Décompresse un gzip, sans dépasser `limit` octets.
pub fn gunzip(bytes: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(bytes).take(limit as u64 + 1).read_to_end(&mut out)?;
    if out.len() > limit { Err(bad("gzip trop grand")) } else { Ok(out) }
}

/// Nombres gros-boutistes ; `real` : des décimaux.
pub fn numbers(bytes: &[u8], size: usize, real: bool) -> Vec<f64> {
    let each = bytes.chunks_exact(size);
    match (size, real) {
        (1, _) => bytes.iter().map(|b| *b as f64).collect(),
        (2, _) => each.map(|c| i16::from_be_bytes([c[0], c[1]]) as f64).collect(),
        (4, false) => each.map(|c| i32::from_be_bytes(c.try_into().unwrap()) as f64).collect(),
        (4, true) => each.map(|c| f32::from_be_bytes(c.try_into().unwrap()) as f64).collect(),
        (_, false) => each.map(|c| i64::from_be_bytes(c.try_into().unwrap()) as f64).collect(),
        (_, true) => each.map(|c| f64::from_be_bytes(c.try_into().unwrap())).collect(),
    }
}

/// Remet ensemble les octets de chaque nombre (`GZIP_2` les range par poids).
fn unshuffle(bytes: &[u8], size: usize) -> Vec<u8> {
    let n = bytes.len() / size;
    (0..n * size).map(|i| bytes[i / size + i % size * n]).collect()
}

struct Column {
    name: String,
    at: usize,
    kind: char,
    /// Sorte des éléments d'un tableau de longueur variable
    of: char,
}

/// Colonnes d'une table binaire, avec leur place dans une ligne.
fn columns(h: &Header) -> Result<Vec<Column>> {
    let mut at = 0;
    let mut out = Vec::new();
    for i in 1..=h.int("TFIELDS").unwrap_or(0).clamp(0, 999) {
        let form = h.text(&format!("TFORM{i}")).trim().to_uppercase();
        let digits = form.chars().take_while(char::is_ascii_digit).count();
        let repeat: usize = if digits == 0 { 1 } else { form[..digits].parse().map_err(|_| bad("TFORM"))? };
        let mut rest = form[digits..].chars();
        let (kind, of) = (rest.next().ok_or_else(|| bad("TFORM"))?, rest.next().unwrap_or(' '));
        out.push(Column { name: h.text(&format!("TTYPE{i}")).trim().to_uppercase(), at, kind, of });
        let size = match kind {
            'L' | 'B' | 'A' => 1,
            'I' => 2,
            'J' | 'E' => 4,
            'K' | 'D' | 'C' | 'P' => 8,
            'M' | 'Q' => 16,
            'X' => { at += repeat.div_ceil(8); continue }
            _ => return Err(bad("TFORM inconnu")),
        };
        at = repeat.checked_mul(size).and_then(|n| n.checked_add(at)).ok_or_else(|| bad("TFORM"))?;
    }
    Ok(out)
}

struct Table<'a> {
    bytes: &'a [u8],
    row: usize,
    heap: usize,
    columns: Vec<Column>,
}

impl<'a> Table<'a> {
    fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    fn cell(&self, c: &Column, row: usize, size: usize) -> Result<&'a [u8]> {
        self.bytes.get(row * self.row + c.at..row * self.row + c.at + size).ok_or_else(|| bad("table incomplète"))
    }

    fn number(&self, c: &Column, row: usize) -> Result<f64> {
        let (size, real) = match c.kind {
            'B' => (1, false),
            'I' => (2, false),
            'J' => (4, false),
            'K' => (8, false),
            'E' => (4, true),
            'D' => (8, true),
            _ => return Err(bad("colonne inattendue")),
        };
        Ok(numbers(self.cell(c, row, size)?, size, real)[0])
    }

    /// Tableau de longueur variable, rangé après la table. Vide si la colonne n'existe pas.
    fn array(&self, name: &str, row: usize) -> Result<(&'a [u8], char)> {
        let Some(c) = self.column(name) else { return Ok((&[], ' ')) };
        let (count, at) = match c.kind {
            'P' => {
                let v = numbers(self.cell(c, row, 8)?, 4, false);
                (v[0], v[1])
            }
            'Q' => {
                let v = numbers(self.cell(c, row, 16)?, 8, false);
                (v[0], v[1])
            }
            _ => return Err(bad("colonne inattendue")),
        };
        let size = match c.of {
            'B' => 1,
            'I' => 2,
            'J' | 'E' => 4,
            'D' | 'K' => 8,
            _ => return Err(bad("colonne inattendue")),
        };
        if !(count >= 0.0 && at >= 0.0 && count < 1e12 && at < 1e12) {
            return Err(bad("table incohérente"));
        }
        let from = self.heap + at as usize;
        let bytes = self.bytes.get(from..from + count as usize * size).ok_or_else(|| bad("table incomplète"))?;
        Ok((bytes, c.of))
    }
}

/// Vrai si cette table contient une image compressée.
pub fn is_image(h: &Header) -> bool {
    h.text("XTENSION").trim() == "BINTABLE" && h.truthy("ZIMAGE")
}

/// Image d'une table compressée, avant `BSCALE` et `BZERO`. `bytes` : la table et ses données.
pub fn decompress(h: &Header, bytes: &[u8], width: usize, height: usize) -> Result<Vec<f64>> {
    let side = |k: &str, default: usize| h.int(k).unwrap_or(default as i64).max(0) as usize;
    let (tile_w, tile_h) = (side("ZTILE1", width), side("ZTILE2", 1));
    let (row, rows) = (side("NAXIS1", 0), side("NAXIS2", 0));
    if tile_w == 0 || tile_h == 0 || width.div_ceil(tile_w) * height.div_ceil(tile_h) > rows {
        return Err(bad("carreaux manquants"));
    }
    let table = Table { bytes, row, heap: side("THEAP", row.saturating_mul(rows)), columns: columns(h)? };
    let bitpix = h.int("ZBITPIX").ok_or_else(|| bad("ZBITPIX absent"))?;
    let real = bitpix < 0;
    let method = h.text("ZCMPTYPE").trim().to_uppercase();
    let setting = |name: &str, default: usize| {
        (1..100).take_while(|i| h.get(&format!("ZNAME{i}")).is_some())
            .find(|i| h.text(&format!("ZNAME{i}")).trim().eq_ignore_ascii_case(name))
            .map_or(default, |i| side(&format!("ZVAL{i}"), default))
    };
    let (block, size) = (setting("BLOCKSIZE", 32), setting("BYTEPIX", 4));
    let quantum = table.column("ZSCALE").zip(table.column("ZZERO"));
    let blank_column = table.column("ZBLANK");
    let blank = h.number("ZBLANK").or_else(|| h.number("BLANK"));
    let dither = match h.text("ZQUANTIZ").trim() {
        "" | "NO_DITHER" => 0,
        "SUBTRACTIVE_DITHER_2" => 2,
        "SUBTRACTIVE_DITHER_1" | "NONE" => 1,
        _ => return Err(bad("ZQUANTIZ inconnu")),
    };
    let random = if dither > 0 && quantum.is_some() { randoms() } else { vec![] };
    let seed = h.int("ZDITHER0").unwrap_or(0);

    let mut out = vec![0.0; width * height];
    for (n, (y0, x0)) in (0..height).step_by(tile_h).flat_map(|y| (0..width).step_by(tile_w).map(move |x| (y, x))).enumerate() {
        let (w, tall) = (tile_w.min(width - x0), tile_h.min(height - y0));
        let count = w * tall;
        // Le nombre d'octets dit la sorte de nombres
        let plain = |bytes: &[u8], exact: bool| match bytes.len() / count {
            size @ (1 | 2 | 4 | 8) if bytes.len() == size * count => Ok(numbers(bytes, size, real && exact)),
            _ => Err(bad("carreau de taille inattendue")),
        };
        let (packed, _) = table.array("COMPRESSED_DATA", n)?;
        let mut values;
        if packed.is_empty() {
            // Carreau que l'arrondi aurait abîmé : ses décimaux sont gardés tels quels
            let (zipped, _) = table.array("GZIP_COMPRESSED_DATA", n)?;
            values = if zipped.is_empty() {
                plain(table.array("UNCOMPRESSED_DATA", n)?.0, true)?
            } else {
                plain(&gunzip(zipped, count * 8)?, true)?
            };
        } else {
            let exact = quantum.is_none();
            values = match method.as_str() {
                "RICE_1" | "RICE_ONE" => rice(packed, count, block, size)?.into_iter().map(|v| v as f64).collect(),
                "GZIP_1" => plain(&gunzip(packed, count * 8)?, exact)?,
                "GZIP_2" => {
                    let bytes = gunzip(packed, count * 8)?;
                    plain(&unshuffle(&bytes, (bytes.len() / count).max(1)), exact)?
                }
                "NOCOMPRESS" => plain(packed, exact)?,
                _ => return Err(bad("compression inconnue")),
            };
            let blank = match blank_column {
                Some(c) => Some(table.number(c, n)?),
                None => blank,
            };
            let scale = match quantum {
                Some((s, z)) => Some((table.number(s, n)?, table.number(z, n)?)),
                None => None,
            };
            let mut first = (n as i64 + seed - 1).rem_euclid(RANDOMS as i64) as usize;
            let mut at = random.get(first).map_or(0, |r| (r * 500.0) as usize);
            for v in &mut values {
                let raw = *v;
                if let Some((scale, zero)) = scale {
                    *v = if dither == 0 {
                        raw * scale + zero
                    } else if dither == 2 && raw == ZERO as f64 {
                        0.0
                    } else {
                        (raw - random[at] as f64 + 0.5) * scale + zero
                    };
                    if dither > 0 {
                        at += 1;
                        if at == RANDOMS {
                            first = (first + 1) % RANDOMS;
                            at = (random[first] * 500.0) as usize;
                        }
                    }
                }
                if blank == Some(raw) {
                    *v = f64::NAN;
                }
            }
        }
        for (i, line) in values.chunks_exact(w).enumerate() {
            out[(y0 + i) * width + x0..][..w].copy_from_slice(line);
        }
    }
    Ok(out)
}

/// Mot-clé qui ne décrit que la table ou la compression, pas l'image.
pub fn is_reserved(key: &str) -> bool {
    let label = key.trim_end_matches(|c: char| c.is_ascii_digit());
    let numbered = label.len() < key.len();
    matches!(key, "TFIELDS" | "THEAP" | "ZSIMPLE" | "ZTENSION" | "ZBITPIX" | "ZNAXIS" | "ZEXTEND" | "ZBLOCKED" | "ZPCOUNT"
                  | "ZGCOUNT" | "ZHECKSUM" | "ZDATASUM" | "ZIMAGE" | "ZCMPTYPE" | "ZMASKCMP" | "ZQUANTIZ" | "ZDITHER0"
                  | "ZBLANK" | "ZSCALE" | "ZZERO")
        || numbered && matches!(label, "TTYPE" | "TFORM" | "TUNIT" | "TNULL" | "TSCAL" | "TZERO" | "TDISP" | "TBCOL" | "TDIM"
                                       | "TCTYP" | "TCUNI" | "TCRPX" | "TCRVL" | "TCDLT" | "TRPOS" | "ZNAXIS" | "ZTILE"
                                       | "ZNAME" | "ZVAL")
}

/// En-tête de l'image contenue dans une table : `NAXIS1` y redevient la largeur de l'image.
pub fn image_header(h: &Header) -> Header {
    let mut out = h.clone();
    for (key, value) in &h.cards {
        if let Some(name) = key.strip_prefix('Z').filter(|k| *k == "BITPIX" || k.starts_with("NAXIS")) {
            out.set(name, value.clone());
        }
    }
    if out.text("EXTNAME") == "COMPRESSED_IMAGE" {
        out.set("EXTNAME", Card::Text(String::new()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suite_pseudo_aleatoire_de_la_norme() {
        let seed = (0..RANDOMS).fold(1u64, |s, _| s * 16807 % 2147483647);
        assert_eq!(seed, 1043618065);
        assert_eq!(randoms().len(), RANDOMS);
    }

    #[test]
    fn un_carreau_tronque_est_une_erreur() {
        assert!(rice(&[], 10, 32, 4).is_err());
        assert!(rice(&[0, 0, 0, 1, 0x12, 0], 1000, 32, 4).is_err());
        assert!(rice(&[0; 40], 10, 0, 4).is_err());
        assert!(gunzip(&[0x1f, 0x8b, 8, 0], 100).is_err());
    }
}
