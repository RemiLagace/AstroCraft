//! Outils d'étoiles, calculés sur les piles linéaires en pleine résolution.
//!
//! - `sharpen_optics` : déconvolution. Mesure la vraie forme des étoiles dans chaque région de l'image,
//!   puis annule ce flou (turbulence, mise au point, coins étirés).
//! - `Survey` et `remove_stars` : retirent les étoiles et reconstruisent ce qu'il y a derrière. Un catalogue
//!   (`skymap.rs`) dit où elles sont ; sans lui, on les reconnaît à leur forme.
//!
//! Ce sont des algorithmes classiques, sans réseau de neurones : un résultat explicable, et aucun détail
//! inventé.

use crate::register::Found;
use crate::stats::{argsort_down, mad, median, median64, median_mut, percentile, percentile_mut};
use crate::tree::{Point, Tree};
use crate::{cv, Plane, Result};
use astrocraft_native::math;
use rayon::prelude::*;
use std::sync::Arc;

const TILE: usize = 768;
const PAD: usize = 48;
const REACH: usize = 180; // plus grand halo cherché, en pixels
const PROFILE: usize = 80;

pub type Report<'a> = &'a (dyn Fn(f64) -> Result<()> + Sync);

fn some_mad(v: &[f32]) -> f64 {
    mad(v).max(1e-9)
}

pub fn pixel_noise(a: &Plane) -> f64 {
    let gaps: Vec<f32> = (0..a.height).step_by(5)
        .flat_map(|y| a.row(y).windows(3).step_by(3).map(|w| w[2] - w[0])).collect();
    some_mad(&gaps) / std::f64::consts::SQRT_2
}

pub fn background(a: &Plane, size: usize) -> Plane {
    let mut out = Plane::new(a.width, a.height);
    astrocraft_native::background::background(&a.data, a.width, size, &mut out.data);
    out
}

/// Étoiles de toute l'image, et bruit d'un pixel.
pub(crate) fn catalogue(a: &Plane, threshold: f32) -> (Vec<Found>, f64) {
    let noise = pixel_noise(a);
    let found = astrocraft_native::detect::catalogue(&a.data, a.width, threshold, noise, 1024, 64);
    (found.into_iter().map(Found::from).collect(), noise)
}

/// Taille usuelle des étoiles vives d'une image, et éclat du milieu.
fn usual_look(found: &[Found]) -> (f64, f64) {
    let peaks: Vec<f64> = found.iter().map(|s| s.peak).collect();
    let order = argsort_down(&peaks);
    let sizes: Vec<f64> = order.iter().take((found.len() / 5).max(20)).map(|&i| found[i].a).collect();
    (median64(&sizes), median64(&peaks))
}

/// Écarte les nœuds de nébuleuse et les galaxies : trop étalés ou trop allongés pour leur éclat.
fn is_star(s: &Found, (usual, middle): (f64, f64)) -> bool {
    s.a < (3.0 * usual).max(4.0) * (1.0 + math::log10(1.0 + s.peak / middle)) && s.a / s.b.max(0.3) < 3.0
}

fn look_like_stars(found: &[Found]) -> Vec<bool> {
    if found.is_empty() {
        return Vec::new();
    }
    let look = usual_look(found);
    found.iter().map(|s| is_star(s, look)).collect()
}

/// Éclat des étoiles les plus vives. Le troisième, et non le premier : un seul point aberrant, plus vif que toutes les
/// étoiles saturées, les ferait passer pour des étoiles trop faibles pour l'être.
fn brightest(found: &[Found]) -> f64 {
    let mut top = [0.0f64; 3];
    for s in found {
        if let Some(k) = top.iter().position(|v| s.peak > *v) {
            top[k..].rotate_right(1);
            top[k] = s.peak;
        }
    }
    if top[2] > 0.0 { top[2] } else { top[0] }
}

fn keep(found: &[Found], good: &[bool]) -> Vec<Found> {
    found.iter().zip(good).filter(|(_, g)| **g).map(|(s, _)| *s).collect()
}

/// `amount` de 0 à 100 ; `fast` : la vitesse avant l'image identique partout. None : rien à faire, ou trop peu d'étoiles
/// pour mesurer leur forme.
pub fn sharpen_optics(a: &Plane, amount: f64, fast: bool, report: Report) -> Result<Option<Plane>> {
    if amount <= 0.0 {
        return Ok(None);
    }
    let (found, noise) = catalogue(a, 25.0);
    // Pour mesurer la forme : étoiles nettes, isolées, ni saturées ni trop faibles
    let mut good = keep(&found, &look_like_stars(&found));
    if good.len() < 40 {
        return Ok(None);
    }
    let top = percentile(&a.every(0, 9, 0, 9).data, 99.99);
    let most = found.iter().map(|s| s.peak).fold(0.0, f64::max);
    let ceiling = (0.6 * most).min(top.max(200.0 * noise));
    good.retain(|s| s.peak < ceiling && s.peak > 40.0 * noise);
    if good.len() < 40 {
        return Ok(None);
    }
    let (w, h) = (a.width, a.height);
    let sky = background(a, 64);
    let step = TILE - 2 * PAD;
    let starts = |n: usize| (0..n.div_ceil(step)).map(move |i| (i * step) as isize - PAD as isize);
    let tiles: Vec<(isize, isize)> = starts(h).flat_map(|y| starts(w).map(move |x| (y, x))).collect();
    let ramp: Vec<f32> = (0..TILE)
        .map(|i| {
            let edge = (i as f64 + 0.5).min(TILE as f64 - i as f64 - 0.5);
            ((edge - PAD as f64 / 4.0) / PAD as f64).clamp(1e-3, 1.0) as f32
        })
        .collect();
    let brightest = a.data.iter().copied().fold(f32::MIN, f32::max);
    let settings = astrocraft_native::sharpen::Settings {
        tile: TILE,
        rounds: (4.0 + 14.0 * amount / 100.0).round_ties_even() as usize,
        noise,
        level: (12.0 * noise) as f32, // socle positif exigé par Richardson-Lucy
        mix: (0.35 + 0.65 * amount / 100.0).min(1.0) as f32,
        saturated: brightest * 0.85,
        fast,
    };
    let places: Vec<[f64; 2]> = good.iter().map(|s| [s.x, s.y]).collect();
    let mut out = Plane::new(w, h);
    for (n, some) in tiles.chunks(48).enumerate() {
        // Par lots : l'avancement et l'annulation suivent
        astrocraft_native::sharpen::sharpen(&a.data, &sky.data, w, &places, some, &ramp, &settings, &mut out.data);
        report((((n + 1) * 48) as f64 / tiles.len() as f64).min(1.0))?;
    }
    // Les régions voisines se fondent l'une dans l'autre
    let total = |n: usize| {
        let mut sum = vec![0.0f32; n];
        for at in starts(n) {
            for (i, k) in ramp.iter().enumerate() {
                if let Ok(p) = usize::try_from(at + i as isize) {
                    if p < n {
                        sum[p] += k;
                    }
                }
            }
        }
        sum
    };
    let (down, across) = (total(h), total(w));
    out.data.par_chunks_mut(w).zip(&down).for_each(|(row, d)| {
        row.iter_mut().zip(&across).for_each(|(v, k)| *v /= d * k);
    });
    Ok(Some(out))
}

// --------------------------------------------------------------- retrait des étoiles

/// Éclat relatif d'une étoile selon la distance à son centre (px).
fn profile(a: &Plane, sky: &Plane, stars: &[Found], noise: f64) -> Vec<f64> {
    let (w, h, r) = (a.width as i64, a.height as i64, PROFILE as i64);
    let order = argsort_down(&stars.iter().map(|s| s.peak).collect::<Vec<_>>());
    let curves: Vec<Vec<f64>> = order.into_par_iter().take(40).filter_map(|i| {
        let s = &stars[i];
        let (x, y) = (s.x.round_ties_even() as i64, s.y.round_ties_even() as i64);
        if !(x >= r && x < w - r && y >= r && y < h - r) || s.peak < 100.0 * noise {
            return None;
        }
        let mut rings = vec![Vec::new(); PROFILE];
        for dy in 1 - r..r {
            for dx in 1 - r..r {
                let ring = math::hypot(dx as f64, dy as f64) as usize;
                if ring < PROFILE {
                    let at = ((y + dy) * w + x + dx) as usize;
                    rings[ring].push(a.data[at] - sky.data[at]);
                }
            }
        }
        // 40e centile par anneau : ignore les étoiles voisines
        Some(rings.iter_mut().map(|v| percentile_mut(v, 40.0) / s.peak).collect())
    }).collect();
    let mut out: Vec<f64> = if curves.len() >= 3 {
        let middle: Vec<f64> = (0..PROFILE).map(|k| median64(&curves.iter().map(|c| c[k]).collect::<Vec<_>>())).collect();
        // Au loin il ne reste que le voisinage (autres étoiles, nébuleuse), pas l'étoile. Sans ce
        // retrait, chaque étoile brillante creuserait un trou de 80 px.
        let far = median64(&middle[50..]);
        middle.iter().map(|v| v - far).collect()
    } else {
        (0..PROFILE).map(|k| math::exp(-0.5 * (k as f64 / 1.6).powi(2))).collect()
    };
    let mut low = f64::INFINITY;
    for v in &mut out {
        low = low.min(v.max(0.0));
        *v = low;
    }
    out[0] = 1.0;
    out
}

