//! Grain artificiel et raccord des trous laissés par les étoiles.
//!
//! Le hasard dépend seulement de la graine, de la couche et de la ligne : le résultat est le même
//! quel que soit le nombre de cœurs.

use crate::dispatch;
use rayon::prelude::*;
use std::sync::OnceLock;

const BAND: usize = 64;

/// Quantiles de la loi normale (approximation d'Acklam, erreur relative de 1e-9).
fn quantile(p: f64) -> f64 {
    const A: [f64; 6] = [-3.969683028665376e1, 2.209460984245205e2, -2.759285104469687e2,
        1.383577518672690e2, -3.066479806614716e1, 2.506628277459239];
    const B: [f64; 5] = [-5.447609879822406e1, 1.615858368580409e2, -1.556989798598866e2,
        6.680131188771972e1, -1.328068155288572e1];
    const C: [f64; 6] = [-7.784894002430293e-3, -3.223964580411365e-1, -2.400758277161838,
        -2.549732539343734, 4.374664141464968, 2.938163982698783];
    const D: [f64; 4] = [7.784695709041462e-3, 3.224671290700398e-1, 2.445134137142996,
        3.754408661907416];
    let poly = |c: &[f64], x: f64| c.iter().fold(0.0, |s, k| s * x + k);
    if p > 0.5 {
        -quantile(1.0 - p)
    } else if p < 0.02425 {
        let q = (-2.0 * p.ln()).sqrt();
        poly(&C, q) / (poly(&D, q) * q + 1.0)
    } else {
        let q = p - 0.5;
        let r = q * q;
        poly(&A, r) * q / (poly(&B, r) * r + 1.0)
    }
}

fn normals() -> &'static [f32; 65536] {
    static TABLE: OnceLock<Box<[f32; 65536]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let v: Vec<f32> = (0..65536).map(|i| quantile((i as f64 + 0.5) / 65536.0) as f32).collect();
        v.into_boxed_slice().try_into().unwrap()
    })
}

#[inline(always)]
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

#[inline(always)]
fn random_row(seed: u64, layer: usize, row: usize, out: &mut [f32]) {
    let table = normals();
    let start = mix(mix(seed ^ ((layer as u64 + 1) << 48)).wrapping_add(row as u64));
    for (i, four) in out.chunks_mut(4).enumerate() {
        let bits = mix(start.wrapping_add((i as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15)));
        for (j, o) in four.iter_mut().enumerate() {
            *o = table[(bits >> (16 * j)) as u16 as usize];
        }
    }
}

