//! Alignement : trouve les étoiles de chaque pose et la transformation vers la référence.
//!
//! 1. détection des étoiles (SEP) ;
//! 2. appariement par triangles : les rapports de longueur des côtés ne changent ni avec la rotation
//!    (retournement au méridien compris), ni avec le décalage, ni avec l'échelle ;
//! 3. affinage par homographie sur toutes les étoiles communes.

use crate::cv::{self, project, Matrix};
use crate::fits::FitsImage;
use crate::stats::{argsort_down, median};
use crate::tree::{Point, Tree};
use crate::{aperture, geometry, Plane};
use astrocraft_native::math;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashSet};

const MAX_STARS: usize = 600;
const MIN_MATCHES: usize = 8;

/// Pixels défectueux d'une image brute : (positions à plat, valeurs de remplacement).
///
/// Un point chaud est seul ; une étoile éclaire toujours ses voisins, même très fine.
pub fn odd_pixels(a: &Plane, colours: bool) -> (Vec<i64>, Vec<f32>) {
    if a.width < 8 || a.height < 8 {
        return (Vec::new(), Vec::new());
    }
    astrocraft_native::odd::odd(&a.data, a.width, colours)
}

/// Pixels qui donnent exactement la même valeur sur toutes les poses (positions à plat).
///
/// Le bruit fait toujours varier un pixel vivant. Celui-ci ne mesure plus rien, même si sa valeur
/// ressemble au ciel et ne se remarque pas sur une seule photo ; idem pour une colonne morte.
pub fn stuck_pixels(images: &[FitsImage]) -> Vec<i64> {
    let (width, height) = (images[0].width, images[0].height);
    if images.iter().any(|i| (i.width, i.height, i.pixel_bytes()) != (width, height, images[0].pixel_bytes())) {
        return Vec::new();
    }
    let n = images[0].pixel_bytes();
    let found: Vec<i64> = (0..height)
        .into_par_iter()
        .flat_map_iter(|y| {
            let first = images[0].raw_row(0, y);
            let rows: Vec<&[u8]> = images[1..].iter().map(|i| i.raw_row(0, y)).collect();
            (0..width).filter(move |x| rows.iter().all(|r| r[x * n..(x + 1) * n] == first[x * n..(x + 1) * n]))
                .map(move |x| (y * width + x) as i64)
        })
        .collect();
    // Trop nombreux : ce sont des bords remplis ou une image sans bruit, pas des défauts
    if (found.len() as f64) < 0.01 * (width * height) as f64 { found } else { Vec::new() }
}

/// Valeurs plausibles pour des pixels morts : moyenne de voisins vivants de même couleur.
pub fn fill(a: &Plane, places: &[i64], colours: bool) -> Vec<f32> {
    let step = if colours { 2 } else { 1 };
    let dead: HashSet<i64> = places.iter().copied().collect();
    let (w, h) = (a.width as i64, a.height as i64);
    let middle = median(&a.every(0, 7, 0, 7).data) as f32;
    places
        .iter()
        .map(|&p| {
            let (x, y) = (p % w, p / w);
            for reach in [1i64, 2, 4] {
                // Plus loin seulement pour les amas
                let (mut sum, mut count) = (0.0, 0);
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (u, v) = ((x + dx * step).clamp(0, w - 1), (y + dy * step).clamp(0, h - 1));
                        let same = (u - x) % step == 0 && (v - y) % step == 0;
                        if same && !dead.contains(&(v * w + u)) {
                            sum += a.data[(v * w + u) as usize] as f64;
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    return (sum / count as f64) as f32;
                }
            }
            middle
        })
        .collect()
}

/// Étoile telle que SEP la décrit.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub x: f64,
    pub y: f64,
    pub peak: f64,
    pub a: f64,
    pub b: f64,
    pub flux: f64,
    pub flag: f64,
}

impl From<[f64; 7]> for Found {
    fn from([x, y, peak, a, b, flux, flag]: [f64; 7]) -> Found {
        Found { x, y, peak, a, b, flux, flag }
    }
}

pub struct Detected {
    /// Image sans son fond de ciel
    pub clean: Plane,
    pub stars: Option<Vec<Found>>,
    pub level: f64,
    pub noise: f64,
}

