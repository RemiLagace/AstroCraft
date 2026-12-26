//! Bords sombres : vignettage que la calibration n'a pas corrigé.

use crate::filters::median5;
use crate::surface::spread;
use astrocraft_core::{stats, Plane};
use rayon::prelude::*;
use std::sync::Arc;

/// Largeur du bord sombre au début et à la fin d'un profil d'éclat.
///
/// Un bord abîmé perd d'un coup une bonne part de sa lumière ; un dégradé du ciel ou une
/// nébuleuse sombre varie en douceur, et ce ciel-là se garde.
fn dark_border(profile: &[f64], level: f64) -> [usize; 2] {
    let n = profile.len();
    let edge = n / 5;
    let width = |p: &[f64]| {
        // Le dégradé mesuré juste à l'intérieur, prolongé jusqu'au bord
        let (from, to) = (n / 8, n / 4);
        let count = (to - from) as f64;
        let middle = (from + to - 1) as f64 / 2.0;
        let mean = p[from..to].iter().sum::<f64>() / count;
        let (mut up, mut down) = (0.0, 0.0);
        for (i, v) in p.iter().enumerate().take(to).skip(from) {
            up += (i as f64 - middle) * (v - mean);
            down += (i as f64 - middle).powi(2);
        }
        let slope = if down > 0.0 { up / down } else { 0.0 };
        let usual = |i: usize| mean + slope * (i as f64 - middle);
        let rest: Vec<f64> = (from..to).map(|i| p[i] - usual(i)).collect();
        let limit = (0.08 * level.abs()).max(4.0 * spread(&rest));
        (0..edge).find(|&i| p[i] >= usual(i) - limit).unwrap_or(edge)
    };
    let back: Vec<f64> = profile.iter().rev().copied().collect();
    if n < 8 { [0, 0] } else { [width(profile), width(&back)] }
}

/// Médiane de chaque colonne d'une bande de lignes.
fn profile(a: &Plane, y0: usize, y1: usize) -> Vec<f64> {
    (0..a.width).into_par_iter().with_min_len(16)
        .map(|x| stats::median_mut(&mut (y0..y1).map(|y| a.at(x, y)).collect::<Vec<_>>())).collect()
}

/// Bords à couper dans toutes les piles : gauche et droite si `turned` est faux, haut et bas sinon.
/// `views` : piles, tournées ou non.
fn border(views: &[Plane], levels: &[f64]) -> [usize; 2] {
    let mut out = [0; 2];
    // L'ombre d'un vignettage est ronde : on mesure aussi près des coins
    for band in 0..5 {
        let found: Vec<[usize; 2]> = views.iter().zip(levels).map(|(a, level)| {
            // Comme `np.array_split` : les premières bandes prennent le reste
            let (size, more) = (a.height / 5, a.height % 5);
            let start = |b: usize| b * size + b.min(more);
            dark_border(&profile(a, start(band), start(band + 1)), *level)
        }).collect();
        for (side, out) in out.iter_mut().enumerate() {
            // Un bord abîmé l'est dans tous les filtres ; une nébuleuse n'en assombrit qu'un
            if found.iter().all(|f| f[side] > 0) {
                *out = (*out).max(found.iter().map(|f| f[side]).max().unwrap_or(0));
            }
        }
    }
    out
}

/// Bords sombres en pixels d'aperçu : haut, bas, gauche, droite. `margin` : bord déjà exclu.
pub fn auto_border(skies: &[Arc<Plane>], margin: usize) -> [usize; 4] {
    let m = margin;
    if skies.iter().any(|a| a.width < 2 * m + 16 || a.height < 2 * m + 16) {
        return [0; 4];
    }
    let views: Vec<Plane> = skies.iter().map(|a| median5(&a.cut(m, a.height - m, m, a.width - m))).collect();
    let levels: Vec<f64> = views.iter().map(|a| stats::median(&a.data)).collect();
    let turn = |views: &[Plane]| views.iter().map(Plane::turned).collect::<Vec<_>>();
    let trim = |views: &[Plane], [low, high]: [usize; 2]| {
        views.iter().map(|a| a.cut(0, a.height, low, a.width - high)).collect::<Vec<_>>()
    };
    let turned = turn(&views);
    let (sides, ends) = (border(&views, &levels), border(&turned, &levels));
    // Un sens après l'autre, le plus touché d'abord : un coin n'est rogné qu'une fois
    let sum = |v: [usize; 2]| v[0] + v[1];
    if sum(sides) >= sum(ends) {
        let ends = border(&turn(&trim(&views, sides)), &levels);
        [ends[0], ends[1], sides[0], sides[1]]
    } else {
        let sides = border(&turn(&trim(&turned, ends)), &levels);
        [ends[0], ends[1], sides[0], sides[1]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_bord_sombre_est_coupe() {
        let sky = Plane::from_fn(200, 160, |x, y| {
            let shade = if x < 12 { 0.5 } else { 1.0 };
            0.1 * shade + 1e-4 * ((x * 7 + y * 13) % 5) as f32
        });
        let [top, bottom, left, right] = auto_border(&[Arc::new(sky.clone()), Arc::new(sky.clone())], 1);
        assert!((10..=13).contains(&left), "{left}");
        assert_eq!((top, bottom, right), (0, 0, 0));
        let flat = Plane::from_fn(200, 160, |x, y| 0.1 + 1e-4 * ((x * 7 + y * 13) % 5) as f32);
        assert_eq!(auto_border(&[Arc::new(sky), Arc::new(flat)], 1), [0; 4], "un seul filtre touché");
    }
    /// Un dégradé du ciel, même marqué, se garde ; un bord qui perd d'un coup sa lumière, non.
    #[test]
    fn un_degrade_n_est_pas_un_bord_sombre() {
        let mut grain = vec![0.0f32; 300];
        astrocraft_native::grain::grain(1, 300, &[(0.0, 0.0005)], &mut grain);
        let smooth: Vec<f64> = grain.iter().enumerate()
            .map(|(i, g)| 0.1 + 0.03 * astrocraft_native::math::sin(i as f64 / 100.0) + *g as f64).collect();
        assert_eq!(dark_border(&smooth, 0.1), [0, 0]);
        let dark: Vec<f64> = grain.iter().enumerate()
            .map(|(i, g)| (0.1 + *g as f64) * if i < 20 { 0.4 + 0.4 * i as f64 / 19.0 } else { 1.0 }).collect();
        let [low, high] = dark_border(&dark, 0.1);
        assert!((18..=24).contains(&low) && high == 0, "{low} {high}");
    }
}
