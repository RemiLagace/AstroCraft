//! Images à montrer et fichiers exportés.

use crate::developer::Developer;
use crate::filters::{resize_rows, Resize, Rgb};
use crate::recipefile;
use crate::view::screen_box;
use astrocraft_core::{json, Error, Job, Result, Value};
use jpeg_encoder::{Encoder, ImageBuffer, JpegColorType, SamplingFactor};
use rayon::prelude::*;
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Format et fin du nom de fichier ; « screen » (fond d'écran) porte sa taille : -1320x2868.jpg
pub const FORMATS: [(&str, &str); 5] =
    [("share", "-web.jpg"), ("screen", "-{}x{}.jpg"), ("jpeg", ".jpg"), ("png", ".png"), ("tiff", ".tif")];
const SHARED: usize = 2048; // plus grand côté de l'image à partager

/// Image prête à afficher : rouge, vert et bleu, un octet chacun.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// Image finale, 16 bits par couleur.
#[derive(Clone, Debug, PartialEq)]
pub struct Image16 {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u16>,
}

fn interleave<T: Copy + Default + Send>([r, g, b]: &Rgb, put: impl Fn(f32) -> T + Sync) -> Vec<T> {
    let mut data = vec![T::default(); r.data.len() * 3];
    data.par_chunks_mut(3 << 14).enumerate().for_each(|(n, out)| {
        let at = n << 14;
        for (i, o) in out.chunks_exact_mut(3).enumerate() {
            (o[0], o[1], o[2]) = (put(r.data[at + i]), put(g.data[at + i]), put(b.data[at + i]));
        }
    });
    data
}

impl Image {
    pub fn from_rgb(rgb: &Rgb) -> Image {
        Image { width: rgb[0].width, height: rgb[0].height, data: interleave(rgb, |v| (v * 255.0 + 0.5) as u8) }
    }
}

impl Image16 {
    pub fn from_rgb(rgb: &Rgb) -> Image16 {
        let data = interleave(rgb, |v| (v * 65535.0).round_ties_even() as u16);
        Image16 { width: rgb[0].width, height: rgb[0].height, data }
    }

    fn row(&self, y: usize) -> &[u16] {
        &self.data[y * self.width * 3..(y + 1) * self.width * 3]
    }

    /// Partie (y0, y1, x0, x1) de l'image à une autre taille, sur 8 bits, sans copie intermédiaire.
    fn resized(&self, [y0, y1, x0, x1]: [usize; 4], (width, height): (usize, usize), scale: (f64, f64), how: Resize) -> Image {
        let mut data = vec![0u8; width * height * 3];
        let read = |y: usize, line: &mut [f32]| {
            line.iter_mut().zip(&self.row(y0 + y)[x0 * 3..]).for_each(|(o, v)| *o = *v as f32);
        };
        let put = |v: f32| eight(v.round_ties_even() as u16);
        resize_rows((x1 - x0, y1 - y0), (width, height), scale, 3, how, read, &mut data, put);
        Image { width, height, data }
    }
}

/// De 16 à 8 bits, arrondi.
fn eight(v: u16) -> u8 {
    ((v as u32 + 128) / 257) as u8
}

// --------------------------------------------------------------- JPEG

/// Une ligne de deux couleurs, moyennée 2 x 2.
type Pair = (usize, Vec<u8>, Vec<u8>);

/// Pixels lus à la demande. La couleur est moyennée 2 x 2 comme dans libjpeg : l'encodeur ne garderait
/// sinon qu'un pixel sur quatre, et de petites étoiles changeraient de teinte.
struct Source<F: Fn(usize, usize) -> [u8; 3]> {
    width: usize,
    height: usize,
    pixel: F,
    pair: RefCell<Pair>,
}

fn ycbcr([r, g, b]: [u8; 3]) -> (u8, u8, u8) {
    jpeg_encoder::rgb_to_ycbcr(r, g, b)
}

impl<F: Fn(usize, usize) -> [u8; 3]> ImageBuffer for Source<F> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.width as u16
    }

    fn height(&self) -> u16 {
        self.height as u16
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let y = y as usize;
        let mut pair = self.pair.borrow_mut();
        let (at, blue, red) = &mut *pair;
        if *at != y / 2 {
            *at = y / 2;
            (blue.clear(), red.clear());
            let rows = [y & !1, (y | 1).min(self.height - 1)];
            for x in (0..self.width).step_by(2) {
                let (mut b, mut r) = (1 + (x as u32 / 2 & 1), 1 + (x as u32 / 2 & 1));
                for row in rows {
                    for x in [x, (x + 1).min(self.width - 1)] {
                        let (_, cb, cr) = ycbcr((self.pixel)(x, row));
                        (b, r) = (b + cb as u32, r + cr as u32);
                    }
                }
                blue.push((b >> 2) as u8);
                red.push((r >> 2) as u8);
            }
        }
        for x in 0..self.width {
            buffers[0].push(ycbcr((self.pixel)(x, y)).0);
            buffers[1].push(blue[x / 2]);
            buffers[2].push(red[x / 2]);
        }
    }
}

