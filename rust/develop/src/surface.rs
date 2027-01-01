//! Fond du ciel : une surface lisse, à soustraire.
//!
//! `fit` ajuste un simple dégradé (polynôme) sur les zones les plus sombres. `fit_glow` suit un fond
//! irrégulier : une surface souple, ajustée partout sauf sur l'objet désigné par l'utilisateur.
//! Une lueur et une grande nébuleuse pâle se ressemblent trop pour qu'un calcul les sépare à coup sûr.

use crate::filters::gaussian;
use crate::measure::percentile;
use crate::settings::rounded;
use astrocraft_core::{stats, Plane};
use astrocraft_native::math;
use rayon::prelude::*;
use std::sync::Arc;

const PIECES: (usize, usize) = (6, 8); // morceaux de la surface, petit et grand côté
const STIFF: f64 = 0.3; // raideur : plus grand = plus lisse
const BOXES: (usize, usize) = (20, 30); // zones de mesure, petit et grand côté
const CALM: f64 = 60.0; // « Auto » : part des zones, les moins détaillées, où le ciel est jugé calme
const DOUBT: f64 = 0.3; // désaccord, en bruits d'un pixel, au-delà duquel « Auto » ne se fie plus à sa surface
const GENTLE: usize = 1; // degré de la correction « Douce »

#[derive(Clone, Debug)]
pub enum Surface {
    Poly { degree: usize, k: Vec<f64> },
    /// Coefficients des splines (lignes, colonnes) ; étendues verticale et horizontale couvertes
    Glow { weights: Vec<Vec<f64>>, spans: [(f64, f64); 2] },
}

fn powers(x: f64, degree: usize) -> impl Iterator<Item = f64> {
    (0..=degree).map(move |i| math::powi(x, i as i32))
}

/// Quatre splines cubiques non nulles en `x` : la première, et leurs valeurs.
fn spline(x: f64, (low, high): (f64, f64), pieces: usize) -> (usize, [f64; 4]) {
    let step = (high - low) / pieces as f64;
    let t = (x.clamp(low, high - 1e-9 * step) - low) / step;
    let i = (t.floor().max(0.0) as usize).min(pieces - 1);
    let f = t - i as f64;
    let g = 1.0 - f;
    (i, [g * g * g / 6.0, (3.0 * f * f * f - 6.0 * f * f + 4.0) / 6.0,
         (3.0 * g * g * g - 6.0 * g * g + 4.0) / 6.0, f * f * f / 6.0])
}

impl Surface {
    /// Soustrait la surface. `u`, `v` : position de chaque colonne et de chaque ligne, -1..1.
    pub fn subtract(&self, a: &mut Plane, u: &[f64], v: &[f64]) {
        let width = a.width.max(1);
        match self {
            Surface::Poly { degree, k } => {
                let columns: Vec<Vec<f32>> =
                    (0..=*degree).map(|i| u.iter().map(|u| math::powif(*u as f32, i as i32)).collect()).collect();
                a.data.par_chunks_mut(width).zip(v).with_min_len(16).for_each(|(row, v)| {
                    let mut k = k.iter();
                    for (i, column) in columns.iter().enumerate() {
                        let part = powers(*v, degree - i).map(|v| k.next().unwrap() * v).sum::<f64>() as f32;
                        row.iter_mut().zip(column).for_each(|(o, c)| *o -= part * c);
                    }
                });
            }
            Surface::Glow { weights, spans } => {
                let columns: Vec<(usize, [f32; 4])> = u.iter()
                    .map(|u| spline(*u, spans[1], weights[0].len() - 3)).map(|(i, k)| (i, k.map(|v| v as f32))).collect();
                a.data.par_chunks_mut(width).zip(v).with_min_len(16).for_each(|(row, v)| {
                    let (first, k) = spline(*v, spans[0], weights.len() - 3);
                    let line: Vec<f32> = (0..weights[0].len())
                        .map(|c| (0..4).map(|j| k[j] * weights[first + j][c]).sum::<f64>() as f32).collect();
                    for (o, (i, k)) in row.iter_mut().zip(&columns) {
                        let near = &line[*i..*i + 4];
                        *o -= near[0] * k[0] + near[1] * k[1] + near[2] * k[2] + near[3] * k[3];
                    }
                });
            }
        }
    }
}

