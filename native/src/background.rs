//! Fond de ciel : niveau de chaque case, sans les étoiles, puis surface lisse entre les cases.
//!
//! Même méthode que SExtractor et SEP (Bertin et Arnouts, 1996), répartie sur tous les cœurs.

use crate::dispatch;
use rayon::prelude::*;

const LEVELS: usize = 4096;

/// Niveau et bruit du ciel dans une case : mode estimé d'un histogramme dont on coupe les extrêmes.
fn mode(cell: &[f32], histogram: &mut Vec<i32>) -> (f64, f64) {
    let stats = |low: f64, high: f64| {
        let (mut n, mut sum, mut square) = (0usize, 0.0f64, 0.0f64);
        for &v in cell {
            let v = v as f64;
            if v >= low && v <= high {
                n += 1;
                sum += v;
                square += v * v;
            }
        }
        let mean = sum / n.max(1) as f64;
        (n, mean, (square / n.max(1) as f64 - mean * mean).max(0.0).sqrt())
    };
    let (_, mean, sigma) = stats(f64::NEG_INFINITY, f64::INFINITY);
    let (n, mean, sigma) = stats((mean - 2.0 * sigma) as f32 as f64, (mean + 2.0 * sigma) as f32 as f64);
    let step = (2.0 / std::f64::consts::PI).sqrt() * 5.0 / 4.0;
    let levels = ((step * n as f64 + 1.0) as usize).min(LEVELS);
    let scale = if sigma > 0.0 { 10.0 * sigma / levels as f64 } else { 1.0 };
    let zero = mean - 5.0 * sigma;
    histogram.clear();
    histogram.resize(levels, 0);
    let shift = 0.499999 - zero / scale;
    for &v in cell {
        let bin = (v as f64 / scale + shift) as i64;
        if bin >= 0 && (bin as usize) < levels {
            histogram[bin as usize] += 1;
        }
    }
    let last = levels as i64 - 1;
    let (mut low, mut high) = (0i64, last);
    let (mut spread, mut before) = (10.0 * last as f64, 1.0f64);
    let (mut average, mut median) = (mean, mean);
    for _ in 0..100 {
        if spread < 0.1 || (spread / before - 1.0).abs() <= 1e-4 {
            break;
        }
        before = spread;
        let (mut below, mut above) = (0i64, 0i64);
        let (mut i, mut j) = (low, high);
        let (mut sum, mut first, mut second) = (0.0f64, 0.0f64, 0.0f64);
        for k in low..=high {
            if below < above {
                below += histogram[i as usize] as i64;
                i += 1;
            } else {
                above += histogram[j as usize] as i64;
                j -= 1;
            }
            let v = histogram[k as usize] as f64;
            sum += v;
            first += v * k as f64;
            second += v * k as f64 * k as f64;
        }
        median = if j >= 0 {
            let beside = histogram[(i.min(last)) as usize].max(histogram[j as usize]).max(1);
            j as f64 + 0.5 + (above - below) as f64 / (2.0 * beside as f64)
        } else {
            0.0
        };
        average = first;
        spread = second;
        if sum > 0.0 {
            average /= sum;
            spread = spread / sum - average * average;
        }
        spread = spread.max(0.0).sqrt();
        let (l, h) = (median - 3.0 * spread, median + 3.0 * spread);
        low = if l > 0.0 { (l + 0.5) as i64 } else { 0 };
        high = if h < last as f64 { (h + 0.5) as i64 } else { last };
    }
    let level = if spread > 0.0 && ((average - median) / spread).abs() < 0.3 {
        2.5 * median - 1.5 * average
    } else if spread > 0.0 {
        median
    } else {
        average
    };
    (zero + level * scale, spread * scale)
}

/// Médiane des cases voisines : une case occupée par une grosse étoile suit les autres.
fn calm(grid: &[f64], ny: usize, nx: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(grid.len());
    for y in 0..ny {
        for x in 0..nx {
            // Au bord, la fenêtre rétrécit des deux côtés à la fois et reste centrée
            let (v, h) = (1.min(y).min(ny - 1 - y), 1.min(x).min(nx - 1 - x));
            let mut near = Vec::with_capacity(9);
            for j in y - v..=y + v {
                near.extend_from_slice(&grid[j * nx + x - h..=j * nx + x + h]);
            }
            near.sort_by(f64::total_cmp);
            out.push(near[near.len() / 2]);
        }
    }
    out
}