/// Halo d'une voisine d'étoile géante, mesuré de chaque côté : la lueur de la grosse monte vers elle
/// et ne doit pas passer pour un halo d'ici.
fn halo_beside_giant(a: &Plane, sky: &Plane, [sx, sy, peak]: [f64; 3], noise: f64) -> usize {
    const RINGS: usize = REACH / 6;
    let (xi, yi) = (sx.round_ties_even().max(0.0) as usize, sy.round_ties_even().max(0.0) as usize);
    let mut parts = vec![Vec::new(); 4 * RINGS];
    for y in (yi.saturating_sub(REACH)..(yi + REACH).min(a.height)).step_by(2) {
        for x in (xi.saturating_sub(REACH)..(xi + REACH).min(a.width)).step_by(2) {
            let (dx, dy) = (x as f64 - sx, y as f64 - sy);
            let ring = (math::hypot(dx, dy) / 6.0) as usize;
            if ring < RINGS {
                let side = ((math::atan2(dy, dx) + std::f64::consts::PI) * 2.0 / std::f64::consts::PI) as usize % 4;
                parts[side * RINGS + ring].push(a.at(x, y) - sky.at(x, y));
            }
        }
    }
    let curve: Vec<f64> = parts.iter_mut().map(|v| if v.len() > 5 { percentile_mut(v, 40.0) } else { f64::NAN }).collect();
    let sides = |k: usize| (0..4).map(move |q| q * RINGS + k);
    let middle: Vec<f64> = (0..RINGS).map(|k| median64(&sides(k).map(|i| curve[i]).filter(|v| v.is_finite()).collect::<Vec<_>>())).collect();
    if middle.iter().any(|v| v.is_nan()) {
        return 0;
    }
    // Un halo reste très faible devant son étoile. Plus fort, c'est une nébuleuse derrière elle : on n'y
    // touche pas (mieux vaut un reste de halo qu'une nébuleuse effacée).
    let most = middle[3..].iter().copied().fold(f64::MIN, f64::max);
    if most - middle.iter().copied().fold(f64::MAX, f64::min) >= 0.02 * peak {
        return 0;
    }
    (0..RINGS - 3)
        .find(|&k| {
            let drop = sides(k).map(|i| curve[i] - curve[i + 3]).filter(|v| v.is_finite()).fold(f64::NAN, f64::min);
            drop.is_nan() || drop < 0.25 * noise
        })
        .map_or(REACH, |k| 6 * (k + 2))
}

/// Rayon du halo de chaque étoile brillante (x, y, éclat) ; `huge` : étoiles géantes et leur rayon.
fn halos(a: &Plane, sky: &Plane, stars: &[[f64; 3]], huge: &[(f64, f64, i64)], noise: f64) -> Vec<i64> {
    let plain = astrocraft_native::halo::radii(&a.data, &sky.data, a.width, stars, noise);
    stars.iter().zip(plain).map(|(s, plain)| {
        // Dans un amas, au contraire, les étoiles serrées s'effacent avec leur lueur commune
        let beside = huge.iter().any(|(x, y, r)| math::hypot(s[0] - x, s[1] - y) < 3.0 * *r as f64);
        if beside { halo_beside_giant(a, sky, *s, noise) as i64 } else { plain }
    }).collect()
}

/// Étoiles saturées énormes, que `is_star` écarte : trop étalées.
///
/// La saturation leur fait un plateau parfaitement plat ; le cœur d'une galaxie ou d'une nébuleuse,
/// lui, est en pointe.
fn giants(a: &Plane, found: &[Found], good: &[bool], usual: f64, sky: f64) -> Vec<Found> {
    if found.len() < 20 {
        return Vec::new();
    }
    let mut peaks: Vec<f64> = found.iter().map(|s| s.peak).collect();
    peaks.sort_by(f64::total_cmp);
    let top = median64(&peaks[peaks.len() - 20..]);
    found.iter().zip(good).filter(|(s, good)| {
        if **good || s.peak <= 0.2 * top || s.a >= 2.0 * s.b {
            return false;
        }
        let (x, y) = (s.x.round_ties_even().max(0.0) as usize, s.y.round_ties_even().max(0.0) as usize);
        let core = a.cut(y.saturating_sub(3), y + 4, x.saturating_sub(3), x + 4).data;
        let (low, high) = core.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        // Le ciel ne compte pas : sous un ciel clair, tout paraîtrait plat
        let (low, high) = (low as f64 - sky, high as f64 - sky);
        low > 0.93 * high && haloed(a, x, y, usual, sky)
    }).map(|(s, _)| *s).collect()
}

/// Vrai si une lueur entoure ce plateau : la lumière d'une étoile s'étale toujours, le disque d'une nébuleuse
/// planétaire s'arrête net. `usual` : taille usuelle des étoiles.
fn haloed(a: &Plane, x: usize, y: usize, usual: f64, sky: f64) -> bool {
    let top = a.at(x, y) as f64 - sky;
    let mut sides = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].map(|(dx, dy)| {
        (1..300i64).find(|k| {
            let (u, v) = (x as i64 + k * dx, y as i64 + k * dy);
            u < 0 || v < 0 || u >= a.width as i64 || v >= a.height as i64 || (a.at(u as usize, v as usize) as f64 - sky) < 0.5 * top
        }).unwrap_or(300)
    });
    sides.sort_unstable();
    glows(a, x, y, 0.5 * (sides[1] + sides[2]) as f64, usual, sky, top)
}

fn glows(a: &Plane, x: usize, y: usize, half: f64, usual: f64, sky: f64, top: f64) -> bool {
    let far = half + 4.0 * usual;
    let reach = far.ceil() as usize + 2;
    let mut ring = Vec::new();
    for v in y.saturating_sub(reach)..(y + reach + 1).min(a.height) {
        for u in x.saturating_sub(reach)..(x + reach + 1).min(a.width) {
            let away = math::hypot(u as f64 - x as f64, v as f64 - y as f64);
            if away >= far && away < far + 2.0 {
                ring.push(a.at(u, v));
            }
        }
    }
    // Encore à la moitié du sommet, l'anneau est dans le même objet : ce n'est pas le tour d'une étoile
    !ring.is_empty() && (0.01..0.5).contains(&((median_mut(&mut ring) - sky) / top))
}

/// Rayon à remplir autour d'une étoile géante : là où son éclat ne chute plus vite.
fn giant_reach(a: &Plane, s: &Found) -> i64 {
    let reach = (12.0 * s.a).min(300.0).floor();
    let start = |c: f64| (c - reach).max(0.0) as usize;
    let mut rings = vec![Vec::new(); (reach / 6.0) as usize];
    for y in (start(s.y)..((s.y + reach) as usize).min(a.height)).step_by(2) {
        for x in (start(s.x)..((s.x + reach) as usize).min(a.width)).step_by(2) {
            let ring = (math::hypot(x as f64 - s.x, y as f64 - s.y) / 6.0) as usize;
            if ring < rings.len() {
                rings[ring].push(a.at(x, y));
            }
        }
    }
    let curve: Vec<f64> = rings.iter_mut().map(|v| percentile_mut(v, 40.0)).collect();
    let far = curve.last().copied().unwrap_or(0.0);
    // Au-delà, ce qui reste est doux et se confond avec la nébuleuse : on le laisse
    let near = curve.iter().position(|v| v - far < 0.35 * far.max(1e-9));
    let radius = near.map_or(reach, |k| 6.0 * (k as f64 + 1.0)).max(2.0 * s.a);
    // Par grands pas : des rayons différents d'un filtre à l'autre feraient des anneaux colorés. La
    // marge couvre le bord du reflet rond que l'optique ajoute autour de ces étoiles.
    (1.25 * (radius / 60.0).ceil() * 60.0) as i64
}

/// Force du grain (variance) pour des détails de 1, 2 et 4 pixels.
fn grain_sizes(a: &Plane, clear: Option<&Plane<u8>>) -> [f64; 3] {
    let mut a = a.clone();
    [1usize, 2, 4].map(|step| {
        let mut kernel = vec![0.0f32; 4 * step + 1];
        [1.0, 4.0, 6.0, 4.0, 1.0].iter().enumerate().for_each(|(i, v)| kernel[i * step] = v / 16.0);
        let smooth = cv::separable(&a, &kernel);
        let layer: Vec<f32> = a.data.iter().zip(&smooth.data).enumerate()
            .filter(|(i, _)| clear.is_none_or(|c| c.data[*i] != 0)).map(|(_, (v, s))| v - s).collect();
        a = smooth.clone();
        some_mad(&layer).powi(2)
    })
}

/// Parts positives (moindres carrés) de trois grains qui redonnent les mesures voulues.
fn positive_shares(columns: &[[f64; 3]; 3], wanted: &[f64; 3]) -> [f64; 3] {
    let mut best = ([0.0; 3], f64::INFINITY);
    // Trois inconnues : on essaie chaque choix de parts nulles et on garde le meilleur
    for used in 1..8usize {
        let picked: Vec<usize> = (0..3).filter(|i| used >> i & 1 == 1).collect();
        let rows: Vec<Vec<f64>> = (0..3).map(|r| picked.iter().map(|&c| columns[c][r] / wanted[r]).collect()).collect();
        let Some(k) = crate::stats::least_squares(&rows, &[1.0; 3], 0.0) else { continue };
        if k.iter().any(|v| *v < 0.0) {
            continue;
        }
        let gap: f64 = rows.iter().map(|r| (r.iter().zip(&k).map(|(a, b)| a * b).sum::<f64>() - 1.0).powi(2)).sum();
        if gap < best.1 {
            best = ([0.0; 3], gap);
            picked.iter().zip(&k).for_each(|(&c, v)| best.0[c] = *v);
        }
    }
    best.0
}

/// Couches (flou, force) d'un grain de même force et de même finesse que celui du ciel.
///
/// L'alignement des poses lie chaque pixel à ses voisins. Un grain sans ce lien paraît plus dur, et la
/// réduction du bruit, réglée sur le vrai, le laisserait en petits points.
fn grain_recipe(a: &Plane, hole: &Plane<u8>, seed: &mut u64) -> Vec<(f64, f32)> {
    let (y, x) = (a.height / 4, a.width / 4);
    let part = a.cut(y, y + 2048, x, x + 2048);
    let clear = hole.cut(y, y + 2048, x, x + 2048).map(|v| (v == 0) as u8);
    let enough = clear.data.iter().filter(|v| **v > 0).count() >= 10000;
    let wanted = grain_sizes(&part, enough.then_some(&clear));
    // Mélange de grains fin, moyen et gros qui redonne les trois mesures
    let blurs = [0.0, 0.7, 1.5];
    let columns = blurs.map(|sigma| {
        let mut layer = Plane::new(512, 512);
        astrocraft_native::grain::grain(draw(seed), 512, &[(sigma, 1.0)], &mut layer.data);
        grain_sizes(&layer, None)
    });
    let shares = positive_shares(&columns, &wanted);
    blurs.into_iter().zip(shares).filter(|(_, s)| *s > 0.0).map(|(b, s)| (b, s.sqrt() as f32)).collect()
}

