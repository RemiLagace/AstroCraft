//! Fichiers reçus -> FITS simples : une seule image en décimaux et un en-tête clair.

use crate::cards::{data_size, has_end, Cards, BLOCK};
use crate::sets::{FileRef, Filter, Place, Set};
use crate::text::{ascii_only, short};
use crate::tiles;
use crate::wcs::Wcs;
use astrocraft_core::fits::Header;
use astrocraft_core::{Error, Result};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;

const MAX_PIXELS: i64 = 250_000_000; // une image plus grande ne tiendrait pas en mémoire
const MAX_SIDE: i64 = 40_000;
pub const FINISHED_PIXELS: usize = 50_000_000; // une image finie plus grande est réduite

/// Refuse une image démesurée avant de lui réserver de la mémoire.
pub fn check_image(h: &Header) -> Result<(usize, usize)> {
    let side = |k: &str| h.int(k).unwrap_or(0);
    let (w, tall) = (side("NAXIS1"), side("NAXIS2"));
    let good = 16..=MAX_SIDE;
    if !good.contains(&w) || !good.contains(&tall) || w * tall > MAX_PIXELS {
        return Err(Error::data(format!("dimensions refusées : {w} x {tall}")));
    }
    Ok((w as usize, tall as usize))
}

/// Écrit l'image sous son nom définitif, seulement une fois complète.
fn save<'a>(path: &Path, cards: &Cards, width: usize, rows: impl ExactSizeIterator<Item = &'a [f32]>) -> Result<()> {
    let part = path.with_extension("fits.part");
    let height = rows.len();
    let write = || -> std::io::Result<()> {
        let mut file = BufWriter::with_capacity(1 << 20, File::create(&part)?);
        file.write_all(&cards.image(width, height))?;
        let mut line = Vec::with_capacity(width * 4);
        for row in rows {
            line.clear();
            row.iter().for_each(|v| line.extend_from_slice(&v.to_be_bytes()));
            file.write_all(&line)?;
        }
        let size = width * height * 4;
        file.write_all(&vec![0; size.next_multiple_of(BLOCK) - size])?;
        file.flush()?;
        std::fs::rename(&part, path)
    };
    write().map_err(|_| {
        let _ = std::fs::remove_file(&part);
        Error::user("save_failed")
    })
}

fn stamp(cards: &mut Cards, filter: &Filter, set: &Set) {
    cards.set("FILTER", filter.name.as_str(), "");
    cards.set("ORIGFILT", ascii_only(&filter.original), "Filter name used by the observatory");
    cards.set("CREDIT", ascii_only(&set.credit), "");
}

// ------------------------- poses

/// L'image d'une pose, dans un fichier qui contient aussi son masque.
struct Found<'a> {
    header: Header,
    /// En-tête de la table, si l'image est compressée
    table: Option<Header>,
    cards: Cards,
    data: &'a [u8],
}

fn find_exposure(bytes: &[u8]) -> Result<Found<'_>> {
    if !bytes.starts_with(b"SIMPLE") {
        return Err(Error::data("ce n'est pas un fichier FITS"));
    }
    let mut at = 0;
    while at < bytes.len() {
        let (raw, size) = Header::parse(&bytes[at..])?;
        let packed = tiles::is_image(&raw);
        let header = if packed { tiles::image_header(&raw) } else { raw.clone() };
        let name = header.text("EXTNAME").trim().to_uppercase();
        let image = packed || !matches!(raw.text("XTENSION").trim(), "BINTABLE" | "TABLE");
        let next = at as u64 + size as u64 + data_size(&raw)?.next_multiple_of(BLOCK as u64);
        if image && header.int("NAXIS") == Some(2) && matches!(name.as_str(), "SCI" | "PRIMARY" | "") {
            let cards = Cards::parse(&bytes[at..])?;
            let data = bytes.get(at + size..).unwrap_or(&[]);
            return Ok(Found { header, table: packed.then_some(raw), cards, data });
        }
        at = next.min(bytes.len() as u64) as usize;
    }
    Err(Error::data("aucune image"))
}