/// `tries` : seuils (en sigmas) et surfaces minimales à essayer l'un après l'autre ; dans un champ
/// trop dense, SEP abandonne et il faut être plus sévère.
pub fn detect(a: &Plane, tries: &[(f32, i32)]) -> Detected {
    let mut clean = Plane::new(a.width, a.height);
    let (level, noise) = astrocraft_native::background::background(&a.data, a.width, 64, &mut clean.data);
    clean.data.par_iter_mut().zip(&a.data).with_min_len(4096).for_each(|(c, v)| *c = v - *c);
    let stars = if noise > 0.0 {
        tries.iter().find_map(|&(level, area)| astrocraft_native::detect::extract(&clean.data, a.width, level, noise, area))
    } else {
        None
    };
    Detected { clean, stars: stars.map(|s| s.into_iter().map(Found::from).collect()), level, noise }
}

/// Étoiles triées par éclat : x, y, flux (coordonnées de l'image reçue).
pub fn find_stars(a: &Plane) -> Vec<[f64; 3]> {
    let binned = a.width * a.height > 6_000_000;
    let small;
    let a = if binned {
        let even = a.cut(0, a.height / 2 * 2, 0, a.width / 2 * 2);
        small = cv::resize_area(&even, even.width / 2, even.height / 2);
        &small
    } else {
        a
    };
    let found = detect(a, &[(8.0, 5), (30.0, 5), (100.0, 5)]);
    let stars: Vec<Found> = found.stars.unwrap_or_default().into_iter()
        .filter(|s| s.a < 12.0 && s.b > 0.4 && s.b / s.a > 0.4).collect();
    let order = argsort_down(&stars.iter().map(|s| s.flux).collect::<Vec<_>>());
    order
        .into_par_iter()
        .take(MAX_STARS)
        .filter_map(|i| {
            let s = &stars[i];
            let (x, y) = aperture::centre(&found.clean, s.x, s.y, s.a.max(0.8));
            // Photométrie d'ouverture : sert aussi à comparer la transparence du ciel entre poses
            let flux = aperture::flux(&found.clean, x, y, 5.0);
            // Centre du pixel regroupé -> coordonnées d'origine
            let (x, y) = if binned { (2.0 * x + 0.5, 2.0 * y + 0.5) } else { (x, y) };
            (x.is_finite() && y.is_finite() && flux > 0.0).then_some([x, y, flux])
        })
        .collect()
}

pub fn points(stars: &[[f64; 3]]) -> Vec<Point> {
    stars.iter().map(|s| [s[0], s[1]]).collect()
}

/// Triangles entre voisins : rapports des côtés, et sommets rangés selon la longueur du côté opposé.
pub(crate) fn triangles(p: &[Point]) -> (Vec<Point>, Vec<[usize; 3]>) {
    let tree = Tree::new(p);
    let mut seen = BTreeSet::new();
    for q in p {
        let near = tree.near(*q, 7.min(p.len()), f64::INFINITY);
        for i in 1..near.len() {
            for j in i + 1..near.len() {
                let mut t = [near[0].1, near[i].1, near[j].1];
                t.sort_unstable();
                seen.insert(t);
            }
        }
    }
    let gap = |a: usize, b: usize| math::hypot(p[a][0] - p[b][0], p[a][1] - p[b][1]);
    seen.into_iter()
        .filter_map(|t| {
            let mut sides = [(gap(t[1], t[2]), t[0]), (gap(t[0], t[2]), t[1]), (gap(t[0], t[1]), t[2])];
            sides.sort_by(|a, b| a.0.total_cmp(&b.0));
            let [a, b, c] = sides.map(|s| s.0);
            (a > 5.0 && a / c > 0.1).then_some(([a / c, b / c], sides.map(|s| s.1)))
        })
        .unzip()
}

/// Similitude exacte (moindres carrés) : décalage, rotation et échelle.
pub fn similarity(src: &[Point], dst: &[Point]) -> Matrix {
    let n = src.len() as f64;
    let mean = |p: &[Point], k: usize| p.iter().map(|q| q[k]).sum::<f64>() / n;
    let (sx, sy, dx, dy) = (mean(src, 0), mean(src, 1), mean(dst, 0), mean(dst, 1));
    let (mut re, mut im, mut size) = (0.0, 0.0, 0.0);
    for (s, d) in src.iter().zip(dst) {
        let (a, b, u, v) = (s[0] - sx, s[1] - sy, d[0] - dx, d[1] - dy);
        re += a * u + b * v;
        im += a * v - b * u;
        size += a * a + b * b;
    }
    let (re, im) = (re / size.max(1e-12), im / size.max(1e-12));
    [re, -im, dx - re * sx + im * sy, im, re, dy - im * sx - re * sy, 0.0, 0.0, 1.0]
}

