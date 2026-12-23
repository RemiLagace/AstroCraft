//! Outils d'étoiles, calculés sur les piles linéaires en pleine résolution.
//!
//! - `sharpen_optics` : déconvolution. Mesure la vraie forme des étoiles dans chaque région de l'image,
//!   puis annule ce flou (turbulence, mise au point, coins étirés).
//! - `remove_stars` : retire les étoiles et reconstruit ce qu'il y a derrière.
//!
//! Ce sont des algorithmes classiques, sans réseau de neurones : rien à télécharger, un résultat
//! explicable, et aucun détail inventé.

use crate::register::Found;
use crate::stats::{argsort_down, mad, median64, percentile, percentile_mut};
use crate::{cv, Plane, Result};
use rayon::prelude::*;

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
fn catalogue(a: &Plane, threshold: f32) -> (Vec<Found>, f64) {
    let noise = pixel_noise(a);
    let found = astrocraft_native::detect::catalogue(&a.data, a.width, threshold, noise, 1024, 64);
    (found.into_iter().map(Found::from).collect(), noise)
}

/// Écarte les nœuds de nébuleuse : trop étalés ou trop allongés pour leur éclat.
fn is_star(found: &[Found]) -> Vec<bool> {
    if found.is_empty() {
        return Vec::new();
    }
    let peaks: Vec<f64> = found.iter().map(|s| s.peak).collect();
    let order = argsort_down(&peaks);
    let usual = median64(&order.iter().take((found.len() / 5).max(20)).map(|&i| found[i].a).collect::<Vec<_>>());
    let middle = median64(&peaks);
    found.iter().map(|s| {
        let limit = (3.0 * usual).max(4.0) * (1.0 + (1.0 + s.peak / middle).log10());
        s.a < limit && s.a / s.b.max(0.3) < 3.0
    }).collect()
}

fn keep(found: &[Found], good: &[bool]) -> Vec<Found> {
    found.iter().zip(good).filter(|(_, g)| **g).map(|(s, _)| *s).collect()
}

