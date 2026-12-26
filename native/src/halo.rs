//! Distance où le halo d'une étoile très brillante se fond dans son entourage.

use crate::math;
use rayon::prelude::*;

const REACH: isize = 180;
const RINGS: usize = 30;

/// 40e centile, avec interpolation : ignore les étoiles voisines.
fn low(values: &mut [f32]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let p = (values.len() - 1) as f64 * 0.4;
    let i = p as usize;
    let (_, &mut a, rest) = values.select_nth_unstable_by(i, f32::total_cmp);
    let b = rest.iter().copied().min_by(f32::total_cmp).unwrap_or(a);
    a as f64 + (b - a) as f64 * (p - i as f64)
}

fn radius(a: &[f32], sky: &[f32], width: usize, star: &[f64; 3], noise: f64, rings: &mut [Vec<f32>]) -> i64 {
    let height = (a.len() / width) as isize;
    let [x, y, peak] = *star;
    let (xi, yi) = (x.round_ties_even() as isize, y.round_ties_even() as isize);
    rings.iter_mut().for_each(Vec::clear);
    for r in ((yi - REACH).max(0)..(yi + REACH).min(height)).step_by(2) {
        for c in ((xi - REACH).max(0)..(xi + REACH).min(width as isize)).step_by(2) {
            let ring = (math::hypot(c as f64 - x, r as f64 - y) / 6.0) as usize;
            if ring < RINGS {
                // Moins le fond local : la pente d'une nébuleuse n'est pas un halo
                let at = r as usize * width + c as usize;
                rings[ring].push(a[at] - sky[at]);
            }
        }
    }
    let curve: Vec<f64> = rings.iter_mut().map(|r| low(r)).collect();
    let most = curve[3..].iter().copied().fold(f64::NAN, f64::max);
    let least = curve.iter().copied().fold(f64::NAN, f64::min);
    // Un halo reste très faible devant son étoile. Plus fort, c'est une nébuleuse derrière elle
    if (most - least).partial_cmp(&(0.02 * peak)) != Some(std::cmp::Ordering::Less) {
        return 0;
    }
    // Le halo est fini quand s'éloigner de 18 px ne fait plus baisser l'éclat
    (0..RINGS - 3)
        .find(|&i| curve[i] - curve[i + 3] < 0.5 * noise)
        .map_or(REACH as i64, |i| 6 * (i as i64 + 2))
}

pub fn radii(a: &[f32], sky: &[f32], width: usize, stars: &[[f64; 3]], noise: f64) -> Vec<i64> {
    stars
        .par_iter()
        .map_init(|| vec![Vec::new(); RINGS], |rings, star| radius(a, sky, width, star, noise, rings))
        .collect()
}
