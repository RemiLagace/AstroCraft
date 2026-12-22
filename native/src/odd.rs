//! Pixels défectueux d'une image brute. Même règle que `odd_pixels` en Python.
//!
//! La médiane du voisinage coûte cher. On compte donc d'abord les voisins nettement plus sombres ou
//! plus clairs : sans majorité, le pixel ne peut pas s'écarter de la médiane, et il est réglé.

use crate::dispatch;
use rayon::prelude::*;

const BAND: usize = 64;

struct Look<'a> {
    a: &'a [f32],
    height: usize,
    width: usize,
    /// Écart entre deux pixels de même couleur, et nombre de voisins de chaque côté
    step: usize,
    reach: usize,
}

/// Coordonnée ramenée dans l'image, au dernier pixel de la même couleur.
fn hold(v: isize, n: usize, step: usize) -> usize {
    let (s, n) = (step as isize, n as isize);
    if v < 0 {
        v.rem_euclid(s) as usize
    } else if v >= n {
        let last = n - 1 - (n - 1 - v).rem_euclid(s);
        last.max(0) as usize
    } else {
        v as usize
    }
}

impl Look<'_> {
    /// Médiane du voisinage.
    fn local(&self, y: usize, x: usize) -> f32 {
        let r = (self.reach * self.step) as isize;
        let mut near = [0.0f32; 25];
        let mut n = 0;
        for dy in (-r..=r).step_by(self.step) {
            let row = hold(y as isize + dy, self.height, self.step) * self.width;
            for dx in (-r..=r).step_by(self.step) {
                near[n] = self.a[row + hold(x as isize + dx, self.width, self.step)];
                n += 1;
            }
        }
        let near = &mut near[..n];
        let (_, middle, _) = near.select_nth_unstable_by(n / 2, f32::total_cmp);
        *middle
    }

    fn excess(&self, y: usize, x: usize) -> f32 {
        self.a[y * self.width + x] - self.local(y, x)
    }

    /// Plus fort et plus faible écart des huit voisins.
    fn around(&self, y: usize, x: usize) -> (f32, f32) {
        let (mut most, mut least) = (f32::NEG_INFINITY, f32::INFINITY);
        for v in y.saturating_sub(1)..(y + 2).min(self.height) {
            for u in x.saturating_sub(1)..(x + 2).min(self.width) {
                if (v, u) != (y, x) {
                    let e = self.excess(v, u);
                    most = most.max(e);
                    least = least.min(e);
                }
            }
        }
        (most, least)
    }
}

/// Compte les voisins sous `centre - limit` et au-dessus de `centre + limit`.
#[inline(always)]
fn count_body(rows: &[&[f32]], centre: &[f32], step: usize, limit: f32, below: &mut [i32], above: &mut [i32]) {
    let w = centre.len();
    below.fill(0);
    above.fill(0);
    let (below, above) = (&mut below[..w], &mut above[..w]);
    for row in rows {
        for i in 0..rows.len() {
            let near = &row[i * step..i * step + w];
            for x in 0..w {
                below[x] += (near[x] < centre[x] - limit) as i32;
                above[x] += (near[x] > centre[x] + limit) as i32;
            }
        }
    }
}

dispatch! {
    fn count(rows: &[&[f32]], centre: &[f32], step: usize, limit: f32, below: &mut [i32], above: &mut [i32])
        => count_body
}

fn median(v: &mut [f32]) -> f32 {
    let n = v.len();
    let (low, &mut high, _) = v.select_nth_unstable_by(n / 2, f32::total_cmp);
    if n % 2 == 1 {
        high
    } else {
        0.5 * (low.iter().copied().max_by(f32::total_cmp).unwrap() + high)
    }
}

/// Positions à plat et valeurs de remplacement.
pub fn odd(a: &[f32], width: usize, colours: bool) -> (Vec<i64>, Vec<f32>) {
    let height = a.len() / width;
    let (step, reach) = if colours { (2, 1) } else { (1, 2) };
    let look = Look { a, height, width, step, reach };
    let mut sample: Vec<f32> = (0..height.div_ceil(5))
        .into_par_iter()
        .flat_map_iter(|y| {
            let look = &look;
            (0..width).step_by(5).map(move |x| look.excess(5 * y, x).abs())
        })
        .collect();
    let mut noise = 1.4826 * median(&mut sample) as f64;
    drop(sample);
    if noise == 0.0 {
        noise = 1e-9;
    }
    let limit = (8.0 * noise) as f32;
    // Un peu moins : l'arrondi ne doit écarter aucun pixel que la règle exacte garderait
    let loose = limit * 0.999;
    let pad = reach * step;
    let side = 2 * reach + 1;
    let need = (side * side / 2 + 1) as i32;
    let found: Vec<(Vec<i64>, Vec<f32>)> = (0..height.div_ceil(BAND))
        .into_par_iter()
        .map(|band| {
            let (first, last) = (band * BAND, ((band + 1) * BAND).min(height));
            // Lignes prolongées de chaque côté, pour compter sans cas particulier au bord
            let wide = width + 2 * pad;
            let mut lines = vec![0.0f32; (last - first + 2 * pad) * wide];
            for (i, line) in lines.chunks_exact_mut(wide).enumerate() {
                let y = hold((first + i) as isize - pad as isize, height, step) * width;
                line[pad..pad + width].copy_from_slice(&a[y..y + width]);
                for j in 0..pad {
                    line[j] = a[y + hold(j as isize - pad as isize, width, step)];
                    line[pad + width + j] = a[y + hold((width + j) as isize, width, step)];
                }
            }
            let (mut below, mut above) = (vec![0i32; width], vec![0i32; width]);
            let (mut places, mut values) = (Vec::new(), Vec::new());
            for y in first..last {
                let rows: Vec<&[f32]> = (0..side)
                    .map(|i| {
                        let at = (y - first + i * step) * wide;
                        &lines[at..at + wide]
                    })
                    .collect();
                let centre = &a[y * width..(y + 1) * width];
                count(&rows, centre, step, loose, &mut below, &mut above);
                for x in 0..width {
                    if below[x] < need && above[x] < need {
                        continue;
                    }
                    let e = look.excess(y, x);
                    if !(e.abs() > limit) {
                        continue;
                    }
                    let (most, least) = look.around(y, x);
                    if (e > limit && most < 0.25 * e) || (e < -limit && least > 0.25 * e) {
                        places.push((y * width + x) as i64);
                        values.push(look.local(y, x));
                    }
                }
            }
            (places, values)
        })
        .collect();
    let (mut places, mut values) = (Vec::new(), Vec::new());
    for (p, v) in found {
        places.extend(p);
        values.extend(v);
    }
    (places, values)
}
