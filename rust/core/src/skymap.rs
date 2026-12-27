//! Repérage dans le ciel : quelles étoiles connues sont sur cette image, et à quel pixel exactement.
//!
//! Le catalogue est « G18 » (HNSKY), tiré de Gaia : toutes les étoiles jusqu'à la magnitude 18 en bleu.
//! Il est téléchargé une fois à la demande de l'utilisateur (`astrocraft-archives`), puis tout se fait
//! sans Internet. Il reste compressé, et seules les régions utiles sont lues.
//!
//! ```text
//! en-tête ──► région du ciel ──► étoiles du catalogue ──► triangles ──► ajustement ──► positions
//! ```

use crate::fits::Header;
use crate::register::{find_stars, pairs, triangles};
use crate::stats::{argsort_down, least_squares, median64};
use crate::tree::{Point, Tree};
use crate::{cv, stars, Error, Plane, Result};
use astrocraft_native::math;
use rayon::prelude::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Repérage et retrait des étoiles d'après le catalogue
pub const VERSION: i64 = 10;
const MAX_RADIUS: f64 = 20.0; // degrés
const ARCSEC: f64 = 180.0 * 3600.0 / std::f64::consts::PI;
/// Parts de chaque anneau du ciel, du pôle Sud au pôle Nord
pub const RINGS: [usize; 18] = [1, 4, 8, 12, 16, 20, 24, 28, 32, 32, 28, 24, 20, 16, 12, 8, 4, 1];

pub fn path(home: &Path) -> PathBuf {
    home.join("catalogue").join("g18.zip")
}

/// Bord sud de l'anneau `k` ; `edge(18)` est le pôle Nord.
fn edge(k: usize) -> f64 {
    match k {
        0 => -90.0,
        18 => 90.0,
        k if k <= 9 => math::asin(((2 * k - 1) as f64).powi(2) / 289.0 - 1.0).to_degrees(),
        k => -edge(18 - k),
    }
}

// --------------------------------------------------------------- lecture du catalogue

/// Étoile du catalogue : position en degrés et magnitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Known {
    pub ra: f64,
    pub dec: f64,
    pub mag: f64,
}

/// Régions (anneau, part), comptées à partir de 1, que touche un cercle du ciel.
fn areas(ra: f64, dec: f64, radius: f64) -> Vec<(usize, usize)> {
    let (low, high) = (dec - radius, dec + radius);
    let half = if low <= -90.0 || high >= 90.0 {
        180.0
    } else {
        math::asin((math::sin(radius.to_radians()) / math::cos(dec.to_radians())).min(1.0)).to_degrees()
    };
    let mut out = Vec::new();
    for (ring, &count) in RINGS.iter().enumerate() {
        if edge(ring + 1) < low || edge(ring) > high {
            continue;
        }
        let width = 360.0 / count as f64;
        for part in 0..count {
            let gap = ((ra - (part as f64 + 0.5) * width + 180.0).rem_euclid(360.0) - 180.0).abs();
            if gap <= half + width / 2.0 {
                out.push((ring + 1, part + 1));
            }
        }
    }
    out
}

/// Étoile rangée en huit octets : la mémoire d'un téléphone est comptée. Une région en a des millions.
#[derive(Clone, Copy)]
struct Packed {
    /// Ascension droite sur 24 bits, puis magnitude en dixièmes + 16
    ra: u32,
    dec: i32,
}

impl Packed {
    fn open(self) -> Known {
        Known {
            ra: (self.ra >> 8) as f64 * (360.0 / 0xff_ffff as f64),
            dec: self.dec as f64 * (90.0 / 0x7f_ffff as f64),
            mag: ((self.ra & 0xff) as f64 - 16.0) / 10.0,
        }
    }
}