/// Pose compressée -> FITS simple. L'en-tête d'origine est gardé, comme Las Cumbres le demande.
pub fn write_exposure(source: &Path, path: &Path, filter: &Filter, set: &Set) -> Result<()> {
    let mut bytes = std::fs::read(source)?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        bytes = tiles::gunzip(&bytes, 4 * MAX_PIXELS as usize)?;
    }
    let Found { header, table, mut cards, data } = find_exposure(&bytes)?;
    let (width, height) = check_image(&header)?;
    let mut values = if let Some(table) = &table {
        tiles::decompress(table, data, width, height)?
    } else {
        let bitpix = header.int("BITPIX").unwrap_or(0);
        let size = match bitpix {
            8 | 16 | 32 | 64 | -32 | -64 => bitpix.unsigned_abs() as usize / 8,
            _ => return Err(Error::data("BITPIX inconnu")),
        };
        let raw = data.get(..width * height * size).ok_or_else(|| Error::data("image incomplète"))?;
        let mut values = tiles::numbers(raw, size, bitpix < 0);
        if let Some(blank) = header.number("BLANK").filter(|_| bitpix > 0) {
            values.iter_mut().filter(|v| **v == blank).for_each(|v| *v = f64::NAN);
        }
        values
    };
    let (scale, zero) = (header.number("BSCALE").unwrap_or(1.0), header.number("BZERO").unwrap_or(0.0));
    if (scale, zero) != (1.0, 0.0) {
        values.iter_mut().for_each(|v| *v = *v * scale + zero);
    }
    let image: Vec<f32> = values.into_iter().map(|v| v as f32).collect();

    cards.remove(|k| {
        table.is_some() && tiles::is_reserved(k) || matches!(k, "SIMPLE" | "XTENSION" | "BITPIX" | "EXTEND" | "PCOUNT" | "GCOUNT" | "GROUPS" | "BSCALE" | "BZERO"
                                | "BLANK" | "EXTNAME" | "EXTVER" | "CHECKSUM" | "DATASUM")
            || k.strip_prefix("NAXIS").is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit()))
    });
    cards.set("IMAGETYP", "Light", "");
    cards.set("CALSTAT", "BDF", "Bias, dark, flat already applied by LCO");
    stamp(&mut cards, filter, set);
    save(path, &cards, width, image.chunks_exact(width))
}

// ------------------------- images déjà empilées

/// Pixels d'un fichier déjà reçu, lus par bandes de lignes.
struct Pixels {
    file: File,
    width: usize,
    height: usize,
    size: usize,
    real: bool,
}

