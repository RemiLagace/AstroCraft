//! Fichiers FITS des poses : lecture en mémoire (caméras INDI) et écriture.

use crate::base::{round, Frame};
use crate::names::{ascii, canonical_filter, safe};
use crate::sys;
use astrocraft_core::fits::{image_header, Card, Header};
use astrocraft_core::{Error, Result};
use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MIN_FREE: u64 = 500_000_000; // octets à laisser sur le disque
const BLOCK: usize = 2880;

/// Première image d'un fichier FITS en mémoire, ramenée à 16 bits.
pub fn read(bytes: &[u8]) -> Result<(Header, Frame)> {
    let mut at = 0;
    while at < bytes.len() {
        let (header, size) = Header::parse(&bytes[at..])?;
        at += size;
        let side = |n: usize| header.int(&format!("NAXIS{n}")).unwrap_or(0).max(0) as usize;
        let (axes, bits) = (header.int("NAXIS").unwrap_or(0), header.int("BITPIX").unwrap_or(0));
        let count = if axes > 0 { (1..=axes as usize).try_fold(1usize, |a, n| a.checked_mul(side(n))) } else { Some(0) };
        let step = bits.unsigned_abs() as usize / 8;
        let extra = header.int("PCOUNT").unwrap_or(0).max(0) as usize;
        let count = count.filter(|n| n.checked_mul(step.max(1)).is_some_and(|n| n <= bytes.len()))
            .ok_or_else(|| Error::data("fichier FITS incomplet"))?;
        let table = matches!(header.text("XTENSION").trim(), "BINTABLE" | "TABLE");
        if axes < 2 || table {
            at += ((count + extra) * step).next_multiple_of(BLOCK);
            continue;
        }
        let planes = if axes == 2 { 1 } else { side(3) };
        let (width, height) = (side(1), side(2));
        let raw = bytes.get(at..at + count * step).ok_or_else(|| Error::data("fichier FITS incomplet"))?;
        if count == 0 || width * height * planes != count {
            return Err(Error::data("image vide"));
        }
        let (scale, zero) = (header.number("BSCALE").unwrap_or(1.0), header.number("BZERO").unwrap_or(0.0));
        // Hors de l'échelle : au bord ; illisible : 0
        let level = |v: f64| (v * scale + zero).clamp(0.0, 65535.0) as u16;
        macro_rules! pixels {
            ($t:ty) => {
                raw.chunks_exact(step).map(|c| level(<$t>::from_be_bytes(c.try_into().expect("taille")) as f64)).collect()
            };
        }
        let data = match bits {
            // Caméra 8 bits : étalée sur toute l'échelle
            8 if scale == 1.0 && zero == 0.0 => raw.iter().map(|v| *v as u16 * 257).collect(),
            8 => pixels!(u8),
            16 => pixels!(i16),
            32 => pixels!(i32),
            64 => pixels!(i64),
            -32 => pixels!(f32),
            -64 => pixels!(f64),
            _ => return Err(Error::data("BITPIX inconnu")),
        };
        return Ok((header, Frame { width, height, planes, data, header: Vec::new() }));
    }
    Err(Error::data("aucune image dans ce fichier"))
}

