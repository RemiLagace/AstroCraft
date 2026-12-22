//! Boucles de calcul d'AstroCraft. Le reste du logiciel est en Python ; chaque fonction a son
//! équivalent dans `astrocraft/stacking.py`, qui sert de référence aux tests.

mod background;
mod blur;
mod combine;
mod decode;
mod detect;
mod fill;
mod grain;
mod halo;
mod lines;
mod odd;
mod sharpen;
mod simd;
mod warp;

use numpy::{PyArray1, PyArray2, PyArrayMethods, PyReadonlyArray1, PyReadonlyArray2, PyReadonlyArray3, PyReadwriteArray1, PyReadwriteArray2, PyReadwriteArray3, PyUntypedArrayMethods};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

fn bad(text: &'static str) -> PyErr {
    PyValueError::new_err(text)
}

/// Moyenne avec rejet. `cube` : (poses, pixels), chaque pose d'un seul tenant en mémoire.
#[pyfunction]
fn clipped_mean<'py>(
    py: Python<'py>,
    cube: PyReadonlyArray2<'py, f32>,
    weights: PyReadonlyArray1<'py, f32>,
    floor: f32,
    limits: (f32, f32),
    mut used: PyReadwriteArray1<'py, u16>,
) -> PyResult<Bound<'py, PyArray1<f32>>> {
    let view = cube.as_array();
    let planes: Vec<&[f32]> = view
        .outer_iter()
        .map(|p| p.to_slice().ok_or_else(|| bad("pose morcelée")))
        .collect::<PyResult<_>>()?;
    let (weights, used) = (weights.as_slice()?, used.as_slice_mut()?);
    let size = cube.shape()[1];
    if weights.len() != planes.len() || used.len() != size {
        return Err(bad("tailles différentes"));
    }
    let out = PyArray1::<f32>::zeros(py, size, false);
    {
        let mut out = out.readwrite();
        let out = out.as_slice_mut()?;
        let limits = combine::Limits { low: limits.0, high: limits.1, floor };
        py.detach(|| {
            let pairs = combine::network(planes.len());
            combine::combine(&planes, weights, &limits, &pairs, out, used);
        });
    }
    Ok(out)
}

/// Pose -> bande de la référence. `source` et `out` : (couleurs, hauteur, largeur).
#[pyfunction]
#[pyo3(name = "warp")]
#[allow(clippy::too_many_arguments)]
fn warp_frame<'py>(
    py: Python<'py>,
    source: PyReadonlyArray3<'py, f32>,
    matrix: [f64; 9],
    first: usize,
    tall: usize,
    inside: [i32; 4],
    limit: f32,
    gain: f32,
    sky: Vec<[f32; 6]>,
    mut out: PyReadwriteArray3<'py, f32>,
) -> PyResult<()> {
    let (channels, height, width) = source.as_array().dim();
    let (planes, _, wide) = out.as_array().dim();
    if planes != channels || sky.len() != channels || height == 0 || width == 0 || wide == 0 {
        return Err(bad("tailles différentes"));
    }
    let (source, out) = (source.as_slice()?, out.as_slice_mut()?);
    // Une zone hors de la source ne doit jamais être lue
    let inside = [inside[0].max(0), inside[1].min(height as i32), inside[2].max(0), inside[3].min(width as i32)];
    let target = warp::Target { matrix, width: wide, first, tall, inside, limit, gain };
    py.detach(|| {
        let each = out.len() / channels;
        for ((data, out), sky) in source.chunks_exact(height * width).zip(out.chunks_exact_mut(each.max(1))).zip(&sky) {
            warp::warp(&warp::Source { data, height, width }, &target, sky, out);
        }
    });
    Ok(())
}

/// Dimensions communes à plusieurs images ; une image vide est refusée.
fn same(shapes: &[&[usize]]) -> PyResult<(usize, usize)> {
    let first = shapes[0];
    if first[0] == 0 || first[1] == 0 || shapes.iter().any(|s| *s != first) {
        return Err(bad("tailles différentes"));
    }
    Ok((first[0], first[1]))
}

/// Fond de ciel par cases de `size` pixels, niveau et bruit typiques.
#[pyfunction]
#[pyo3(name = "background")]
fn sky_background<'py>(py: Python<'py>, a: PyReadonlyArray2<'py, f32>, size: usize) -> PyResult<(Bound<'py, PyArray2<f32>>, f64, f64)> {
    let (height, width) = same(&[a.shape()])?;
    if size == 0 {
        return Err(bad("case vide"));
    }
    let out = PyArray2::<f32>::zeros(py, [height, width], false);
    let (level, noise) = {
        let (a, mut out) = (a.as_slice()?, out.readwrite());
        let out = out.as_slice_mut()?;
        py.detach(|| background::background(a, width, size, out))
    };
    Ok((out, level, noise))
}

