//! Netteté optique : mesure la forme des étoiles autour de chaque tuile, puis annule ce flou par
//! Richardson-Lucy amorti. Même calcul que `sharpen_optics` en Python, avec des convolutions par
//! transformée de Fourier sur la tuile entière.

use crate::blur::{blur, lowest, mirror};
use crate::dispatch;
use crate::exact::Line;
use crate::math;
use rayon::prelude::*;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rustfft::{Fft, FftPlanner, FftPlannerScalar};
use std::sync::Arc;

const PSF: usize = 31;
const HALF: usize = PSF / 2;

pub struct Settings {
    pub tile: usize,
    pub rounds: usize,
    pub noise: f64,
    /// Socle positif exigé par Richardson-Lucy
    pub level: f32,
    pub mix: f32,
    pub saturated: f32,
    /// Transformées propres au processeur : plus rapides, mais l'image change un peu d'un appareil à l'autre
    pub fast: bool,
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

/// Forme moyenne des 60 étoiles utilisables les plus proches ; None s'il y en a trop peu.
fn local_psf(a: &[f32], width: usize, stars: &[[f64; 2]], cx: f64, cy: f64) -> Option<Vec<f32>> {
    const CUT: usize = PSF + 6;
    let height = a.len() / width;
    let mut near: Vec<(f64, [f64; 2])> =
        stars.iter().map(|s| ((s[0] - cx).powi(2) + (s[1] - cy).powi(2), *s)).collect();
    near.sort_by(|p, q| p.0.total_cmp(&q.0));
    let mut cuts: Vec<Vec<f32>> = Vec::with_capacity(60);
    for (_, [x, y]) in near.into_iter().take(60) {
        let (left, top) = (x as f32 - (CUT / 2) as f32, y as f32 - (CUT / 2) as f32);
        let (x0, y0) = (left.floor(), top.floor());
        let (fx, fy) = (left - x0, top - y0);
        let at = |dy: usize, dx: usize| {
            let v = (y0 as isize + dy as isize).clamp(0, height as isize - 1) as usize;
            let u = (x0 as isize + dx as isize).clamp(0, width as isize - 1) as usize;
            a[v * width + u]
        };
        let pixel = |j: usize, i: usize| {
            (1.0 - fy) * ((1.0 - fx) * at(j, i) + fx * at(j, i + 1))
                + fy * ((1.0 - fx) * at(j + 1, i) + fx * at(j + 1, i + 1))
        };
        let last = CUT - 1;
        let mut edge: Vec<f32> =
            (0..CUT).flat_map(|i| [pixel(0, i), pixel(last, i), pixel(i, 0), pixel(i, last)]).collect();
        let sky = median(&mut edge);
        let cut: Vec<f32> = (0..PSF * PSF).map(|n| pixel(n / PSF + 3, n % PSF + 3) - sky).collect();
        let total: f64 = cut.iter().map(|&v| v as f64).sum();
        if total > 0.0 {
            cuts.push(cut.iter().map(|v| v / total as f32).collect());
        }
    }
    if cuts.len() < 12 {
        return None;
    }
    let mut column = vec![0.0f32; cuts.len()];
    let mut psf: Vec<f64> = (0..PSF * PSF)
        .map(|i| {
            column.iter_mut().zip(&cuts).for_each(|(c, cut)| *c = cut[i]);
            median(&mut column) as f64
        })
        .collect();
    // Le halo est trop faible pour être lu pixel par pixel : son bruit ajouterait de la lumière
    // aux étoiles. On prend la médiane de chaque anneau, moins le niveau du bord.
    let distance = |i: usize| {
        let (y, x) = ((i / PSF) as f64 - HALF as f64, (i % PSF) as f64 - HALF as f64);
        math::hypot(y, x)
    };
    let mut halo: Vec<f64> = (0..=HALF)
        .map(|k| {
            let mut ring: Vec<f32> = (0..PSF * PSF)
                .filter(|&i| distance(i).round_ties_even() as usize == k)
                .map(|i| psf[i] as f32)
                .collect();
            median(&mut ring) as f64
        })
        .collect();
    let border = halo[HALF - 2..].iter().sum::<f64>() / 3.0;
    let mut least = f64::INFINITY;
    for v in &mut halo {
        least = least.min((*v - border).max(0.0));
        *v = least;
    }
    for (i, v) in psf.iter_mut().enumerate() {
        let d = distance(i);
        if d > 5.0 {
            let k = d as usize;
            *v = match k.cmp(&HALF) {
                std::cmp::Ordering::Less => halo[k] + (halo[k + 1] - halo[k]) * (d - k as f64),
                std::cmp::Ordering::Equal if d == k as f64 => halo[HALF],
                _ => 0.0,
            };
        }
        *v = v.max(0.0);
    }
    let sum: f64 = psf.iter().sum();
    Some(psf.iter().map(|v| (v / sum) as f32).collect())
}

/// Transformées d'un carré de `n` pixels de côté. Le spectre est rangé par colonnes.
struct Fourier {
    n: usize,
    forward: Arc<dyn RealToComplex<f32>>,
    backward: Arc<dyn ComplexToReal<f32>>,
    down: Arc<dyn Fft<f32>>,
    up: Arc<dyn Fft<f32>>,
}

struct Work {
    square: Vec<f32>,
    rows: Vec<Complex32>,
    columns: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

#[inline(always)]
fn turn_body(from: &[Complex32], width: usize, to: &mut [Complex32]) {
    const SIDE: usize = 16;
    let height = from.len() / width;
    for y0 in (0..height).step_by(SIDE) {
        for x0 in (0..width).step_by(SIDE) {
            for x in x0..(x0 + SIDE).min(width) {
                for y in y0..(y0 + SIDE).min(height) {
                    to[x * height + y] = from[y * width + x];
                }
            }
        }
    }
}

dispatch! { fn turn(from: &[Complex32], width: usize, to: &mut [Complex32]) => turn_body }

#[inline(always)]
fn times_body(a: &mut [Complex32], k: &[Complex32], sign: f32) {
    for (a, k) in a.iter_mut().zip(k) {
        let im = sign * k.im;
        *a = Complex32::new(a.re * k.re - a.im * im, a.re * im + a.im * k.re);
    }
}

dispatch! { fn times(a: &mut [Complex32], k: &[Complex32], sign: f32) => times_body }

impl Fourier {
    fn new(n: usize, fast: bool) -> Self {
        if !fast {
            let mut plan = FftPlannerScalar::<f32>::new();
            return Fourier {
                n,
                forward: Arc::new(Line::forward(n, &mut plan)),
                backward: Arc::new(Line::backward(n, &mut plan)),
                down: plan.plan_fft_forward(n),
                up: plan.plan_fft_inverse(n),
            };
        }
        let mut real = RealFftPlanner::<f32>::new();
        let mut whole = FftPlanner::<f32>::new();
        Fourier {
            n,
            forward: real.plan_fft_forward(n),
            backward: real.plan_fft_inverse(n),
            down: whole.plan_fft_forward(n),
            up: whole.plan_fft_inverse(n),
        }
    }