/// Étoiles d'une région. Cinq octets chacune ; une ligne FF FF FF donne la magnitude et l'octet fort de
/// la déclinaison des étoiles qui la suivent.
fn decode(data: &[u8]) -> Result<Vec<Packed>> {
    if data.len() < 110 || data[109] != 5 {
        return Err(Error::data("catalogue"));
    }
    let (mut top, mut mag) = (0i32, 0u32);
    Ok(data[110..].chunks_exact(5).filter_map(|r| {
        if r[..3] == [255, 255, 255] {
            (top, mag) = (r[3] as i32 - 128, r[4] as u32);
            return None;
        }
        let ra = r[0] as u32 | (r[1] as u32) << 8 | (r[2] as u32) << 16;
        Some(Packed { ra: ra << 8 | mag, dec: (top << 16) + ((r[4] as i32) << 8) + r[3] as i32 })
    }).collect())
}

/// Le catalogue ouvert, avec les régions déjà lues.
pub struct Catalogue {
    file: File,
    /// Nom, début, taille compressée, taille, compressée ou non
    entries: Vec<(String, u64, usize, usize, bool)>,
    read: Vec<((usize, usize), Vec<Packed>)>,
}

fn number(b: &[u8], at: usize, size: usize) -> Result<usize> {
    let part = b.get(at..at + size).ok_or_else(|| Error::data("catalogue"))?;
    Ok(part.iter().rev().fold(0, |n, v| n << 8 | *v as usize))
}

impl Catalogue {
    /// Lit la table des matières du fichier zip.
    pub fn open(path: &Path) -> Result<Catalogue> {
        let bad = || Error::data("catalogue");
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let tail = size.min(66_000);
        file.seek(SeekFrom::Start(size - tail))?;
        let mut end = Vec::new();
        file.read_to_end(&mut end)?;
        let at = end.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(bad)?;
        let (count, length, start) = (number(&end, at + 10, 2)?, number(&end, at + 12, 4)?, number(&end, at + 16, 4)?);
        if (start + length) as u64 > size {
            return Err(bad());
        }
        let mut table = vec![0; length];
        file.seek(SeekFrom::Start(start as u64))?;
        file.read_exact(&mut table)?;
        let (mut entries, mut p) = (Vec::with_capacity(count), 0);
        for _ in 0..count {
            if table.get(p..p + 4) != Some(b"PK\x01\x02") {
                return Err(bad());
            }
            let [name, extra, note] = [number(&table, p + 28, 2)?, number(&table, p + 30, 2)?, number(&table, p + 32, 2)?];
            let text = String::from_utf8_lossy(table.get(p + 46..p + 46 + name).ok_or_else(bad)?).into_owned();
            entries.push((text, number(&table, p + 42, 4)? as u64, number(&table, p + 20, 4)?, number(&table, p + 24, 4)?,
                          number(&table, p + 10, 2)? == 8));
            p += 46 + name + extra + note;
        }
        Ok(Catalogue { file, entries, read: Vec::new() })
    }