/// Nombre suivant du tirage (SplitMix64).
fn draw(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*seed ^ (*seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Un hasard propre à chaque filtre et à chaque couleur : le même grain dans tous s'additionnerait en
/// points visibles au lieu de s'atténuer. Il ne vient pas des pixels : un arrondi différent, d'un
/// appareil à l'autre, changerait alors tout le grain.
fn seed_of(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Rend à la photo les pixels des trous où le remplissage est plus clair qu'elle, puis remplit de nouveau le reste.
///
/// Une étoile ne fait qu'ajouter de la lumière : ce qu'il y a derrière n'est jamais plus clair. Un tel remplissage
/// vient d'une voisine restée au bord du trou, ou d'une nébuleuse qui recouvrirait une bande de poussière.
fn fill_below(a: &Plane, hole: &mut Plane<u8>, map: &Plane) -> Plane {
    let mut filled = Plane::new(a.width, a.height);
    let calm = cv::separable(a, &[0.0625, 0.25, 0.375, 0.25, 0.0625]);
    for turn in 0..4 {
        astrocraft_native::fill::fill(&a.data, &hole.data, a.width, &mut filled.data);
        if turn == 3 {
            break;
        }
        let back: usize = hole.data.par_chunks_mut(a.width).enumerate().map(|(y, row)| {
            let mut back = 0;
            for (x, h) in row.iter_mut().enumerate().filter(|(_, h)| **h > 0) {
                if filled.at(x, y) - calm.at(x, y) > 1.5 * map.at(x / BLOCK, y / BLOCK) {
                    *h = 0;
                    back += 1;
                }
            }
            back
        }).sum();
        if back == 0 {
            break;
        }
    }
    filled
}

/// Les trous prennent la couleur de leur entourage, avec le même grain et un bord doux.
fn patch(a: &Plane, hole: &mut Plane<u8>, map: &Plane, seed: &mut u64) -> Plane {
    let mut filled = fill_below(a, hole, map);
    let layers = grain_recipe(&filled, hole, seed);
    astrocraft_native::grain::patch(&a.data, &hole.data, a.width, draw(seed), &layers, &mut filled.data);
    filled
}

// --------------------------------------------------------------- ce qui est une étoile

const DEPTH: f64 = 18.0; // le catalogue est complet jusqu'à cette magnitude
const BLOCK: usize = 64;

/// Bruit et matière fine par case de 64 px : une étoile se perd plus tôt dans une nébuleuse.
fn noise_map(a: &Plane, least: f64) -> Plane {
    let (w, h) = (a.width, a.height);
    let (across, down) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    let start = |i: usize, size: usize| (i * BLOCK).min(size.saturating_sub(BLOCK));
    let cells: Vec<f32> = (0..across * down).into_par_iter().map(|k| {
        let (x, y) = (start(k % across, w), start(k / across, h));
        let mut gaps: Vec<f32> = (y..(y + BLOCK).min(h)).step_by(2).flat_map(|v| {
            let row = a.row(v);
            (x..(x + BLOCK).min(w.saturating_sub(2))).map(move |u| row[u + 2] - row[u])
        }).collect();
        let middle = median_mut(&mut gaps) as f32;
        gaps.iter_mut().for_each(|g| *g = (*g - middle).abs());
        median_mut(&mut gaps) as f32
    }).collect();
    // Une case où une grosse étoile domine prend la valeur de ses voisines
    let calm = cv::median_blur(&Plane::from_vec(across, down, cells), 3);
    calm.map(|v| (v * (1.4826 / std::f64::consts::SQRT_2) as f32).max(least as f32))
}

fn local(grid: &Plane, x: f64, y: f64) -> f64 {
    let cell = |v: f64, n: usize| (v.max(0.0) as usize / BLOCK).min(n - 1);
    grid.at(cell(x, grid.width), cell(y, grid.height)) as f64
}

/// Étoile à retirer.
#[derive(Clone, Copy)]
struct Spot {
    x: f64,
    y: f64,
    peak: f64,
    mag: f64,
    size: f64,
}

/// Lumière d'un point au-dessus de son entourage immédiat, si elle sort du grain.
///
/// `sure` : un autre filtre y a vu une étoile. Une trace suffit alors, moyenne de neuf pixels.
fn glimpse(a: &Plane, noise: &Plane, x: f64, y: f64, sure: bool) -> Option<f64> {
    let (x, y) = (x.round_ties_even(), y.round_ties_even());
    if !(x >= 7.0 && y >= 7.0 && x < a.width as f64 - 7.0 && y < a.height as f64 - 7.0) {
        return None;
    }
    let at = |v: i64, u: i64| a.at((x as i64 + u) as usize, (y as i64 + v) as usize);
    let core: Vec<f32> = (-1..2).flat_map(|v| (-1..2).map(move |u| (v, u))).map(|(v, u)| at(v, u)).collect();
    let mut ring = [(-6, 0), (-4, 4), (0, 6), (4, 4), (6, 0), (4, -4), (0, -6), (-4, -4)].map(|(v, u)| at(v, u));
    let around = median_mut(&mut ring);
    let seen = core.iter().copied().fold(f32::MIN, f32::max) as f64 - around;
    let trace = core.iter().map(|v| *v as f64).sum::<f64>() / 9.0 - around;
    let grain = local(noise, x, y);
    (seen > 4.0 * grain || sure && trace > 1.5 * grain).then_some(seen)
}

/// Vrai au milieu d'une galaxie : bien au-delà d'une étoile (`usual`, sa taille), la lumière descend encore de
/// tous les côtés. Autour d'une étoile posée sur une nébuleuse, il y a toujours un côté où elle ne descend pas.
fn heart(a: &Plane, x: f64, y: f64, usual: f64) -> bool {
    let (near, far) = (2.5 * usual, 7.0 * usual);
    let reach = (far + usual).ceil();
    let (x, y) = (x.round_ties_even(), y.round_ties_even());
    if !(x >= reach && y >= reach && x < a.width as f64 - reach && y < a.height as f64 - reach) {
        return false;
    }
    let (x, y, reach) = (x as usize, y as usize, reach as usize);
    let mut sides = vec![Vec::new(); 8];
    for v in y - reach..=y + reach {
        for u in x - reach..=x + reach {
            let away = math::hypot(u as f64 - x as f64, v as f64 - y as f64);
            let ring = [near, far].iter().position(|r| away >= *r && away < r + usual);
            if let Some(ring) = ring {
                sides[4 * ring + 2 * (u > x) as usize + (v > y) as usize].push(a.at(u, v));
            }
        }
    }
    let light: Vec<f64> = sides.iter_mut().map(|v| median_mut(v)).collect();
    let drop = (0..4).map(|k| light[k] - light[k + 4]).fold(f64::INFINITY, f64::min);
    drop > 0.2 * (a.at(x, y) as f64 - median64(&light[4..]))
}

/// Éclat d'une étoile à ce pixel, si la lumière y retombe en pointe. Un cœur de galaxie est une bosse douce : tout
/// près de son sommet, il garde la moitié de son éclat.
fn pointed(a: &Plane, x: usize, y: usize, usual: f64, noise: f64) -> Option<f64> {
    let starts = [1.3 * usual, 2.5 * usual, 7.0 * usual];
    let width = usual.max(1.0);
    let reach = (starts[2] + width).ceil() as usize;
    if x < reach || y < reach || x + reach >= a.width || y + reach >= a.height {
        return None;
    }
    let mut rings = [Vec::new(), Vec::new(), Vec::new()];
    let mut sides = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for v in y - reach..=y + reach {
        for u in x - reach..=x + reach {
            let away = math::hypot(u as f64 - x as f64, v as f64 - y as f64);
            for (ring, start) in rings.iter_mut().zip(starts) {
                if away >= start && away < start + width {
                    ring.push(a.at(u, v));
                }
            }
            if away >= starts[1] && away < starts[1] + width {
                sides[if u > x && v <= y { 0 } else if v > y && u >= x { 1 } else if u < x && v >= y { 2 } else { 3 }].push(a.at(u, v));
            }
        }
    }
    let [mut shoulder, mut near, mut far] = rings;
    let (top, ground) = (a.at(x, y) as f64, median_mut(&mut far));
    // Le quart le plus sombre : dans un amas, les voisines éclairent le reste de l'anneau
    let peak = top - percentile_mut(&mut near, 25.0);
    let steep = median_mut(&mut shoulder) - ground < 0.3 * (top - ground);
    // Le trait d'un capteur saturé, ou l'aigrette d'une étoile vive : la lumière continue, sans creux. Une
    // voisine, elle, laisse un creux entre deux
    let line = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
        (1..=reach as i64).all(|k| a.at((x as i64 + k * dx) as usize, (y as i64 + k * dy) as usize) as f64 - ground > 0.4 * (top - ground))
    });
    // De tous les côtés : contre une bande de poussière, le bord d'un cœur de galaxie ne retombe que d'un seul
    let around = sides.iter_mut().all(|side| percentile_mut(side, 25.0) - ground < 0.4 * (top - ground));
    (steep && around && !line && peak > (0.8 * (top - ground)).max(8.0 * noise)).then_some(peak)
}

const LEVEL: f64 = 0.33; // éclat d'une étoile saturée, au moins, par rapport au plus vif de l'image
const WIDEST: f64 = 20.0; // plus large que tant d'étoiles usuelles, c'est de la matière

/// Demi-largeur d'une étoile saturée, d'après son centre. None pour une galaxie ou une nébuleuse.
///
/// La saturation fait un plateau rond aux bords raides : il occupe presque toute la largeur, et rien n'y est plus
/// vif. Une galaxie, même au cœur large, a perdu bien avant sa mi-hauteur les premiers 15 % de son éclat.
fn plateau(a: &Plane, x: usize, y: usize, usual: f64, most: f64) -> Option<f64> {
    [WIDEST, 4.0 * WIDEST].iter().find_map(|far| plateau_within(a, x, y, usual, most, far * usual))
}

/// De même, avec le ciel pris à cette distance.
fn plateau_within(a: &Plane, x: usize, y: usize, usual: f64, most: f64, far: f64) -> Option<f64> {
    // Le ciel d'ici : le quart le plus sombre d'un anneau hors de portée
    let far = far.ceil() as usize;
    let mut ring = Vec::new();
    for v in (y.saturating_sub(far + 2)..(y + far + 3).min(a.height)).step_by(2) {
        for u in (x.saturating_sub(far + 2)..(x + far + 3).min(a.width)).step_by(2) {
            if math::hypot(u as f64 - x as f64, v as f64 - y as f64) >= far as f64 {
                ring.push(a.at(u, v));
            }
        }
    }
    let ground = percentile_mut(&mut ring, 25.0);
    let top = a.at(x, y) as f64 - ground;
    // Les étoiles saturées d'une image ont presque toutes le même éclat, après la netteté au moins 0,38 du plus vif
    if top.is_nan() || top < LEVEL * most {
        return None;
    }
    // Où la lumière passe sous cette part du sommet, dans huit directions ; None au bord de l'image
    let reach = |part: f64| {
        let level = ground + part * top;
        [(1i64, 0i64), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)].map(|(dx, dy)| {
            let step = math::hypot(dx as f64, dy as f64);
            let mut last = a.at(x, y) as f64;
            for k in 1..=(far as f64 / step) as i64 {
                let (u, v) = (x as i64 + k * dx, y as i64 + k * dy);
                if u < 0 || v < 0 || u >= a.width as i64 || v >= a.height as i64 {
                    return None;
                }
                let now = a.at(u as usize, v as usize) as f64;
                if now < level {
                    return Some(step * ((k - 1) as f64 + (last - level) / (last - now).max(1e-12)));
                }
                last = now;
            }
            Some(far as f64)
        })
    };
    let (flat, sides) = (reach(0.85), reach(0.5));
    let mut seen: Vec<f64> = sides.iter().flatten().copied().collect();
    let steep = flat.iter().zip(&sides).filter(|(f, s)| f.zip(**s).is_some_and(|(f, s)| f > 0.6 * s)).count();
    if seen.len() < 4 || 4 * steep < 3 * seen.len() {
        return None;
    }
    seen.sort_by(f64::total_cmp);
    let half = 0.5 * (seen[0] + seen[seen.len() / 2]);
    // Un côté peut traverser une voisine, saturée elle aussi. Deux côtés opposés : un trait, une galaxie ou un anneau
    let long = |s: Option<f64>| s.is_some_and(|s| s >= (far as f64).min(1.7 * seen[0]));
    if half <= 1.5 * usual || (0..4).any(|k| long(sides[k]) && long(sides[k + 4])) {
        return None;
    }
    let around = half.ceil() as usize;
    let brighter = (y.saturating_sub(around)..=(y + around).min(a.height - 1)).any(|v| {
        a.row(v)[x.saturating_sub(around)..=(x + around).min(a.width - 1)].iter().any(|w| *w as f64 - ground > 1.2 * top)
    });
    (!brighter && glows(a, x, y, half, usual, ground, top)).then_some(half)
}