/// Zones de mesure d'une image, ligne par ligne, sans les vides : (y0, y1, x0, x1).
fn places((w, h): (usize, usize), (ny, nx): (usize, usize)) -> Vec<[usize; 4]> {
    (0..ny * nx).map(|n| (n / nx, n % nx))
        .map(|(i, j)| [i * h / ny, (i + 1) * h / ny, j * w / nx, (j + 1) * w / nx])
        .filter(|[y0, y1, x0, x1]| y0 < y1 && x0 < x1).collect()
}

fn centre([y0, y1, x0, x1]: [usize; 4], u: &[f64], v: &[f64]) -> [f64; 2] {
    [stats::median64(&u[x0..x1]), stats::median64(&v[y0..y1])]
}

/// Fond de chaque zone : (u, v, éclat).
fn boxes(a: &Plane, u: &[f64], v: &[f64], count: (usize, usize)) -> Vec<[f64; 3]> {
    places((a.width, a.height), count).into_par_iter().map(|b| {
        let [pu, pv] = centre(b, u, v);
        [pu, pv, percentile(&mut a.cut(b[0], b[1], b[2], b[3]).data, 30.0)]
    }).collect()
}

/// Écart typique, jamais nul.
pub fn spread(v: &[f64]) -> f64 {
    match stats::mad64(v) {
        s if s > 0.0 => s,
        _ => 1e-9,
    }
}

fn chosen(v: &[f64], ok: &[bool]) -> Vec<f64> {
    v.iter().zip(ok).filter(|(_, ok)| **ok).map(|(v, _)| *v).collect()
}

/// Fond lisse, ajusté sur les zones les plus sombres de l'image.
pub fn fit(a: &Plane, u: &[f64], v: &[f64], degree: usize) -> Surface {
    let points = boxes(a, u, v, BOXES);
    Surface::Poly { degree, k: fit_among(&points, degree, &vec![true; points.len()]) }
}

/// `among` : zones permises.
fn fit_among(points: &[[f64; 3]], degree: usize, among: &[bool]) -> Vec<f64> {
    let terms: Vec<Vec<f64>> = points.iter().map(|[u, v, _]| {
        (0..=degree).flat_map(|i| powers(*v, degree - i).map(move |v| math::powi(*u, i as i32) * v)).collect()
    }).collect();
    let z: Vec<f64> = points.iter().map(|p| p[2]).collect();
    let mut ok = among.to_vec();
    let count = (degree + 1) * (degree + 2) / 2;
    let mut k = vec![0.0; count];
    for _ in 0..8 {
        let rows: Vec<Vec<f64>> = terms.iter().zip(&ok).filter(|(_, ok)| **ok).map(|(t, _)| t.clone()).collect();
        k = stats::least_squares(&rows, &chosen(&z, &ok), 0.0)
            .or_else(|| stats::least_squares(&rows, &chosen(&z, &ok), 1e-9)).unwrap_or(k);
        let rest: Vec<f64> = terms.iter().zip(&z).map(|(t, z)| z - t.iter().zip(&k).map(|(t, k)| t * k).sum::<f64>()).collect();
        // Rejet dissymétrique : ce qui dépasse du fond est de la nébuleuse, pas du gradient
        let s = spread(&chosen(&rest, &ok));
        let new: Vec<bool> = rest.iter().zip(among).map(|(r, among)| *among && *r < s && *r > -3.5 * s).collect();
        if new.iter().filter(|v| **v).count() < 4 * count || new == ok {
            break;
        }
        ok = new;
    }
    k
}

/// Ce que « Auto » a trouvé dans une pile : détails de chaque zone, et désaccord en bruits d'un pixel.
pub struct Found {
    details: Vec<f64>,
    doubt: f64,
}

