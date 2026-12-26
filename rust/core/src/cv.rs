//! Opérations d'image d'OpenCV dont AstroCraft a besoin, avec les mêmes conventions : centres de
//! pixels, bords, tailles de noyaux. Le résultat complet se vérifie avec
//! `tests/test_rust_references.py`.

use crate::Plane;
use astrocraft_native::blur::{kernel, mirror};
use astrocraft_native::math;
use rayon::prelude::*;

/// Matrice 3 x 3, ligne par ligne.
pub type Matrix = [f64; 9];
pub const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum())
}

pub fn invert(m: &Matrix) -> Matrix {
    let c = |a: usize, b: usize, c: usize, d: usize| m[a] * m[d] - m[b] * m[c];
    let k = [c(4, 5, 7, 8), c(2, 1, 8, 7), c(1, 2, 4, 5), c(5, 3, 8, 6), c(0, 2, 6, 8), c(2, 0, 5, 3),
             c(3, 4, 6, 7), c(1, 0, 7, 6), c(0, 1, 3, 4)];
    let det = m[0] * k[0] + m[1] * k[3] + m[2] * k[6];
    k.map(|v| v / det)
}

pub fn project(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    let k = 1.0 / (m[6] * x + m[7] * y + m[8]);
    ((m[0] * x + m[1] * y + m[2]) * k, (m[3] * x + m[4] * y + m[5]) * k)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Border {
    /// Rien à lire hors de l'image : cette valeur
    Constant(f32),
    /// Le bord se prolonge
    Replicate,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Inter {
    Nearest,
    Linear,
    Cubic,
    Lanczos4,
}

fn cubic_weights(t: f32) -> [f32; 4] {
    const A: f32 = -0.75;
    let w0 = ((A * (t + 1.0) - 5.0 * A) * (t + 1.0) + 8.0 * A) * (t + 1.0) - 4.0 * A;
    let w1 = ((A + 2.0) * t - (A + 3.0)) * t * t + 1.0;
    let u = 1.0 - t;
    let w2 = ((A + 2.0) * u - (A + 3.0)) * u * u + 1.0;
    [w0, w1, w2, 1.0 - w0 - w1 - w2]
}

fn lanczos_weights(t: f32) -> [f32; 8] {
    let t = t as f64;
    let sinc = |x: f64| {
        let a = std::f64::consts::PI * x;
        if a.abs() < 1e-9 { 1.0 } else { math::sin(a) / a }
    };
    let w: [f64; 8] = std::array::from_fn(|i| {
        let x = i as f64 - 3.0 - t;
        if x.abs() < 4.0 { sinc(x) * sinc(x / 4.0) } else { 0.0 }
    });
    let sum: f64 = w.iter().sum();
    w.map(|v| (v / sum) as f32)
}

/// Valeur de l'image entre les pixels.
#[inline]
pub fn sample(a: &Plane, x: f32, y: f32, inter: Inter, border: Border) -> f32 {
    let (w, h) = (a.width as i64, a.height as i64);
    let get = |x: i64, y: i64| match border {
        _ if x >= 0 && y >= 0 && x < w && y < h => a.data[(y * w + x) as usize],
        Border::Constant(v) => v,
        Border::Replicate => a.data[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize],
    };
    if !x.is_finite() || !y.is_finite() {
        return if let Border::Constant(v) = border { v } else { f32::NAN };
    }
    if inter == Inter::Nearest {
        return get(x.round_ties_even() as i64, y.round_ties_even() as i64);
    }
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let (ix, iy) = (fx as i64, fy as i64);
    if inter == Inter::Linear {
        let top = get(ix, iy) * (1.0 - tx) + get(ix + 1, iy) * tx;
        let end = get(ix, iy + 1) * (1.0 - tx) + get(ix + 1, iy + 1) * tx;
        // Un voisin inconnu de poids nul ne doit pas effacer un pixel connu
        if tx == 0.0 && ty == 0.0 {
            return get(ix, iy);
        }
        return top * (1.0 - ty) + end * ty;
    }
    let mut sum = 0.0;
    if inter == Inter::Cubic {
        let (wx, wy) = (cubic_weights(tx), cubic_weights(ty));
        for (j, ky) in wy.iter().enumerate() {
            let line: f32 = wx.iter().enumerate()
                .map(|(i, k)| k * get(ix - 1 + i as i64, iy - 1 + j as i64)).sum();
            sum += ky * line;
        }
    } else {
        let (wx, wy) = (lanczos_weights(tx), lanczos_weights(ty));
        for (j, ky) in wy.iter().enumerate() {
            let line: f32 = wx.iter().enumerate()
                .map(|(i, k)| k * get(ix - 3 + i as i64, iy - 3 + j as i64)).sum();
            sum += ky * line;
        }
    }
    sum
}

/// `place(x, y)` : point de l'image de départ pour chaque pixel d'arrivée.
pub fn remap(a: &Plane, width: usize, height: usize, inter: Inter, border: Border,
             place: impl Fn(usize, usize) -> (f64, f64) + Sync) -> Plane {
    let mut out = Plane::new(width, height);
    if width > 0 {
        out.data.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                let (u, v) = place(x, y);
                *o = sample(a, u as f32, v as f32, inter, border);
            }
        });
    }
    out
}