/// Noyau gaussien, de même étendue que celui d'OpenCV ; vide si `sigma` est nul.
fn kernel(sigma: f64) -> Vec<f32> {
    if sigma <= 0.0 {
        return vec![1.0];
    }
    let half = ((sigma * 8.0 + 1.0).round() as i32 | 1) / 2;
    let raw: Vec<f64> =
        (-half..=half).map(|x| (-(x * x) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|v| (v / sum) as f32).collect()
}

/// Somme pondérée de lignes décalées : flou d'une ligne, dans un sens ou dans l'autre.
#[inline(always)]
fn weigh(k: &[f32], line: impl Fn(usize) -> usize, source: &[f32], out: &mut [f32]) {
    let w = out.len();
    out.fill(0.0);
    for (i, &k) in k.iter().enumerate() {
        let at = line(i);
        for (o, v) in out.iter_mut().zip(&source[at..at + w]) {
            *o += k * v;
        }
    }
}

#[inline(always)]
fn grain_body(seed: u64, first: usize, width: usize, layers: &[(Vec<f32>, f32)], out: &mut [f32]) {
    let rows = out.len() / width;
    out.fill(0.0);
    let mut sum = vec![0.0f32; width];
    for (n, (k, force)) in layers.iter().enumerate() {
        let edge = k.len() - 1;
        let mut raw = vec![0.0f32; width + edge];
        let mut lines = vec![0.0f32; (rows + edge) * width];
        for (r, line) in lines.chunks_exact_mut(width).enumerate() {
            random_row(seed, n, first + r, &mut raw);
            weigh(k, |i| i, &raw, line);
        }
        for (r, o) in out.chunks_exact_mut(width).enumerate() {
            weigh(k, |i| (r + i) * width, &lines, &mut sum);
            for (o, s) in o.iter_mut().zip(&sum) {
                *o += force * s;
            }
        }
    }
}

dispatch! {
    fn grain_band(seed: u64, first: usize, width: usize, layers: &[(Vec<f32>, f32)], out: &mut [f32])
        => grain_body
}

fn kernels(layers: &[(f64, f32)]) -> Vec<(Vec<f32>, f32)> {
    layers.iter().map(|&(sigma, force)| (kernel(sigma), force)).collect()
}

pub fn grain(seed: u64, width: usize, layers: &[(f64, f32)], out: &mut [f32]) {
    let layers = kernels(layers);
    out.par_chunks_mut(BAND * width)
        .enumerate()
        .for_each(|(n, out)| grain_band(seed, n * BAND, width, &layers, out));
}

/// Bord adouci des trous pour les lignes `first..`, avec l'image prolongée en miroir.
#[inline(always)]
fn soft_body(hole: &[u8], width: usize, first: usize, k: &[f32], out: &mut [f32]) {
    let height = hole.len() / width;
    let half = k.len() / 2;
    let mirror = |v: isize, n: usize| -> usize {
        let last = n as isize - 1;
        let v = v.abs();
        (if v > last { (2 * last - v).max(0) } else { v }) as usize
    };
    let mut wide = vec![0.0f32; width + 2 * half];
    for (r, out) in out.chunks_exact_mut(width).enumerate() {
        wide.fill(0.0);
        for (i, &k) in k.iter().enumerate() {
            let y = mirror((first + r + i) as isize - half as isize, height);
            for (o, &v) in wide[half..].iter_mut().zip(&hole[y * width..(y + 1) * width]) {
                *o += k * v as f32;
            }
        }
        for i in 0..half {
            wide[i] = wide[half + mirror(i as isize - half as isize, width)];
            wide[half + width + i] = wide[half + mirror((width + i) as isize, width)];
        }
        weigh(k, |i| i, &wide, out);
    }
}

#[inline(always)]
fn blend_body(image: &[f32], hole: &[u8], soft: &[f32], grain: &[f32], out: &mut [f32]) {
    for (i, o) in out.iter_mut().enumerate() {
        let s = if hole[i] != 0 { 1.0 } else { soft[i] };
        *o = image[i] + s * (*o + grain[i] - image[i]);
    }
}

dispatch! {
    fn soft_band(hole: &[u8], width: usize, first: usize, k: &[f32], out: &mut [f32]) => soft_body
}
dispatch! {
    fn blend(image: &[f32], hole: &[u8], soft: &[f32], grain: &[f32], out: &mut [f32]) => blend_body
}

/// Remplace les trous par `filled` plus un grain, avec un bord doux. Le résultat prend la place
/// de `filled`.
pub fn patch(image: &[f32], hole: &[u8], width: usize, seed: u64, layers: &[(f64, f32)], filled: &mut [f32]) {
    let layers = kernels(layers);
    let k = kernel(0.8);
    filled.par_chunks_mut(BAND * width).enumerate().for_each_init(
        || (vec![0.0f32; BAND * width], vec![0.0f32; BAND * width]),
        |(soft, grain), (n, out)| {
            let at = n * BAND * width;
            let (soft, grain) = (&mut soft[..out.len()], &mut grain[..out.len()]);
            soft_band(hole, width, n * BAND, &k, soft);
            grain_band(seed, n * BAND, width, &layers, grain);
            blend(&image[at..at + out.len()], &hole[at..at + out.len()], soft, grain, out);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_grain_est_centre_et_de_force_un() {
        let mut g = vec![0.0f32; 512 * 512];
        grain(7, 512, &[(0.0, 1.0)], &mut g);
        let n = g.len() as f64;
        let mean = g.iter().map(|&v| v as f64).sum::<f64>() / n;
        let var = g.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / n;
        assert!(mean.abs() < 0.01 && (var - 1.0).abs() < 0.02, "{mean} {var}");
    }

    #[test]
    fn deux_graines_donnent_deux_grains() {
        let (mut a, mut b) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
        grain(1, 64, &[(0.0, 1.0)], &mut a);
        grain(2, 64, &[(0.0, 1.0)], &mut b);
        let link: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() / 4096.0;
        assert!(link.abs() < 0.06, "{link}");
    }
}