/// `format(x, "g")` de Python, pour une durée de pose.
fn short(x: f64) -> String {
    let digits = (5 - x.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let text = format!("{x:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

/// Place demandée et place libre, en milliards d'octets.
pub fn disk_params(folder: &Path) -> Value {
    let free = sys::free_space(folder).unwrap_or(0);
    json!({"need": round(MIN_FREE as f64 / 1e9, 1), "free": round(free as f64 / 1e9, 1)})
}

fn header(frame: &Frame, target: &str, filter: Option<&str>, seconds: f64, position: Option<(f64, f64)>) -> Vec<u8> {
    let mut h = image_header(16, frame.width, frame.height, frame.planes);
    h.cards.retain(|(key, _)| key != "EXTEND"); // une seule image par fichier
    h.set("BSCALE", 1);
    h.set("BZERO", 32768);
    h.set("OBJECT", ascii(target));
    if let Some(filter) = filter {
        h.set("FILTER", ascii(filter));
    }
    h.set("EXPTIME", seconds);
    h.set("IMAGETYP", "Light Frame");
    if let Some((ra, dec)) = position {
        h.set("RA", round(ra, 6));
        h.set("DEC", round(dec, 6));
    }
    // Liste blanche côté pilote : jamais la latitude ni la longitude de l'observateur.
    for (key, value) in &frame.header {
        h.set(key, match value {
            Card::Text(t) => Card::Text(ascii(t)),
            other => other.clone(),
        });
    }
    h.set("SWCREATE", "AstroCraft");
    let mut bytes = h.bytes();
    for card in bytes.chunks_exact_mut(80) {
        let note: &[u8] = match card[..8].trim_ascii_end() {
            b"EXPTIME" => b" / [s]",
            b"RA" | b"DEC" => b" / [deg] J2000",
            _ => continue,
        };
        let end = card.trim_ascii_end().len();
        if end + note.len() <= 80 {
            card[end..end + note.len()].copy_from_slice(note);
        }
    }
    bytes
}

/// Écrit la pose d'un seul coup dans `<captures>/<cible>/<filtre>/`, sans jamais remplacer un
/// fichier existant.
pub fn save_frame(captures: &Path, frame: &Frame, target: &str, filter: Option<&str>, seconds: f64,
                  position: Option<(f64, f64)>) -> Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let filter = filter.filter(|f| !f.is_empty());
    let colour = frame.bayer() || frame.planes > 1;
    let mut label = canonical_filter(filter.unwrap_or(""), colour);
    if let Some(filter) = filter.filter(|f| !colour && *f != label) {
        label = safe(filter); // deux filtres proches gardent chacun leur dossier
    }
    let folder = captures.join(target).join(&label);
    std::fs::create_dir_all(&folder)?;
    let size = frame.data.len() * 2;
    if sys::free_space(&folder)? < size as u64 + MIN_FREE {
        return Err(Error::with("disk_full", disk_params(captures)));
    }
    let date: String = frame.get("DATE-OBS").map(Card::text).unwrap_or_default().chars().take(19)
        .map(|c| if c.is_ascii_digit() || c == 'T' { c } else { '-' }).collect();
    let base = format!("{target}_{label}_{}s_{date}", short(seconds));
    let partial = folder.join(format!(".{base}.{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let outcome = write(&partial, &header(frame, target, filter, seconds, position), &frame.data)
        .and_then(|()| place(&partial, &folder, &base));
    let _ = std::fs::remove_file(&partial);
    Ok(outcome?)
}

fn write(path: &Path, header: &[u8], data: &[u16]) -> std::io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(header)?;
    let mut bytes = Vec::with_capacity(1 << 20);
    for part in data.chunks(1 << 19) {
        bytes.clear();
        bytes.extend(part.iter().flat_map(|v| (v ^ 0x8000).to_be_bytes())); // BZERO = 32768
        file.write_all(&bytes)?;
    }
    let size = data.len() * 2;
    file.write_all(&vec![0; size.next_multiple_of(BLOCK) - size])?;
    file.sync_all()
}

/// Donne son nom au fichier complet.
fn place(partial: &Path, folder: &Path, base: &str) -> std::io::Result<PathBuf> {
    for n in 1..10000 {
        let path = folder.join(if n == 1 { format!("{base}.fits") } else { format!("{base}_{n}.fits") });
        // Un lien échoue si le nom est pris, contrairement à `rename`
        match std::fs::hard_link(partial, &path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => {}
        }
        // exFAT, Android et certains partages : pas de liens. On réserve le nom, puis on remplace.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        if let Err(e) = std::fs::rename(partial, &path) {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        return Ok(path);
    }
    Err(ErrorKind::AlreadyExists.into())
}