    fn work(&self) -> Work {
        let zero = Complex32::new(0.0, 0.0);
        let half = self.n / 2 + 1;
        let scratch = [
            self.forward.get_scratch_len(),
            self.backward.get_scratch_len(),
            self.down.get_inplace_scratch_len(),
            self.up.get_inplace_scratch_len(),
        ];
        Work {
            square: vec![0.0; self.n * self.n],
            rows: vec![zero; self.n * half],
            columns: vec![zero; self.n * half],
            scratch: vec![zero; scratch.into_iter().max().unwrap()],
        }
    }

    /// `square` -> `columns`.
    fn spectrum(&self, w: &mut Work) {
        let half = self.n / 2 + 1;
        for (line, out) in w.square.chunks_exact_mut(self.n).zip(w.rows.chunks_exact_mut(half)) {
            self.forward.process_with_scratch(line, out, &mut w.scratch).expect("tailles fixes");
        }
        turn(&w.rows, half, &mut w.columns);
        self.down.process_with_scratch(&mut w.columns, &mut w.scratch);
    }

    /// Flou de `a` (tuile de `width` pixels de large) par la forme `shape` ; en miroir si `sign` = -1.
    fn filter(&self, a: &[f32], width: usize, shape: &[Complex32], sign: f32, w: &mut Work, out: &mut [f32]) {
        let (n, half, height) = (self.n, self.n / 2 + 1, a.len() / width);
        for (y, line) in w.square.chunks_exact_mut(n).enumerate() {
            if y >= height + 2 * HALF {
                line.fill(0.0);
                continue;
            }
            let from = mirror(y as isize - HALF as isize, height) * width;
            line[HALF..HALF + width].copy_from_slice(&a[from..from + width]);
            crate::blur::extend(line, HALF, width);
            line[width + 2 * HALF..].fill(0.0);
        }
        self.spectrum(w);
        times(&mut w.columns, shape, sign);
        self.up.process_with_scratch(&mut w.columns, &mut w.scratch);
        turn(&w.columns, n, &mut w.rows);
        let scale = 1.0 / (n * n) as f32;
        for (y, out) in out.chunks_exact_mut(width).enumerate() {
            let line = &mut w.rows[(y + HALF) * half..(y + HALF + 1) * half];
            line[0].im = 0.0; // toujours nul pour une image réelle, à l'arrondi près
            if n % 2 == 0 {
                line[half - 1].im = 0.0;
            }
            let real = &mut w.square[..n];
            self.backward.process_with_scratch(line, real, &mut w.scratch).expect("tailles fixes");
            for (o, v) in out.iter_mut().zip(&real[HALF..]) {
                *o = v * scale;
            }
        }
    }

