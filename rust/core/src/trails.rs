//! Repérage des traînées de satellites et d'avions dans une image brute calibrée.
//!
//! Une traînée trop pâle pour être vue pixel par pixel ressort quand on additionne des centaines de
//! pixels le long de la bonne droite. On retire donc les étoiles et le fond, puis on additionne selon
//! toutes les droites possibles (`lines.rs`).

use crate::cv::{self, box_blur, dilate, resize_area, resize_linear, Border, Inter};
use crate::stats::{linspace, mad, median, median64};
use crate::Plane;
use astrocraft_native::math;
use ndarray::ArrayView2;

/// Extrémités puis demi-largeur : x0, y0, x1, y1, demi-largeur, en pixels de l'image d'origine.
pub type Trail = [f64; 5];
type Line = [f64; 4];

const COARSE: usize = 1024; // plus grand côté, en pixels, de l'image où l'on cherche les droites
const MAX_TRAILS: usize = 8; // au-delà, l'image est à rejeter, pas à réparer
/// Seuil en sigmas. Les alignements fortuits d'étoiles montent à 7,9 dans un champ très dense, et ils
/// reviendraient au même endroit sur toutes les images : rien ne pourrait boucher ces trous-là.
const DETECT: f64 = 8.5;
const DOUBT: f64 = 7.2; // entre les deux, on regarde la droite ajustée de près avant de trancher
const HOT: f32 = 5.0; // au-dessus, en sigmas : une étoile, ou une traînée vive
const STAR: f32 = 1.5; // valeur donnée aux pixels brillants, en sigmas
const SURE: f64 = 8.0; // signal exigé le long de la droite ajustée dans les cas douteux
const REACH: usize = 30; // demi-largeur explorée autour d'une droite, en pixels réduits
const SIDE: usize = 2 * REACH + 1;

struct Flat {
    /// Image sans fond ni étoiles, en sigmas
    z: Plane,
    /// La même, avec les étoiles
    raw: Plane,
    hot: Plane<u8>,
    /// Astres très brillants : x, y, rayon
    bright: Vec<[f64; 3]>,
}

pub fn find_trails(a: &Plane) -> Vec<Trail> {
    let (w, h) = (a.width, a.height);
    if w.min(h) < 128 {
        return Vec::new();
    }
    let step = w.max(h).div_ceil(2 * COARSE).max(1);
    let small = if step == 1 { a.clone() } else { resize_area(&a.cut(0, h / step * step, 0, w / step * step), w / step, h / step) };
    let mut flat = flatten(&small);
    let known = flat.z.map(|v| (v != 0.0) as u8 as f32);
    let mut trails = Vec::new();
    for _ in 0..2 * MAX_TRAILS {
        // Refait à chaque tour : une traînée vive éteindrait sinon sa voisine plus pâle
        let calm = calm(&flat.z, &flat.hot);
        let Some((guess, score)) = best_line(&calm, &known) else { break };
        let (line, half, real) = refine(&calm, &flat, guess, score);
        // Effacée dans tous les cas, sinon la même droite ressortirait au tour suivant
        let end = |x: f64, y: f64| (x.round_ties_even(), y.round_ties_even());
        cv::stroke(&mut flat.z, end(line[0], line[1]), end(line[2], line[3]), (2.0 * half + 3.0).floor(), 0.0);
        if real {
            let s = step as f64;
            let p = line.map(|v| (v + 0.5) * s - 0.5);
            trails.push([p[0], p[1], p[2], p[3], (half + 0.5) * s + 1.0]);
            if trails.len() == MAX_TRAILS {
                break;
            }
        }
    }
    trails
}