/// Centres des disques qui remplissent des plateaux, du plus grand au plus petit : deux étoiles saturées qui se
/// touchent en donnent deux. `flat` : non nul sur les plateaux.
fn discs(mut flat: Plane<u16>) -> Vec<(usize, usize)> {
    if flat.data.iter().all(|v| *v == 0) {
        return Vec::new();
    }
    // Distance au bord, en tiers de pixel : un aller, un retour
    let (w, h) = (flat.width as i64, flat.height as i64);
    let steps = [(-1i64, -1i64, 4u16), (0, -1, 3), (1, -1, 4), (-1, 0, 3)];
    for back in [false, true] {
        for k in 0..w * h {
            let k = if back { w * h - 1 - k } else { k };
            let (x, y) = (k % w, k / w);
            let near = steps.iter().map(|&(dx, dy, far)| {
                let (u, v) = if back { (x - dx, y - dy) } else { (x + dx, y + dy) };
                let inside = u >= 0 && v >= 0 && u < w && v < h;
                far + if inside { flat.at(u as usize, v as usize).min(u16::MAX - 4) } else { 0 }
            }).min().unwrap_or(0);
            let now = flat.at(x as usize, y as usize);
            flat.set(x as usize, y as usize, now.min(near));
        }
    }
    let mut out = Vec::new();
    while out.len() < 50 {
        let (k, most) = flat.data.iter().enumerate().fold((0, 0), |best, (k, v)| if *v > best.1 { (k, *v) } else { best });
        if most == 0 {
            break;
        }
        let (x, y) = (k as i64 % w, k as i64 / w);
        out.push((x as usize, y as usize));
        // Ce disque et son bord
        let reach = 1.3 * most as f64 / 3.0 + 3.0;
        let around = reach.ceil() as i64;
        for v in (y - around).max(0)..(y + around + 1).min(h) {
            for u in (x - around).max(0)..(x + around + 1).min(w) {
                if math::hypot((u - x) as f64, (v - y) as f64) <= reach {
                    flat.set(u as usize, v as usize, 0);
                }
            }
        }
    }
    out
}

/// Étoiles qui se touchent, détectées comme un seul gros objet : une par pointe.
fn untangle(a: &Plane, s: &Found, scale: &Scale, map: &Plane, most: f64) -> Vec<Found> {
    let reach = (2.0 * s.a + 3.0).min(100.0);
    let start = |c: f64| (c - reach).max(2.0) as usize;
    let end = |c: f64, n: usize| ((c + reach).max(0.0) as usize).min(n.saturating_sub(3));
    let mut out = Vec::new();
    let (left, high) = (start(s.x), start(s.y));
    // Distance au bord des plateaux ; zéro ailleurs
    let mut flat = Plane::<u16>::new((end(s.x, a.width) + 1).saturating_sub(left).max(1), (end(s.y, a.height) + 1).saturating_sub(high).max(1));
    for y in start(s.y)..=end(s.y, a.height) {
        for x in start(s.x)..=end(s.x, a.width) {
            let top = a.at(x, y);
            let light = top as f64 - scale.sky;
            let flat_here = light > 0.2 * most && (y - 2..=y + 2).all(|v| (x - 2..=x + 2).all(|u| (a.at(u, v) as f64 - scale.sky - light).abs() < 0.15 * light));
            if flat_here {
                flat.set(x - left, y - high, u16::MAX);
                continue;
            }
            let summit = (y - 2..=y + 2).all(|v| (x - 2..=x + 2).all(|u| {
                if (v, u) < (y, x) { a.at(u, v) < top } else { a.at(u, v) <= top }
            }));
            if !summit || math::hypot(x as f64 - s.x, y as f64 - s.y) > reach {
                continue;
            }
            if let Some(peak) = pointed(a, x, y, scale.usual, local(map, x as f64, y as f64)) {
                let (x, y, size) = (x as f64, y as f64, scale.usual);
                out.push(Found { x, y, peak, a: size, b: size / scale.long, flux: peak / scale.ratio, flag: 0.0 });
            }
        }
    }
    out.extend(discs(flat).into_iter().filter_map(|(x, y)| {
        let (x, y) = (x + left, y + high);
        let peak = a.at(x, y) as f64;
        let size = 2.0 * plateau(a, x, y, scale.usual, most)?; // le halo compris
        Some(Found { x: x as f64, y: y as f64, peak, a: size, b: size, flux: 6.0 * peak * size * size, flag: 0.0 })
    }));
    out
}

/// Vrai si une étoile est posée sur un disque de matière : une petite nébuleuse planétaire, si vive soit-elle. Bien
/// au-delà de la pointe, il reste de la lumière de tous les côtés, alors qu'une étoile seule n'en a presque plus :
/// moins de 4 % pour 98 % des étoiles larges de quinze champs, contre 10 à 47 % ici. Sans pointe nette, une étoile
/// saturée s'étale davantage : on regarde plus loin.
fn on_disc(a: &Plane, s: &Found, usual: f64, most: f64, map: &Plane) -> bool {
    if s.a <= 2.3 * usual || s.a >= WIDEST * usual {
        return false;
    }
    // Le sommet, qui n'est pas toujours au centre
    let reach = s.a.ceil() as i64;
    let (cx, cy) = (s.x.round_ties_even() as i64, s.y.round_ties_even() as i64);
    let (mut x, mut y, mut top) = (0, 0, f32::MIN);
    for v in (cy - reach).max(0)..(cy + reach + 1).min(a.height as i64) {
        for u in (cx - reach).max(0)..(cx + reach + 1).min(a.width as i64) {
            if a.at(u as usize, v as usize) > top {
                (x, y, top) = (u as usize, v as usize, a.at(u as usize, v as usize));
            }
        }
    }
    let sharp = pointed(a, x, y, usual, 0.0).is_some();
    // Trop peu vive pour être saturée, une étoile a toujours une pointe : dix exceptions sur 1373 objets larges
    if !sharp && s.peak < LEVEL * most && s.peak > 100.0 * local(map, s.x, s.y) {
        return true;
    }
    // Peu vive, l'étoile part seule : son trou est bien plus petit que ce qu'il y a derrière
    if s.a <= 3.0 * usual || sharp && s.peak < 500.0 * local(map, s.x, s.y) {
        return false;
    }
    let far = WIDEST * usual;
    let reach = (far + 2.0 * usual).ceil() as usize;
    if x < reach || y < reach || x + reach >= a.width || y + reach >= a.height {
        return false;
    }
    // Une ou plusieurs étoiles saturées : leur plateau le prouve
    let (left, high, size) = (x - reach, y - reach, 2 * reach + 1);
    let flat = Plane::from_fn(size, size, |u, v| if a.at(left + u, high + v) >= 0.95 * top { u16::MAX } else { 0 });
    if discs(flat).into_iter().take(4).any(|(u, v)| plateau(a, left + u, high + v, usual, most).is_some()) {
        return false;
    }
    let mut rings = [Vec::new(), Vec::new(), Vec::new()];
    for v in y - reach..=y + reach {
        for u in x - reach..=x + reach {
            let away = math::hypot(u as f64 - x as f64, v as f64 - y as f64);
            if let Some(ring) = [4.0 * usual, 8.0 * usual, far].iter().position(|r| away >= *r && away < r + 2.0 * usual) {
                rings[ring].push(a.at(u, v));
            }
        }
    }
    // Le quart le plus sombre : entre les étoiles d'un amas, il fait noir
    let [near, wide, far] = rings.map(|mut v| percentile_mut(&mut v, 25.0));
    let part = |light: f64| (light - far) / (top as f64 - far);
    if sharp { part(near) > 0.05 } else { part(near) > 0.4 || part(wide) > 0.1 }
}