/// `matrix` : image de départ -> image d'arrivée (elle est inversée ici, comme dans OpenCV).
pub fn warp(a: &Plane, matrix: &Matrix, width: usize, height: usize, inter: Inter, border: Border) -> Plane {
    warp_back(a, &invert(matrix), width, height, inter, border)
}

/// `back` : image d'arrivée -> image de départ (`WARP_INVERSE_MAP`).
pub fn warp_back(a: &Plane, back: &Matrix, width: usize, height: usize, inter: Inter, border: Border) -> Plane {
    remap(a, width, height, inter, border, |x, y| project(back, x as f64, y as f64))
}

// --------------------------------------------------------------- changement de taille

/// Poids de chaque pixel de départ pour chaque pixel d'arrivée, sur un axe.
fn axis(from: usize, to: usize, weights: impl Fn(f64) -> (i64, Vec<f32>)) -> Vec<(Vec<usize>, Vec<f32>)> {
    (0..to)
        .map(|i| {
            let (first, w) = weights((i as f64 + 0.5) * from as f64 / to as f64 - 0.5);
            let at = (0..w.len() as i64).map(|k| (first + k).clamp(0, from as i64 - 1) as usize).collect();
            (at, w)
        })
        .collect()
}

fn area_axis(from: usize, to: usize) -> Vec<(Vec<usize>, Vec<f32>)> {
    let scale = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (low, high) = (i as f64 * scale, ((i + 1) as f64 * scale).min(from as f64));
            let (first, last) = (low.floor() as usize, (high.ceil() as usize).min(from));
            let mut at = Vec::new();
            let mut w = Vec::new();
            for p in first..last {
                let part = high.min((p + 1) as f64) - low.max(p as f64);
                if part > 1e-6 {
                    at.push(p);
                    w.push(part);
                }
            }
            let sum: f64 = w.iter().sum();
            (at, w.iter().map(|v| (v / sum) as f32).collect())
        })
        .collect()
}

fn resample(a: &Plane, columns: &[(Vec<usize>, Vec<f32>)], rows: &[(Vec<usize>, Vec<f32>)]) -> Plane {
    let (width, height) = (columns.len(), rows.len());
    let mut out = Plane::new(width, height);
    if width == 0 {
        return out;
    }
    out.data.par_chunks_mut(width).with_min_len(4).zip(rows).for_each_init(
        || vec![0.0f32; a.width],
        |line, (o, (at, w))| {
            line.fill(0.0);
            for (&y, &k) in at.iter().zip(w) {
                line.iter_mut().zip(a.row(y)).for_each(|(l, v)| *l += v * k);
            }
            for (o, (at, w)) in o.iter_mut().zip(columns) {
                *o = at.iter().zip(w).map(|(&x, k)| line[x] * k).sum();
            }
        },
    );
    out
}