/// Marque dans `mask` (origine `x0`, `y0`) les pixels couverts par une traînée. Vrai si touché.
pub fn mark(trails: &[Trail], mask: &mut Plane<u8>, y0: usize, x0: usize) -> bool {
    let mut any = false;
    let (left, right) = (x0 as f64, (x0 + mask.width) as f64);
    for &[ax, ay, bx, by, half] in trails {
        let length = math::hypot(bx - ax, by - ay).max(1e-6);
        let (ux, uy) = (((bx - ax) / length) as f32, ((by - ay) / length) as f32);
        // Bande de lignes touchées seulement : une région loin de la traînée ne coûte rien
        let top = (ay.min(by) - half).floor().max(y0 as f64) as usize - y0;
        let end = ((ay.max(by) + half).ceil() + 1.0 - y0 as f64).clamp(0.0, mask.height as f64) as usize;
        if top >= end || ax.max(bx) + half < left || ax.min(bx) - half > right {
            continue;
        }
        let (half, length) = (half as f32, length as f32);
        for y in top..end {
            let dy = (y0 + y) as f32 - ay as f32;
            for (x, m) in mask.row_mut(y).iter_mut().enumerate() {
                let dx = (x0 + x) as f32 - ax as f32;
                let (across, along) = (dx * uy - dy * ux, dx * ux + dy * uy);
                if across.abs() <= half && along >= -half && along <= length + half {
                    *m = 1;
                    any = true;
                }
            }
        }
    }
    any
}

fn thin(a: &Plane) -> Vec<f32> {
    a.every(0, 3, 0, 3).data
}

fn flatten(small: &Plane) -> Flat {
    let (w, h) = (small.width, small.height);
    // Médiane de petites cases : ni une étoile ni une traînée n'occupe la majorité d'un voisinage.
    // Écrêtée avant la moyenne des cases, sinon une traînée très vive creuse un fossé à ses côtés.
    let some = thin(small);
    let top = (median(&some) + 10.0 * mad(&some)) as f32;
    let tiny = resize_area(&small.map(|v| v.min(top)), (w / 8).max(8), (h / 8).max(8));
    // Bords en miroir, dernier pixel répété
    let fold = |v: i64, n: usize| (if v < 0 { -v - 1 } else if v >= n as i64 { 2 * n as i64 - 1 - v } else { v }) as usize;
    let wide = Plane::from_fn(tiny.width + 4, tiny.height + 4, |x, y| {
        tiny.at(fold(x as i64 - 2, tiny.width), fold(y as i64 - 2, tiny.height))
    });
    let sky = cv::median_blur(&wide, 5).cut(2, tiny.height + 2, 2, tiny.width + 2);
    let mut raw = small.zip(&resize_linear(&sky, w, h), |a, b| a - b);
    let middle = median(&thin(&raw)) as f32;
    raw.data.iter_mut().for_each(|v| *v -= middle);
    let noise = mad(&thin(&raw)).max(1e-12) as f32;
    raw.data.iter_mut().for_each(|v| *v /= noise);

    let hot = raw.map(|v| (v > HOT) as u8);
    let (labels, count) = cv::components(&hot, true);
    let thick = cv::distance(&hot);
    let mut holes = dilate(&hot, 1).zip(&hot, |a, b| a - b); // pourtour des étoiles
    // Cœur de chaque astre très brillant : le pixel le plus loin du bord de sa tache
    let mut heart = vec![(0.0f32, 0usize); count + 1];
    for (i, &d) in thick.data.iter().enumerate() {
        let best = &mut heart[labels.data[i] as usize];
        if d >= 5.0 && d > best.0 {
            *best = (d, i);
        }
    }
    let mut bright = Vec::new();
    for &(radius, i) in heart[1..].iter().filter(|h| h.0 > 0.0) {
        let (x, y, r) = (i % w, i / w, radius as f64);
        bright.push([x as f64, y as f64, r]);
        // Le halo et la base des aigrettes dépassent de la partie saturée
        cv::disc(&mut holes, x as i64, y as i64, (2.5 * r + 2.0) as i64, 1);
    }

    // Les pixels brillants comptent tous pour STAR : une étoile pèse à peine, alors qu'une traînée
    // vive, brillante sur toute sa longueur, reste très au-dessus du hasard
    let mut z = Plane::from_vec(w, h, raw.data.iter().zip(&hot.data).zip(&holes.data)
        .map(|((v, hot), hole)| if *hole > 0 { 0.0 } else if *hot > 0 { STAR } else { v.clamp(-3.0, 3.0) }).collect());
    let seen = box_blur(&holes.map(|v| (v == 0) as u8 as f32), 65, 65, false);
    let mean = box_blur(&z, 65, 65, false);
    let square = box_blur(&z.map(|v| v * v), 65, 65, false);
    for i in 0..z.data.len() {
        let seen = seen.data[i] + 1e-3;
        let mean = mean.data[i] / seen;
        let spread = (square.data[i] / seen - mean * mean).max(0.5).sqrt();
        z.data[i] = if holes.data[i] > 0 { 0.0 } else { (z.data[i] - mean) / spread };
    }
    // Colonnes puis lignes du capteur ; correction bornée pour ne pas gommer une traînée verticale
    let fix = |sum: f64, used: usize| (sum / used.max(1) as f64).clamp(-0.3, 0.3) as f32;
    let mut columns = vec![(0.0f64, 0usize); w];
    for y in 0..h {
        columns.iter_mut().zip(z.row(y)).for_each(|(c, v)| *c = (c.0 + *v as f64, c.1 + (*v != 0.0) as usize));
    }
    for y in 0..h {
        z.row_mut(y).iter_mut().zip(&columns).for_each(|(v, c)| *v -= fix(c.0, c.1));
    }
    for y in 0..h {
        let row = z.row_mut(y);
        let shift = fix(row.iter().map(|v| *v as f64).sum(), row.iter().filter(|v| **v != 0.0).count());
        row.iter_mut().for_each(|v| *v -= shift);
    }
    z.data.iter_mut().zip(&holes.data).for_each(|(v, hole)| if *hole > 0 { *v = 0.0 });
    Flat { z, raw, hot, bright }
}