/// Détails de taille moyenne dans chaque zone, sans ceux que le bruit explique ; et le bruit.
///
/// Une nébuleuse a des filaments et des bords ; la lueur du ciel n'en a pas.
fn details(a: &Plane) -> (Vec<f64>, f64) {
    // Autour de zéro, l'arrondi du lissage est plus petit : il ferait changer de camp une zone à la limite
    // du calme, donc le fond, d'un processeur à l'autre
    let middle = stats::median(&a.data) as f32;
    let a = &a.map(|v| v - middle);
    let soft = gaussian(a, 3.0);
    let band = soft.zip(&gaussian(&soft, 12.0), |a, b| a - b);
    let grain = a.zip(&gaussian(a, 1.5), |a, b| a - b);
    let measure = |x: &Plane| -> Vec<f64> {
        places((a.width, a.height), BOXES).into_par_iter().map(|[y0, y1, x0, x1]| match stats::mad(&x.cut(y0, y1, x0, x1).data) {
            s if s > 0.0 => s,
            _ => 1e-9,
        }).collect()
    };
    let (wide, fine) = (measure(&band), measure(&grain));
    // Ce que le bruit seul laisse dans la bande
    let share = stats::percentile64(&wide.iter().zip(&fine).map(|(w, f)| (w / f).powi(2)).collect::<Vec<_>>(), 10.0);
    let found = wide.iter().zip(&fine).map(|(w, f)| (w * w - share * f * f).max(0.0).sqrt()).collect();
    (found, stats::median64(&fine))
}

/// Fond suivi sur le ciel calme seulement : la nébuleuse, pleine de détails, ne l'attire pas.
fn fit_auto(a: &Plane, u: &[f64], v: &[f64]) -> (Surface, Found) {
    let (details, noise) = details(a);
    let points = boxes(a, u, v, BOXES);
    let among = |part: f64| {
        let most = stats::percentile64(&details, part);
        fit_among(&points, 3, &details.iter().map(|d| *d <= most).collect::<Vec<_>>())
    };
    let [k, strict, large] = [CALM, CALM - 20.0, CALM + 20.0].map(among);
    // Le vrai fond ne dépend pas des zones choisies. S'il en dépend, la nébuleuse est partout.
    let line = |a: &[f64], n: usize| -> Vec<f64> { (0..n).map(|i| a[0] + (a[a.len() - 1] - a[0]) * i as f64 / (n - 1) as f64).collect() };
    let mut gap = Plane::new(30, 20);
    let apart = Surface::Poly { degree: 3, k: strict.iter().zip(&large).map(|(a, b)| a - b).collect() };
    apart.subtract(&mut gap, &line(u, 30), &line(v, 20));
    let count = gap.data.len() as f64;
    let mean = gap.data.iter().map(|v| *v as f64).sum::<f64>() / count;
    let spread = (gap.data.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>() / count).sqrt();
    (Surface::Poly { degree: 3, k }, Found { details, doubt: spread / noise })
}

/// Reste-t-il trop peu de ciel calme pour connaître le fond ? Un seul filtre qui doute suffit.
pub fn doubtful<'a>(mut found: impl Iterator<Item = &'a Found>) -> bool {
    found.any(|f| f.doubt > DOUBT)
}

/// Fond « auto » de toutes les piles d'une image.
///
/// Quand l'objet couvre presque tout (M 31), la surface souple invente une lueur dans les coins, là où rien ne la
/// retient : on se contente alors de la correction « Douce ». Toutes les piles changent ensemble, sinon le ciel se teinterait.
pub fn fit_together(skies: &[Arc<Plane>], u: &[f64], v: &[f64]) -> Vec<(Surface, Found)> {
    let mut all: Vec<(Surface, Found)> = skies.par_iter().map(|a| fit_auto(a, u, v)).collect();
    if doubtful(all.iter().map(|a| &a.1)) {
        all.par_iter_mut().zip(skies).for_each(|((surface, _), a)| *surface = fit(a, u, v, GENTLE));
    }
    all
}

