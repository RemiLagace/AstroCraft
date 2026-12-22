//! Remplit les trous à partir du voisinage, du plus fin au plus grossier (pyramide d'images).

use crate::dispatch;
use rayon::prelude::*;

const TAPS: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];

struct Level {
    height: usize,
    width: usize,
    /// Somme pondérée des pixels connus, puis part de pixels connus
    values: Vec<f32>,
    weights: Vec<f32>,
}

fn mirror(v: isize, n: usize) -> usize {
    let last = n as isize - 1;
    let v = v.abs();
    (if v > last { 2 * last - v } else { v }) as usize
}

/// Réduit de moitié une ligne déjà réduite en hauteur.
#[inline(always)]
fn halve_body(line: &[f32], out: &mut [f32]) {
    let w = line.len();
    let safe = ((w - 1) / 2).max(1);
    for x in 1..safe {
        let s: &[f32; 5] = line[2 * x - 2..2 * x + 3].try_into().unwrap();
        out[x] = (s[0] + s[4]) * TAPS[0] + (s[1] + s[3]) * TAPS[1] + s[2] * TAPS[2];
    }
    for x in std::iter::once(0).chain(safe..out.len()) {
        out[x] = (0..5).map(|i| TAPS[i] * line[mirror((2 * x + i) as isize - 2, w)]).sum();
    }
}

dispatch! { fn halve(line: &[f32], out: &mut [f32]) => halve_body }

#[inline(always)]
fn gather_body(a: &[f32], hole: &[u8], k: f32, values: &mut [f32], weights: &mut [f32]) {
    for i in 0..a.len() {
        let known = hole[i] == 0;
        values[i] += if known { k * a[i] } else { 0.0 };
        weights[i] += if known { k } else { 0.0 };
    }
}

dispatch! {
    fn gather(a: &[f32], hole: &[u8], k: f32, values: &mut [f32], weights: &mut [f32]) => gather_body
}

#[inline(always)]
fn add_body(a: &[f32], k: f32, out: &mut [f32]) {
    for (o, v) in out.iter_mut().zip(a) {
        *o += k * v;
    }
}

dispatch! { fn add(a: &[f32], k: f32, out: &mut [f32]) => add_body }

/// Niveau suivant. `sum` ajoute une ligne de la source, avec son poids, aux deux lignes données.
fn down(height: usize, width: usize, sum: impl Fn(usize, f32, &mut [f32], &mut [f32]) + Sync) -> Level {
    let (h, w) = (height.div_ceil(2), width.div_ceil(2));
    let (mut values, mut weights) = (vec![0.0f32; h * w], vec![0.0f32; h * w]);
    values.par_chunks_mut(w).zip(weights.par_chunks_mut(w)).enumerate().for_each_init(
        || (vec![0.0f32; width], vec![0.0f32; width]),
        |(v, k), (y, (values, weights))| {
            v.fill(0.0);
            k.fill(0.0);
            for (i, &tap) in TAPS.iter().enumerate() {
                sum(mirror((2 * y + i) as isize - 2, height), tap, v, k);
            }
            halve(v, values);
            halve(k, weights);
        },
    );
    Level { height: h, width: w, values, weights }
}

/// Ligne `y` de l'image doublée, comme `pyrUp` d'OpenCV.
fn up(source: &[f32], h: usize, w: usize, y: usize, line: &mut [f32], out: &mut [f32]) {
    line.fill(0.0);
    let s = y / 2;
    let row = |r: usize| &source[r * w..(r + 1) * w];
    let next = (s + 1).min(h - 1); // la dernière ligne est répétée
    if y % 2 == 0 {
        add(row(if s > 0 { s - 1 } else { 1 }), 0.125, line);
        add(row(s), 0.75, line);
        add(row(next), 0.125, line);
    } else {
        add(row(s), 0.5, line);
        add(row(next), 0.5, line);
    }
    double(line, out);
}

#[inline(always)]
fn double_body(line: &[f32], out: &mut [f32]) {
    let w = line.len();
    for (x, pair) in out.chunks_mut(2).enumerate() {
        let right = line[(x + 1).min(w - 1)];
        let left = if x > 0 { line[x - 1] } else { line[1] };
        pair[0] = 0.125 * (left + right) + 0.75 * line[x];
        if let Some(o) = pair.get_mut(1) {
            *o = 0.5 * (line[x] + right);
        }
    }
}

dispatch! { fn double(line: &[f32], out: &mut [f32]) => double_body }

#[inline(always)]
fn trust_body(values: &[f32], weights: &[f32], out: &mut [f32]) {
    for ((o, v), k) in out.iter_mut().zip(values).zip(weights) {
        // Là où le niveau fin a peu de données, on fait confiance au niveau grossier
        let trust = (k / 0.5).clamp(0.0, 1.0);
        *o = trust * (v / k.max(1e-6)) + (1.0 - trust) * *o;
    }
}

dispatch! { fn trust(values: &[f32], weights: &[f32], out: &mut [f32]) => trust_body }

pub fn fill(a: &[f32], hole: &[u8], width: usize, out: &mut [f32]) {
    let height = a.len() / width;
    if height.min(width) <= 8 || hole.par_iter().all(|&h| h == 0) {
        out.par_iter_mut().zip(a.par_iter().zip(hole)).for_each(|(o, (&v, &h))| *o = if h == 0 { v } else { 0.0 });
        return;
    }
    let mut levels = vec![down(height, width, |y, k, v, w| {
        let at = y * width..(y + 1) * width;
        gather(&a[at.clone()], &hole[at], k, v, w)
    })];
    loop {
        let last = levels.last().unwrap();
        if last.height.min(last.width) <= 8 || last.weights.par_iter().all(|&k| k >= 0.05) {
            break;
        }
        let next = down(last.height, last.width, |y, k, v, w| {
            let at = y * last.width..(y + 1) * last.width;
            add(&last.values[at.clone()], k, v);
            add(&last.weights[at], k, w);
        });
        levels.push(next);
    }
    let last = levels.pop().unwrap();
    let mut current = last.values;
    current.par_iter_mut().zip(&last.weights).for_each(|(v, k)| *v /= k.max(1e-6));
    let (mut h, mut w) = (last.height, last.width);
    while let Some(level) = levels.pop() {
        let mut finer = vec![0.0f32; level.values.len()];
        finer.par_chunks_mut(level.width).enumerate().for_each_init(
            || vec![0.0f32; w],
            |line, (y, out)| {
                up(&current, h, w, y, line, out);
                let at = y * level.width..(y + 1) * level.width;
                trust(&level.values[at.clone()], &level.weights[at], out);
            },
        );
        (current, h, w) = (finer, level.height, level.width);
    }
    out.par_chunks_mut(width).enumerate().for_each_init(
        || vec![0.0f32; w],
        |line, (y, out)| {
            up(&current, h, w, y, line, out);
            let at = y * width..(y + 1) * width;
            for ((o, &v), &h) in out.iter_mut().zip(&a[at.clone()]).zip(&hole[at]) {
                *o = if h == 0 { v } else { *o };
            }
        },
    );
}