/// Le catalogue compte des noyaux de galaxies pour des étoiles. On les reconnaît au milieu d'un gros objet gardé,
/// bien plus vifs que leur magnitude ne le dit.
fn hearts(a: &Plane, kept: &[Found], known: &[[f64; 3]], tree: &Tree, scale: &Scale, map: &Plane) -> Vec<Point> {
    kept.iter().filter(|s| s.a > 5.0 * scale.usual).flat_map(|s| {
        tree.near([s.x, s.y], usize::MAX, (0.3 * s.a).clamp(3.0, 15.0)).into_iter().map(|(_, k)| known[k]).filter(|&[x, y, mag]| {
            let flux = math::pow(10.0, -0.4 * (mag - scale.zero));
            flux < 0.05 * s.flux && glimpse(a, map, x, y, false).is_some_and(|seen| seen > 2.5 * scale.ratio * flux)
                && heart(a, x, y, scale.usual)
        }).map(|[x, y, _]| [x, y]).collect::<Vec<_>>()
    }).collect()
}

/// Étoiles du catalogue que la détection a manquées, mais qui se voient.
fn hidden(a: &Plane, known: &[[f64; 3]], used: &[Point], noise: &Plane, zero: f64, ratio: f64, usual: f64) -> Vec<Spot> {
    let tree = Tree::new(used);
    known.par_iter().filter_map(|&[kx, ky, mag]| {
        let peak = ratio * math::pow(10.0, -0.4 * (mag - zero));
        if peak <= 5.0 * local(noise, kx.round_ties_even(), ky.round_ties_even()) || tree.nearest([kx, ky], 2.5).is_some() {
            return None;
        }
        glimpse(a, noise, kx, ky, false).map(|seen| Spot { x: kx, y: ky, peak: peak.min(seen), mag, size: usual })
    }).collect()
}

/// Ce que l'image apprend de ses étoiles : magnitude d'un flux de 1, éclat par flux, forme usuelle.
#[derive(Clone, Copy)]
struct Scale {
    zero: f64,
    ratio: f64,
    usual: f64,
    long: f64,
    /// Voir `usual_look`
    look: (f64, f64),
    /// Fond de l'image entière
    sky: f64,
}

/// Taille d'une étoile à retirer de `a`. Au-delà de trois fois la taille usuelle, il faut qu'elle soit saturée :
/// sinon, c'est une étoile posée sur un gros morceau de matière.
fn star_size(a: &Plane, s: &Found, usual: f64, most: f64) -> f64 {
    let cell = |v: f64, n: usize| (v.round_ties_even().max(0.0) as usize).min(n - 1);
    let plain = s.a.min(3.0 * usual);
    if s.a <= plain {
        return plain;
    }
    plateau(a, cell(s.x, a.width), cell(s.y, a.height), usual, most).map_or(plain, |half| s.a.min(4.0 * half).max(plain))
}

/// Vrai si cette détection, sans étoile du catalogue à sa place, est quand même une étoile.
///
/// `guess` : magnitude d'après l'éclat ; `usual` et `long` : taille et allongement des étoiles d'ici.
fn unlisted(s: &Found, guess: f64, known: &[[f64; 3]], tree: &Tree, (usual, long): (f64, f64), noise: f64, noise0: f64) -> bool {
    let stretch = s.a / s.b.max(0.3);
    // Plus faible que le catalogue. Deux magnitudes de marge : une étoile rouge y paraît plus faible
    let beyond = guess > DEPTH - 2.0;
    let star = if noise < 1.6 * noise0 {
        // Sur le ciel calme, rien à abîmer : la forme suffit. Il manque aussi quelques étoiles vives au
        // catalogue. Une galaxie, plus étalée qu'une étoile, reste.
        (stretch < 2.0 * long && s.a < if beyond { 2.0 } else { 1.5 } * usual)
            || (guess < 13.0 && stretch < 3.0 && s.a < 5.0 * usual) // petit amas, étoile double
    } else {
        // Dans une nébuleuse, il faut être très faible, ou bien plus vif que la matière autour
        s.a < 1.5 * usual && stretch < 1.5 * long && (beyond || s.peak > 30.0 * noise)
    };
    // Étoiles serrées : le centre mesuré tombe entre elles, mais elles expliquent la lumière reçue
    star || tree.near([s.x, s.y], usize::MAX, 2.5 + 1.5 * s.a.min(5.0 * usual)).iter()
        .map(|(_, k)| math::pow(10.0, -0.4 * (known[*k][2] - guess))).sum::<f64>() > 0.3
}

/// Avis sur une détection.
#[derive(Clone, Copy)]
struct Verdict {
    /// Magnitude, si c'est une étoile
    mag: Option<f64>,
    /// Une étoile du catalogue, et rien d'autre : l'avis des autres filtres n'y change rien
    sure: bool,
}

/// Ce qu'une image dit de ses étoiles, avant d'en retirer une seule.
///
/// Dans l'ordre : `Survey::new` pour chaque filtre, `gather`, `Survey::probe` pour chaque filtre, `agree`, `Survey::measure` pour chaque filtre, `widen`, puis
/// `remove_stars`. `known` : x, y et magnitude des étoiles du champ (`skymap::locate`), ou rien.
pub struct Survey {
    /// D'après le catalogue ; sinon, d'après la forme
    listed: bool,
    found: Vec<Found>,
    verdicts: Vec<Verdict>,
    /// Ce que cette image ou une autre garde : à protéger dans toutes
    kept: Vec<Found>,
    /// De même, les noyaux de galaxies que le catalogue prend pour des étoiles
    hearts: Vec<Point>,
    /// Objets de tous les filtres, les mêmes pour tous, puis leur lumière et leur largeur dans celui-ci
    places: Arc<Vec<Point>>,
    lights: Vec<(f32, f32)>,
    /// Étoiles qu'une autre image a détectées, et pas celle-ci : x, y et magnitude
    missed: Vec<[f64; 3]>,
    /// Étoiles à retirer au premier passage, et rayon à remplir autour de chacune
    spots: Vec<Spot>,
    radius: Vec<i64>,
    /// Étoiles géantes : x, y et rayon
    huge: Vec<(f64, f64, i64)>,
    /// Éclat d'une étoile selon la distance à son centre
    shape: Vec<f64>,
    noise: f64,
    map: Plane,
    scale: Scale,
}

impl Survey {
    /// Sans catalogue, ou si trop peu de ses étoiles se voient dans `a`, la forme décide. None : aucune étoile.
    pub fn new(a: &Plane, known: &[[f64; 3]]) -> Option<Survey> {
        let noise = pixel_noise(a);
        let map = noise_map(a, noise);
        let (mut found, _) = catalogue(a, 5.0);
        if found.is_empty() {
            return None;
        }
        let look = usual_look(&found);
        let places: Vec<Point> = known.iter().map(|k| [k[0], k[1]]).collect();
        let tree = Tree::new(&places);
        let most = brightest(&found);
        let mut clear: Vec<(&Found, f64)> = found.iter()
            .filter(|s| s.a < 5.0 && s.peak > 20.0 * noise && s.peak < 0.5 * most)
            .filter_map(|s| Some((s, tree.nearest([s.x, s.y], 2.5).map(|(_, k)| known[k][2])?))).collect();
        let listed = clear.len() >= 5;
        if !listed {
            // Les magnitudes ne servent alors qu'à comparer les étoiles d'ici entre elles
            let guess = |s: &Found| -2.5 * math::log10(s.flux.max(1e-12));
            let stars = || found.iter().filter(|s| is_star(s, look));
            clear = stars().filter(|s| s.peak > 20.0 * noise && s.peak < 0.5 * most).map(|s| (s, guess(s))).collect();
            if clear.len() < 5 {
                clear = stars().map(|s| (s, guess(s))).collect();
            }
        }
        if clear.is_empty() {
            return None;
        }
        let middle = |f: &dyn Fn(&Found, f64) -> f64| median64(&clear.iter().map(|(s, m)| f(s, *m)).collect::<Vec<_>>());
        let scale = Scale {
            zero: middle(&|s, m| m + 2.5 * math::log10(s.flux.max(1e-12))),
            ratio: middle(&|s, _| s.peak / s.flux.max(1e-12)),
            usual: middle(&|s, _| s.a),
            long: middle(&|s, _| s.a / s.b.max(0.3)),
            look,
            sky: median(&a.every(0, 9, 0, 9).data),
        };
        let mut verdicts = judge(&found, listed.then_some((known, &tree)), &scale, &map, noise);
        // Une petite nébuleuse vive reste entière, avec son étoile centrale. Le catalogue la compte pour une étoile
        let discs: Vec<bool> = found.par_iter().map(|s| on_disc(a, s, scale.usual, most, &map)).collect();
        let mut centres = Vec::new();
        for ((s, v), _) in found.iter().zip(&mut verdicts).zip(&discs).filter(|(_, d)| **d) {
            *v = Verdict { mag: None, sure: false };
            // Une étoile bien plus faible que la nébuleuse n'est que posée dessus : elle part, elle seule
            centres.extend(tree.near([s.x, s.y], usize::MAX, (0.5 * s.a).clamp(SAME, 20.0)).into_iter()
                .filter(|(_, k)| math::pow(10.0, -0.4 * (known[*k][2] - scale.zero)) > 0.05 * s.flux).map(|(_, k)| places[k]));
        }
        if !listed {
            let stars: Vec<Point> = found.iter().zip(&verdicts).filter(|(_, v)| v.mag.is_some()).map(|(s, _)| [s.x, s.y]).collect();
            let seen = Tree::new(&stars);
            let tangled: Vec<Vec<Found>> = found.par_iter().zip(&verdicts)
                .zip(&discs).map(|((s, v), disc)| if v.mag.is_some() || *disc { Vec::new() } else { untangle(a, s, &scale, &map, most) }).collect();
            // Le sommet du paquet est une étoile : il n'y a rien d'autre à garder
            let whole: Vec<bool> = tangled.iter().zip(&found).map(|(some, s)| !some.iter().any(|t| t.peak > 0.7 * s.peak)).collect();
            let (mut one, mut two) = (whole.iter(), whole.iter());
            verdicts.retain(|_| *one.next().unwrap());
            found.retain(|_| *two.next().unwrap());
            for s in tangled.into_iter().flatten().filter(|s| seen.nearest([s.x, s.y], 2.5).is_none()) {
                verdicts.push(Verdict { mag: Some(scale.zero - 2.5 * math::log10(s.flux.max(1e-12))), sure: false });
                found.push(s);
            }
        }
        let kept: Vec<Found> = found.iter().zip(&verdicts).filter(|(_, v)| v.mag.is_none()).map(|(s, _)| *s).collect();
        let mut hearts = if listed { hearts(a, &kept, known, &tree, &scale, &map) } else { Vec::new() };
        hearts.extend(centres);
        Some(Survey {
            listed, hearts, found, verdicts, kept, places: Arc::default(), lights: Vec::new(), missed: Vec::new(), spots: Vec::new(), radius: Vec::new(), huge: Vec::new(),
            shape: Vec::new(), noise, map, scale,
        })
    }