/// Baisse le poids des zones contrastées : une nébuleuse fluctue en grand, pas le bruit.
fn calm(z: &Plane, hot: &Plane<u8>) -> Plane {
    let (w, h) = (z.width, z.height);
    // Moyenne locale à zéro, sinon une traînée effacée (à zéro) ressort sur ses abords négatifs
    let used = z.map(|v| (v != 0.0) as u8 as f32);
    let (mean, seen) = (box_blur(z, 65, 65, false), box_blur(&used, 65, 65, false));
    let mut z = Plane::from_vec(w, h, (0..z.data.len())
        .map(|i| z.data[i] - used.data[i] * mean.data[i] / (seen.data[i] + 1e-3)).collect());
    // Médiane de cases : une nébuleuse en remplit la majorité, une traînée jamais ; elle ne
    // s'affaiblit donc pas elle-même
    let smooth = box_blur(&z.zip(hot, |v, hot| if hot > 0 { 0.0 } else { v }), 5, 5, false);
    let rough = resize_area(&smooth.map(|v| v * v), (w / 13).max(5), (h / 13).max(5));
    let rough = cv::median_blur(&rough, 5);
    let rough = resize_linear(&rough, w, h);
    let level = median(&rough.data).max(1e-6) as f32;
    z.data.iter_mut().zip(&rough.data).for_each(|(v, r)| *v /= (r / level).max(1.0));
    z
}

/// Tronçon de droite le plus significatif et ses sigmas.
fn best_line(z: &Plane, known: &Plane) -> Option<(Line, f64)> {
    let half = |n: usize| (n as f64 / 2.0).round_ties_even() as usize;
    let (w, h) = (half(z.width), half(z.height));
    let mut img = resize_area(z, w, h);
    let cover = resize_area(known, w, h);
    let n = img.data.len() as f64;
    let mean = img.data.iter().map(|v| *v as f64).sum::<f64>() / n;
    let spread = (img.data.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>() / n).sqrt().max(1e-6);
    img.data.iter_mut().for_each(|v| *v = (*v as f64 / spread) as f32);
    let found = astrocraft_native::lines::best_line(
        ArrayView2::from_shape((h, w), &img.data).ok()?, ArrayView2::from_shape((h, w), &cover.data).ok()?, DOUBT)?;
    let mut u = [found.x as f64, (found.x + found.shift as i64) as f64];
    let mut v = [found.row as f64, (found.row + found.size - 1) as f64];
    if found.view & 1 != 0 {
        let last = if found.view & 2 != 0 { h } else { w } as f64 - 1.0;
        u = u.map(|u| last - u);
    }
    if found.view & 2 != 0 {
        std::mem::swap(&mut u, &mut v);
    }
    Some(([u[0], v[0], u[1], v[1]].map(|p| (p + 0.5) * 2.0 - 0.5), found.score))
}