/// Étoiles détectées : une ligne par étoile (x, y, éclat, a, b, flux, alertes).
#[pyfunction]
fn catalogue<'py>(py: Python<'py>, a: PyReadonlyArray2<'py, f32>, threshold: f32, noise: f64, band: usize, over: usize) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (_, width) = same(&[a.shape()])?;
    if band == 0 {
        return Err(bad("bande vide"));
    }
    let a = a.as_slice()?;
    let found = py.detach(|| detect::catalogue(a, width, threshold, noise, band, over));
    PyArray1::from_vec(py, found.concat()).reshape([found.len(), 7])
}

/// Étoiles d'une image sans fond, au premier des seuils que SEP accepte ; None si aucun.
#[pyfunction]
fn extract<'py>(py: Python<'py>, a: PyReadonlyArray2<'py, f32>, tries: Vec<(f32, i32)>, noise: f64) -> PyResult<Option<Bound<'py, PyArray2<f64>>>> {
    let (_, width) = same(&[a.shape()])?;
    let a = a.as_slice()?;
    let found = py.detach(|| tries.iter().find_map(|&(level, area)| detect::extract(a, width, level, noise, area)));
    found.map(|f| PyArray1::from_vec(py, f.concat()).reshape([f.len(), 7])).transpose()
}

/// Octets d'une image FITS, une ligne par ligne -> décimaux.
#[pyfunction]
#[pyo3(name = "decode")]
fn decode_fits<'py>(py: Python<'py>, raw: PyReadonlyArray2<'py, u8>, bitpix: i32, scale: f32, zero: f32) -> PyResult<Bound<'py, PyArray2<f32>>> {
    let kind = decode::Kind::from_bitpix(bitpix).ok_or_else(|| bad("BITPIX inconnu"))?;
    let view = raw.as_array();
    let (height, bytes) = view.dim();
    if height == 0 || bytes == 0 || bytes % kind.bytes() != 0 || view.strides()[1] != 1 {
        return Err(bad("lignes morcelées"));
    }
    let out = PyArray2::<f32>::zeros(py, [height, bytes / kind.bytes()], false);
    {
        let mut out = out.readwrite();
        let out = out.as_slice_mut()?;
        py.detach(|| decode::decode(view, kind, scale, zero, out));
    }
    Ok(out)
}

/// Pixels défectueux : positions à plat, valeurs de remplacement.
#[pyfunction]
fn odd_pixels<'py>(py: Python<'py>, a: PyReadonlyArray2<'py, f32>, colours: bool) -> PyResult<(Bound<'py, PyArray1<i64>>, Bound<'py, PyArray1<f32>>)> {
    let (height, width) = same(&[a.shape()])?;
    if height < 8 || width < 8 {
        return Err(bad("image trop petite"));
    }
    let a = a.as_slice()?;
    let (places, values) = py.detach(|| odd::odd(a, width, colours));
    Ok((PyArray1::from_vec(py, places), PyArray1::from_vec(py, values)))
}

/// Droite la plus marquée : (orientation, longueur, décalage, ligne, x, note), ou None.
#[pyfunction]
fn best_line<'py>(py: Python<'py>, image: PyReadonlyArray2<'py, f32>, cover: PyReadonlyArray2<'py, f32>, least: f64) -> PyResult<Option<(usize, usize, usize, usize, i64, f64)>> {
    let (height, width) = same(&[image.shape(), cover.shape()])?;
    if height < 32 || width < 32 {
        return Err(bad("image trop petite"));
    }
    let (image, cover) = (image.as_array(), cover.as_array());
    let found = py.detach(|| lines::best_line(image, cover, least));
    Ok(found.map(|f| (f.view, f.size, f.shift, f.row, f.x, f.score)))
}

/// Remplit les trous (`hole` non nul) à partir du voisinage.
#[pyfunction]
#[pyo3(name = "fill")]
fn fill_holes<'py>(py: Python<'py>, a: PyReadonlyArray2<'py, f32>, hole: PyReadonlyArray2<'py, u8>) -> PyResult<Bound<'py, PyArray2<f32>>> {
    let (height, width) = same(&[a.shape(), hole.shape()])?;
    let out = PyArray2::<f32>::zeros(py, [height, width], false);
    {
        let (a, hole, mut out) = (a.as_slice()?, hole.as_slice()?, out.readwrite());
        let out = out.as_slice_mut()?;
        py.detach(|| fill::fill(a, hole, width, out));
    }
    Ok(out)
}