pub fn apply(m: &Matrix, p: &[Point]) -> Vec<Point> {
    p.iter().map(|q| project(m, q[0], q[1]).into()).collect()
}

/// Paires (pose, référence) à moins de `radius` ; une étoile de référence ne sert qu'une fois.
pub(crate) fn pairs(m: &Matrix, src: &[Point], dst: &Tree, radius: f64) -> Vec<(usize, usize)> {
    let mut found: Vec<(f64, usize, usize)> = apply(m, src).iter().enumerate()
        .filter_map(|(i, p)| dst.nearest(*p, radius).map(|(d, j)| (d, i, j))).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = HashSet::new();
    let mut out: Vec<(usize, usize)> = found.into_iter().filter(|f| used.insert(f.2)).map(|f| (f.1, f.2)).collect();
    out.sort_by_key(|p| p.1);
    out
}

pub struct Match {
    /// Pose -> référence
    pub matrix: Matrix,
    pub pairs: Vec<(usize, usize)>,
    /// Écart typique en pixels
    pub error: f64,
}

pub fn find_match(stars: &[[f64; 3]], reference: &[[f64; 3]]) -> Option<Match> {
    if stars.len() < MIN_MATCHES || reference.len() < MIN_MATCHES {
        return None;
    }
    let (src, dst) = (points(stars), points(reference));
    let tree = Tree::new(&dst);
    let needed = MIN_MATCHES.max((0.15 * src.len().min(dst.len()) as f64) as usize);
    for bright in [60usize, 150, 300] {
        let some = &src[..bright.min(src.len())];
        let (shape_s, tri_s) = triangles(some);
        let (shape_d, tri_d) = triangles(&dst[..bright.min(dst.len())]);
        if tri_s.is_empty() || tri_d.is_empty() {
            continue;
        }
        let shapes = Tree::new(&shape_d);
        let mut candidates: Vec<(f64, usize, usize)> = shape_s.iter().enumerate()
            .filter_map(|(i, s)| shapes.nearest(*s, 0.004).map(|(d, j)| (d, i, j))).collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(usize, Matrix)> = None;
        for &(_, s, d) in candidates.iter().take(1500) {
            let m = similarity(&tri_s[s].map(|i| src[i]), &tri_d[d].map(|i| dst[i]));
            let scale = math::hypot(m[0], m[3]);
            if !(scale > 0.8 && scale < 1.25) {
                continue; // même instrument : l'échelle ne change presque pas
            }
            let count = some.iter().filter(|p| tree.nearest(project(&m, p[0], p[1]).into(), 4.0).is_some()).count();
            if count > best.as_ref().map_or(0, |b| b.0) {
                best = Some((count, m));
                if count as f64 > 0.7 * some.len() as f64 {
                    break;
                }
            }
        }
        let Some((_, mut m)) = best.filter(|b| b.0 >= MIN_MATCHES) else { continue };
        for radius in [8.0, 4.0, 2.0] {
            let found = pairs(&m, &src, &tree, radius);
            if found.len() < MIN_MATCHES {
                break;
            }
            let from: Vec<Point> = found.iter().map(|p| src[p.0]).collect();
            let to: Vec<Point> = found.iter().map(|p| dst[p.1]).collect();
            let fitted = if found.len() >= 25 { geometry::fit_robust(&from, &to, radius / 2.0) } else { Some(similarity(&from, &to)) };
            match fitted {
                Some(better) => m = better,
                None => break,
            }
        }
        let found = pairs(&m, &src, &tree, 2.0);
        if found.len() >= needed {
            let sum: f64 = found.iter().map(|&(i, j)| {
                let (x, y) = project(&m, src[i][0], src[i][1]);
                (x - dst[j][0]).powi(2) + (y - dst[j][1]).powi(2)
            }).sum();
            return Some(Match { matrix: m, error: (sum / found.len() as f64).sqrt(), pairs: found });
        }
    }
    None
}

/// Bord (px) que certaines poses ne couvrent pas.
pub fn margin(matrices: &[Matrix], width: usize, height: usize) -> usize {
    let (w, h) = (width as f64, height as f64);
    let mut worst = 0.0f64;
    for m in matrices {
        let p = apply(m, &[[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]]);
        let sorted = |k: usize| {
            let mut v: Vec<f64> = p.iter().map(|q| q[k]).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        let (x, y) = (sorted(0), sorted(1));
        worst = worst.max(x[1]).max(w - x[2]).max(y[1]).max(h - y[2]);
    }
    (worst.ceil() + 4.0).min(0.15 * w.min(h)) as usize
}