/// Prolonge la droite jusqu'aux bords ; rend aussi la place du tronçon d'origine (0 à 1).
fn cross(line: &Line, w: usize, h: usize) -> Option<(Line, f64, f64)> {
    let [x0, y0, x1, y1] = *line;
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    for (p, d, n) in [(x0, dx, w), (y0, dy, h)] {
        if d.abs() > 1e-9 {
            let (a, b) = (-p / d, (n as f64 - 1.0 - p) / d);
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
        }
    }
    if !(hi - lo >= 1e-6) || !(hi - lo).is_finite() {
        return None;
    }
    let place = |t: f64| ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
    Some(([x0 + lo * dx, y0 + lo * dy, x0 + hi * dx, y0 + hi * dy], place(0.0), place(1.0)))
}

/// Image redressée : une ligne par pas le long de la droite, REACH pixels de chaque côté.
fn corridor(a: &Plane, ends: &Line) -> Plane {
    let [x0, y0, x1, y1] = *ends;
    let length = math::hypot(x1 - x0, y1 - y0);
    let (ux, uy) = ((x1 - x0) / length, (y1 - y0) / length);
    let r = REACH as f64;
    let back = [-uy, ux, x0 + r * uy, ux, uy, y0 - r * ux, 0.0, 0.0, 1.0];
    cv::warp_back(a, &back, SIDE, (length as usize).max(2), Inter::Linear, Border::Constant(0.0))
}

/// Somme de `chunk` lignes, pour chaque morceau et chaque colonne.
fn pile(strip: &Plane, first: usize, rows: usize, chunk: usize) -> Plane {
    let mut out = Plane::new(SIDE, rows);
    for r in 0..rows {
        for y in 0..chunk {
            let from = strip.row(first + r * chunk + y);
            out.row_mut(r).iter_mut().zip(from).for_each(|(o, v)| *o += v);
        }
    }
    out
}