/// `amount` de 0 à 100. None : rien à faire, ou trop peu d'étoiles pour mesurer leur forme.
pub fn sharpen_optics(a: &Plane, amount: f64, report: Report) -> Result<Option<Plane>> {
    if amount <= 0.0 {
        return Ok(None);
    }
    let (found, noise) = catalogue(a, 25.0);
    // Pour mesurer la forme : étoiles nettes, isolées, ni saturées ni trop faibles
    let mut good = keep(&found, &is_star(&found));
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
                let ring = (dx as f64).hypot(dy as f64) as usize;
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
        (0..PROFILE).map(|k| (-0.5 * (k as f64 / 1.6).powi(2)).exp()).collect()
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
fn halo_beside_giant(a: &Plane, sky: &Plane, s: &Found, noise: f64) -> usize {
    const RINGS: usize = REACH / 6;
    let (xi, yi) = (s.x.round_ties_even().max(0.0) as usize, s.y.round_ties_even().max(0.0) as usize);
    let mut parts = vec![Vec::new(); 4 * RINGS];
    for y in (yi.saturating_sub(REACH)..(yi + REACH).min(a.height)).step_by(2) {
        for x in (xi.saturating_sub(REACH)..(xi + REACH).min(a.width)).step_by(2) {
            let (dx, dy) = (x as f64 - s.x, y as f64 - s.y);
            let ring = (dx.hypot(dy) / 6.0) as usize;
            if ring < RINGS {
                let side = ((dy.atan2(dx) + std::f64::consts::PI) * 2.0 / std::f64::consts::PI) as usize % 4;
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
    if most - middle.iter().copied().fold(f64::MAX, f64::min) >= 0.02 * s.peak {
        return 0;
    }
    (0..RINGS - 3)
        .find(|&k| {
            let drop = sides(k).map(|i| curve[i] - curve[i + 3]).filter(|v| v.is_finite()).fold(f64::NAN, f64::min);
            drop.is_nan() || drop < 0.25 * noise
        })
        .map_or(REACH, |k| 6 * (k + 2))
}

/// Étoiles saturées énormes, que `is_star` écarte : trop étalées.
///
/// La saturation leur fait un plateau parfaitement plat ; le cœur d'une galaxie ou d'une nébuleuse,
/// lui, est en pointe.
fn giants(a: &Plane, found: &[Found], good: &[bool]) -> Vec<Found> {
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
        low > 0.93 * high
    }).map(|(s, _)| *s).collect()
}

/// Rayon à remplir autour d'une étoile géante : là où son éclat ne chute plus vite.
fn giant_reach(a: &Plane, s: &Found) -> i64 {
    let reach = (12.0 * s.a).min(300.0).floor();
    let start = |c: f64| (c - reach).max(0.0) as usize;
    let mut rings = vec![Vec::new(); (reach / 6.0) as usize];
    for y in (start(s.y)..((s.y + reach) as usize).min(a.height)).step_by(2) {
        for x in (start(s.x)..((s.x + reach) as usize).min(a.width)).step_by(2) {
            let ring = ((x as f64 - s.x).hypot(y as f64 - s.y) / 6.0) as usize;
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
/// appareil à l'autre, changerait alors tout le grain. Mêmes nombres que `Draws` dans `stars.py`.
fn seed_of(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// `name` choisit le grain : il doit différer d'un filtre et d'une couleur à l'autre.
pub fn remove_stars(a: &Plane, name: &str, report: Report) -> Result<Plane> {
    let (w, h) = (a.width, a.height);
    let noise = pixel_noise(a);
    let mut seed = seed_of(name);
    let mut shape: Option<Vec<f64>> = None;
    let mut result: Option<Plane> = None;
    // Deuxième passe : attrape les étoiles faibles que cachaient les grosses
    for turn in 0..2 {
        let now = result.as_ref().unwrap_or(a);
        let (every, _) = catalogue(now, 5.0);
        let good = is_star(&every);
        let found = keep(&every, &good);
        report(0.25 + 0.5 * turn as f64)?;
        if found.is_empty() {
            break;
        }
        let sky = background(now, 64);
        let shape = shape.get_or_insert_with(|| profile(now, &sky, &found, noise));
        // Rayon où l'étoile disparaît sous le bruit
        let mut radius: Vec<i64> = found.iter().map(|s| {
            let need = 0.35 * noise / s.peak.max(1e-9);
            let far = shape.partition_point(|v| *v > need) as f64 + 1.0;
            far.max((2.2 * s.a).ceil()).clamp(2.0, 80.0) as i64
        }).collect();
        let mut huge = Vec::new();
        if turn == 0 {
            huge = giants(a, &every, &good).iter().map(|s| (s.x, s.y, giant_reach(a, s))).collect();
            let mut brightest = argsort_down(&found.iter().map(|s| s.peak).collect::<Vec<_>>());
            brightest.truncate(400);
            brightest.retain(|&i| found[i].peak > 150.0 * noise);
            let stars: Vec<[f64; 3]> = brightest.iter().map(|&i| [found[i].x, found[i].y, found[i].peak]).collect();
            let plain = astrocraft_native::halo::radii(&now.data, &sky.data, w, &stars, noise);
            for (&i, plain) in brightest.iter().zip(plain) {
                let s = &found[i];
                // Dans un amas, au contraire, les étoiles serrées s'effacent avec leur lueur commune
                let beside = huge.iter().any(|(x, y, r)| (s.x - x).hypot(s.y - y) < 3.0 * *r as f64);
                radius[i] = radius[i].max(if beside { halo_beside_giant(now, &sky, s, noise) as i64 } else { plain });
            }
        }
        drop(sky);
        let mut hole = Plane::<u8>::new(w, h);
        for &(x, y, r) in &huge {
            cv::disc(&mut hole, x.round_ties_even() as i64, y.round_ties_even() as i64, r, 1);
        }
        for (s, r) in found.iter().zip(radius) {
            cv::disc(&mut hole, s.x.round_ties_even() as i64, s.y.round_ties_even() as i64, r, 1);
        }
        if turn == 1 {
            // Points isolés (résidus d'étoiles, pixels défectueux), clairs ou sombres
            let calm = cv::median_blur(now, 5);
            let limit = (4.5 * noise) as f32;
            let odd = now.zip(&calm, |v, c| ((v - c).abs() > limit) as u8);
            drop(calm);
            let odd = cv::dilate(&odd, 1);
            hole.data.iter_mut().zip(&odd.data).for_each(|(h, o)| *h |= o);
        }
        // Les trous prennent la couleur de leur entourage, avec le même grain et un bord doux
        let mut filled = Plane::new(w, h);
        astrocraft_native::fill::fill(&now.data, &hole.data, w, &mut filled.data);
        let layers = grain_recipe(&filled, &hole, &mut seed);
        astrocraft_native::grain::patch(&now.data, &hole.data, w, draw(&mut seed), &layers, &mut filled.data);
        result = Some(filled);
        report(0.5 + 0.5 * turn as f64)?;
    }
    Ok(result.unwrap_or_else(|| a.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::median;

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
        let b = remove_stars(&a, "Ha/0", &|_| Ok(())).unwrap();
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
            .map(|(a, name)| remove_stars(a, name, &|_| Ok(())).unwrap());
        let noise = pixel_noise(&a);
        let gap = |b: &Plane| percentile(&one.zip(b, |x, y| (x - y).abs()).data, 99.9);
        assert!(gap(&two) < 0.01 * noise, "{}", gap(&two) / noise);
        assert!(gap(&other) > noise, "chaque filtre a son grain");
    }

    #[test]
    fn memes_tirages_que_python() {
        let mut seed = seed_of("Ha/0");
        assert_eq!([draw(&mut seed), draw(&mut seed)], [5386797361813411327, 11194547341971829580]);
    }

    #[test]
    fn la_nettete_affine_sans_eclaircir() {
        let a = field(600, 500);
        let b = sharpen_optics(&a, 60.0, &|_| Ok(())).unwrap().expect("assez d'étoiles");
        let sum = |p: &Plane| p.data.iter().map(|v| *v as f64).sum::<f64>();
        assert!((sum(&a) / sum(&b) - 1.0).abs() < 0.01);
        assert!(percentile(&b.data, 99.99) > percentile(&a.data, 99.99));
    }
}
