//! Droite la plus marquée d'une image : sommes le long de toutes les droites possibles (transformée
//! de Radon rapide), par tronçons de plusieurs longueurs. Même calcul que `_best_line` en Python.

use crate::dispatch;
use numpy::ndarray::ArrayView2;
use rayon::prelude::*;

pub struct Found {
    pub view: usize,
    pub size: usize,
    pub shift: usize,
    pub row: usize,
    pub x: i64,
    pub score: f64,
}

/// Bout à bout : `lower` décalé de `shift` sous `upper`.
#[inline(always)]
fn join_body(upper: &[f32], lower: &[f32], shift: usize, out: &mut [f32]) {
    let end = out.len() - shift;
    for ((o, a), b) in out[..end].iter_mut().zip(&upper[..end]).zip(&lower[shift..]) {
        *o = a + b;
    }
    out[end..].copy_from_slice(&upper[end..]);
}

dispatch! { fn join(upper: &[f32], lower: &[f32], shift: usize, out: &mut [f32]) => join_body }

/// Note de chaque départ d'une droite : signal moins le plus brillant de ses deux côtés.
#[inline(always)]
fn score_body(total: &[f32], count: &[f32], least: f32, width: usize, side: &mut [f32], out: &mut [f32]) {
    let n = total.len();
    let mut sum = [0.0f32; 1];
    // Moyenne de 8 pixels, de x - 4 à x + 3
    for x in 4..n - 3 {
        let t: &[f32; 8] = total[x - 4..x + 4].try_into().unwrap();
        side[x] = 0.125 * (((t[0] + t[1]) + (t[2] + t[3])) + ((t[4] + t[5]) + (t[6] + t[7])));
    }
    for x in (0..4).chain(n - 3..n) {
        sum[0] = total[x.saturating_sub(4)..(x + 4).min(n)].iter().sum();
        side[x] = 0.125 * sum[0];
    }
    let force = (width as f32).sqrt();
    for x in 7..n - 7 {
        let core = if width == 1 { total[x] } else { (total[x - 1] + total[x] + total[x + 1]) / 3.0 };
        let beside = if side[x - 7] > side[x + 7] { side[x - 7] } else { side[x + 7] };
        let weight = count[x].sqrt();
        let weight = if weight > least { weight } else { least };
        out[x] = (core - beside) * force / weight;
    }
}

dispatch! {
    fn score(total: &[f32], count: &[f32], least: f32, width: usize, side: &mut [f32], out: &mut [f32])
        => score_body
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

/// Meilleure droite parmi ces tronçons : (note, ligne du tableau, x).
fn best_of(total: &[f32], count: &[f32], span: usize, size: usize, margin: usize) -> Option<(f64, usize, usize)> {
    let least = (size as f64 * 0.4).sqrt() as f32;
    let mut best: Option<(f64, usize, usize)> = None;
    for width in [1, 3] {
        let rows: Vec<(f32, usize, Vec<f32>)> = total
            .par_chunks_exact(span)
            .zip(count.par_chunks_exact(span))
            .enumerate()
            .with_min_len(8)
            .map_init(
                || (vec![0.0f32; span], vec![-9.0f32; span]),
                |(side, out), (r, (total, count))| {
                    score(total, count, least, width, side, out);
                    let mut top = (f32::NEG_INFINITY, 0);
                    for (x, &v) in out.iter().enumerate() {
                        if v > top.0 {
                            top = (v, x);
                        }
                    }
                    let sample = if r % 7 == 0 {
                        out[margin.min(span - 7)..span - 7].iter().step_by(5).copied().collect()
                    } else {
                        Vec::new()
                    };
                    (top.0, top.1, sample)
                },
            )
            .collect();
        let mut sample: Vec<f32> = rows.iter().flat_map(|r| r.2.iter().copied()).collect();
        let spread = if sample.is_empty() {
            0.0
        } else {
            let middle = median(&mut sample);
            sample.iter_mut().for_each(|v| *v = (*v - middle).abs());
            1.4826 * median(&mut sample) as f64
        };
        let mut top = (f32::NEG_INFINITY, 0, 0);
        for (r, row) in rows.iter().enumerate() {
            if row.0 > top.0 {
                top = (row.0, r, row.1);
            }
        }
        let note = top.0 as f64 / spread.max(1.0);
        if best.is_none_or(|b| note > b.0) {
            best = Some((note, top.1, top.2));
        }
    }
    best
}

/// `cover` : part de pixels connus de chaque point de `image`. Rien sous la note `least`.
pub fn best_line(image: ArrayView2<f32>, cover: ArrayView2<f32>, least: f64) -> Option<Found> {
    let mut best: Option<Found> = None;
    for view in 0..4 {
        // Quatre orientations, pour que toute droite penche de 0 à 45 degrés vers la droite
        let turn = |a: ArrayView2<f32>| {
            let a = if view & 2 != 0 { a.reversed_axes() } else { a };
            let (h, w) = a.dim();
            let mut out = vec![0.0f32; h * (w + h)];
            for (y, row) in out.chunks_exact_mut(w + h).enumerate() {
                for (x, o) in row[h..].iter_mut().enumerate() {
                    *o = a[[y, if view & 1 != 0 { w - 1 - x } else { x }]];
                }
            }
            (out, h, w)
        };
        let (values, h, w) = turn(image);
        let (known, _, _) = turn(cover);
        // Une droite peut entrer dans l'image par le côté : départ jusqu'à -h
        let span = w + h;
        let full = h.next_power_of_two();
        let shortest = full / 8;
        let mut now = [values, known];
        let (mut size, mut blocks) = (1, h);
        while blocks > 1 {
            let old = blocks;
            size *= 2;
            blocks = old.div_ceil(2);
            // Tronçons `first`, `first` + 2... prolongés par leur suivant
            let pile = |old_data: &[f32], first: usize, blocks: usize| {
                let mut out = vec![0.0f32; size * blocks * span];
                out.par_chunks_exact_mut(span).with_min_len(16).enumerate().for_each(|(r, out)| {
                    let (s, b) = (r / blocks, r % blocks);
                    let row = |b: usize| {
                        let at = (s / 2 * old + b) * span;
                        &old_data[at..at + span]
                    };
                    let upper = row(first + 2 * b);
                    if first + 2 * b + 1 < old {
                        join(upper, row(first + 2 * b + 1), s.div_ceil(2), out);
                    } else {
                        out.copy_from_slice(upper);
                    }
                });
                out
            };
            let mut keep = |total: &[f32], count: &[f32], blocks: usize, top: usize| {
                if let Some((note, r, x)) = best_of(total, count, span, size, h) {
                    if note > best.as_ref().map_or(least, |b| b.score) {
                        best = Some(Found {
                            view,
                            size,
                            shift: r / blocks,
                            row: top + r % blocks * size,
                            x: x as i64 - h as i64,
                            score: note,
                        });
                    }
                }
            };
            if size == shortest && old > 2 {
                // Les plus courts se chevauchent à moitié : une courte traînée à cheval sur deux
                // tronçons perdrait sinon la moitié de son signal dans chacun
                let n = (old - 1) / 2;
                keep(&pile(&now[0], 1, n), &pile(&now[1], 1, n), n, size / 2);
            }
            now = [pile(&now[0], 0, blocks), pile(&now[1], 0, blocks)];
            if size >= shortest {
                keep(&now[0], &now[1], blocks, 0);
            }
        }
    }
    best
}