/// Courbures d'une spline passant par les points `v`, comme SExtractor les calcule.
fn bend(v: &[f64]) -> Vec<f64> {
    let n = v.len();
    let (mut d, mut u) = (vec![0.0; n], vec![0.0; n]);
    for i in 1..n.saturating_sub(1) {
        d[i] = -1.0 / (d[i - 1] + 4.0);
        u[i] = d[i] * (u[i - 1] - 6.0 * (v[i + 1] + v[i - 1] - 2.0 * v[i]));
    }
    if n > 1 {
        d[n - 1] = 0.0;
        for i in (1..n - 1).rev() {
            d[i] = (d[i] * d[i + 1] + u[i]) / 6.0;
        }
    }
    d
}

/// Case de départ et position (0 à 1) entre deux centres de cases.
fn place(p: f64, n: usize) -> (usize, f64) {
    let i = (p.floor() as isize).clamp(0, n as isize - 2);
    (i as usize, p - i as f64)
}

#[inline(always)]
fn row_body(node: &[f64], bent: &[f64], places: &[(u32, f32)], out: &mut [f32]) {
    let mut from = 0;
    while from < out.len() {
        let i = places[from].0 as usize;
        let to = from + places[from..].iter().take_while(|p| p.0 as usize == i).count();
        let (a, b) = (node[i] as f32, node[i + 1] as f32);
        let (da, db) = (bent[i] as f32, bent[i + 1] as f32);
        for (o, &(_, t)) in out[from..to].iter_mut().zip(&places[from..to]) {
            let c = 1.0 - t;
            *o = c * (a + (c * c - 1.0) * da) + t * (b + (t * t - 1.0) * db);
        }
        from = to;
    }
}

dispatch! {
    fn row(node: &[f64], bent: &[f64], places: &[(u32, f32)], out: &mut [f32]) => row_body
}

/// Écrit le fond dans `out` et rend le niveau et le bruit typiques de l'image.
pub fn background(a: &[f32], width: usize, size: usize, out: &mut [f32]) -> (f64, f64) {
    let height = a.len() / width;
    let (ny, nx) = (height.div_ceil(size), width.div_ceil(size));
    let (grid, noise): (Vec<f64>, Vec<f64>) = (0..ny * nx)
        .into_par_iter()
        .map_init(
            || (Vec::new(), Vec::new()),
            |(cell, histogram), n| {
                let (y, x) = (n / nx * size, n % nx * size);
                cell.clear();
                for y in y..(y + size).min(height) {
                    cell.extend_from_slice(&a[y * width + x..y * width + (x + size).min(width)]);
                }
                mode(cell, histogram)
            },
        )
        .unzip();
    let grid = calm(&grid, ny, nx);
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
    };
    let typical = (middle(grid.clone()), middle(calm(&noise, ny, nx)));
    let bent: Vec<Vec<f64>> =
        (0..nx).map(|x| bend(&(0..ny).map(|y| grid[y * nx + x]).collect::<Vec<_>>())).collect();
    let places: Vec<(u32, f32)> = (0..width)
        .map(|x| if nx < 2 { (0, 0.0) } else {
            let (i, t) = place((x as f64 + 0.5) / size as f64 - 0.5, nx);
            (i as u32, t as f32)
        })
        .collect();
    out.par_chunks_mut(width).enumerate().for_each(|(y, out)| {
        let node: Vec<f64> = if ny < 2 {
            grid.clone()
        } else {
            let (j, t) = place(y as f64 / size as f64 - 0.5, ny);
            let c = 1.0 - t;
            (0..nx)
                .map(|x| {
                    c * grid[j * nx + x] + t * grid[(j + 1) * nx + x]
                        + (c * c * c - c) * bent[x][j] + (t * t * t - t) * bent[x][j + 1]
                })
                .collect()
        };
        if nx < 2 {
            out.fill(node[0] as f32);
        } else {
            row(&node, &bend(&node), &places, out);
        }
    });
    typical
}