/// Grain artificiel : somme de couches (flou, force).
#[pyfunction]
#[pyo3(name = "grain")]
fn make_grain<'py>(py: Python<'py>, height: usize, width: usize, seed: u64, layers: Vec<(f64, f32)>) -> PyResult<Bound<'py, PyArray2<f32>>> {
    same(&[&[height, width]])?;
    let out = PyArray2::<f32>::zeros(py, [height, width], false);
    {
        let mut out = out.readwrite();
        let out = out.as_slice_mut()?;
        py.detach(|| grain::grain(seed, width, &layers, out));
    }
    Ok(out)
}

/// Raccorde `filled` à l'image, avec du grain. Le résultat remplace `filled`.
#[pyfunction]
fn patch<'py>(
    py: Python<'py>,
    image: PyReadonlyArray2<'py, f32>,
    hole: PyReadonlyArray2<'py, u8>,
    seed: u64,
    layers: Vec<(f64, f32)>,
    mut filled: PyReadwriteArray2<'py, f32>,
) -> PyResult<()> {
    let (_, width) = same(&[image.shape(), hole.shape(), filled.shape()])?;
    let (image, hole, filled) = (image.as_slice()?, hole.as_slice()?, filled.as_slice_mut()?);
    py.detach(|| grain::patch(image, hole, width, seed, &layers, filled));
    Ok(())
}

/// Rayon du halo de chaque étoile (x, y, éclat).
#[pyfunction]
fn halo_radii<'py>(
    py: Python<'py>,
    a: PyReadonlyArray2<'py, f32>,
    sky: PyReadonlyArray2<'py, f32>,
    stars: Vec<[f64; 3]>,
    noise: f64,
) -> PyResult<Vec<i64>> {
    let (_, width) = same(&[a.shape(), sky.shape()])?;
    let (a, sky) = (a.as_slice()?, sky.as_slice()?);
    Ok(py.detach(|| halo::radii(a, sky, width, &stars, noise)))
}

/// Ajoute à `out` les tuiles demandées, rendues plus nettes et pondérées par `ramp`.
#[pyfunction]
#[pyo3(name = "sharpen")]
#[allow(clippy::too_many_arguments)]
fn sharpen_tiles<'py>(
    py: Python<'py>,
    a: PyReadonlyArray2<'py, f32>,
    sky: PyReadonlyArray2<'py, f32>,
    stars: Vec<[f64; 2]>,
    tiles: Vec<(isize, isize)>,
    ramp: PyReadonlyArray1<'py, f32>,
    rounds: usize,
    noise: f64,
    level: f32,
    mix: f32,
    saturated: f32,
    mut out: PyReadwriteArray2<'py, f32>,
) -> PyResult<()> {
    let (height, width) = same(&[a.shape(), sky.shape(), out.shape()])?;
    let (a, sky, ramp, out) = (a.as_slice()?, sky.as_slice()?, ramp.as_slice()?, out.as_slice_mut()?);
    let tile = ramp.len() as isize;
    let outside = |at: isize, n: usize| at + tile <= 0 || at >= n as isize;
    if tiles.iter().any(|&(y, x)| outside(y, height) || outside(x, width)) {
        return Err(bad("tuile hors de l'image"));
    }
    let settings = sharpen::Settings { tile: ramp.len(), rounds, noise, level, mix, saturated };
    py.detach(|| sharpen::sharpen(a, sky, width, &stars, &tiles, ramp, &settings, out));
    Ok(())
}

#[pymodule]
fn astrocraft_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(clipped_mean, m)?)?;
    m.add_function(wrap_pyfunction!(sky_background, m)?)?;
    m.add_function(wrap_pyfunction!(catalogue, m)?)?;
    m.add_function(wrap_pyfunction!(extract, m)?)?;
    m.add_function(wrap_pyfunction!(decode_fits, m)?)?;
    m.add_function(wrap_pyfunction!(odd_pixels, m)?)?;
    m.add_function(wrap_pyfunction!(best_line, m)?)?;
    m.add_function(wrap_pyfunction!(fill_holes, m)?)?;
    m.add_function(wrap_pyfunction!(make_grain, m)?)?;
    m.add_function(wrap_pyfunction!(patch, m)?)?;
    m.add_function(wrap_pyfunction!(sharpen_tiles, m)?)?;
    m.add_function(wrap_pyfunction!(halo_radii, m)?)?;
    m.add_function(wrap_pyfunction!(warp_frame, m)?)
}