    fn load(&mut self, ring: usize, part: usize) -> Result<Vec<Packed>> {
        let wanted = format!("g18_{ring:02}{part:02}.290");
        let (_, start, packed, size, deflated) = self.entries.iter().find(|e| e.0 == wanted).cloned()
            .filter(|e| e.3 < 200_000_000 && e.2 < 200_000_000).ok_or_else(|| Error::data("catalogue"))?;
        let mut head = [0; 30];
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut head)?;
        let skip = number(&head, 26, 2)? + number(&head, 28, 2)?;
        self.file.seek(SeekFrom::Current(skip as i64))?;
        let mut data = Vec::with_capacity(size);
        let body = (&mut self.file).take(packed as u64);
        if deflated {
            flate2::read::DeflateDecoder::new(body).take(size as u64).read_to_end(&mut data)?;
        } else {
            body.take(size as u64).read_to_end(&mut data)?;
        }
        decode(&data)
    }

    /// Étoiles d'un cercle du ciel, de la plus brillante à la plus faible.
    pub fn around(&mut self, ra: f64, dec: f64, radius: f64) -> Result<Vec<Known>> {
        let wanted = areas(ra, dec, radius);
        self.read.retain(|(k, _)| wanted.contains(k));
        for &(ring, part) in &wanted {
            if !self.read.iter().any(|(k, _)| *k == (ring, part)) {
                let stars = self.load(ring, part)?;
                self.read.push(((ring, part), stars));
            }
        }
        let limit = math::cos(radius.to_radians());
        let (sin0, cos0) = math::sin_cos(dec.to_radians());
        let mut out = Vec::new();
        for key in &wanted {
            let Some((_, stars)) = self.read.iter().find(|(k, _)| k == key) else { continue };
            out.par_extend(stars.par_iter().map(|s| s.open()).filter(|s| {
                let (sin, cos) = math::sin_cos(s.dec.to_radians());
                sin * sin0 + cos * cos0 * math::cos((s.ra - ra).to_radians()) > limit
            }));
        }
        out.sort_by(|a: &Known, b| a.mag.total_cmp(&b.mag));
        Ok(out)
    }
}

/// Projection sur le plan tangent en (ra, dec), en secondes d'arc.
fn project(stars: &[Known], (ra, dec): (f64, f64)) -> Vec<Point> {
    let (sin0, cos0) = math::sin_cos(dec.to_radians());
    stars.par_iter().map(|s| {
        let ((sa, ca), (sd, cd)) = (math::sin_cos((s.ra - ra).to_radians()), math::sin_cos(s.dec.to_radians()));
        let far = sin0 * sd + cos0 * cd * ca;
        [ARCSEC * cd * sa / far, ARCSEC * (cos0 * sd - sin0 * cd * ca) / far]
    }).collect()
}

/// Inverse de `project`, pour un point.
fn unproject(p: Point, (ra, dec): (f64, f64)) -> (f64, f64) {
    let (x, y) = (p[0] / ARCSEC, p[1] / ARCSEC);
    let (sin0, cos0) = math::sin_cos(dec.to_radians());
    let far = cos0 - y * sin0;
    ((ra + math::atan2(x, far).to_degrees()).rem_euclid(360.0), math::atan2(sin0 + y * cos0, math::hypot(x, far)).to_degrees())
}

// --------------------------------------------------------------- ce que dit l'en-tête

/// Où regarde le télescope ; `scale` en secondes d'arc par pixel, si l'en-tête permet de la connaître.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hint {
    pub ra: f64,
    pub dec: f64,
    pub scale: Option<f64>,
}

/// Degrés, écrits en nombre ou en « 16 30 12.0 ».
fn angle(h: &Header, key: &str, hours: bool) -> Option<f64> {
    if let Some(v) = h.number(key) {
        return Some(v).filter(|v| v.is_finite());
    }
    let text = h.text(key);
    let parts: Vec<f64> = text.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter(|s| !s.is_empty())
        .map(|s| s.parse().ok()).collect::<Option<_>>()?;
    match parts[..] {
        [_] => text.trim().parse().ok(),
        [d, m, s] => {
            let v = d + m / 60.0 + s / 3600.0;
            let v = if text.trim().starts_with('-') { -v } else { v };
            Some(if hours { 15.0 * v } else { v })
        }
        _ => None,
    }
}

