//! Moyenne pondérée après rejet, pixel par pixel. Même calcul que `clipped_mean` en Python.

use crate::dispatch;

/// Pixels traités ensemble : une ligne de cache.
const LANES: usize = 16;
type Lane = [f32; LANES];

/// Paires à comparer pour trier `n` valeurs (réseau pair-impair de Batcher).
pub fn network(n: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut p = 1;
    while p < n {
        let mut k = p;
        while k >= 1 {
            let mut j = k % p;
            while j + k < n {
                for i in 0..k.min(n - j - k) {
                    if (i + j) / (2 * p) == (i + j + k) / (2 * p) {
                        out.push((i + j, i + j + k));
                    }
                }
                j += 2 * k;
            }
            k /= 2;
        }
        p *= 2;
    }
    out
}

pub struct Limits {
    pub low: f32,
    pub high: f32,
    pub floor: f32,
}

/// `planes` : les poses, à plat ; NaN = pas de donnée.
#[inline(always)]
fn combine_body(
    planes: &[&[f32]],
    weights: &[f32],
    limits: &Limits,
    pairs: &[(usize, usize)],
    out: &mut [f32],
    used: &mut [u16],
) {
    let n = planes.len();
    let mut raw: Vec<Lane> = vec![[0.0; LANES]; n];
    let mut sorted: Vec<Lane> = vec![[0.0; LANES]; n];
    let total = out.len();
    let mut start = 0;
    while start < total {
        let size = LANES.min(total - start);
        for (lane, plane) in raw.iter_mut().zip(planes) {
            if size == LANES {
                lane.copy_from_slice(&plane[start..start + LANES]);
            } else {
                lane.fill(f32::NAN);
                lane[..size].copy_from_slice(&plane[start..start + size]);
            }
        }
        let mut count = [0i32; LANES];
        for (lane, sort) in raw.iter().zip(sorted.iter_mut()) {
            for i in 0..LANES {
                let valid = lane[i].is_finite();
                count[i] += valid as i32;
                sort[i] = if valid { lane[i] } else { f32::INFINITY };
            }
        }
        let mut below = [f32::NEG_INFINITY; LANES];
        let mut above = [f32::INFINITY; LANES];
        if n >= 3 {
            for &(a, b) in pairs {
                let (x, y) = (sorted[a], sorted[b]);
                for i in 0..LANES {
                    sorted[a][i] = if x[i] < y[i] { x[i] } else { y[i] };
                    sorted[b][i] = if x[i] < y[i] { y[i] } else { x[i] };
                }
            }
            let centre = quantile(&sorted, &count, 0.5);
            let q3 = quantile(&sorted, &count, 0.75);
            let q1 = quantile(&sorted, &count, 0.25);
            for i in 0..LANES {
                let spread = (q3[i] - q1[i]) / 1.349;
                let sigma = if spread > limits.floor { spread } else { limits.floor };
                below[i] = -limits.low * sigma;
                above[i] = limits.high * sigma;
            }
            // Écarts mesurés depuis le centre, comme en Python
            let mut kept = [0i32; LANES];
            for lane in &raw {
                for i in 0..LANES {
                    let d = lane[i] - centre[i];
                    kept[i] += (d > below[i] && d < above[i]) as i32;
                }
            }
            for i in 0..LANES {
                if kept[i] == 0 {
                    // Tout serait rejeté : on garde tout
                    below[i] = f32::NEG_INFINITY;
                    above[i] = f32::INFINITY;
                }
            }
            accumulate(&raw, weights, &centre, &below, &above, size, start, out, used);
        } else {
            accumulate(&raw, weights, &[0.0; LANES], &below, &above, size, start, out, used);
        }
        start += size;
    }
}

#[inline(always)]
fn quantile(sorted: &[Lane], count: &[i32; LANES], q: f64) -> Lane {
    let mut out = [0.0; LANES];
    for i in 0..LANES {
        let last = (count[i] - 1).max(0) as usize;
        let position = last as f64 * q;
        let low = position as usize;
        let high = (low + 1).min(last);
        let t = (position - low as f64) as f32;
        let (a, b) = (sorted[low][i], sorted[high][i]);
        out[i] = a * (1.0 - t) + b * t;
    }
    out
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn accumulate(
    raw: &[Lane],
    weights: &[f32],
    centre: &Lane,
    below: &Lane,
    above: &Lane,
    size: usize,
    start: usize,
    out: &mut [f32],
    used: &mut [u16],
) {
    let (mut sum, mut total, mut kept) = ([0.0f32; LANES], [0.0f32; LANES], [0u32; LANES]);
    for (lane, &w) in raw.iter().zip(weights) {
        for i in 0..LANES {
            let d = lane[i] - centre[i];
            let keep = lane[i].is_finite() & (d > below[i]) & (d < above[i]);
            sum[i] += if keep { lane[i] * w } else { 0.0 };
            total[i] += if keep { w } else { 0.0 };
            kept[i] += keep as u32;
        }
    }
    for i in 0..size {
        out[start + i] = sum[i] / total[i].max(1e-12);
        used[start + i] = kept[i] as u16;
    }
}

dispatch! {
    pub fn combine(
        planes: &[&[f32]],
        weights: &[f32],
        limits: &Limits,
        pairs: &[(usize, usize)],
        out: &mut [f32],
        used: &mut [u16],
    ) => combine_body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_reseau_trie_toutes_les_tailles() {
        // Principe du zéro-un : un réseau qui trie toutes les suites de 0 et de 1 trie tout
        for n in 1..=14usize {
            let pairs = network(n);
            for bits in 0..(1u32 << n) {
                let mut v: Vec<u32> = (0..n).map(|i| bits >> i & 1).collect();
                for &(a, b) in &pairs {
                    if v[a] > v[b] {
                        v.swap(a, b);
                    }
                }
                assert!(v.windows(2).all(|w| w[0] <= w[1]), "n = {n}");
            }
        }
    }

    #[test]
    fn un_satellite_est_rejete_et_un_trou_ignore() {
        let mut planes = vec![vec![1.0f32; 21]; 9];
        planes[4][7] = 50.0;
        planes[2][20] = f32::NAN;
        let views: Vec<&[f32]> = planes.iter().map(|p| p.as_slice()).collect();
        let (mut out, mut used) = (vec![0.0; 21], vec![0; 21]);
        let limits = Limits { low: 3.5, high: 3.0, floor: 0.01 };
        combine(&views, &[1.0; 9], &limits, &network(9), &mut out, &mut used);
        assert!(out.iter().all(|v| (v - 1.0).abs() < 1e-6));
        assert_eq!((used[0], used[7], used[20]), (9, 8, 8));
    }
}