/// `INTER_AREA` : moyenne exacte pour réduire ; pour agrandir, comme OpenCV, presque linéaire.
pub fn resize_area(a: &Plane, width: usize, height: usize) -> Plane {
    if width > a.width || height > a.height {
        return resize_linear(a, width, height);
    }
    resample(a, &area_axis(a.width, width), &area_axis(a.height, height))
}

pub fn resize_linear(a: &Plane, width: usize, height: usize) -> Plane {
    let weights = |p: f64| (p.floor() as i64, vec![1.0 - (p - p.floor()) as f32, (p - p.floor()) as f32]);
    resample(a, &axis(a.width, width, weights), &axis(a.height, height, weights))
}

pub fn resize_cubic(a: &Plane, width: usize, height: usize) -> Plane {
    let weights = |p: f64| (p.floor() as i64 - 1, cubic_weights((p - p.floor()) as f32).to_vec());
    resample(a, &axis(a.width, width, weights), &axis(a.height, height, weights))
}

/// Taille `round(n * scale)`, comme `cv2.resize(a, None, fx, fy, INTER_AREA)`.
pub fn shrink(a: &Plane, scale: f64) -> Plane {
    let size = |n: usize| ((n as f64 * scale).round_ties_even() as usize).max(1);
    resize_area(a, size(a.width), size(a.height))
}

// --------------------------------------------------------------- flous et voisinages

/// Flou gaussien, bords en miroir. Même noyau que `cv2.GaussianBlur(a, (0, 0), sigma)`.
pub fn gaussian(a: &Plane, sigma: f64) -> Plane {
    separable(a, &kernel(sigma))
}

/// Noyau symétrique appliqué aux lignes puis aux colonnes, bords en miroir (`REFLECT_101`).
pub fn separable(a: &Plane, k: &[f32]) -> Plane {
    let (w, h, half) = (a.width, a.height, k.len() / 2);
    let mut out = Plane::new(w, h);
    if w == 0 {
        return out;
    }
    out.data.par_chunks_mut(w).with_min_len(8).enumerate().for_each_init(
        || vec![0.0f32; w + 2 * half],
        |wide, (y, out)| {
            let middle = &mut wide[half..half + w];
            middle.iter_mut().zip(a.row(y)).for_each(|(o, v)| *o = k[half] * v);
            for i in 1..=half {
                let up = a.row(mirror(y as isize - i as isize, h));
                let down = a.row(mirror((y + i) as isize, h));
                let k = k[half + i];
                middle.iter_mut().zip(up).zip(down).for_each(|((o, u), d)| *o += k * (u + d));
            }
            astrocraft_native::blur::extend(wide, half, w);
            out.iter_mut().zip(&wide[half..half + w]).for_each(|(o, v)| *o = k[half] * v);
            for i in 1..=half {
                let k = k[half + i];
                let (left, right) = (&wide[half - i..half - i + w], &wide[half + i..half + i + w]);
                out.iter_mut().zip(left).zip(right).for_each(|((o, l), r)| *o += k * (l + r));
            }
        },
    );
    out
}

