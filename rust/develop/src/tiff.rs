//! TIFF 16 bits en couleurs : le strict nécessaire pour l'écrire et pour y relire la description.

use astrocraft_core::{Error, Result};
use flate2::{write::ZlibEncoder, Compression};
use rayon::prelude::*;
use std::io::{Seek, Write};

const SHORT: u16 = 3;
const LONG: u16 = 4;
const LONG8: u16 = 16;
const ASCII: u16 = 2;
const DESCRIPTION: u16 = 270;
const SOFTWARE: u16 = 305;

/// Écrit l'image, bandes compressées sans perte. `text` : description, en ASCII ; `software` : nom du logiciel.
pub fn write(file: &mut (impl Write + Seek), data: &[u16], width: usize, height: usize, text: &[u8], software: &str) -> Result<()> {
    let line = width * 3;
    // Bandes d'environ 256 Ko, comme tifffile
    let rows = ((256 << 10) / (line * 2)).clamp(1, height.max(1));
    let big = data.len() * 2 > 0xF000_0000; // au-delà de 4 Go, les adresses passent sur 64 bits
    file.write_all(if big { b"II\x2b\0\x08\0\0\0\0\0\0\0\0\0\0\0" } else { b"II\x2a\0\0\0\0\0" })?;
    let mut at = if big { 16u64 } else { 8 };
    let (mut offsets, mut sizes) = (Vec::new(), Vec::new());
    for group in data.chunks(line * rows * 32) {
        let strips: Vec<std::io::Result<Vec<u8>>> = group.par_chunks(line * rows).map(|strip| {
            let bytes: Vec<u8> = strip.iter().flat_map(|v| v.to_le_bytes()).collect();
            let mut out = ZlibEncoder::new(Vec::with_capacity(bytes.len()), Compression::new(6));
            out.write_all(&bytes)?;
            out.finish()
        }).collect();
        for strip in strips {
            let strip = strip?;
            file.write_all(&strip)?;
            offsets.push(at);
            sizes.push(strip.len() as u64);
            at += strip.len() as u64;
        }
    }
    // Étiquettes, dans l'ordre de leur numéro
    let place = if big { LONG8 } else { LONG };
    let mut description = text.to_vec();
    description.push(0);
    let software = [software.as_bytes(), b"\0"].concat();
    let number = |kind: u16, values: &[u64]| -> Vec<u8> {
        let size = match kind {
            SHORT => 2,
            LONG => 4,
            _ => 8,
        };
        values.iter().flat_map(|v| v.to_le_bytes()[..size].to_vec()).collect()
    };
    let tags: Vec<(u16, u16, usize, Vec<u8>)> = vec![
        (256, LONG, 1, number(LONG, &[width as u64])),
        (257, LONG, 1, number(LONG, &[height as u64])),
        (258, SHORT, 3, number(SHORT, &[16; 3])),
        (259, SHORT, 1, number(SHORT, &[8])), // compression zlib
        (262, SHORT, 1, number(SHORT, &[2])), // rouge, vert, bleu
        (DESCRIPTION, ASCII, description.len(), description),
        (273, place, offsets.len(), number(place, &offsets)),
        (277, SHORT, 1, number(SHORT, &[3])),
        (278, LONG, 1, number(LONG, &[rows as u64])),
        (279, place, sizes.len(), number(place, &sizes)),
        (284, SHORT, 1, number(SHORT, &[1])),
        (SOFTWARE, ASCII, software.len(), software),
    ];
    // Les longues valeurs d'abord, puis la table, puis son adresse dans l'en-tête
    let room = if big { 8 } else { 4 };
    let mut table = Vec::new();
    let mut put = |v: u64, size: usize| table.extend_from_slice(&v.to_le_bytes()[..size]);
    put(tags.len() as u64, if big { 8 } else { 2 });
    let mut fields = Vec::new();
    for (tag, kind, count, bytes) in &tags {
        let value = if bytes.len() > room {
            let pad = (at % 2) as usize;
            file.write_all(&[0u8][..pad])?;
            at += pad as u64;
            file.write_all(bytes)?;
            at += bytes.len() as u64;
            at - bytes.len() as u64
        } else {
            let mut near = [0u8; 8];
            near[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(near)
        };
        fields.push((*tag, *kind, *count, value));
    }
    for (tag, kind, count, value) in fields {
        put(tag as u64, 2);
        put(kind as u64, 2);
        put(count as u64, room);
        put(value, room);
    }
    put(0, room); // pas d'autre image
    let pad = (at % 2) as usize;
    file.write_all(&[0u8][..pad])?;
    at += pad as u64;
    file.write_all(&table)?;
    file.seek(std::io::SeekFrom::Start(if big { 8 } else { 4 }))?;
    file.write_all(&at.to_le_bytes()[..room])?;
    Ok(())
}

/// Description de la première image d'un TIFF.
pub fn description(data: &[u8]) -> Result<Vec<u8>> {
    let short = || Error::data("TIFF abîmé");
    let little = data.starts_with(b"II");
    let read = |at: u64, size: usize| -> Result<u64> {
        let from = usize::try_from(at).map_err(|_| short())?;
        let bytes = data.get(from..from.checked_add(size).ok_or_else(short)?).ok_or_else(short)?;
        let add = |v: u64, b: &u8| v << 8 | *b as u64;
        Ok(if little { bytes.iter().rev().fold(0, add) } else { bytes.iter().fold(0, add) })
    };
    let big = read(2, 2)? == 43;
    let (room, count_size) = if big { (8, 8) } else { (4, 2) };
    let table = read(if big { 8 } else { 4 }, room)?;
    let entry = 4 + 2 * room as u64;
    for i in 0..read(table, count_size)? {
        let at = table.checked_add(count_size as u64 + i * entry).ok_or_else(short)?;
        if read(at, 2)? != DESCRIPTION as u64 {
            continue;
        }
        let count = read(at + 4, room)?;
        let value = at + 4 + room as u64;
        let from = if count > room as u64 { read(value, room)? } else { value };
        let end = from.checked_add(count).ok_or_else(short)?;
        let text = data.get(from as usize..end as usize).ok_or_else(short)?;
        return Ok(text.split(|b| *b == 0).next().unwrap_or_default().to_vec());
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_description_se_relit() {
        let mut file = std::io::Cursor::new(Vec::new());
        write(&mut file, &[7; 5 * 3 * 3], 5, 3, b"{\"a\": 1}", "AstroCraft").unwrap();
        assert_eq!(description(file.get_ref()).unwrap(), b"{\"a\": 1}");
        for cut in 0..file.get_ref().len() {
            let _ = description(&file.get_ref()[..cut]); // jamais d'arrêt brutal
        }
    }
}
