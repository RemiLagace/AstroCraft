//! Petite image JPEG, relue et réécrite : ce qui part à l'interface vient de nous.

use astrocraft_core::{cv, pictures, Error, Plane, Result};
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

const MAX_SIDE: usize = 16_384;

pub fn shrink(data: &[u8], most: usize) -> Result<Vec<u8>> {
    if !data.starts_with(b"\xff\xd8\xff") {
        return Err(Error::data("pas un JPEG"));
    }
    let bad = || Error::data("JPEG illisible");
    let options = DecoderOptions::default().set_max_width(MAX_SIDE).set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder.decode().map_err(|_| bad())?;
    let (width, height) = decoder.dimensions().ok_or_else(bad)?;
    if width * height == 0 || pixels.len() != width * height * 3 {
        return Err(bad());
    }
    let scale = most as f64 / width.max(height) as f64;
    if scale >= 1.0 {
        return pictures::jpeg(&pixels, width, height, 88);
    }
    let colour = |c: usize| Plane::from_vec(width, height, pixels.iter().skip(c).step_by(3).map(|v| *v as f32).collect());
    let small = [0, 1, 2].map(|c| cv::shrink(&colour(c), scale));
    let mixed: Vec<u8> = (0..small[0].data.len())
        .flat_map(|i| [0, 1, 2].map(|c| small[c].data[i].round_ties_even().clamp(0.0, 255.0) as u8)).collect();
    pictures::jpeg(&mixed, small[0].width, small[0].height, 88)
}