/// `known` : position d'une cible d'après son nom, si l'en-tête ne donne que lui.
pub fn place(h: &Header, known: &dyn Fn(&str) -> Option<(f64, f64)>) -> Option<Hint> {
    let position = [("RA", "DEC"), ("OBJCTRA", "OBJCTDEC"), ("CRVAL1", "CRVAL2")].into_iter()
        .filter(|(one, _)| *one != "CRVAL1" || h.text("CTYPE1").starts_with("RA"))
        .find_map(|(one, two)| {
            let (ra, dec) = (angle(h, one, true)?, angle(h, two, false)?);
            ((0.0..=360.0).contains(&ra) && (-90.0..=90.0).contains(&dec)).then_some((ra % 360.0, dec))
        });
    let (ra, dec) = position.or_else(|| Some(h.text("OBJECT").trim().to_string()).filter(|n| !n.is_empty()).and_then(|n| known(&n)))?;
    let size = |names: &[&str]| names.iter().filter_map(|n| h.number(n)).find(|v| v.is_finite() && *v > 0.0);
    let scale = size(&["PIXSCALE", "SCALE"])
        .or_else(|| Some(206.265 * size(&["XPIXSZ", "PIXSZ"])? / size(&["FOCALLEN", "FOCAL"])?));
    Some(Hint { ra, dec, scale: scale.filter(|s| *s > 0.05 && *s < 60.0) })
}

// --------------------------------------------------------------- reconnaître le champ

/// Similitude du ciel vers l'image, en nombres complexes : rotation et échelle, décalage, miroir.
#[derive(Clone, Copy)]
struct Start {
    count: usize,
    turn: Point,
    shift: Point,
    flip: bool,
}

impl Start {
    fn apply(&self, p: Point) -> Point {
        let x = if self.flip { -p[0] } else { p[0] };
        let [a, b] = self.turn;
        [a * x - b * p[1] + self.shift[0], b * x + a * p[1] + self.shift[1]]
    }

    fn back(&self, p: Point) -> Point {
        let [a, b] = self.turn;
        let (x, y, n) = (p[0] - self.shift[0], p[1] - self.shift[1], a * a + b * b);
        let (u, v) = ((a * x + b * y) / n, (a * y - b * x) / n);
        [if self.flip { -u } else { u }, v]
    }

    /// Similitude de deux triangles. Vu en miroir, un triangle tourne dans l'autre sens.
    fn between(from: [Point; 3], to: [Point; 3]) -> Start {
        let side = |t: &[Point; 3]| (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0]) > 0.0;
        let flip = side(&from) != side(&to);
        let from = from.map(|p| [if flip { -p[0] } else { p[0] }, p[1]]);
        let mean = |t: &[Point; 3], k: usize| (t[0][k] + t[1][k] + t[2][k]) / 3.0;
        let (mk, ms) = ([mean(&from, 0), mean(&from, 1)], [mean(&to, 0), mean(&to, 1)]);
        let (mut re, mut im, mut size) = (0.0, 0.0, 0.0);
        for (f, t) in from.iter().zip(&to) {
            let (a, b, u, v) = (f[0] - mk[0], f[1] - mk[1], t[0] - ms[0], t[1] - ms[1]);
            re += a * u + b * v;
            im += a * v - b * u;
            size += a * a + b * b;
        }
        let (re, im) = (re / size, im / size);
        Start { count: 0, turn: [re, im], shift: [ms[0] - re * mk[0] + im * mk[1], ms[1] - im * mk[0] - re * mk[1]], flip }
    }
}

