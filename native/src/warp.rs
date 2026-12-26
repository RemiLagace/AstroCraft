//! Rééchantillonne une pose sur la grille de référence, en un seul passage.
//!
//! Lanczos sur 8 x 8 pixels, borné par le voisinage là où l'image est abrupte : sans cela, un anneau
//! noir entoure les étoiles vives. Le fond de ciel et la transparence sont corrigés au passage.

use crate::dispatch;
use crate::math;
use std::sync::OnceLock;

/// Positions possibles entre deux pixels. OpenCV en a 32 ; ici l'arrondi reste sous 1/500 de pixel.
const STEPS: usize = 256;
const TAPS: usize = 8;

fn table() -> &'static [[f32; TAPS]] {
    static TABLE: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let sinc = |x: f64| {
            let a = std::f64::consts::PI * x;
            if a.abs() < 1e-9 { 1.0 } else { math::sin(a) / a }
        };
        (0..STEPS)
            .map(|s| {
                let t = s as f64 / STEPS as f64;
                let w: [f64; TAPS] = std::array::from_fn(|i| {
                    let x = i as f64 - 3.0 - t;
                    if x.abs() < 4.0 { sinc(x) * sinc(x / 4.0) } else { 0.0 }
                });
                let sum: f64 = w.iter().sum();
                std::array::from_fn(|i| (w[i] / sum) as f32)
            })
            .collect()
    })
}

pub struct Source<'a> {
    pub data: &'a [f32],
    pub height: usize,
    pub width: usize,
}

pub struct Target {
    /// Point de la bande -> point de la source (matrice 3 x 3, ligne par ligne)
    pub matrix: [f64; 9],
    pub width: usize,
    pub first: usize,
    /// Hauteur de la pose, pour le fond de ciel
    pub tall: usize,
    /// Partie de la source vraiment couverte : y0, y1, x0, x1
    pub inside: [i32; 4],
    pub limit: f32,
    pub gain: f32,
}

#[inline(always)]
fn soft_row(s: &Source, xs: &[f32], ys: &[f32], out: &mut [f32]) {
    let (w, h) = (s.width as i32, s.height as i32);
    for ((o, &x), &y) in out.iter_mut().zip(xs).zip(ys) {
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (ix, iy) = (fx as i32, fy as i32);
        let (x0, x1) = (ix.clamp(0, w - 1) as usize, (ix + 1).clamp(0, w - 1) as usize);
        let (y0, y1) = (iy.clamp(0, h - 1) as usize, (iy + 1).clamp(0, h - 1) as usize);
        let (a, b) = (y0 * s.width, y1 * s.width);
        let top = s.data[a + x0] * (1.0 - tx) + s.data[a + x1] * tx;
        let bottom = s.data[b + x0] * (1.0 - tx) + s.data[b + x1] * tx;
        *o = top * (1.0 - ty) + bottom * ty;
    }
}

#[inline(always)]
fn lanczos(s: &Source, weights: &[[f32; TAPS]], x: f32, y: f32) -> f32 {
    // Arrondi à la position tabulée la plus proche, pixel suivant compris
    let px = (x * STEPS as f32).round() as i32;
    let py = (y * STEPS as f32).round() as i32;
    let bits = STEPS.trailing_zeros();
    let (ix, iy) = ((px >> bits) - 3, (py >> bits) - 3);
    let wx = &weights[(px & (STEPS as i32 - 1)) as usize];
    let wy = &weights[(py & (STEPS as i32 - 1)) as usize];
    let (w, h) = (s.width as i32, s.height as i32);
    let mut lines = [0.0f32; TAPS];
    if ix >= 0 && iy >= 0 && ix + TAPS as i32 <= w && iy + TAPS as i32 <= h {
        let start = iy as usize * s.width + ix as usize;
        for (j, &k) in wy.iter().enumerate() {
            let at = start + j * s.width;
            let row: &[f32; TAPS] = s.data[at..at + TAPS].try_into().unwrap();
            for i in 0..TAPS {
                lines[i] += row[i] * k;
            }
        }
    } else {
        for (j, &k) in wy.iter().enumerate() {
            let at = (iy + j as i32).clamp(0, h - 1) as usize * s.width;
            for (i, line) in lines.iter_mut().enumerate() {
                *line += s.data[at + (ix + i as i32).clamp(0, w - 1) as usize] * k;
            }
        }
    }
    let p: [f32; TAPS] = std::array::from_fn(|i| lines[i] * wx[i]);
    ((p[0] + p[4]) + (p[2] + p[6])) + ((p[1] + p[5]) + (p[3] + p[7]))
}

