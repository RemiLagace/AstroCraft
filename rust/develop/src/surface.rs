//! Fond du ciel : une surface lisse, à soustraire.
//!
//! `fit` ajuste un simple dégradé (polynôme) sur les zones les plus sombres. `fit_glow` suit un fond
//! irrégulier : une surface souple, ajustée partout sauf sur l'objet désigné par l'utilisateur.
//! Une lueur et une grande nébuleuse pâle se ressemblent trop pour qu'un calcul les sépare à coup sûr.

use crate::measure::percentile;
use astrocraft_core::{stats, Plane};
use rayon::prelude::*;

const PIECES: (usize, usize) = (6, 8); // morceaux de la surface, petit et grand côté
const STIFF: f64 = 0.3; // raideur : plus grand = plus lisse
const BOXES: (usize, usize) = (20, 30); // zones de mesure, petit et grand côté

#[derive(Clone, Debug)]
pub enum Surface {
    Poly { degree: usize, k: Vec<f64> },
    /// Coefficients des splines (lignes, colonnes) ; étendues verticale et horizontale couvertes
    Glow { weights: Vec<Vec<f64>>, spans: [(f64, f64); 2] },
}

fn powers(x: f64, degree: usize) -> impl Iterator<Item = f64> {
    (0..=degree).map(move |i| x.powi(i as i32))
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
                    (0..=*degree).map(|i| u.iter().map(|u| (*u as f32).powi(i as i32)).collect()).collect();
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

/// Fond de chaque zone : (u, v, éclat).
fn boxes(a: &Plane, u: &[f64], v: &[f64], (ny, nx): (usize, usize)) -> Vec<[f64; 3]> {
    let (w, h) = (a.width, a.height);
    (0..ny * nx).into_par_iter().filter_map(|n| {
        let (i, j) = (n / nx, n % nx);
        let (y0, y1, x0, x1) = (i * h / ny, (i + 1) * h / ny, j * w / nx, (j + 1) * w / nx);
        let mut part = a.cut(y0, y1, x0, x1).data;
        (!part.is_empty()).then(|| {
            [stats::median64(&u[x0..x1]), stats::median64(&v[y0..y1]), percentile(&mut part, 30.0)]
        })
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
    let terms: Vec<Vec<f64>> = points.iter().map(|[u, v, _]| {
        (0..=degree).flat_map(|i| powers(*v, degree - i).map(move |v| u.powi(i as i32) * v)).collect()
    }).collect();
    let z: Vec<f64> = points.iter().map(|p| p[2]).collect();
    let mut ok = vec![true; z.len()];
    let count = (degree + 1) * (degree + 2) / 2;
    let mut k = vec![0.0; count];
    for _ in 0..8 {
        let rows: Vec<Vec<f64>> = terms.iter().zip(&ok).filter(|(_, ok)| **ok).map(|(t, _)| t.clone()).collect();
        k = stats::least_squares(&rows, &chosen(&z, &ok), 0.0)
            .or_else(|| stats::least_squares(&rows, &chosen(&z, &ok), 1e-9)).unwrap_or(k);
        let rest: Vec<f64> = terms.iter().zip(&z).map(|(t, z)| z - t.iter().zip(&k).map(|(t, k)| t * k).sum::<f64>()).collect();
        // Rejet dissymétrique : ce qui dépasse du fond est de la nébuleuse, pas du gradient
        let s = spread(&chosen(&rest, &ok));
        let new: Vec<bool> = rest.iter().map(|r| *r < s && *r > -3.5 * s).collect();
        if new.iter().filter(|v| **v).count() < 4 * count || new == ok {
            break;
        }
        ok = new;
    }
    Surface::Poly { degree, k }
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
        zones.iter().all(|[x, y, r]| (pu - (2.0 * x - 1.0)).hypot((pv - (2.0 * y - 1.0)) * ratio) > 2.0 * r)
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
}