/// Première correspondance. `sky` : catalogue en secondes d'arc, `seen` : étoiles de l'image, les
/// brillantes d'abord ; `low` et `high` : pixels par seconde d'arc permis.
fn recognise(sky: &[Point], seen: &[Point], area: f64, low: f64, high: f64) -> Option<Start> {
    let tree = Tree::new(seen);
    let mut best: Option<Start> = None;
    for (known, bright) in [(60usize, 60usize), (60, 150), (120, 120), (250, 60), (250, 250), (500, 150)] {
        if (known > 60 && known / 2 >= sky.len()) || (bright > 60 && bright / 2 >= seen.len()) {
            continue;
        }
        let some = &sky[..known.min(sky.len())];
        let ((shape_k, tri_k), (shape_s, tri_s)) = (triangles(some), triangles(&seen[..bright.min(seen.len())]));
        if tri_k.is_empty() || tri_s.is_empty() {
            continue;
        }
        let shapes = Tree::new(&shape_s);
        let mut tries: Vec<(f64, Start)> = shape_k.par_iter().enumerate().flat_map_iter(|(i, s)| {
            let from = tri_k[i].map(|k| some[k]);
            let near = shapes.near(*s, usize::MAX, 0.004);
            near.into_iter().map(|(gap, j)| (gap, Start::between(from, tri_s[j].map(|k| seen[k])))).collect::<Vec<_>>()
        }).filter(|(_, s)| {
            let scale = math::hypot(s.turn[0], s.turn[1]);
            scale > low && scale < high
        }).collect();
        tries.sort_by(|a, b| a.0.total_cmp(&b.0));
        tries.truncate(20_000);
        let chance = known as f64 * (bright as f64 * std::f64::consts::PI * 16.0 / area).min(1.0);
        let needed = 10f64.max(0.25 * some.len().min(bright).min(seen.len()) as f64).max(6.0 + 4.0 * chance);
        let enough = needed.max(0.5 * some.len().min(seen.len()) as f64);
        for part in tries.chunks(500) {
            let counts: Vec<usize> = part.par_iter()
                .map(|(_, s)| some.iter().filter(|p| tree.nearest(s.apply(**p), 4.0).is_some()).count()).collect();
            // Le premier des meilleurs, comme numpy
            let most = counts.iter().copied().max().unwrap_or(0);
            if most > best.map_or(0, |b| b.count) {
                let k = counts.iter().position(|c| *c == most).unwrap_or(0);
                best = Some(Start { count: most, ..part[k].1 });
            }
            if best.is_some_and(|b| b.count as f64 >= enough) {
                break;
            }
        }
        if best.is_some_and(|b| b.count as f64 >= needed) {
            return best;
        }
    }
    None
}

/// Surface polynomiale pour x et pour y, en coordonnées centrées.
struct Fit {
    degree: usize,
    k: [Vec<f64>; 2],
}

fn powers(p: Point, degree: usize) -> Vec<f64> {
    (0..=degree).flat_map(|i| (0..=degree - i).map(move |j| math::powi(p[0], i as i32) * math::powi(p[1], j as i32))).collect()
}

impl Fit {
    fn new(from: &[Point], to: &[Point], degree: usize) -> Option<Fit> {
        let rows: Vec<Vec<f64>> = from.par_iter().map(|p| powers(*p, degree)).collect();
        let solve = |k: usize| least_squares(&rows, &to.iter().map(|p| p[k]).collect::<Vec<_>>(), 0.0);
        Some(Fit { degree, k: [solve(0)?, solve(1)?] })
    }

    fn at(&self, p: Point) -> Point {
        let v = powers(p, self.degree);
        [0, 1].map(|k| v.iter().zip(&self.k[k]).map(|(a, b)| a * b).sum())
    }
}

/// Taille de l'image, et passage aux coordonnées centrées.
struct Frame {
    w: f64,
    h: f64,
}

impl Frame {
    fn scaled(&self, p: &[Point]) -> Vec<Point> {
        let size = self.w.max(self.h);
        p.iter().map(|q| [(q[0] - self.w / 2.0) / size, (q[1] - self.h / 2.0) / size]).collect()
    }

    fn centred(&self, p: Point) -> Point {
        [p[0] - self.w / 2.0, p[1] - self.h / 2.0]
    }

    fn inside(&self, p: &[Point], edge: f64) -> Vec<usize> {
        (0..p.len()).filter(|&i| p[i][0] > -edge && p[i][1] > -edge && p[i][0] < self.w + edge && p[i][1] < self.h + edge).collect()
    }

    /// Nouvelles positions : `fit` appliqué aux positions de départ.
    fn moved(&self, q: &[Point], fit: &Fit) -> Vec<Point> {
        q.par_iter().map(|p| {
            let [x, y] = fit.at(*p);
            [x + self.w / 2.0, y + self.h / 2.0]
        }).collect()
    }
}

