//! Boucles de calcul d'AstroCraft. Le reste du logiciel est en Python ; chaque fonction a son
//! équivalent dans `astrocraft/stacking.py`, qui sert de référence aux tests.

mod combine;
mod simd;
mod warp;

use numpy::{PyArray1, PyArrayMethods, PyReadonlyArray1, PyReadonlyArray2, PyReadonlyArray3, PyReadwriteArray1, PyReadwriteArray3, PyUntypedArrayMethods};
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

#[pymodule]
fn astrocraft_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(clipped_mean, m)?)?;
    m.add_function(wrap_pyfunction!(warp_frame, m)?)
}
