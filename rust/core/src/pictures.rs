//! Images à montrer ou à partager : JPEG et PNG.

use crate::{Error, Plane, Result};

/// `pixels` : 1 octet (gris) ou 3 octets (rouge, vert, bleu) par pixel.
pub fn jpeg(pixels: &[u8], width: usize, height: usize, quality: u8) -> Result<Vec<u8>> {
    let colour = if pixels.len() == width * height * 3 { jpeg_encoder::ColorType::Rgb } else { jpeg_encoder::ColorType::Luma };
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(pixels, width as u16, height as u16, colour)
        .map_err(|e| Error::data(e.to_string()))?;
    Ok(out)
}

pub fn png(pixels: &[u8], width: usize, height: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(if pixels.len() == width * height * 3 { png::ColorType::Rgb } else { png::ColorType::Grayscale });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(pixels)).map_err(|e| Error::data(e.to_string()))?;
    Ok(out)
}

/// Rend visible une image brute, presque noire autrement.
pub fn autostretch(a: &Plane) -> Vec<u8> {
    let middle = crate::stats::median(&a.data) as f32;
    let spread = match crate::stats::mad(&a.data) as f32 {
        v if v > 0.0 => v,
        _ => 1e-6,
    };
    let black = (middle - 2.8 * spread).max(0.0);
    let range = (a.data.iter().copied().fold(f32::MIN, f32::max) - black).max(1e-6);
    let level = ((middle - black) / range).clamp(1e-6, 0.99);
    let target = 0.2f32;
    let m = level * (target - 1.0) / (2.0 * target * level - target - level);
    a.data
        .iter()
        .map(|v| {
            let x = ((v - black) / range).clamp(0.0, 1.0);
            let x = (m - 1.0) * x / ((2.0 * m - 1.0) * x - m);
            (x.clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect()
}
