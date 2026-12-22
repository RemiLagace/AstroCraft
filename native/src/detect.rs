//! Étoiles de toute l'image, détectées par bandes en parallèle avec SEP (dossier `sep/`).

use crate::background::background;
use rayon::prelude::*;
use std::ffi::{c_int, c_short, c_void};

const FLOAT: c_int = 42;
const STDDEV: c_short = 1;
const RELATIVE: c_int = 0;
const MATCHED: c_int = 1;

/// `sep_image` de `sep/sep.h`
#[repr(C)]
struct Image {
    data: *const c_void,
    noise: *const c_void,
    mask: *const c_void,
    segmap: *const c_void,
    dtype: c_int,
    ndtype: c_int,
    mdtype: c_int,
    sdtype: c_int,
    segids: *mut i64,
    idcounts: *mut i64,
    numids: i64,
    w: i64,
    h: i64,
    noiseval: f64,
    noise_type: c_short,
    gain: f64,
    maskthresh: f64,
}

/// Début de `sep_catalog` : SEP crée et libère la structure, on n'en lit que ces champs
#[repr(C)]
struct Catalog {
    nobj: c_int,
    thresh: *mut f32,
    pixels: [*mut i64; 2],
    bounds: [*mut i64; 4],
    x: *mut f64,
    y: *mut f64,
    second: [*mut f64; 3],
    errors: [*mut f64; 3],
    a: *mut f32,
    b: *mut f32,
    theta: *mut f32,
    ellipse: [*mut f32; 3],
    cflux: *mut f32,
    flux: *mut f32,
    cpeak: *mut f32,
    peak: *mut f32,
    places: [*mut i64; 4],
    flag: *mut c_short,
}

extern "C" {
    #[allow(clippy::too_many_arguments)]
    fn sep_extract(
        image: *const Image, thresh: f32, thresh_type: c_int, minarea: c_int, conv: *const f32,
        convw: i64, convh: i64, filter_type: c_int, deblend_nthresh: c_int, deblend_cont: f64,
        clean_flag: c_int, clean_param: f64, catalog: *mut *mut Catalog,
    ) -> c_int;
    fn sep_catalog_free(catalog: *mut Catalog);
}

/// x, y, éclat, demi-axes a et b, flux, alertes de SEP ; None si le champ est trop dense à ce seuil.
pub fn extract(a: &[f32], width: usize, threshold: f32, noise: f64, minarea: i32) -> Option<Vec<[f64; 7]>> {
    let kernel = [1.0f32, 2.0, 1.0, 2.0, 4.0, 2.0, 1.0, 2.0, 1.0];
    let null = std::ptr::null();
    let image = Image {
        data: a.as_ptr().cast(),
        noise: null,
        mask: null,
        segmap: null,
        dtype: FLOAT,
        ndtype: 0,
        mdtype: 0,
        sdtype: 0,
        segids: std::ptr::null_mut(),
        idcounts: std::ptr::null_mut(),
        numids: 0,
        w: width as i64,
        h: (a.len() / width) as i64,
        noiseval: noise,
        noise_type: STDDEV,
        gain: 0.0,
        maskthresh: 0.0,
    };
    let mut catalog: *mut Catalog = std::ptr::null_mut();
    // SAFETY : les tailles décrivent `a` et `kernel`, que SEP ne fait que lire. Le catalogue, s'il
    // est rendu, a `nobj` éléments par colonne ; il est copié avant d'être libéré.
    unsafe {
        let status = sep_extract(&image, threshold, RELATIVE, minarea, kernel.as_ptr(), 3, 3, MATCHED,
                                 32, 0.005, 1, 1.0, &mut catalog);
        if status != 0 || catalog.is_null() {
            return None;
        }
        let c = &*catalog;
        let out = (0..c.nobj as usize)
            .map(|i| {
                [*c.x.add(i), *c.y.add(i), *c.peak.add(i) as f64, *c.a.add(i) as f64,
                 *c.b.add(i) as f64, *c.flux.add(i) as f64, *c.flag.add(i) as f64]
            })
            .collect();
        sep_catalog_free(catalog);
        Some(out)
    }
}

pub fn catalogue(a: &[f32], width: usize, threshold: f32, noise: f64, band: usize, over: usize) -> Vec<[f64; 7]> {
    let height = a.len() / width;
    let bands: Vec<Vec<[f64; 7]>> = (0..height.div_ceil(band))
        .into_par_iter()
        .map(|n| {
            let y = n * band;
            let (y0, y1) = (y.saturating_sub(over), (y + band + over).min(height));
            let part = &a[y0 * width..y1 * width];
            let mut clean = vec![0.0f32; part.len()];
            background(part, width, 32, &mut clean);
            clean.iter_mut().zip(part).for_each(|(c, p)| *c = p - *c);
            let found = [1.0, 4.0, 16.0].iter().find_map(|f| extract(&clean, width, threshold * f, noise, 4));
            let (low, high) = (y as f64, (y + band) as f64);
            found
                .unwrap_or_default()
                .into_iter()
                .map(|mut s| { s[1] += y0 as f64; s })
                .filter(|s| s[1] >= low && s[1] < high)
                .collect()
        })
        .collect();
    bands.concat()
}