    /// Mesure dans `a` les objets de tous les filtres.
    pub fn probe(&mut self, a: &Plane) {
        let usual = self.scale.usual;
        self.lights = self.places.par_iter().map(|p| probe(a, p[0], p[1], usual).unwrap_or((f32::NAN, 0.0))).collect();
    }

    /// Choisit les étoiles à retirer de `a` et mesure jusqu'où va la lumière de chacune.
    pub fn measure(&mut self, a: &Plane, known: &[[f64; 3]]) {
        let Survey { found, verdicts, map, noise, .. } = &*self;
        let (noise, Scale { zero, ratio, usual, .. }) = (*noise, self.scale);
        let most = brightest(found);
        let places: Vec<Point> = known.iter().map(|k| [k[0], k[1]]).collect();
        let tree = Tree::new(&places);
        let mut spots: Vec<Spot> = found.iter().zip(verdicts)
            .filter_map(|(s, v)| Some(Spot { x: s.x, y: s.y, peak: s.peak, mag: v.mag?, size: if self.listed { s.a.min(3.0 * usual) } else { star_size(a, s, usual, most) } })).collect();
        let huge: Vec<(f64, f64, i64)> = giants(a, found, &look_like_stars(found), usual, self.scale.sky).iter()
            .filter(|s| !self.listed || tree.near([s.x, s.y], usize::MAX, s.a).iter().any(|(_, k)| known[*k][2] < DEPTH - 6.0))
            .map(|s| (s.x, s.y, giant_reach(a, s))).collect();
        // Même posée sur un morceau de nébuleuse que l'on garde, une étoile connue part, elle seule
        let used: Vec<Point> = spots.iter().map(|s| [s.x, s.y]).chain(self.hearts.iter().copied()).collect();
        if self.listed {
            spots.extend(hidden(a, known, &used, map, zero, ratio, usual));
        }
        spots.extend(self.missed.iter().filter_map(|&[x, y, mag]| {
            glimpse(a, map, x, y, true).map(|peak| Spot { x, y, peak, mag, size: usual })
        }));
        if spots.is_empty() {
            self.huge = huge;
            return;
        }
        let sky = background(a, 64);
        let stars: Vec<Found> = spots.iter().map(|s| Found { x: s.x, y: s.y, peak: s.peak, a: s.size, b: s.size, flux: 0.0, flag: 0.0 }).collect();
        let shape = profile(a, &sky, &stars, noise);
        let grain: Vec<f64> = spots.iter().map(|s| local(map, s.x, s.y)).collect();
        let mut radius = fading(&spots, &grain, &shape);
        let mut bright = argsort_down(&spots.iter().map(|s| s.peak).collect::<Vec<_>>());
        bright.truncate(400);
        bright.retain(|&i| spots[i].peak > 150.0 * grain[i]);
        let stars: Vec<[f64; 3]> = bright.iter().map(|&i| [spots[i].x, spots[i].y, spots[i].peak]).collect();
        let halo = halos(a, &sky, &stars, &huge, noise);
        let calm: Vec<bool> = bright.iter().map(|&i| grain[i] < 1.6 * noise).collect();
        // La lueur d'une nébuleuse passe pour celle de l'étoile. La magnitude dit alors jusqu'où va vraiment le
        // halo : comme pour les étoiles pareilles sur le ciel calme.
        let most: Vec<i64> = bright.iter().enumerate().map(|(n, &i)| {
            let same: Vec<f64> = (0..bright.len()).filter(|&k| calm[k] && (spots[bright[k]].mag - spots[i].mag).abs() < 1.0)
                .map(|k| halo[k] as f64).collect();
            match (same.len() >= 3, calm[n]) {
                (true, calm) => (median64(&same) * if calm { 1.25 } else { 1.0 }) as i64,
                (false, true) => halo[n],
                (false, false) => 0,
            }
        }).collect();
        let wide: Vec<usize> = (0..bright.len()).filter(|&n| halo[n] > most[n]).collect();
        for (n, &i) in bright.iter().enumerate() {
            // Sans catalogue, un amas serré part avec sa lueur, que plusieurs étoiles vives se partagent. Au cœur
            // d'une galaxie, il n'y en a qu'une ou deux.
            let crowd = !self.listed && wide.iter().filter(|&&k| {
                let other = &spots[bright[k]];
                math::hypot(other.x - spots[i].x, other.y - spots[i].y) < halo[n] as f64
            }).count() > 5;
            // Posée sur un petit objet que l'on garde, sa lueur passe pour le halo de l'étoile
            let on_top = self.kept.iter().any(|k| {
                k.a > 3.0 * usual && k.a < WIDEST * usual && math::hypot(k.x - spots[i].x, k.y - spots[i].y) < 2.0 * k.a
            });
            if !on_top {
                radius[i] = radius[i].max(if crowd { halo[n] } else { halo[n].min(most[n]) });
            }
        }
        (self.spots, self.radius, self.huge, self.shape) = (spots, radius, huge, shape);
    }
}

/// Rayon où chaque étoile disparaît sous le bruit (`grain`, celui de sa région).
fn fading(spots: &[Spot], grain: &[f64], shape: &[f64]) -> Vec<i64> {
    spots.iter().zip(grain).map(|(s, noise)| {
        let need = 0.35 * noise / s.peak.max(1e-9);
        let far = shape.partition_point(|v| *v > need) as f64 + 1.0;
        far.max((2.2 * s.size).ceil()).clamp(2.0, 80.0) as i64
    }).collect()
}

/// `known` : étoiles du catalogue et leur arbre. Sans elles, la forme décide.
fn judge(found: &[Found], known: Option<(&[[f64; 3]], &Tree)>, scale: &Scale, map: &Plane, noise: f64) -> Vec<Verdict> {
    let Scale { zero, usual, long, look, .. } = *scale;
    found.par_iter().map(|s| {
        let guess = zero - 2.5 * math::log10(s.flux.max(1e-12));
        let Some((known, tree)) = known else {
            return Verdict { mag: is_star(s, look).then_some(guess), sure: false };
        };
        // Une grosse étoile saturée a un centre peu précis : on cherche plus loin. Mais un morceau de
        // nébuleuse contient aussi des étoiles : elles doivent expliquer sa lumière.
        let listed = if s.a > 3.0 * usual {
            let near: Vec<f64> = tree.near([s.x, s.y], usize::MAX, s.a.clamp(2.5, 20.0)).iter().map(|(_, k)| known[*k][2]).collect();
            let light: f64 = near.iter().map(|m| math::pow(10.0, -0.4 * (m - zero)) / s.flux.max(1e-12)).sum();
            near.into_iter().min_by(f64::total_cmp).filter(|_| light > 0.3)
        } else {
            tree.nearest([s.x, s.y], 2.5).map(|(_, k)| known[k][2])
        };
        let looks = || s.a < 40.0 && unlisted(s, guess, known, tree, (usual, long), local(map, s.x, s.y), noise);
        Verdict { mag: listed.or_else(|| looks().then_some(guess)), sure: listed.is_some() }
    }).collect()
}

const SAME: f64 = 3.0; // écart entre deux filtres pour un même objet, en pixels

/// Distance au centre d'un gros objet gardé où rien n'est une étoile, sauf une pointe déjà reconnue. Contre une bande
/// de poussière, le centre d'une galaxie bouge de quelques pixels d'un filtre à l'autre.
fn heartland(s: &Found, usual: f64) -> f64 {
    if s.a > 3.0 * usual { (0.3 * s.a).clamp(SAME, 10.0) } else { SAME }
}

/// Lumière d'un point au-dessus de son entourage, et rayon où elle tombe de moitié.
fn probe(a: &Plane, x: f64, y: f64, usual: f64) -> Option<(f32, f32)> {
    let reach = (6.0 * usual).ceil().max(6.0) as usize;
    let (x, y) = (x.round_ties_even(), y.round_ties_even());
    let edge = reach as f64;
    if !(x >= edge && y >= edge && x + edge < a.width as f64 && y + edge < a.height as f64) {
        return None;
    }
    let (x, y) = (x as usize, y as usize);
    let top = (y - 1..=y + 1).map(|v| a.row(v)[x - 1..=x + 1].iter().sum::<f32>()).sum::<f32>() / 9.0;
    let mut ring = Vec::new();
    for v in y - reach..=y + reach {
        for u in x - reach..=x + reach {
            let away = math::hypot(u as f64 - x as f64, v as f64 - y as f64);
            if away >= 4.0 * usual && away < reach as f64 {
                ring.push(a.at(u, v));
            }
        }
    }
    let ground = percentile_mut(&mut ring, 30.0) as f32;
    let light = top - ground;
    let half = (y - reach..=y + reach).map(|v| a.row(v)[x - reach..=x + reach].iter().filter(|w| **w - ground > 0.5 * light).count()).sum::<usize>();
    Some((light, (half as f64 / std::f64::consts::PI).sqrt() as f32))
}