/// Moyenne d'un rectangle `kw` x `kh`, comme `cv2.blur` ; ancre au centre (`k / 2`).
/// `zero` : hors de l'image vaut 0, au lieu du miroir.
pub fn box_blur(a: &Plane, kw: usize, kh: usize, zero: bool) -> Plane {
    let (w, h) = (a.width, a.height);
    let place = |v: isize, n: usize| -> Option<usize> {
        if v >= 0 && (v as usize) < n { Some(v as usize) } else if zero { None } else { Some(mirror(v, n)) }
    };
    let mut lines = Plane::new(w, h);
    if w == 0 || h == 0 {
        return lines;
    }
    let anchor = (kw / 2) as isize;
    lines.data.par_chunks_mut(w).with_min_len(8).enumerate().for_each(|(y, out)| {
        let row = a.row(y);
        let get = |x: isize| place(x, w).map_or(0.0, |x| row[x] as f64);
        let mut sum: f64 = (0..kw as isize).map(|i| get(i - anchor)).sum();
        for (x, o) in out.iter_mut().enumerate() {
            *o = (sum / kw as f64) as f32;
            let x = x as isize;
            sum += get(x + kw as isize - anchor) - get(x - anchor);
        }
    });
    if kh == 1 {
        return lines;
    }
    let anchor = (kh / 2) as isize;
    let mut out = Plane::new(w, h);
    // Par blocs de lignes : chaque bloc repart d'une somme exacte
    out.data.par_chunks_mut(w * 64).enumerate().for_each(|(n, out)| {
        let mut sum = vec![0.0f64; w];
        let start = (n * 64) as isize;
        let add = |sum: &mut [f64], y: isize, sign: f64| {
            if let Some(y) = place(y, h) {
                sum.iter_mut().zip(lines.row(y)).for_each(|(s, v)| *s += sign * *v as f64);
            }
        };
        (0..kh as isize).for_each(|i| add(&mut sum, start + i - anchor, 1.0));
        for (i, out) in out.chunks_mut(w).enumerate() {
            out.iter_mut().zip(&sum).for_each(|(o, s)| *o = (s / kh as f64) as f32);
            let y = start + i as isize;
            add(&mut sum, y + kh as isize - anchor, 1.0);
            add(&mut sum, y - anchor, -1.0);
        }
    });
    out
}

/// Corrélation avec un petit noyau quelconque. `zero` : 0 hors de l'image, sinon miroir.
pub fn filter(a: &Plane, k: &Plane, zero: bool) -> Plane {
    let (w, h) = (a.width, a.height);
    let (ax, ay) = ((k.width / 2) as isize, (k.height / 2) as isize);
    let mut out = Plane::new(w, h);
    if w == 0 {
        return out;
    }
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
        for j in 0..k.height {
            let v = y as isize + j as isize - ay;
            if zero && (v < 0 || v >= h as isize) {
                continue;
            }
            let row = a.row(mirror(v, h));
            for i in 0..k.width {
                let weight = k.at(i, j);
                if weight == 0.0 {
                    continue;
                }
                let shift = i as isize - ax;
                for (x, o) in out.iter_mut().enumerate() {
                    let u = x as isize + shift;
                    if u >= 0 && u < w as isize {
                        *o += weight * row[u as usize];
                    } else if !zero {
                        *o += weight * row[mirror(u, w)];
                    }
                }
            }
        }
    });
    out
}

/// Médiane d'un carré de `size` pixels (impair) ; le bord se prolonge.
pub fn median_blur(a: &Plane, size: usize) -> Plane {
    let (w, h, r) = (a.width, a.height, (size / 2) as i64);
    let mut out = Plane::new(w, h);
    if w == 0 {
        return out;
    }
    out.data.par_chunks_mut(w).enumerate().for_each_init(
        || vec![0.0f32; size * size],
        |near, (y, out)| {
            for (x, o) in out.iter_mut().enumerate() {
                let mut n = 0;
                for j in -r..=r {
                    let row = a.row((y as i64 + j).clamp(0, h as i64 - 1) as usize);
                    for i in -r..=r {
                        near[n] = row[(x as i64 + i).clamp(0, w as i64 - 1) as usize];
                        n += 1;
                    }
                }
                *o = *near.select_nth_unstable_by(size * size / 2, f32::total_cmp).1;
            }
        },
    );
    out
}