/// Cercle [x, y, rayon] à proposer, autour de la région la plus riche en détails, tous filtres confondus.
pub fn advise(found: &[&Found], u: &[f64], v: &[f64]) -> [f64; 3] {
    let step = |p: &[f64]| (p[p.len() - 1] - p[0]) / (p.len() - 1).max(1) as f64;
    let ratio = step(u).abs() / step(v).abs().max(1e-12);
    let points: Vec<[f64; 2]> = places((u.len(), v.len()), BOXES).into_iter().map(|b| centre(b, u, v)).collect();
    let mut rich = vec![0.0; points.len()];
    for f in found {
        let (low, high) = (stats::percentile64(&f.details, 50.0), stats::percentile64(&f.details, 95.0));
        rich.iter_mut().zip(&f.details).for_each(|(r, t)| *r += ((t - low) / (high - low).max(1e-12)).clamp(0.0, 1.0) / found.len() as f64);
    }
    let (mut best, mut zone) = (f64::NEG_INFINITY, [0.5, 0.5, 0.15]);
    for n in 0..15 {
        let r = (0.06 + 0.02 * n as f64) * ratio.max(1.0);
        let scores: Vec<f64> = points.par_iter().map(|[x, y]| {
            // Une zone sans détails coûte : le cercle s'arrête au bord de l'objet
            let sum: f64 = points.iter().zip(&rich).filter(|([pu, pv], _)| math::hypot(x - pu, (y - pv) * ratio) <= 2.0 * r)
                .map(|(_, rich)| rich - 0.2).sum();
            rounded(sum, 9)
        }).collect();
        for (score, [x, y]) in scores.iter().zip(&points) {
            if *score > best {
                (best, zone) = (*score, [(x + 1.0) / 2.0, (y + 1.0) / 2.0, r.min(1.0)]);
            }
        }
    }
    zone.map(|v| rounded(v, 4))
}

/// Courbure de la surface : rappel ajouté aux équations.
fn penalty(rows: usize, columns: usize) -> Vec<Vec<f64>> {
    // d' d, où `d` est la différence répétée une ou deux fois
    let squared = |n: usize, d: &[f64]| {
        let mut out = vec![vec![0.0; n]; n];
        for s in 0..=n - d.len() {
            for i in 0..d.len() {
                for j in 0..d.len() {
                    out[s + i][s + j] += d[i] * d[j];
                }
            }
        }
        out
    };
    let (first, second): (&[f64], &[f64]) = (&[-1.0, 1.0], &[1.0, -2.0, 1.0]);
    let (a, b) = (squared(rows, second), squared(columns, second));
    let (c, d) = (squared(rows, first), squared(columns, first));
    let same = |i: usize, j: usize| (i == j) as u8 as f64;
    (0..rows * columns).map(|p| {
        (0..rows * columns).map(|q| {
            let (i, j, k, l) = (p / columns, q / columns, p % columns, q % columns);
            a[i][j] * same(k, l) + same(i, j) * b[k][l] + c[i][j] * d[k][l]
        }).collect()
    }).collect()
}