/// Rassemble les objets de tous les filtres, pour que chacun les mesure.
pub fn gather(surveys: &mut [Survey]) {
    let mut places: Vec<Point> = Vec::new();
    for s in surveys.iter() {
        let new: Vec<Point> = {
            let tree = Tree::new(&places);
            s.found.iter().map(|f| [f.x, f.y]).filter(|p| tree.nearest(*p, 1.5).is_none()).collect()
        };
        places.extend(new);
    }
    let places = Arc::new(places);
    surveys.iter_mut().for_each(|s| s.places = places.clone());
}

/// Objets d'une seule couleur, parmi ceux de `gather` : des nœuds de nébuleuse, pas des étoiles.
///
/// Une étoile brille dans tous les filtres, à peu près dans les proportions des autres étoiles. Un nœud ne brille que
/// dans quelques raies : vif en hydrogène, il peut manquer en oxygène. Un pixel chaud ou un rayon cosmique n'est, lui
/// aussi, que dans un filtre, mais il n'est pas plus large qu'une étoile.
fn knots(surveys: &[Survey]) -> Vec<bool> {
    let count = surveys.first().map_or(0, |s| s.places.len());
    let none = vec![false; count];
    if surveys.len() < 2 || surveys.iter().any(|s| s.lights.len() != count) {
        return none;
    }
    // Des étoiles ordinaires, vues par tous les filtres, donnent les proportions usuelles
    let places = &surveys[0].places;
    let mut plain = vec![false; count];
    let tree = Tree::new(places);
    let tops: Vec<f64> = surveys.iter().map(|s| LEVEL * brightest(&s.found)).collect();
    for (s, &top) in surveys.iter().zip(&tops) {
        for (f, v) in s.found.iter().zip(&s.verdicts) {
            if v.mag.is_some() && f.a < 1.3 * s.scale.usual && f.peak < top && f.peak > 20.0 * local(&s.map, f.x, f.y) {
                if let Some((_, k)) = tree.nearest([f.x, f.y], 1.5) {
                    plain[k] = true;
                }
            }
        }
    }
    let grain = |s: &Survey, k: usize| local(&s.map, places[k][0], places[k][1]);
    let mut stars: Vec<usize> = (0..count).filter(|&k| plain[k] && surveys.iter().all(|s| s.lights[k].0 as f64 > 3.0 * grain(s, k))).collect();
    if stars.len() < 100 {
        return none;
    }
    let first: Vec<f64> = stars.iter().map(|&k| surveys[0].lights[k].0 as f64).collect();
    let scale: Vec<f64> = surveys.iter().map(|s| median64(&stars.iter().zip(&first).map(|(&k, f)| s.lights[k].0 as f64 / f).collect::<Vec<_>>())).collect();
    let wide: Vec<f64> = surveys.iter().map(|s| median64(&stars.iter().map(|&k| s.lights[k].1 as f64).collect::<Vec<_>>())).collect();
    // Part du filtre le plus faible, là où une étoile de cet éclat se verrait bien ; et le filtre le plus fort
    let weakest = |k: usize| -> Option<(f64, usize)> {
        // Peut-être saturé : coupé au même plafond partout, un objet n'a plus les proportions de sa couleur
        if surveys.iter().zip(&tops).any(|(s, top)| s.lights[k].0 as f64 > *top) {
            return None;
        }
        let light: Vec<f64> = surveys.iter().zip(&scale).map(|(s, c)| s.lights[k].0 as f64 / c).collect();
        let best = (0..light.len()).filter(|&n| light[n].is_finite()).max_by(|a, b| light[*a].total_cmp(&light[*b]))?;
        let least = (0..light.len()).filter(|&n| light[n].is_finite() && light[best] * scale[n] > 8.0 * grain(&surveys[n], k))
            .map(|n| light[n].max(0.0) / light[best]).fold(f64::INFINITY, f64::min);
        (surveys[best].lights[k].0 as f64 > 8.0 * grain(&surveys[best], k)).then_some((least, best))
    };
    stars.retain(|&k| weakest(k).is_some());
    let mut parts: Vec<f64> = stars.iter().filter_map(|&k| weakest(k)).map(|w| w.0).collect();
    if parts.is_empty() {
        return none;
    }
    parts.sort_by(f64::total_cmp);
    // Sous cette part, presque aucune étoile de cette image, même très rouge ou très bleue
    let limit = (0.8 * parts[parts.len() / 200]).min(0.2);
    (0..count).into_par_iter().map(|k| weakest(k).is_some_and(|(part, best)| part < limit && surveys[best].lights[k].1 as f64 > 1.4 * wide[best])).collect()
}

/// Accorde les images superposées d'un projet : un même objet part de toutes, ou reste dans toutes.
///
/// Une petite galaxie retirée en bleu et en rouge mais pas en vert deviendrait verte. L'image où l'objet
/// se détache le mieux décide pour les autres. Un avis d'après la forme ne change rien à ceux du catalogue.
pub fn agree(surveys: &mut [Survey]) {
    let clarity = |s: &Survey, i: usize| s.found[i].peak / local(&s.map, s.found[i].x, s.found[i].y);
    let mut order: Vec<(f64, usize, usize)> = surveys.iter().enumerate()
        .flat_map(|(n, s)| (0..s.found.len()).map(move |i| (clarity(s, i), n, i))).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let places: Vec<Vec<Point>> = surveys.iter().map(|s| s.found.iter().map(|s| [s.x, s.y]).collect()).collect();
    let trees: Vec<Tree> = places.iter().map(|p| Tree::new(p)).collect();
    let mut done: Vec<Vec<bool>> = surveys.iter().map(|s| vec![false; s.found.len()]).collect();
    let listed: Vec<bool> = surveys.iter().map(|s| s.listed).collect();
    let knots = knots(surveys);
    let all = surveys.first().map(|s| s.places.clone()).unwrap_or_default();
    let objects = Tree::new(&all);
    let mut kept = Vec::new();
    for (_, n, i) in order {
        if std::mem::replace(&mut done[n][i], true) {
            continue;
        }
        let (own, mut verdict) = (surveys[n].found[i], surveys[n].verdicts[i]);
        // Un filtre plus net voit ici le milieu d'un gros objet, sans pointe : ce n'est pas une étoile
        let inside = |m: usize| trees[m].near([own.x, own.y], usize::MAX, 10.0).into_iter().any(|(far, k)| {
            done[m][k] && surveys[m].verdicts[k].mag.is_none() && far <= heartland(&surveys[m].found[k], surveys[m].scale.usual)
        });
        if !verdict.sure && verdict.mag.is_some() && ((0..surveys.len()).any(|m| m != n && listed[m] == listed[n] && inside(m))
            || objects.nearest([own.x, own.y], 1.5).is_some_and(|(_, k)| knots[k])) {
            verdict.mag = None;
            surveys[n].verdicts[i] = verdict;
        }
        let mut same = Vec::new();
        for (m, tree) in trees.iter().enumerate().filter(|(m, _)| *m != n && listed[*m] == listed[n]) {
            match (tree.nearest([own.x, own.y], SAME), verdict.mag) {
                (Some((_, k)), _) if !done[m][k] => same.push((m, k)),
                (None, Some(mag)) => surveys[m].missed.push([own.x, own.y, mag]),
                _ => {}
            }
        }
        for (m, k) in same {
            done[m][k] = true;
            surveys[m].verdicts[k] = verdict;
        }
        if verdict.mag.is_none() {
            kept.push((listed[n], own));
        }
    }
    let hearts: Vec<Point> = surveys.iter().flat_map(|s| s.hearts.iter().copied()).collect();
    for s in surveys {
        s.hearts.clone_from(&hearts);
        // À sa place dans le filtre le plus net, et à celle d'ici
        let own = s.found.iter().zip(&s.verdicts).filter(|(_, v)| v.mag.is_none()).map(|(s, _)| *s);
        s.kept = kept.iter().filter(|(listed, _)| *listed == s.listed).map(|(_, own)| *own).chain(own).collect();
    }
}

/// Donne à chaque étoile le même rayon dans tous les filtres.
///
/// Sinon, un petit objet posé sur le bord ne partirait que des filtres au grand rayon, et changerait de couleur.
/// Le plus grand sur le ciel calme, où il n'y a rien à perdre. Dans une nébuleuse, celui du milieu : la matière
/// passe parfois pour un halo.
pub fn widen(surveys: &mut [Survey]) {
    let places: Vec<Vec<Point>> = surveys.iter().map(|s| s.spots.iter().map(|s| [s.x, s.y]).collect()).collect();
    let trees: Vec<Tree> = places.iter().map(|p| Tree::new(p)).collect();
    let calm = |x: f64, y: f64| 2 * surveys.iter().filter(|s| local(&s.map, x, y) < 1.6 * s.noise).count() >= surveys.len();
    let common: Vec<Vec<i64>> = places.iter().map(|own| own.iter().map(|p| {
        let mut all: Vec<i64> = trees.iter().zip(surveys.iter())
            .filter_map(|(t, s)| t.nearest(*p, SAME).map(|(_, k)| s.radius[k])).collect();
        all.sort_unstable();
        all[if calm(p[0], p[1]) { all.len() - 1 } else { all.len() / 2 }]
    }).collect()).collect();
    let huge: Vec<(f64, f64, i64)> = surveys.iter().flat_map(|s| &s.huge).map(|&(x, y, _)| {
        // Zéro là où ce n'est pas une géante : elle y a déjà son trou d'étoile
        let mut all: Vec<i64> = surveys.iter().map(|s| {
            s.huge.iter().filter(|h| math::hypot(h.0 - x, h.1 - y) < 10.0).map(|h| h.2).max().unwrap_or(0)
        }).collect();
        all.sort_unstable();
        (x, y, all[if calm(x, y) { all.len() - 1 } else { (all.len() - 1) / 2 }])
    }).filter(|h| h.2 > 0).collect();
    for (s, common) in surveys.iter_mut().zip(common) {
        s.radius = common;
        s.huge.clone_from(&huge);
    }
}