/// Ajuste des positions approximatives d'après les étoiles brillantes de l'image.
fn settle(mut p: Vec<Point>, seen: &[Point], f: &Frame) -> Option<Vec<Point>> {
    let mut inside = f.inside(&p, 0.0);
    inside.truncate(seen.len() * 3 / 2);
    let (tree, q) = (Tree::new(seen), f.scaled(&p));
    for (radius, degree) in [(8.0, 1), (5.0, 2), (3.0, 3), (2.0, 3)] {
        let some: Vec<Point> = inside.iter().map(|&i| p[i]).collect();
        let found = pairs(&cv::IDENTITY, &some, &tree, radius);
        if found.len() < 10 {
            return None;
        }
        let mut degree: usize = degree;
        while degree > 1 && (degree + 1) * (degree + 2) * 3 / 2 > found.len() {
            degree -= 1;
        }
        let from: Vec<Point> = found.iter().map(|m| q[inside[m.0]]).collect();
        let to: Vec<Point> = found.iter().map(|m| f.centred(seen[m.1])).collect();
        p = f.moved(&q, &Fit::new(&from, &to, degree)?);
    }
    Some(p)
}

/// Décalage le plus fréquent entre ces étoiles et leurs voisines sur l'image.
fn vote(p: &[Point], seen: &[Point], tree: &Tree) -> Option<Point> {
    const REACH: f64 = 8.0;
    const BINS: usize = 34; // demi-pixels, de -8,5 à 8,5
    let gaps: Vec<Point> = p.iter().flat_map(|q| {
        tree.near(*q, usize::MAX, REACH).into_iter().map(move |(_, k)| [seen[k][0] - q[0], seen[k][1] - q[1]])
    }).collect();
    let bin = |v: f64| ((v + REACH + 0.5) * 2.0) as usize;
    let mut votes = vec![0u32; BINS * BINS];
    gaps.iter().for_each(|g| votes[bin(g[0]) * BINS + bin(g[1])] += 1);
    let sum = |i: usize, j: usize| -> u32 {
        (i.saturating_sub(1)..(i + 2).min(BINS)).map(|a| votes[a * BINS + j.saturating_sub(1)..a * BINS + (j + 2).min(BINS)].iter().sum::<u32>()).sum()
    };
    let mut best = (0, 0, 0);
    for i in 0..BINS {
        for j in 0..BINS {
            let n = sum(i, j);
            if n > best.0 {
                best = (n, i, j);
            }
        }
    }
    if (best.0 as f64) < 6f64.max(0.3 * p.len() as f64) {
        return None;
    }
    let middle = |i: usize| i as f64 / 2.0 - REACH - 0.25;
    let close: Vec<&Point> = gaps.iter().filter(|g| math::hypot(g[0] - middle(best.1), g[1] - middle(best.2)) < 1.0).collect();
    let part = |k: usize| median64(&close.iter().map(|g| g[k]).collect::<Vec<_>>());
    (!close.is_empty()).then(|| [part(0), part(1)])
}