/// Ajuste droite, étendue et demi-largeur ; dit aussi si c'est bien une traînée.
fn refine(z: &Plane, flat: &Flat, guess: Line, score: f64) -> (Line, f64, bool) {
    let (w, h) = (z.width, z.height);
    let refused = (guess, 3.0, false);
    let mut line = guess;
    for spread in [6.0, 2.0] {
        // Balayage large, puis fin autour du résultat
        let Some((ends, t0, t1)) = cross(&line, w, h) else { return refused };
        let strip = corridor(z, &ends);
        let n = strip.height as f64;
        let a = (t0 * n) as usize;
        let b = ((t1 * n) as usize).max(a + 2);
        let chunk = ((b - a) / 24).max(8);
        let rows = (b - a) / chunk;
        if rows < 4 || a + rows * chunk > strip.height {
            return refused;
        }
        let blocks = box_blur(&pile(&strip, a, rows, chunk), 3, 1, false);
        let (pos, grid) = (linspace(0.0, 1.0, rows), linspace(-spread, spread, 25));
        // Décalage différent à chaque bout du tronçon : corrige position et angle d'un coup
        let mut best = (f64::NEG_INFINITY, 0.0, 0.0);
        for &d0 in &grid {
            for &d1 in &grid {
                let total: f64 = pos.iter().enumerate().map(|(r, p)| {
                    let at = REACH as f64 + d0 + (d1 - d0) * p;
                    let lo = at as usize;
                    let f = at - lo as f64;
                    blocks.at(lo, r) as f64 * (1.0 - f) + blocks.at(lo + 1, r) as f64 * f
                }).sum();
                if total > best.0 {
                    best = (total, d0, d1);
                }
            }
        }
        let (_, d0, d1) = best;
        let [x0, y0, x1, y1] = ends;
        let length = math::hypot(x1 - x0, y1 - y0);
        let (nx, ny) = (-(y1 - y0) / length, (x1 - x0) / length);
        let (pa, pb) = (a as f64 / n, (a + rows * chunk) as f64 / n);
        line = [x0 + (x1 - x0) * pa + d0 * nx, y0 + (y1 - y0) * pa + d0 * ny,
                x0 + (x1 - x0) * pb + d1 * nx, y0 + (y1 - y0) * pb + d1 * ny];
    }

    let Some((ends, t0, t1)) = cross(&line, w, h) else { return refused };
    let strip = corridor(z, &ends);
    let chunk = (strip.height / 64).max(8);
    let rows = strip.height / chunk;
    if rows == 0 {
        return refused;
    }
    let mut level = Vec::with_capacity(rows);
    let mut used = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut sums = [(0.0f64, 0usize); 2]; // la droite, puis ses deux côtés
        for y in r * chunk..(r + 1) * chunk {
            for (x, &v) in strip.row(y).iter().enumerate() {
                let core = (REACH - 1..REACH + 2).contains(&x);
                if core || (4..REACH - 10).contains(&x) || (REACH + 11..SIDE - 4).contains(&x) {
                    let s = &mut sums[!core as usize];
                    *s = (s.0 + v as f64, s.1 + (v != 0.0) as usize);
                }
            }
        }
        used.push(sums[0].1.max(1) as f64);
        level.push(sums[0].0 / sums[0].1.max(1) as f64 - sums[1].0 / sums[1].1.max(1) as f64);
    }
    let a = ((t0 * rows as f64) as usize).min(rows - 1);
    let b = ((t1 * rows as f64).ceil() as usize).max(a + 1).min(rows);
    // Étendue la plus vraisemblable : somme maximale de (niveau - une fraction du niveau moyen)
    let mean = level[a..b].iter().sum::<f64>() / (b - a) as f64;
    let least = 0.4 * mean.max(0.05);
    let typical = median64(&used);
    let (mut first, mut last, mut top, mut run, mut start) = (0, 0, f64::NEG_INFINITY, 0.0, 0);
    for i in 0..rows {
        // Croisement déjà effacé : ni pour ni contre
        let gain = if used[i] < 0.3 * typical { 0.0 } else { level[i] - least };
        if run <= 0.0 {
            (run, start) = (0.0, i);
        }
        run += gain;
        if run > top {
            (top, first, last) = (run, start, i + 1);
        }
    }
    let sigma = 1.0 / typical.sqrt();
    // Sans son dixième le plus brillant, une vraie traînée reste visible, même clignotante ; un nœud de
    // nébuleuse ou deux étoiles alignées, non
    let mut kept = level[first..last].to_vec();
    kept.sort_by(f64::total_cmp);
    kept.truncate((kept.len() * 9 / 10).max(1));
    let strength = kept.iter().sum::<f64>() / (kept.len() as f64).sqrt();
    let long = ((last - first) * chunk) as f64 >= 0.12 * w.min(h) as f64;
    let mut real = long && strength > if score > DETECT { 2.5 } else { SURE } * sigma;
    let raw = corridor(&flat.raw, &ends);
    if real && !flat.bright.is_empty() && (last - first) * 2 < rows {
        // Éclat réel : dans `z`, les pixels vifs sont tous ramenés à la même valeur
        let glow: Vec<f64> = (first..last)
            .map(|r| median(&raw.cut(r * chunk, (r + 1) * chunk, REACH - 1, REACH + 2).data)).collect();
        real = !is_spike(&ends, first as f64 / rows as f64, last as f64 / rows as f64, &glow, &flat.bright);
    }
    // La fin d'une traînée pâle est incertaine : mieux vaut couvrir trop que pas assez
    first = first.saturating_sub(2);
    last = (last + 2).min(rows);
    if first <= 3 {
        first = 0;
    }
    if last + 3 >= rows {
        last = rows;
    }
    let [x0, y0, x1, y1] = ends;
    let (p, q) = (first as f64 / rows as f64, last as f64 / rows as f64);
    let line = [x0 + (x1 - x0) * p, y0 + (y1 - y0) * p, x0 + (x1 - x0) * q, y0 + (y1 - y0) * q];
    (line, half_width(&raw, first * chunk, last * chunk), real)
}