/// Retire de `a` les étoiles que dit `survey`, une fois les filtres d'accord.
///
/// Avec un catalogue, un point d'une nébuleuse assez brillant pour y être, mais qui n'y est pas, est un morceau de
/// matière : il reste. Voir `unlisted` pour les autres. `name` choisit le grain : il doit différer d'un filtre et
/// d'une couleur à l'autre.
pub fn remove_stars(a: &Plane, name: &str, known: &[[f64; 3]], survey: &Survey, report: Report) -> Result<Plane> {
    let (w, h) = (a.width, a.height);
    let Survey { kept, noise, map, scale, .. } = survey;
    let (noise, Scale { zero, usual, .. }) = (*noise, *scale);
    let mut seed = seed_of(name);
    let places: Vec<Point> = known.iter().map(|k| [k[0], k[1]]).collect();
    let tree = Tree::new(&places);
    let before: Vec<Point> = kept.iter().map(|s| [s.x, s.y]).collect();
    let old = Tree::new(&before);
    let mut result: Option<Plane> = None;
    // Les trous remplis au premier passage, avec leur bord
    let mut edge = Plane::<u8>::new(0, 0);
    for turn in 0..2 {
        let now = result.as_ref().unwrap_or(a);
        report(0.25 + 0.5 * turn as f64)?;
        let again;
        let (spots, radius, huge) = if turn == 0 {
            (&survey.spots, &survey.radius, &survey.huge[..])
        } else {
            let found = catalogue(now, 5.0).0;
            let verdicts = judge(&found, survey.listed.then_some((known, &tree)), scale, map, noise);
            let spots: Vec<Spot> = found.iter().zip(verdicts).filter_map(|(s, v)| {
                let mut mag = v.mag;
                if v.sure && survey.hearts.iter().any(|h| math::hypot(h[0] - s.x, h[1] - s.y) < 2.0 * SAME) {
                    mag = None;
                } else if !v.sure {
                    let cell = |v: f64, n: usize| (v.round_ties_even().max(0.0) as usize).min(n - 1);
                    if old.near([s.x, s.y], usize::MAX, 10.0).into_iter().any(|(far, k)| far <= heartland(&kept[k], usual)) {
                        mag = None; // gardé au premier passage
                    } else if s.a < 3.0 * usual && edge.at(cell(s.x, w), cell(s.y, h)) > 0 {
                        // Contre un trou déjà rempli : une miette d'étoile
                        mag = mag.or(Some(zero - 2.5 * math::log10(s.flux.max(1e-12))));
                    }
                }
                Some(Spot { x: s.x, y: s.y, peak: s.peak, mag: mag?, size: s.a.min(3.0 * usual) })
            }).collect();
            let grain: Vec<f64> = spots.iter().map(|s| local(map, s.x, s.y)).collect();
            let radius = fading(&spots, &grain, &survey.shape);
            again = (spots, radius);
            (&again.0, &again.1, &[][..])
        };
        if spots.is_empty() {
            break;
        }
        let mut hole = Plane::<u8>::new(w, h);
        for (x, y, r) in huge.iter().copied().chain(spots.iter().zip(radius).map(|(s, r)| (s.x, s.y, *r))) {
            cv::disc(&mut hole, x.round_ties_even() as i64, y.round_ties_even() as i64, r, 1);
        }
        if turn == 1 {
            // Points isolés : résidus d'étoiles et pixels défectueux
            let calm = cv::median_blur(now, 5);
            let mut odd = Plane::from_fn(w, h, |x, y| {
                ((now.at(x, y) - calm.at(x, y)).abs() > 4.5 * map.at(x / BLOCK, y / BLOCK)) as u8
            });
            drop(calm);
            // Le cœur d'une galaxie ou d'un nœud gardé est pointu, lui aussi : on n'y touche pas
            for s in kept {
                cv::disc(&mut odd, s.x.round_ties_even() as i64, s.y.round_ties_even() as i64, (3.0 * s.a + 2.0).min(80.0) as i64, 0);
            }
            let odd = cv::dilate(&odd, 1);
            hole.data.iter_mut().zip(&odd.data).for_each(|(h, o)| *h |= o);
        } else {
            edge = cv::dilate(&hole, 3);
        }
        result = Some(patch(now, &mut hole, map, &mut seed));
        report(0.5 + 0.5 * turn as f64)?;
    }
    Ok(result.unwrap_or_else(|| a.clone()))
}

/// Tout le retrait, pour des images superposées et leur nom. `pipeline` mène les mêmes étapes, une image à la fois
/// en mémoire.
pub fn starless(images: &[(&Plane, &str)], known: &[[f64; 3]]) -> Result<Vec<Plane>> {
    let mut surveys = Vec::new();
    let mut place = Vec::new();
    for (a, _) in images {
        let survey = Survey::new(a, known);
        place.push(survey.as_ref().map(|_| surveys.len()));
        surveys.extend(survey);
    }
    gather(&mut surveys);
    for ((a, _), place) in images.iter().zip(&place) {
        if let Some(n) = place {
            surveys[*n].probe(a);
        }
    }
    agree(&mut surveys);
    for ((a, _), place) in images.iter().zip(&place) {
        if let Some(n) = place {
            surveys[*n].measure(a, known);
        }
    }
    widen(&mut surveys);
    images.iter().zip(place).map(|((a, name), place)| {
        place.map_or_else(|| Ok((*a).clone()), |n| remove_stars(a, name, known, &surveys[n], &|_| Ok(())))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(w: usize, h: usize) -> Plane {
        let mut seed = 3;
        let mut unit = move || (draw(&mut seed) >> 40) as f64 / (1u64 << 24) as f64;
        let mut a = Plane::from_vec(w, h, (0..w * h).map(|_| (0.05 + 0.0005 * ((0..6).map(|_| unit()).sum::<f64>() - 3.0) * 1.41) as f32).collect());
        for _ in 0..180 {
            let (x, y, peak) = (unit() * w as f64, unit() * h as f64, 0.01 + 0.3 * unit().powi(3));
            for v in (y as usize).saturating_sub(12)..(y as usize + 13).min(h) {
                for u in (x as usize).saturating_sub(12)..(x as usize + 13).min(w) {
                    let d = (u as f64 - x).powi(2) + (v as f64 - y).powi(2);
                    a.data[v * w + u] += (peak * (-d / (2.0 * 1.8f64.powi(2))).exp()) as f32;
                }
            }
        }
        a
    }

    #[test]
    fn les_etoiles_disparaissent_et_le_ciel_reste() {
        let a = field(600, 500);
        let b = starless(&[(&a, "Ha/0")], &[]).unwrap().remove(0);
        let noise = pixel_noise(&a);
        assert!((median(&a.data) - median(&b.data)).abs() < 0.5 * noise);
        assert!(percentile(&a.data, 99.9) > 0.055 && percentile(&b.data, 99.99) < 0.05 + 6.0 * noise);
        assert!((pixel_noise(&b) / noise - 1.0).abs() < 0.15);
    }

    /// La mémoire et le processeur changent les derniers chiffres d'une pile : l'image doit rester la même.
    #[test]
    fn un_arrondi_ne_change_pas_le_grain() {
        let a = field(600, 500);
        let nearly = a.map(|v| v * (1.0 + f32::EPSILON));
        let [one, two, other] = [(&a, "Ha/0"), (&nearly, "Ha/0"), (&a, "OIII/0")]
            .map(|(a, name)| starless(&[(a, name)], &[]).unwrap().remove(0));
        let noise = pixel_noise(&a);
        let gap = |b: &Plane| percentile(&one.zip(b, |x, y| (x - y).abs()).data, 99.9);
        assert!(gap(&two) < 0.01 * noise, "{}", gap(&two) / noise);
        assert!(gap(&other) > noise, "chaque filtre a son grain");
    }

    #[test]
    fn tirages_toujours_les_memes() {
        let mut seed = seed_of("Ha/0");
        assert_eq!([draw(&mut seed), draw(&mut seed)], [5386797361813411327, 11194547341971829580]);
    }

    #[test]
    fn la_nettete_affine_sans_eclaircir() {
        let a = field(600, 500);
        let b = sharpen_optics(&a, 60.0, false, &|_| Ok(())).unwrap().expect("assez d'étoiles");
        let sum = |p: &Plane| p.data.iter().map(|v| *v as f64).sum::<f64>();
        assert!((sum(&a) / sum(&b) - 1.0).abs() < 0.01);
        assert!(percentile(&b.data, 99.99) > percentile(&a.data, 99.99));
    }
    /// La saturation fait un plateau ; le cœur d'une galaxie, lui, est en pointe.
    #[test]
    fn un_noyau_de_galaxie_n_est_pas_une_geante() {
        let small = field(600, 500);
        let with = |light: &dyn Fn(f64) -> f64| {
            let a = Plane::from_fn(600, 500, |x, y| {
                small.at(x, y) + light(math::hypot(x as f64 - 300.0, y as f64 - 250.0)) as f32
            });
            let found = catalogue(&a, 5.0).0;
            giants(&a, &found, &look_like_stars(&found), 1.8, 0.05).iter().map(|s| math::hypot(s.x - 300.0, s.y - 250.0) < 2.0).collect::<Vec<_>>()
        };
        let glow = |r: f64| 0.25 * (-r / 45.0).exp();
        assert_eq!(with(&|r| (40.0 * (-r * r / 90.0).exp() + glow(r)).min(0.9)), [true]);
        assert!(with(&|r| 0.8 * (-r / 14.0).exp()).is_empty());
    }
}
