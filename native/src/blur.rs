//! Flous gaussiens et minimum/maximum du voisinage, image prolongée en miroir comme avec OpenCV.

use crate::dispatch;
use crate::math;

/// Noyau gaussien, de même étendue que celui d'OpenCV ; un seul point si `sigma` est nul.
pub fn kernel(sigma: f64) -> Vec<f32> {
    if sigma <= 0.0 {
        return vec![1.0];
    }
    let half = ((sigma * 8.0 + 1.0).round() as i32 | 1) / 2;
    let raw: Vec<f64> =
        (-half..=half).map(|x| math::exp(-(x * x) as f64 / (2.0 * sigma * sigma))).collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|v| (v / sum) as f32).collect()
}

/// Coordonnée en miroir, sans répéter le bord.
pub fn mirror(v: isize, n: usize) -> usize {
    let last = n as isize - 1;
    let v = v.abs();
    (if v > last { (2 * last - v).max(0) } else { v }) as usize
}

/// Ligne prolongée de `half` pixels en miroir de chaque côté.
pub fn extend(line: &mut [f32], half: usize, width: usize) {
    for i in 0..half {
        line[i] = line[half + mirror(i as isize - half as isize, width)];
        line[half + width + i] = line[half + mirror((width + i) as isize, width)];
    }
}

/// Le noyau est symétrique : on additionne d'abord les deux côtés.
#[inline(always)]
fn blur_body(a: &[f32], width: usize, k: &[f32], out: &mut [f32]) {
    let height = a.len() / width;
    let half = k.len() / 2;
    let mut wide = vec![0.0f32; width + 2 * half];
    for (y, out) in out.chunks_exact_mut(width).enumerate() {
        let row = |v: isize| {
            let at = mirror(v, height) * width;
            &a[at..at + width]
        };
        for (o, v) in wide[half..half + width].iter_mut().zip(row(y as isize)) {
            *o = k[half] * v;
        }
        for i in 1..=half {
            let (up, down) = (row(y as isize - i as isize), row((y + i) as isize));
            let k = k[half + i];
            for ((o, u), d) in wide[half..half + width].iter_mut().zip(up).zip(down) {
                *o += k * (u + d);
            }
        }
        extend(&mut wide, half, width);
        for (o, v) in out.iter_mut().zip(&wide[half..half + width]) {
            *o = k[half] * v;
        }
        for i in 1..=half {
            let (left, right) = (&wide[half - i..half - i + width], &wide[half + i..half + i + width]);
            let k = k[half + i];
            for ((o, l), r) in out.iter_mut().zip(left).zip(right) {
                *o += k * (l + r);
            }
        }
    }
}

dispatch! { fn blur_with(a: &[f32], width: usize, k: &[f32], out: &mut [f32]) => blur_body }

pub fn blur(a: &[f32], width: usize, sigma: f64, out: &mut [f32]) {
    blur_with(a, width, &kernel(sigma), out);
}

/// Minimum d'un carré de `2 * half + 1` pixels ; hors de l'image, rien ne compte.
#[inline(always)]
fn lowest_body(a: &[f32], width: usize, half: usize, out: &mut [f32]) {
    let height = a.len() / width;
    let mut line = vec![0.0f32; width];
    for (y, out) in out.chunks_exact_mut(width).enumerate() {
        line.fill(f32::INFINITY);
        for v in y.saturating_sub(half)..(y + half + 1).min(height) {
            for (o, &v) in line.iter_mut().zip(&a[v * width..(v + 1) * width]) {
                *o = if v < *o { v } else { *o };
            }
        }
        out.copy_from_slice(&line);
        for i in 1..=half.min(width - 1) {
            for (o, &v) in out.iter_mut().zip(&line[i..]) {
                *o = if v < *o { v } else { *o };
            }
            for (o, &v) in out[i..].iter_mut().zip(&line) {
                *o = if v < *o { v } else { *o };
            }
        }
    }
}

dispatch! { pub fn lowest(a: &[f32], width: usize, half: usize, out: &mut [f32]) => lowest_body }