/// Ajuste les positions région par région, avec toutes les étoiles : (positions, paires, écart).
/// `p` et `seen` vont des plus brillantes aux plus faibles.
fn refine(mut p: Vec<Point>, seen: &[Point], f: &Frame) -> Option<(Vec<Point>, usize, f64)> {
    let mut inside = f.inside(&p, 10.0);
    inside.truncate(seen.len());
    let (tree, q) = (Tree::new(seen), f.scaled(&p));
    let (mut count, mut error) = (0, f64::INFINITY);
    for _ in 0..2 {
        let across = (inside.len() as f64 / 60.0).sqrt().clamp(1.0, 16.0) as usize;
        let down = ((across as f64 * f.h / f.w).round_ties_even() as usize).max(1);
        let cell = |v: f64, n: usize, size: f64| (v * n as f64 / size).floor().clamp(0.0, n as f64 - 1.0) as usize;
        let mut cells = vec![Vec::new(); across * down];
        for &i in &inside {
            cells[cell(p[i][1], down, f.h) * across + cell(p[i][0], across, f.w)].push(i);
        }
        let found: Vec<(usize, usize)> = cells.par_iter().filter(|c| c.len() >= 6).flat_map_iter(|c| {
            let first: Vec<Point> = c.iter().take(120).map(|&i| p[i]).collect();
            let shift = vote(&first, seen, &tree);
            let near = |i: usize| shift.and_then(|s| tree.nearest([p[i][0] + s[0], p[i][1] + s[1]], 1.5)).map(|(_, k)| (i, k));
            c.iter().filter_map(|&i| near(i)).collect::<Vec<_>>()
        }).collect();
        if found.is_empty() {
            return None;
        }
        let degree = match found.len() {
            401.. => 5,
            61.. => 3,
            26.. => 2,
            _ => 1,
        };
        let mut good = vec![true; found.len()];
        let mut fit = None;
        for _ in 0..3 {
            let kept = || found.iter().zip(&good).filter(|(_, g)| **g).map(|(m, _)| m);
            let from: Vec<Point> = kept().map(|m| q[m.0]).collect();
            let to: Vec<Point> = kept().map(|m| f.centred(seen[m.1])).collect();
            let new = Fit::new(&from, &to, degree)?;
            let gaps: Vec<f64> = found.par_iter().map(|m| {
                let (a, b) = (new.at(q[m.0]), f.centred(seen[m.1]));
                math::hypot(a[0] - b[0], a[1] - b[1])
            }).collect();
            let usual = |good: &[bool]| median64(&gaps.iter().zip(good).filter(|(_, g)| **g).map(|(v, _)| *v).collect::<Vec<_>>());
            let limit = (4.0 * usual(&good)).max(0.5);
            good = gaps.iter().map(|g| *g < limit).collect();
            (count, error) = (good.iter().filter(|g| **g).count(), usual(&good));
            fit = Some(new);
        }
        p = f.moved(&q, &fit?);
    }
    Some((p, count, error))
}

/// Champ reconnu.
#[derive(Clone, Debug)]
pub struct Sky {
    /// x, y et magnitude
    pub stars: Vec<[f64; 3]>,
    pub pairs: usize,
    /// Écart médian, en pixels
    pub error: f64,
    pub ra: f64,
    pub dec: f64,
    pub scale: f64,
}