fn encode(width: usize, height: usize, quality: u8, pixel: impl Fn(usize, usize) -> [u8; 3]) -> Result<Vec<u8>> {
    if width == 0 || height == 0 || width.max(height) > 65500 {
        return Err(Error::data("image trop grande pour un JPEG"));
    }
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(SamplingFactor::F_2_2);
    let source = Source { width, height, pixel, pair: RefCell::new((usize::MAX, Vec::new(), Vec::new())) };
    encoder.encode_image(source).map_err(|e| Error::data(e.to_string()))?;
    Ok(out)
}

pub fn jpeg(image: &Image, quality: u8) -> Result<Vec<u8>> {
    assert_eq!(image.data.len(), image.width * image.height * 3, "taille de l'image");
    encode(image.width, image.height, quality, |x, y| {
        let at = (y * image.width + x) * 3;
        [image.data[at], image.data[at + 1], image.data[at + 2]]
    })
}

// --------------------------------------------------------------- export

/// Fond d'écran : sa taille en pixels, et la partie de l'image à garder.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
    /// Centre voulu, en parts de l'image
    pub x: f64,
    pub y: f64,
    /// 1 = le plus grand cadre possible
    pub zoom: f64,
}

/// Format d'un fichier exporté, d'après son nom.
pub fn export_kind(name: &str) -> &'static str {
    if name.strip_suffix(".jpg").is_some_and(|n| sized(n).is_some()) {
        return "screen";
    }
    FORMATS.iter().filter(|(k, _)| *k != "screen").find(|(_, end)| name.ends_with(end)).map_or("recipe", |(k, _)| k)
}

/// Nom sans sa taille finale « -1320x2868 ».
fn sized(name: &str) -> Option<&str> {
    let (start, size) = name.rsplit_once('-')?;
    let (w, h) = size.split_once('x')?;
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
    (digits(w) && digits(h)).then_some(start)
}

/// Nom commun aux fichiers d'un même export.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((start, end)) if !end.is_empty() && end.chars().all(|c| c.is_alphanumeric() || c == '_') => {
            start.strip_suffix("-web").or_else(|| sized(start)).unwrap_or(start)
        }
        _ => name,
    }
}

/// PNG 8 bits écrit au fil de l'eau, recette juste après l'en-tête.
fn write_png(path: &Path, image: &Image16, recipe: &[u8], software: &str) -> Result<()> {
    let bad = |e: png::EncodingError| match e {
        png::EncodingError::IoError(e) => Error::Io(e),
        e => Error::data(e.to_string()),
    };
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), image.width as u32, image.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(bad)?;
    writer.write_chunk(png::chunk::ChunkType(*b"tEXt"), &recipefile::png_software(software)).map_err(bad)?;
    writer.write_chunk(png::chunk::ChunkType(*b"iTXt"), &recipefile::png_text(recipe)).map_err(bad)?;
    let mut stream = writer.stream_writer_with_size(1 << 20).map_err(bad)?;
    let mut line = vec![0u8; image.width * 3];
    for y in 0..image.height {
        line.iter_mut().zip(image.row(y)).for_each(|(o, v)| *o = eight(*v));
        stream.write_all(&line)?;
    }
    stream.finish().map_err(bad)
}

