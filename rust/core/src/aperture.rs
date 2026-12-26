//! Mesures d'une étoile dans un cercle : lumière, centre pondéré, rayon à mi-lumière. Mêmes
//! définitions que SEP (`sum_circle`, `winpos`, `flux_radius`).

use crate::Plane;
use astrocraft_native::math;

/// Rayon où un pixel n'est que partiellement dans le cercle.
const CORNER: f64 = 0.7072;

/// Lignes ou colonnes à parcourir autour de `c`.
fn range(c: f64, r: f64, n: usize) -> std::ops::Range<usize> {
    let low = (c - r + 0.5).max(0.0) as usize;
    let high = (c + r + 1.4999999).max(0.0) as usize;
    low.min(n)..high.min(n)
}

/// Appelle `f(dx, dy, valeur, part du pixel dans le cercle)`.
fn inside(a: &Plane, x: f64, y: f64, r: f64, parts: usize, mut f: impl FnMut(f64, f64, f64, f64)) {
    let (inner, outer) = ((r - CORNER).max(0.0).powi(2), (r + CORNER).powi(2));
    let step = 1.0 / parts as f64;
    let first = 0.5 * (step - 1.0);
    for iy in range(y, r, a.height) {
        for ix in range(x, r, a.width) {
            let (dx, dy) = (ix as f64 - x, iy as f64 - y);
            let d = dx * dx + dy * dy;
            if d >= outer {
                continue;
            }
            let mut part = 1.0;
            if d > inner {
                let count = (0..parts * parts)
                    .filter(|k| {
                        let u = dx + first + (k % parts) as f64 * step;
                        let v = dy + first + (k / parts) as f64 * step;
                        u * u + v * v < r * r
                    })
                    .count();
                part = count as f64 * step * step;
            }
            f(dx, dy, a.at(ix, iy) as f64, part);
        }
    }
}

pub fn flux(a: &Plane, x: f64, y: f64, r: f64) -> f64 {
    let mut sum = 0.0;
    inside(a, x, y, r, 5, |_, _, v, part| sum += v * part);
    sum
}

/// Centre pondéré par une gaussienne de largeur `sigma`, affiné par étapes.
pub fn centre(a: &Plane, mut x: f64, mut y: f64, sigma: f64) -> (f64, f64) {
    let k = 1.0 / (2.0 * sigma * sigma);
    for _ in 0..16 {
        let (mut sum, mut mx, mut my) = (0.0, 0.0, 0.0);
        inside(a, x, y, 4.0 * sigma, 11, |dx, dy, v, part| {
            let v = v * part * math::exp(-(dx * dx + dy * dy) * k);
            sum += v;
            mx += v * dx;
            my += v * dy;
        });
        if sum <= 0.0 {
            break;
        }
        let (dx, dy) = (mx / sum, my / sum);
        x += 2.0 * dx;
        y += 2.0 * dy;
        if dx * dx + dy * dy < 1e-8 {
            break;
        }
    }
    (x, y)
}

/// Rayon contenant la moitié de `total`.
pub fn half_radius(a: &Plane, x: f64, y: f64, most: f64, total: f64) -> f64 {
    const RINGS: usize = 64;
    const PARTS: usize = 5;
    let step = most / RINGS as f64;
    let mut rings = [0.0; RINGS];
    let size = 1.0 / PARTS as f64;
    let first = 0.5 * (size - 1.0);
    for iy in range(y, most, a.height) {
        for ix in range(x, most, a.width) {
            let v = a.at(ix, iy) as f64 * size * size;
            for k in 0..PARTS * PARTS {
                let dx = ix as f64 - x + first + (k % PARTS) as f64 * size;
                let dy = iy as f64 - y + first + (k / PARTS) as f64 * size;
                let ring = (math::hypot(dx, dy) / step) as usize;
                if ring < RINGS {
                    rings[ring] += v;
                }
            }
        }
    }
    let wanted = 0.5 * total;
    if wanted <= 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    for (i, v) in rings.iter().enumerate() {
        if sum + v >= wanted {
            return step * (i as f64 + (wanted - sum) / v);
        }
        sum += v;
    }
    most
}