fn extreme<T: Copy + Default + Send + Sync + PartialOrd>(a: &Plane<T>, half: usize, larger: bool) -> Plane<T> {
    let (w, h) = (a.width, a.height);
    let best = |p: T, q: T| if (q > p) == larger && q != p { q } else { p };
    let mut out = Plane::new(w, h);
    if w == 0 {
        return out;
    }
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
        let mut line = a.row(y).to_vec();
        for v in y.saturating_sub(half)..(y + half + 1).min(h) {
            line.iter_mut().zip(a.row(v)).for_each(|(l, &v)| *l = best(*l, v));
        }
        for (x, o) in out.iter_mut().enumerate() {
            let near = &line[x.saturating_sub(half)..(x + half + 1).min(w)];
            *o = near[1..].iter().fold(near[0], |p, &q| best(p, q));
        }
    });
    out
}

/// Maximum d'un carré de `2 * half + 1` pixels (`cv2.dilate`) ; hors de l'image, rien ne compte.
pub fn dilate<T: Copy + Default + Send + Sync + PartialOrd>(a: &Plane<T>, half: usize) -> Plane<T> {
    extreme(a, half, true)
}

/// Minimum d'un carré de `2 * half + 1` pixels (`cv2.erode`).
pub fn erode<T: Copy + Default + Send + Sync + PartialOrd>(a: &Plane<T>, half: usize) -> Plane<T> {
    extreme(a, half, false)
}

/// Moitié de la taille, après un flou 5 x 5 (`cv2.pyrDown`).
pub fn half_size(a: &Plane) -> Plane {
    let soft = separable(a, &[1.0, 4.0, 6.0, 4.0, 1.0].map(|v: f32| v / 16.0));
    soft.every(0, 2, 0, 2)
}

// --------------------------------------------------------------- formes

/// Taches de pixels non nuls : étiquette de chaque pixel (0 = rien) et nombre de taches.
/// `eight` : les coins se touchent aussi.
pub fn components(a: &Plane<u8>, eight: bool) -> (Plane<u32>, usize) {
    let (w, h) = (a.width, a.height);
    let mut label = Plane::<u32>::new(w, h);
    let mut count = 0u32;
    let mut todo = Vec::new();
    for start in 0..a.data.len() {
        if a.data[start] == 0 || label.data[start] != 0 {
            continue;
        }
        count += 1;
        label.data[start] = count;
        todo.push(start);
        while let Some(p) = todo.pop() {
            let (x, y) = ((p % w) as i64, (p / w) as i64);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]
                .into_iter().take(if eight { 8 } else { 4 })
            {
                let (u, v) = (x + dx, y + dy);
                if u >= 0 && v >= 0 && u < w as i64 && v < h as i64 {
                    let q = v as usize * w + u as usize;
                    if a.data[q] != 0 && label.data[q] == 0 {
                        label.data[q] = count;
                        todo.push(q);
                    }
                }
            }
        }
    }
    (label, count as usize)
}

/// Distance de chaque pixel non nul au plus proche pixel nul, exacte (Felzenszwalb et Huttenlocher).
pub fn distance(a: &Plane<u8>) -> Plane {
    let far = 1e12f64;
    let pass = |f: &[f64]| -> Vec<f64> {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0.0f64; n + 1]);
        let mut k = 0;
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2 * q - 2 * p) as f64;
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f64::INFINITY;
                break;
            }
        }
        let mut k = 0;
        (0..n)
            .map(|q| {
                while z[k + 1] < q as f64 {
                    k += 1;
                }
                let d = q as f64 - v[k] as f64;
                d * d + f[v[k]]
            })
            .collect()
    };
    let (w, h) = (a.width, a.height);
    let columns: Vec<Vec<f64>> = (0..w).into_par_iter()
        .map(|x| pass(&(0..h).map(|y| if a.at(x, y) != 0 { far } else { 0.0 }).collect::<Vec<_>>()))
        .collect();
    let rows: Vec<Vec<f64>> = (0..h).into_par_iter()
        .map(|y| pass(&columns.iter().map(|c| c[y]).collect::<Vec<_>>())).collect();
    Plane::from_vec(w, h, rows.concat().iter().map(|v| v.sqrt() as f32).collect())
}