impl Pixels {
    /// Les `rows` lignes suivantes.
    fn read(&mut self, rows: usize) -> Result<Vec<f32>> {
        let mut bytes = vec![0; rows * self.width * self.size];
        self.file.read_exact(&mut bytes)?;
        if (self.size, self.real) == (4, true) {
            return Ok(bytes.chunks_exact(4).map(|c| f32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect());
        }
        Ok(tiles::numbers(&bytes, self.size, self.real).into_iter().map(|v| v as f32).collect())
    }
}

/// En-tête et pixels d'un morceau de fichier (une extension seule, ou un FITS entier).
fn open_part(path: &Path) -> Result<(Header, Pixels)> {
    let mut file = File::open(path)?;
    let (mut text, mut block) = (Vec::new(), [0; BLOCK]);
    while !has_end(&block) {
        if text.len() > 3_000_000 {
            return Err(Error::data("en-tête FITS sans fin"));
        }
        file.read_exact(&mut block)?;
        text.extend_from_slice(&block);
    }
    let (header, _) = Header::parse(&text)?;
    let (width, height) = check_image(&header)?;
    let (size, real) = match header.int("BITPIX") {
        Some(16) => (2, false),
        Some(32) => (4, false),
        Some(-32) => (4, true),
        Some(-64) => (8, true),
        _ => return Err(Error::data("BITPIX inattendu")),
    };
    if file.metadata()?.len() < (text.len() + width * height * size) as u64 {
        return Err(Error::data("image incomplète"));
    }
    Ok((header, Pixels { file, width, height, size, real }))
}

/// Moyenne par blocs de n x n, en ignorant les pixels vides. Zéro = rien vu, comme dans l'original.
fn bin_mean(from: &mut Pixels, n: usize) -> Result<(usize, Vec<f32>)> {
    let (w, h) = (from.width / n, from.height / n);
    let mut out = Vec::with_capacity(w * h);
    for _ in 0..h {
        let band = from.read(n)?;
        let mut sums = vec![(0.0f64, 0u32); w];
        for row in band.chunks_exact(from.width) {
            for (sum, cell) in sums.iter_mut().zip(row.chunks_exact(n)) {
                for v in cell.iter().filter(|v| !v.is_nan()) {
                    *sum = (sum.0 + *v as f64, sum.1 + 1);
                }
            }
        }
        out.extend(sums.iter().map(|(s, k)| if *k > 0 { (s / *k as f64) as f32 } else { 0.0 }));
    }
    Ok((w, out))
}

/// Image déjà empilée : rognée à ce qui a été vu, réduite si elle est immense, avec sa position.
///
/// L'alignement des filtres se fait plus tard, à l'empilement, d'après cette position.
/// `most` : nombre de pixels à partir duquel elle est réduite.
pub fn write_finished(source: &Path, path: &Path, file: &FileRef, filter: &Filter, set: &Set, most: usize) -> Result<()> {
    let (header, mut pixels) = open_part(source)?;
    let mut wcs = Wcs::read(&header).ok_or_else(|| Error::data("position dans le ciel absente"))?;
    if header.cards.iter().any(|(k, _)| k.starts_with("PV1_") || k.starts_with("PV2_")) {
        // Aucune de nos sources n'en a ; l'ignorer placerait mal les étoiles
        return Err(Error::data("distorsion que nous ne savons pas réécrire"));
    }
    let n = (((pixels.width * pixels.height) as f64 / most as f64).sqrt().ceil() as usize).max(1);
    let (width, mut image) = if n > 1 {
        wcs.bin(n);
        bin_mean(&mut pixels, n)?
    } else {
        let rows = pixels.height;
        (pixels.width, pixels.read(rows)?)
    };
    image.iter_mut().filter(|v| !v.is_finite()).for_each(|v| *v = 0.0);

    let seen = |row: &[f32]| row.iter().any(|v| *v != 0.0);
    let rows: Vec<usize> = image.chunks_exact(width).enumerate().filter(|(_, r)| seen(r)).map(|(y, _)| y).collect();
    let mut used = vec![false; width];
    for row in image.chunks_exact(width) {
        used.iter_mut().zip(row).for_each(|(u, v)| *u |= *v != 0.0);
    }
    let cols: Vec<usize> = (0..width).filter(|x| used[*x]).collect();
    if rows.len() < 16 || cols.len() < 16 || image.iter().all(|v| *v == image[0]) {
        return Err(Error::data("image vide"));
    }
    let (y0, y1, x0, x1) = (rows[0], rows[rows.len() - 1] + 1, cols[0], cols[cols.len() - 1] + 1);
    wcs.cut(x0, y0);
    let cards = finished_header(file.place.as_deref(), filter, set, &header, &wcs);
    save(path, &cards, x1 - x0, image[y0 * width..y1 * width].chunks_exact(width).map(|r| &r[x0..x1]))
}

/// En-tête neuf : un FITS de Webb en a des centaines, dont peu nous servent.
fn finished_header(place: Option<&Place>, filter: &Filter, set: &Set, header: &Header, wcs: &Wcs) -> Cards {
    let primary = place.map_or(header, |p| &p.primary);
    let mut out = Cards::default();
    let known = |key: &str, other: &str| {
        let text = if primary.truthy(key) { primary.text(key) } else { other.into() };
        short(&ascii_only(&text), 68)
    };
    out.set("OBJECT", ascii_only(&set.title), "");
    out.set("TELESCOP", known("TELESCOP", &set.telescope), "");
    out.set("INSTRUME", known("INSTRUME", &set.instrument), "");
    out.set("ORIGIN", if set.source == "sky" { "CDS hips2fits" } else { "STScI MAST" }, "");
    if let Some(date) = &set.date {
        out.set("DATE-OBS", date.as_str(), "");
    }
    if filter.exposure != 0.0 {
        out.set("EXPTIME", filter.exposure, "[s] Total exposure");
        out.set("LIVETIME", filter.exposure, "");
    }
    out.set("STACKCNT", 1, "Already stacked by the observatory");
    out.set("CALSTAT", "BDF", "");
    if header.truthy("BUNIT") {
        out.set("BUNIT", short(&ascii_only(&header.text("BUNIT")), 60), "");
    }
    stamp(&mut out, filter, set);
    crate::wcshead::write(wcs, header, &mut out);
    out
}
