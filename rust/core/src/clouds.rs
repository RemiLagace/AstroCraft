//! Repérage des nuages qui ne couvrent qu'une partie d'une pose.
//!
//! Un nuage se voit mal dans le fond du ciel, mais il affaiblit les étoiles qu'il couvre. On compare
//! donc chaque étoile à son éclat habituel dans les autres poses, zone par zone. Un arbre ou le bord
//! d'un abri est trouvé de la même façon.

use crate::cv::{self, invert, Border, Inter};
use crate::register::{apply, points};
use crate::stacking::Frame;
use crate::stats::{median64, percentile64};
use crate::tree::{Point, Tree};
use crate::Plane;
use std::sync::OnceLock;

const ROWS: usize = 16; // lignes et colonnes de la carte
const COLUMNS: usize = 24;
const NEAR: usize = 9; // étoiles consultées pour juger une zone
const ENOUGH: usize = 40; // étoiles communes : en dessous, on ne juge pas
const CLEAR_OF_LIMIT: f64 = 2.5; // éclat exigé, en multiple de l'étoile la plus faible de la pose
const VEILED: f64 = 0.70; // éclat restant sous lequel une zone est voilée
const EDGE: f64 = 0.85; // le nuage s'étend jusqu'ici autour d'une zone voilée
const SMALLEST: f64 = 0.015; // part de l'image : plus petit, c'est un hasard
const GRAIN: usize = 509;

/// Éclat des étoiles de chaque pose, zone par zone, comparé aux autres (1 = habituel).
fn brightness(frames: &[Frame]) -> Vec<Option<Vec<f64>>> {
    let none = || vec![None; frames.len()];
    if frames.len() < 3 {
        return none();
    }
    let placed: Vec<Vec<Point>> = frames.iter().map(|f| apply(&f.matrix(), &points(&f.stars))).collect();
    let Some(sky) = placed.iter().rev().max_by_key(|p| p.len()) else { return none() };
    let mut flux = vec![vec![f64::NAN; sky.len()]; frames.len()];
    let mut seen = vec![vec![false; sky.len()]; frames.len()]; // l'étoile tombe dans le champ de cette pose
    let mut spots = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let (w, h) = (f.photo.width as f64, f.photo.height as f64);
        let spot = apply(&invert(&f.matrix()), sky);
        let tree = Tree::new(&placed[i]);
        for (s, [x, y]) in spot.iter().enumerate() {
            seen[i][s] = *x > 20.0 && *x < w - 20.0 && *y > 20.0 && *y < h - 20.0;
            if let Some((_, j)) = tree.nearest(sky[s], 4.0) {
                flux[i][s] = f.stars[j][2] * f.gain;
            }
        }
        spots.push(spot);
    }
    // Étoiles qu'on retrouve d'habitude : leur absence veut alors dire quelque chose
    let usual: Vec<usize> = (0..sky.len())
        .filter(|&s| {
            let total = seen.iter().filter(|v| v[s]).count();
            let found = (0..frames.len()).filter(|&i| seen[i][s] && flux[i][s].is_finite()).count();
            total >= 3 && found as f64 >= 0.6 * total as f64
        })
        .collect();
    if usual.len() < ENOUGH {
        return none();
    }
    // Éclat habituel : plutôt celui des bonnes poses, car un nuage peut durer longtemps
    let habit: Vec<f64> = usual.iter()
        .map(|&s| percentile64(&flux.iter().map(|f| f[s]).filter(|v| v.is_finite()).collect::<Vec<_>>(), 70.0)).collect();
    frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let (w, h) = (f.photo.width as f64, f.photo.height as f64);
            // Une étoile à la limite du visible disparaît au moindre voile : elle ne prouve rien
            let faint = if f.stars.is_empty() { f64::INFINITY } else {
                percentile64(&f.stars.iter().map(|s| s[2]).collect::<Vec<_>>(), 5.0) * f.gain
            };
            let good: Vec<usize> = (0..usual.len()).filter(|&k| seen[i][usual[k]] && habit[k] > CLEAR_OF_LIMIT * faint).collect();
            if good.len() < ENOUGH {
                return None;
            }
            let places: Vec<Point> = good.iter().map(|&k| spots[i][usual[k]]).collect();
            let ratio: Vec<f64> = good.iter().map(|&k| flux[i][usual[k]] / habit[k]).map(|v| if v.is_finite() { v } else { 0.0 }).collect();
            let tree = Tree::new(&places);
            Some((0..ROWS * COLUMNS)
                .map(|c| {
                    let centre = [((c % COLUMNS) as f64 + 0.5) * w / COLUMNS as f64, ((c / COLUMNS) as f64 + 0.5) * h / ROWS as f64];
                    let near = tree.near(centre, NEAR, f64::INFINITY);
                    if near[NEAR / 2].0 > 0.2 * w.max(h) {
                        return f64::NAN; // étoiles trop loin pour juger
                    }
                    median64(&near.iter().map(|n| ratio[n.1]).collect::<Vec<_>>())
                })
                .collect())
        })
        .collect()
}