/// Aigrette : trait court centré sur une étoile brillante et qui pâlit en s'en éloignant.
fn is_spike(ends: &Line, p: f64, q: f64, glow: &[f64], bright: &[[f64; 3]]) -> bool {
    let (dx, dy) = (ends[2] - ends[0], ends[3] - ends[1]);
    let length = math::hypot(dx, dy);
    let (ux, uy) = (dx / length, dy / length);
    bright.iter().any(|[x, y, radius]| {
        let (x, y) = (x - ends[0], y - ends[1]);
        let centre = ((x * ux + y * uy) / length - p) / (q - p);
        if !((x * uy - y * ux).abs() < radius + 2.0 && centre > -0.15 && centre < 1.15) {
            return false;
        }
        // Position de chaque morceau : une traînée qui croise l'étoile, elle, ne pâlit pas
        let away: Vec<f64> = (0..glow.len()).map(|i| ((i as f64 + 0.5) / glow.len() as f64 - centre).abs()).collect();
        let half = away.iter().copied().fold(0.0, f64::max) / 2.0;
        let part = |near: bool| median64(&glow.iter().zip(&away).filter(|(_, a)| (**a < half) == near).map(|(g, _)| *g).collect::<Vec<_>>());
        part(false) < 0.5 * part(true)
    })
}

/// Distance au centre où la traînée se perd dans le fond, ailes comprises.
fn half_width(raw: &Plane, a: usize, b: usize) -> f64 {
    let strip = raw.cut(a, b, 0, SIDE).map(|v| v.min(30.0)).turned();
    if strip.width == 0 {
        return 2.5;
    }
    let mut width = 1.5f64;
    // Médiane : insensible aux étoiles. Moyenne : voit les éclats d'un feu clignotant.
    let middle: Vec<f32> = (0..SIDE).map(|x| median(strip.row(x)) as f32).collect();
    let mean: Vec<f32> = (0..SIDE).map(|x| (strip.row(x).iter().map(|v| *v as f64).sum::<f64>() / strip.width as f64) as f32).collect();
    for (profile, sigmas) in [(middle, 3.0), (mean, 4.0)] {
        let outer: Vec<f32> = profile.iter().enumerate().filter(|(x, _)| x.abs_diff(REACH) > 20).map(|(_, v)| *v).collect();
        let base = median(&outer);
        let limit = (sigmas * mad(&outer)).max(0.02);
        let lit: Vec<bool> = profile.iter().map(|v| *v as f64 - base > limit).collect();
        for side in [lit[REACH..].to_vec(), lit[..=REACH].iter().rev().copied().collect::<Vec<_>>()] {
            // Tolère un creux isolé
            let dark = (1..side.len()).find(|&i| !side[i] && !side.get(i + 1).copied().unwrap_or(false));
            width = width.max(dark.map_or(REACH as f64, |i| i as f64 - 1.0));
        }
    }
    width + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bruit reproductible, à peu près gaussien.
    fn noise(w: usize, h: usize) -> Plane {
        let mut seed = 12345u64;
        Plane::from_fn(w, h, |_, _| {
            (0..6).map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
            }).sum::<f32>() * 1.41
        })
    }

    #[test]
    fn une_trainee_pale_est_trouvee_au_bon_endroit() {
        let mut a = noise(700, 500);
        for x in 0..700usize {
            let y = 60.0 + 0.5 * x as f64;
            (-1..=1).for_each(|d| { let v = (y as i64 + d) as usize; a.set(x, v, a.at(x, v) + 1.3); });
        }
        let found = find_trails(&a);
        assert_eq!(found.len(), 1);
        let [x0, y0, x1, y1, half] = found[0];
        let gap = |x: f64, y: f64| (y - 60.0 - 0.5 * x).abs();
        assert!(gap(x0, y0) < 4.0 && gap(x1, y1) < 4.0 && half < 12.0, "{:?}", found[0]);
    }

    #[test]
    fn rien_dans_du_bruit() {
        assert!(find_trails(&noise(600, 600)).is_empty());
    }
}