/// `zones` : [x, y, rayon] des objets protégés, en parts de l'image (le rayon, en part de la largeur).
pub fn fit_glow(a: &Plane, u: &[f64], v: &[f64], zones: &[[f64; 3]]) -> Surface {
    let (w, h) = (a.width, a.height);
    let turn = |p: (usize, usize)| if h > w { (p.1, p.0) } else { p };
    let pieces = turn(PIECES);
    // Un pixel est carré : la même distance vaut plus en v qu'en u si l'image est large
    let step = |p: &[f64]| (p[p.len() - 1] - p[0]) / (p.len() - 1).max(1) as f64;
    let ratio = step(u).abs() / step(v).abs().max(1e-12);
    let points = boxes(a, u, v, turn(BOXES));
    let z: Vec<f64> = points.iter().map(|p| p[2]).collect();
    let free: Vec<bool> = points.iter().map(|[pu, pv, _]| {
        zones.iter().all(|[x, y, r]| math::hypot(pu - (2.0 * x - 1.0), (pv - (2.0 * y - 1.0)) * ratio) > 2.0 * r)
    }).collect();
    let count = |v: &[bool]| v.iter().filter(|v| **v).count();
    let spans = [(v[0], v[v.len() - 1]), (u[0], u[u.len() - 1])];
    let (rows, columns) = (pieces.0 + 3, pieces.1 + 3);
    if count(&free) < 12 {
        // Tout est protégé : on n'enlève qu'une constante
        return Surface::Glow { weights: vec![vec![stats::percentile64(&z, 20.0); columns]; rows], spans };
    }
    let size = rows * columns;
    let design: Vec<Vec<f64>> = points.iter().map(|[pu, pv, _]| {
        let ((i, a), (j, b)) = (spline(*pv, spans[0], pieces.0), spline(*pu, spans[1], pieces.1));
        let mut line = vec![0.0; size];
        (0..16).for_each(|n| line[(i + n / 4) * columns + j + n % 4] = a[n / 4] * b[n % 4]);
        line
    }).collect();
    let stiff = penalty(rows, columns);
    let middle = stats::median64(&chosen(&z, &free));
    let mut ok = free.clone();
    let mut k = vec![0.0; size];
    for _ in 0..12 {
        // Un soupçon de rappel : sous un grand cercle, la surface reste définie
        let mut left: Vec<Vec<f64>> = stiff.iter().map(|row| row.iter().map(|v| STIFF * v).collect()).collect();
        (0..size).for_each(|i| left[i][i] += 1e-9);
        let mut right = vec![0.0; size];
        for ((line, z), _) in design.iter().zip(&z).zip(&ok).filter(|(_, ok)| **ok) {
            let near: Vec<usize> = (0..size).filter(|i| line[*i] != 0.0).collect();
            for &i in &near {
                right[i] += line[i] * (z - middle);
                near.iter().for_each(|&j| left[i][j] += line[i] * line[j]);
            }
        }
        k = stats::solve(left, right).unwrap_or(k);
        let rest: Vec<f64> =
            design.iter().zip(&z).map(|(d, z)| z - middle - d.iter().zip(&k).map(|(d, k)| d * k).sum::<f64>()).collect();
        let s = spread(&chosen(&rest, &ok));
        // Les autres objets, oubliés par l'utilisateur, sont écartés aussi
        let new: Vec<bool> = rest.iter().zip(&free).map(|(r, free)| *free && *r < 3.0 * s && *r > -5.0 * s).collect();
        if (count(&new) as f64) < (0.3 * count(&free) as f64).max(12.0) || new == ok {
            break;
        }
        ok = new;
    }
    let weights = k.chunks(columns).map(|row| row.iter().map(|v| v + middle).collect()).collect(); // les splines somment à 1
    Surface::Glow { weights, spans }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axes(w: usize, h: usize) -> (Vec<f64>, Vec<f64>) {
        let axis = |n: usize| (0..n).map(|i| 2.0 * (i as f64 + 0.5) / n as f64 - 1.0).collect();
        (axis(w), axis(h))
    }

    #[test]
    fn un_degrade_disparait() {
        let (w, h) = (240, 160);
        let (u, v) = axes(w, h);
        let sky = Plane::from_fn(w, h, |x, y| (0.1 + 0.02 * u[x] - 0.03 * v[y] + 0.01 * u[x] * v[y]) as f32);
        for surface in [fit(&sky, &u, &v, 2), fit_glow(&sky, &u, &v, &[[0.5, 0.5, 0.05]])] {
            let mut flat = sky.clone();
            surface.subtract(&mut flat, &u, &v);
            let worst = flat.data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(worst < 5e-3, "{worst}");
        }
    }

    #[test]
    fn les_splines_somment_a_un() {
        for i in 0..=50 {
            let (_, k) = spline(-1.0 + i as f64 / 25.0, (-1.0, 1.0), 6);
            assert!((k.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
    }
    /// Bruit de force un, le même partout.
    fn noise(seed: u64, w: usize, h: usize) -> Plane {
        let mut a = Plane::new(w, h);
        astrocraft_native::grain::grain(seed, w, &[(0.0, 1.0)], &mut a.data);
        a
    }

    fn value(surface: &Surface, u: &[f64], v: &[f64]) -> Vec<f64> {
        let mut a = Plane::new(u.len(), v.len());
        surface.subtract(&mut a, u, v);
        a.data.iter().map(|v| -*v as f64).collect()
    }

    fn deviation(v: &[f64]) -> f64 {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    }

    /// Lueur, nébuleuse au milieu, et l'image qu'elles donnent.
    fn uneven(w: usize, h: usize) -> (Plane, Plane, Plane) {
        let (u, v) = axes(w, h);
        let bump = |x: f64, y: f64, wide: f64| (-(x * x + y * y) / wide).exp();
        let ratio = w as f64 / h as f64;
        let light = Plane::from_fn(w, h, |i, j| {
            let (x, y) = (u[i], v[j]);
            (0.03 * bump(x - 0.9, y + 0.8, 0.5) + 0.02 * bump(x + 0.8, y - 0.6, 0.4) + 0.006 * x) as f32
        });
        let nebula = Plane::from_fn(w, h, |i, j| (0.03 * bump((u[i] - 0.1) * ratio, v[j] + 0.1, 0.12)) as f32);
        let mut image = light.zip(&nebula, |a, b| 0.05 + a + b);
        image.data.iter_mut().zip(noise(1, w, h).data).for_each(|(v, n)| *v += 0.003 * n);
        (light, nebula, image)
    }

    /// Le cercle garde l'essentiel de la nébuleuse, et la lueur s'efface même dessous.
    #[test]
    fn une_lueur_irreguliere_s_efface() {
        let (light, nebula, image) = uneven(600, 400);
        for turned in [false, true] {
            let turn = |a: &Plane| if turned { a.turned() } else { a.clone() };
            let (light, nebula, image) = (turn(&light), turn(&nebula), turn(&image));
            let (u, v) = axes(image.width, image.height);
            let zone = if turned { [0.45, 0.55, 0.39] } else { [0.55, 0.45, 0.26] };
            // Part de la lueur qui reste, et part de la nébuleuse gardée
            let result = |surface: Surface| {
                let mut left = image.clone();
                surface.subtract(&mut left, &u, &v);
                let mut calm: Vec<f32> = left.data.iter().zip(&nebula.data).filter(|(_, n)| **n < 1e-4).map(|(v, _)| *v).collect();
                let level = stats::median_mut(&mut calm);
                let kept: f64 = left.data.iter().zip(&nebula.data).map(|(v, n)| (*v as f64 - level) * *n as f64).sum();
                let all: f64 = nebula.data.iter().map(|n| (*n as f64).powi(2)).sum();
                let error = gaussian(&left.zip(&nebula, |a, b| a - b), 8.0);
                let spread = |a: &Plane| deviation(&a.data.iter().map(|v| *v as f64).collect::<Vec<_>>());
                (spread(&error) / spread(&light), kept / all)
            };
            let (rest, kept) = result(fit_glow(&image, &u, &v, &[zone]));
            assert!(rest < 0.25 && (0.85..1.05).contains(&kept), "{rest} {kept}");
            // Mieux que « Forte », sur les deux plans
            let (old_rest, old_kept) = result(fit(&image, &u, &v, 3));
            assert!(rest < 0.75 * old_rest && kept > old_kept + 0.08, "{old_rest} {old_kept}");
        }
    }

    #[test]
    fn des_cercles_extremes_donnent_un_fond_sense() {
        let (_, _, image) = uneven(300, 200);
        let (u, v) = axes(300, 200);
        for zones in [&[][..], &[[0.5, 0.5, 1.0]], &[[0.0, 0.0, 0.5], [1.0, 1.0, 0.7]]] {
            let sky = value(&fit_glow(&image, &u, &v, zones), &u, &v);
            assert!(sky.iter().all(|v| *v > 0.0 && *v < 0.15), "{zones:?}");
        }
    }

    /// Lueur connue, et ciel où une nébuleuse pleine de filaments couvre `cover` de l'image.
    fn cloudy(cover: f64, w: usize, h: usize) -> (Vec<f64>, Plane) {
        let (u, v) = axes(w, h);
        let mut threads = vec![0.0f32; w * h];
        for (seed, size) in [(3, 6.0), (4, 12.0), (5, 40.0)] {
            let soft = gaussian(&noise(seed, w, h), size);
            threads.iter_mut().zip(soft.data).for_each(|(t, v)| *t += v * size as f32);
        }
        let grain = noise(6, w, h);
        let (mut light, mut image) = (Vec::new(), Plane::new(w, h));
        for i in 0..w * h {
            let (x, y) = (u[i % w], v[i / w]);
            // À la portée d'une surface de degré 3
            light.push(0.01 * (x - y + 0.8 * x * x - 0.6 * x * y + 0.7 * x.powi(3)));
            let far = math::hypot(x + 0.3, (y - 0.2) * h as f64 / w as f64) / cover;
            let nebula = 0.02 / (1.0 + far.powi(6)) * (1.0 + 1.5 * threads[i] as f64).max(0.0);
            image.data[i] = (0.05 + light[i] + nebula) as f32 + 0.002 * grain.data[i];
        }
        (light, image)
    }

    /// « Auto » suit la vraie lueur mieux que toutes les forces, et trouve l'objet.
    #[test]
    fn auto_fait_mieux_que_les_forces() {
        let (w, h) = (720, 480);
        let (light, image) = cloudy(0.3, w, h);
        let (u, v) = axes(w, h);
        let error = |s: &Surface| deviation(&value(s, &u, &v).iter().zip(&light).map(|(a, b)| a - b).collect::<Vec<_>>());
        let least = (1..=3).map(|n| error(&fit(&image, &u, &v, n))).fold(f64::MAX, f64::min);
        let (surface, found) = fit_auto(&image, &u, &v);
        assert!(error(&surface) < 0.8 * least, "{} {least}", error(&surface));
        let [x, y, r] = advise(&[&found], &u, &v);
        assert!(!doubtful([&found].into_iter()) && math::hypot(x - 0.35, (y - 0.6) * h as f64 / w as f64) < 0.08, "{x} {y}");
        assert!((0.1..0.25).contains(&r), "{r}");
    }

    /// Une nébuleuse partout : plus de ciel calme auquel se fier.
    #[test]
    fn auto_doute_quand_la_nebuleuse_est_partout() {
        let (u, v) = axes(720, 480);
        let found = fit_auto(&cloudy(3.0, 720, 480).1, &u, &v).1;
        assert!(doubtful([&found].into_iter()));
    }

    /// Une galaxie aussi grande que la photo, dans un ciel sans lueur : « Auto » n'en invente pas dans les coins.
    #[test]
    fn auto_n_invente_pas_de_lueur_autour_d_une_grande_galaxie() {
        let (w, h) = (480, 960);
        let (u, v) = axes(w, h);
        let mut threads = vec![0.0f32; w * h];
        for (seed, size) in [(13, 6.0), (14, 12.0)] {
            threads.iter_mut().zip(gaussian(&noise(seed, w, h), size).data).for_each(|(t, v)| *t += v * size as f32);
        }
        let grain = noise(16, w, h);
        let sky = |tint: f32| Arc::new(Plane::from_fn(w, h, |i, j| {
            // Un disque penché, d'un bord à l'autre
            let (x, y) = (u[i], v[j] * 2.0);
            let (along, across) = (0.45 * x + 0.89 * y, 0.89 * x - 0.45 * y);
            let disc = 0.04 * (-(along / 1.1).powi(2) - (across / 0.45).powi(2)).exp() as f32;
            let n = j * w + i;
            0.05 + tint * disc * (1.0 + 0.5 * threads[n]).max(0.0) + 0.002 * grain.data[n]
        }));
        let skies = [sky(1.0), sky(0.1)];
        // Part inventée : écart du fond trouvé, entre les coins et le milieu, en bruits d'un pixel
        let bend = |s: &Surface| {
            let all = value(s, &u, &v);
            let (low, high) = all.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            (high - low) / 0.002
        };
        assert!(bend(&fit_auto(&skies[0], &u, &v).0) > 1.0, "l'essai ne montre plus le défaut");
        let all = fit_together(&skies, &u, &v);
        for (surface, _) in &all {
            assert!(bend(surface) < 0.5, "{}", bend(surface));
            assert!(matches!(surface, Surface::Poly { degree: GENTLE, .. }), "toutes les piles ensemble");
        }
    }

    #[test]
    fn auto_sur_une_image_unie() {
        let (u, v) = axes(90, 60);
        for level in [0.0, 0.2] {
            let (surface, found) = fit_auto(&Plane::filled(90, 60, level), &u, &v);
            assert!(value(&surface, &u, &v).iter().all(|v| (v - level as f64).abs() < 1e-6));
            let circle = advise(&[&found], &u, &v);
            assert!(!doubtful([&found].into_iter()) && circle.iter().all(|v| v.is_finite()));
        }
    }
}