#[inline(always)]
fn places(m: &[f64; 9], y: f64, xs: &mut [f32], ys: &mut [f32]) {
    let (a, b, c) = (m[1] * y + m[2], m[4] * y + m[5], m[7] * y + m[8]);
    for (i, (sx, sy)) in xs.iter_mut().zip(ys.iter_mut()).enumerate() {
        let x = i as f64;
        let k = 1.0 / (m[6] * x + c);
        *sx = ((m[0] * x + a) * k) as f32;
        *sy = ((m[3] * x + b) * k) as f32;
    }
}

#[inline(always)]
fn warp_body(s: &Source, t: &Target, sky: &[f32; 6], out: &mut [f32]) {
    let weights = table();
    let w = t.width;
    let rows = out.len() / w;
    let line = || vec![0.0f32; w];
    // Trois lignes : la précédente, la courante, la suivante
    let mut xs = [line(), line(), line()];
    let mut ys = [line(), line(), line()];
    let mut soft = [line(), line(), line()];
    let (mut low, mut high) = (line(), line());
    let u: Vec<f32> = (0..w).map(|x| 2.0 * x as f32 / w as f32 - 1.0).collect();
    places(&t.matrix, 0.0, &mut xs[2], &mut ys[2]);
    soft_row(s, &xs[2], &ys[2], &mut soft[2]);
    for r in 0..rows {
        xs.rotate_left(1);
        ys.rotate_left(1);
        soft.rotate_left(1);
        if r + 1 < rows {
            places(&t.matrix, (r + 1) as f64, &mut xs[2], &mut ys[2]);
            soft_row(s, &xs[2], &ys[2], &mut soft[2]);
        }
        let before = if r > 0 { &soft[0] } else { &soft[1] };
        let after = if r + 1 < rows { &soft[2] } else { &soft[1] };
        for x in 0..w {
            let (a, b, c) = (before[x], soft[1][x], after[x]);
            low[x] = a.min(b).min(c);
            high[x] = a.max(b).max(c);
        }
        let v = 2.0 * (t.first + r) as f32 / t.tall as f32 - 1.0;
        let k0 = sky[0] + sky[2] * v + sky[5] * v * v;
        let k1 = sky[1] + sky[4] * v;
        let row = &mut out[r * w..(r + 1) * w];
        for (x, o) in row.iter_mut().enumerate() {
            let (sx, sy) = (xs[1][x], ys[1][x]);
            let (nx, ny) = (sx.round() as i32, sy.round() as i32);
            let [y0, y1, x0, x1] = t.inside;
            if nx < x0 || nx >= x1 || ny < y0 || ny >= y1 {
                *o = f32::NAN;
                continue;
            }
            let mut value = lanczos(s, weights, sx, sy);
            let (l, r) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let least = low[l].min(low[x]).min(low[r]);
            let most = high[l].max(high[x]).max(high[r]);
            if most - least > t.limit {
                value = value.max(least).min(most);
            }
            *o = value * t.gain + (k0 + k1 * u[x]) + sky[3] * u[x] * u[x];
        }
    }
}

dispatch! {
    pub fn warp(s: &Source, t: &Target, sky: &[f32; 6], out: &mut [f32]) => warp_body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(matrix: [f64; 9], w: usize, h: usize) -> Target {
        Target { matrix, width: w, first: 0, tall: h, inside: [0, h as i32, 0, w as i32], limit: 1e9, gain: 1.0 }
    }

    #[test]
    fn sans_mouvement_rien_ne_change() {
        let data: Vec<f32> = (0..40 * 30).map(|i| (i * 7 % 13) as f32).collect();
        let s = Source { data: &data, height: 30, width: 40 };
        let mut out = vec![0.0; 1200];
        warp(&s, &target([1., 0., 0., 0., 1., 0., 0., 0., 1.], 40, 30), &[0.0; 6], &mut out);
        assert!(out.iter().zip(&data).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn hors_de_la_pose_rien() {
        let data = vec![1.0f32; 1200];
        let s = Source { data: &data, height: 30, width: 40 };
        let mut out = vec![0.0; 1200];
        warp(&s, &target([1., 0., 5.5, 0., 1., 0., 0., 0., 1.], 40, 30), &[0.0; 6], &mut out);
        assert!((out[0] - 1.0).abs() < 1e-6 && out[39].is_nan());
    }
}