    fn shape(&self, psf: &[f32], w: &mut Work) -> Vec<Complex32> {
        w.square.fill(0.0);
        for (i, v) in psf.iter().enumerate() {
            let place = |k: usize| (k + self.n - HALF) % self.n;
            w.square[place(i / PSF) * self.n + place(i % PSF)] = *v;
        }
        self.spectrum(w);
        w.columns.clone()
    }
}

/// Rapport entre l'image et l'estimation floutée. L'amortissement évite d'amplifier le bruit.
#[inline(always)]
fn ratio_body(a: &[f32], calm: f32, blurred: &mut [f32]) {
    for (b, a) in blurred.iter_mut().zip(a) {
        let base = if *b > 1e-7 { *b } else { 1e-7 };
        let excess = a - base;
        let damp = excess * excess;
        *b = 1.0 + damp / (damp + calm) * excess / base;
    }
}

dispatch! { fn ratio(a: &[f32], calm: f32, blurred: &mut [f32]) => ratio_body }

fn sharpen_block(block: &[f32], sky: &[f32], width: usize, psf: &[f32], s: &Settings, f: &Fourier, w: &mut Work) -> Vec<f32> {
    let n = block.len();
    let shape = f.shape(psf, w);
    let raised: Vec<f32> = block.iter().zip(sky).map(|(b, k)| (b - (k - s.level)).max(1e-7)).collect();
    let calm = ((2.0 * s.noise) * (2.0 * s.noise)) as f32;
    let mut sharp = raised.clone();
    let (mut one, mut two) = (vec![0.0f32; n], vec![0.0f32; n]);
    for _ in 0..s.rounds {
        f.filter(&sharp, width, &shape, 1.0, w, &mut one);
        ratio(&raised, calm, &mut one);
        f.filter(&one, width, &shape, -1.0, w, &mut two);
        sharp.iter_mut().zip(&two).for_each(|(e, k)| *e *= k);
    }
    // Pas d'anneau noir autour des étoiles : jamais plus sombre que le voisinage
    blur(block, width, 1.0, &mut one);
    lowest(&one, width, 3, &mut two);
    let margin = (0.5 * s.noise) as f32;
    for i in 0..n {
        sharp[i] = (sharp[i] + (sky[i] - s.level)).max(block[i].min(two[i] - margin));
    }
    // Affiner n'est pas éclaircir : la lumière gagnée en trop dans un voisinage est reprise là où
    // elle a été ajoutée, au cœur des étoiles
    let mut extra = raised;
    extra.iter_mut().zip(sharp.iter().zip(block)).for_each(|(e, (s, b))| *e = s - b);
    blur(&extra, width, 14.0, &mut one);
    extra.iter_mut().for_each(|e| *e = e.max(0.0));
    blur(&extra, width, 14.0, &mut two);
    for i in 0..n {
        sharp[i] -= extra[i] * (one[i].max(0.0) / two[i].max(1e-12)).min(1.0);
    }
    // Cœur saturé : forme inconnue
    if block.iter().any(|&b| b > s.saturated) {
        extra.iter_mut().zip(block).for_each(|(e, &b)| *e = if b > s.saturated { -1.0 } else { 0.0 });
        lowest(&extra, width, 4, &mut one);
        blur(&one, width, 2.0, &mut two);
    } else {
        two.fill(0.0);
    }
    for i in 0..n {
        sharp[i] = block[i] + s.mix * (1.0 + two[i]) * (sharp[i] - block[i]);
    }
    sharp
}

/// Ajoute à `out` les tuiles `tiles` (coin haut, coin gauche), pondérées par `ramp`.
#[allow(clippy::too_many_arguments)]
pub fn sharpen(a: &[f32], sky: &[f32], width: usize, stars: &[[f64; 2]], tiles: &[(isize, isize)], ramp: &[f32], s: &Settings, out: &mut [f32]) {
    let height = a.len() / width;
    let side = s.tile + 2 * HALF;
    let n = (side..).find(|&n| {
        let mut m = n;
        for p in [2, 3, 5] {
            while m % p == 0 {
                m /= p;
            }
        }
        n % 2 == 0 && m == 1
    });
    let fourier = Fourier::new(n.unwrap(), s.fast);
    let span = |at: isize, n: usize| (at.max(0) as usize, ((at + s.tile as isize) as usize).min(n));
    let done: Vec<Vec<f32>> = tiles
        .par_iter()
        .with_max_len(1)
        .map_init(
            || fourier.work(),
            |work, &(y, x)| {
                let ((y0, y1), (x0, x1)) = (span(y, height), span(x, width));
                let cut = |a: &[f32]| -> Vec<f32> {
                    (y0..y1).flat_map(|v| a[v * width + x0..v * width + x1].iter().copied()).collect()
                };
                let block = cut(a);
                let psf = local_psf(a, width, stars, (x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0);
                match psf {
                    Some(psf) => sharpen_block(&block, &cut(sky), x1 - x0, &psf, s, &fourier, work),
                    None => block,
                }
            },
        )
        .collect();
    // Toujours dans le même ordre : le résultat ne dépend pas du nombre de cœurs
    for (tile, &(y, x)) in done.iter().zip(tiles) {
        let ((y0, _), (x0, x1)) = (span(y, height), span(x, width));
        for (j, line) in tile.chunks_exact(x1 - x0).enumerate() {
            let k = ramp[(y0 as isize - y) as usize + j];
            let ramp = &ramp[(x0 as isize - x) as usize..];
            let at = (y0 + j) * width + x0;
            for ((o, v), r) in out[at..at + x1 - x0].iter_mut().zip(line).zip(ramp) {
                *o += v * (k * r);
            }
        }
    }
}