impl Developer {
    /// Exporte l'image dans `folder`, sous « stem-1 » ou le prochain numéro libre, avec sa recette.
    ///
    /// `raw` : recette ; `note` : document complet de `recipefile::build`, fait avec la même recette ;
    /// `formats` : clés de `FORMATS`. Rend [{kind, name, path, size}].
    #[allow(clippy::too_many_arguments)]
    pub fn export(&self, raw: &Value, note: &Value, formats: &[String], screen: Option<Screen>, folder: &Path, name: &str,
                  job: &Job) -> Result<Value> {
        let image = self.full(raw, |p| job.report(0.7 * p, "export.render", json!({})))?;
        let embedded = recipefile::dumps(note)?;
        let software = note["software"].as_str().unwrap_or("AstroCraft");
        std::fs::create_dir_all(folder)?;
        // Un export n'écrase jamais le précédent
        let taken: Vec<String> = std::fs::read_dir(folder)?
            .filter_map(|e| Some(stem(&e.ok()?.file_name().to_string_lossy()).to_string())).collect();
        let name = (1..).map(|n| format!("{name}-{n}")).find(|n| !taken.contains(n)).unwrap_or_default();
        let mut files = Vec::new();
        let mut add = |kind: &str, path: &Path| -> Result<()> {
            files.push(json!({"kind": kind, "name": path.file_name().unwrap_or_default().to_string_lossy(),
                              "path": path.to_string_lossy(), "size": std::fs::metadata(path)?.len()}));
            Ok(())
        };
        let kinds: Vec<(&str, &str)> = FORMATS.into_iter()
            .filter(|(k, _)| formats.iter().any(|f| f == k) && (*k != "screen" || screen.is_some())).collect();
        for (n, (kind, end)) in kinds.iter().enumerate() {
            job.report(0.7 + 0.3 * n as f64 / kinds.len() as f64, "export.write", json!({"format": kind}))?;
            let mut path = folder.join(format!("{name}{end}"));
            let all = [0, image.height, 0, image.width];
            let longest = image.width.max(image.height);
            let bytes = match (*kind, screen) {
                ("tiff", _) => {
                    let mut file = BufWriter::new(File::create(&path)?);
                    crate::tiff::write(&mut file, &image.data, image.width, image.height, &embedded, software)?;
                    file.flush()?;
                    None
                }
                ("png", _) => {
                    write_png(&path, &image, &embedded, software)?;
                    None
                }
                ("screen", Some(s)) => {
                    path = folder.join(format!("{name}-{}x{}.jpg", s.width, s.height));
                    let zone = screen_box(image.width, image.height, &s);
                    let (w, h) = (zone[3] - zone[2], zone[1] - zone[0]);
                    let how = if s.width > w { Resize::Cubic } else { Resize::Area };
                    let scale = (w as f64 / s.width as f64, h as f64 / s.height as f64);
                    Some(jpeg(&image.resized(zone, (s.width, s.height), scale, how), 95)?)
                }
                ("share", _) if longest > SHARED => {
                    let f = SHARED as f64 / longest as f64;
                    let size = |n: usize| ((n as f64 * f).round_ties_even() as usize).max(1);
                    let to = (size(image.width), size(image.height));
                    Some(jpeg(&image.resized(all, to, (1.0 / f, 1.0 / f), Resize::Area), 90)?)
                }
                _ => Some(encode(image.width, image.height, if *kind == "share" { 90 } else { 95 }, |x, y| {
                    let at = (y * image.width + x) * 3;
                    [eight(image.data[at]), eight(image.data[at + 1]), eight(image.data[at + 2])]
                })?),
            };
            if let Some(bytes) = bytes {
                std::fs::write(&path, recipefile::embed_jpeg(&bytes, &embedded, software))?;
            }
            add(kind, &path)?;
        }
        let path = folder.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_string_pretty(note)?)?;
        add("recipe", &path)?;
        Ok(Value::Array(files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_nom_dit_le_format() {
        for (name, kind) in [("m51-1-web.jpg", "share"), ("m51-1-1320x2868.jpg", "screen"), ("m51-1.jpg", "jpeg"),
                             ("m51-1.png", "png"), ("m51-1.tif", "tiff"), ("m51-1.json", "recipe")] {
            assert_eq!(export_kind(name), kind);
            assert_eq!(stem(name), "m51-1");
        }
    }

    #[test]
    fn seize_bits_vers_huit() {
        for v in 0..=65535u16 {
            assert_eq!(eight(v), (v as f64 / 257.0 + 0.5) as u8);
        }
    }

    /// L'option « simd » de l'encodeur arrondit autrement avec AVX2 : elle reste éteinte dans `Cargo.toml`.
    #[test]
    fn jpeg_pareil_partout() {
        let (width, height) = (240, 160);
        let data = (0..width * height * 3).map(|i| ((i * i / 7 + i * 31) % 251) as u8).collect();
        let file = jpeg(&Image { width, height, data }, 95).unwrap();
        // FNV-1a du fichier ; à remplacer seulement si l'encodage change exprès
        let sum = file.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!(sum, 0x2f334e23d51bc7d1, "{sum:#x}");
    }
}