/// Remplit `clouds` (zones voilées) et `veil` (éclat restant), et corrige `gain`.
pub fn find_clouds(frames: &mut [Frame]) {
    for f in frames.iter_mut() {
        f.clouds = None;
        f.veil = 1.0;
    }
    for _ in 0..2 {
        // Le gain d'une pose à moitié voilée était faux : on recommence une fois
        let levels = brightness(frames);
        for (f, level) in frames.iter_mut().zip(levels) {
            let Some(level) = level else { continue };
            let known: Vec<f64> = level.iter().copied().filter(|v| v.is_finite()).collect();
            let clear = percentile64(&known, 85.0);
            if known.is_empty() || clear <= 0.0 {
                continue;
            }
            let level: Vec<f64> = level.iter().map(|v| if v.is_finite() { v / clear } else { 1.0 }).collect();
            f.clouds = zones(&level);
            if let Some(zones) = &f.clouds {
                let dim: Vec<f64> = level.iter().zip(&zones.data).filter(|(v, z)| **z > 0 && **v < EDGE).map(|(v, _)| *v).collect();
                f.veil = median64(&dim);
                f.gain /= clear;
            }
        }
    }
}

fn zones(level: &[f64]) -> Option<Plane<u8>> {
    let low = Plane::from_vec(COLUMNS, ROWS, level.iter().map(|v| (*v < EDGE) as u8).collect());
    let (label, count) = cv::components(&low, false);
    let mut out = Plane::<u8>::new(COLUMNS, ROWS);
    for k in 1..=count as u32 {
        let zone = |i: usize| label.data[i] == k;
        let dark = (0..level.len()).filter(|&i| zone(i) && level[i] < VEILED).count();
        if dark as f64 >= SMALLEST * level.len() as f64 {
            (0..level.len()).filter(|&i| zone(i)).for_each(|i| out.data[i] = 1);
        }
    }
    out.data.contains(&1).then(|| cv::dilate(&out, 1))
}

fn grain() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut seed = 7u64;
        (0..GRAIN * GRAIN)
            .map(|_| {
                // SplitMix64 : toujours le même tirage
                seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
            })
            .collect()
    })
}

/// Marque dans `mask` (origine `x0`, `y0` d'une pose de `width` x `height`) les pixels à laisser aux
/// autres poses. Au bord, de moins en moins de pixels sont retirés, au hasard : la pile change de
/// nombre de poses en douceur, sans couture visible.
pub fn mark(zones: &Plane<u8>, height: usize, width: usize, mask: &mut Plane<u8>, y0: usize, x0: usize) {
    let zones = zones.map(|v| v as f32);
    let (sx, sy) = (zones.width as f32 / width as f32, zones.height as f32 / height as f32);
    let grain = grain();
    for y in 0..mask.height {
        let v = ((y0 + y) as f32 + 0.5) * sy - 0.5;
        for (x, m) in mask.row_mut(y).iter_mut().enumerate() {
            let part = cv::sample(&zones, ((x0 + x) as f32 + 0.5) * sx - 0.5, v, Inter::Linear, Border::Replicate);
            if part > grain[(y0 + y) % GRAIN * GRAIN + (x0 + x) % GRAIN] {
                *m = 1;
            }
        }
    }
}