/// Disque plein.
pub fn disc<T: Copy + Default>(a: &mut Plane<T>, x: i64, y: i64, radius: i64, value: T) {
    for v in (y - radius).max(0)..=(y + radius).min(a.height as i64 - 1) {
        let dy = (v - y) as f64;
        let half = ((radius as f64 + 0.5).powi(2) - dy * dy).max(0.0).sqrt().floor() as i64;
        let (x0, x1) = ((x - half).max(0), (x + half).min(a.width as i64 - 1));
        if x0 <= x1 {
            a.row_mut(v as usize)[x0 as usize..=x1 as usize].fill(value);
        }
    }
}

/// Trait plein d'épaisseur `width`, bouts ronds.
pub fn stroke<T: Copy + Default>(a: &mut Plane<T>, from: (f64, f64), to: (f64, f64), width: f64, value: T) {
    let half = width / 2.0;
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = (dx * dx + dy * dy).max(1e-12);
    let low = (from.1.min(to.1) - half).floor().max(0.0) as usize;
    let high = (from.1.max(to.1) + half).ceil().min(a.height as f64 - 1.0);
    if high < 0.0 {
        return;
    }
    for y in low..=high as usize {
        // Colonnes possibles sur cette ligne, sinon tout l'écran serait parcouru
        let (mut x0, mut x1) = (from.0.min(to.0) - half, from.0.max(to.0) + half);
        if dy.abs() > 1e-9 {
            let at = from.0 + (y as f64 - from.1) * dx / dy;
            let reach = half * (long.sqrt() / dy.abs()) + 1.0;
            (x0, x1) = (x0.max(at - reach), x1.min(at + reach));
        }
        for x in x0.floor().max(0.0) as usize..=(x1.ceil().max(-1.0) as i64).min(a.width as i64 - 1).max(-1) as isize as usize {
            if x >= a.width {
                break;
            }
            let (px, py) = (x as f64 - from.0, y as f64 - from.1);
            let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
            if (px - t * dx).powi(2) + (py - t * dy).powi(2) <= half * half {
                a.set(x, y, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Plane {
        Plane::from_fn(w, h, |x, y| (x * 3 + y * 7 % 11) as f32)
    }

    #[test]
    fn inverse_et_produit_se_compensent() {
        let m = [1.1, 0.2, 5.0, -0.1, 0.9, -3.0, 1e-5, 2e-5, 1.0];
        let p = multiply(&m, &invert(&m));
        assert!(p.iter().zip(&IDENTITY).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn reduire_garde_la_moyenne() {
        let a = ramp(60, 40);
        let mean = |p: &Plane| p.data.iter().sum::<f32>() / p.data.len() as f32;
        assert!((mean(&a) - mean(&resize_area(&a, 17, 9))).abs() < 0.01);
    }

    #[test]
    fn sans_mouvement_rien_ne_change() {
        let a = ramp(20, 12);
        for inter in [Inter::Nearest, Inter::Linear, Inter::Cubic, Inter::Lanczos4] {
            let b = warp(&a, &IDENTITY, 20, 12, inter, Border::Replicate);
            assert!(a.data.iter().zip(&b.data).all(|(a, b)| (a - b).abs() < 1e-4), "{inter:?}");
        }
    }

    #[test]
    fn la_distance_est_exacte() {
        let mut a = Plane::filled(15, 11, 1u8);
        a.set(4, 3, 0);
        let d = distance(&a);
        assert_eq!(d.at(4, 3), 0.0);
        assert!((d.at(10, 9) - (36.0f32 + 36.0).sqrt()).abs() < 1e-5);
    }

    #[test]
    fn un_trait_ne_deborde_pas() {
        let mut a = Plane::<u8>::new(30, 30);
        stroke(&mut a, (-5.0, 10.0), (40.0, 10.0), 3.0, 1);
        assert_eq!(a.data.iter().map(|&v| v as usize).sum::<usize>(), 90);
        stroke(&mut a, (200.0, 5.0), (300.0, 9.0), 3.0, 1);
        assert_eq!(a.data.iter().map(|&v| v as usize).sum::<usize>(), 90);
    }
}