/// Étoiles du catalogue présentes sur l'image, ou None si le ciel n'est pas reconnu.
pub fn locate(image: &Plane, hint: &Hint, catalogue: &mut Catalogue) -> Result<Option<Sky>> {
    let (w, h) = (image.width as f64, image.height as f64);
    let bright: Vec<Point> = find_stars(image).iter().map(|s| [s[0], s[1]]).collect();
    if bright.len() < 10 {
        return Ok(None);
    }
    let half = math::hypot(w, h) / 2.0 / 3600.0;
    let guesses: Vec<(f64, f64)> = match hint.scale {
        Some(s) => vec![(s, 1.2)],
        None => [2.0, 1.3, 3.1, 0.85, 0.55, 4.8, 0.36, 7.5].map(|s| (s, 1.25)).to_vec(),
    };
    for (scale, slack) in guesses {
        let radius = half * scale;
        if radius > MAX_RADIUS {
            continue;
        }
        // Le télescope ne vise pas toujours là où il le dit : on cherche aussi tout autour
        for step in 0..if hint.scale.is_some() { 7 } else { 1 } {
            let (north, east) = if step == 0 { (0.0, 0.0) } else { math::sin_cos((step - 1) as f64 * std::f64::consts::FRAC_PI_3) };
            let dec = hint.dec + 0.8 * radius * north;
            if dec.abs() > 90.0 {
                continue;
            }
            let ra = (hint.ra + 0.8 * radius * east / math::cos(dec.to_radians()).max(0.02)).rem_euclid(360.0);
            let sky = project(&catalogue.around(ra, dec, radius)?, (ra, dec));
            let Some(start) = recognise(&sky, &bright, w * h, 1.0 / scale / slack, slack / scale) else { continue };
            if let Some(found) = finish(image, catalogue, (ra, dec), start, &bright)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn finish(image: &Plane, catalogue: &mut Catalogue, centre: (f64, f64), start: Start, bright: &[Point]) -> Result<Option<Sky>> {
    let f = Frame { w: image.width as f64, h: image.height as f64 };
    // Vrai centre de l'image, pour lire tout le champ, coins compris
    let (ra, dec) = unproject(start.back([f.w / 2.0, f.h / 2.0]), centre);
    let scale = 1.0 / math::hypot(start.turn[0], start.turn[1]);
    let radius = (1.05 * math::hypot(f.w, f.h) / 2.0 * scale / 3600.0 + 0.02).min(MAX_RADIUS);
    let known = catalogue.around(ra, dec, radius)?;
    let first: Vec<Point> = project(&known, centre).into_iter().map(|p| start.apply(p)).collect();
    let Some(p) = settle(first, bright, &f) else { return Ok(None) };
    let (mut found, noise) = stars::catalogue(image, 5.0);
    found.retain(|s| s.peak > 15.0 * noise);
    let order = argsort_down(&found.iter().map(|s| s.flux).collect::<Vec<_>>());
    let seen: Vec<Point> = order.iter().map(|&i| [found[i].x, found[i].y]).collect();
    if seen.len() < 10 {
        return Ok(None);
    }
    let Some((p, pairs, error)) = refine(p, &seen, &f).filter(|r| r.1 >= 12 && r.2 <= 0.8) else { return Ok(None) };
    let stars = f.inside(&p, 40.0).into_iter().map(|i| [p[i][0], p[i][1], known[i].mag]).collect();
    Ok(Some(Sky { stars, pairs, error, ra, dec, scale }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exemple_de_la_documentation() {
        // Sirius : C3 06 48 et D7 39 E8, dans un paquet de magnitude -1
        let mut data = vec![b' '; 109];
        data.extend([5, 255, 255, 255, (0xe8u8 as i8 as i32 + 128) as u8, 6, 0xc3, 6, 0x48, 0xd7, 0x39]);
        let s = decode(&data).unwrap()[0].open();
        assert!((s.ra / 15.0 - 6.75247662).abs() < 1e-6 && (s.dec + 16.7161401).abs() < 1e-6 && s.mag == -1.0);
        assert!(decode(&data[..100]).is_err());
    }

    #[test]
    fn les_regions_couvrent_le_ciel() {
        assert!((edge(1) + 85.23224404).abs() < 1e-7 && (edge(14) - 56.14497387).abs() < 1e-7 && edge(9) == 0.0);
        assert_eq!(RINGS.iter().sum::<usize>(), 290);
        assert_eq!(areas(10.0, 89.9, 1.0).len(), 1);
        assert_eq!(areas(0.0, 5.0, 1.0), [(10, 1), (10, 32)]);
    }

    #[test]
    fn aller_et_retour_dans_le_plan() {
        let p = project(&[Known { ra: 359.2, dec: 61.0, mag: 9.0 }], (0.5, 60.0))[0];
        let (ra, dec) = unproject(p, (0.5, 60.0));
        assert!((ra - 359.2).abs() < 1e-9 && (dec - 61.0).abs() < 1e-9);
        let s = Start { count: 0, turn: [0.3, -0.4], shift: [5.0, 6.0], flip: true };
        let q = s.back(s.apply([12.0, -7.0]));
        assert!((q[0] - 12.0).abs() < 1e-9 && (q[1] + 7.0).abs() < 1e-9);
    }
}
