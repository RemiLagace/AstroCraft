//! Moteur d'empilement.
//!
//! Toutes les poses, tous filtres confondus, sont alignées sur UNE référence : une seule interpolation
//! par pixel, et les filtres se superposent sans deuxième alignement. L'image finale est calculée par
//! bandes, en relisant dans chaque fichier la zone utile : aucun fichier temporaire, et une mémoire
//! bornée quel que soit le nombre de poses.

use crate::calibration::Calibration;
use crate::choices::{CloudChoice, Fixes, TrailChoice};
use crate::cv::{self, invert, multiply, project, Border, Inter, Matrix, IDENTITY};
use crate::fits::{FitsImage, Header};
use crate::library::Photo;
use crate::quality::Graded;
use crate::register::{self, apply, find_match, Match};
use crate::stats::{argsort, interp, least_squares, linspace, mad, mad64, median, median64, percentile_mut};
use crate::trails::{self, find_trails, Trail};
use crate::{clouds, geometry, memory, wcs, Error, Job, Plane, Result};
use astrocraft_native::math;
use rayon::prelude::*;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Choix de la référence : le premier filtre présent
const ORDER: [&str; 9] = ["Ha", "L", "RGB", "G", "R", "B", "OIII", "SII", "Mono"];
/// À augmenter si le résultat du calcul change : invalide le cache. Le même numéro qu'en Python tant
/// que les deux donnent la même image : une recette passe alors de l'une à l'autre.
pub const VERSION: i64 = 13;
/// Idem, quand la mesure de chaque pose change.
pub const ANALYSIS: i64 = 12;
const GRID: (usize, usize) = (12, 16); // mesures du fond de ciel par pose : lignes, colonnes
const LONE: f64 = 5.0; // sigmas : au-dessous, la « trace » est aussi dans une autre pose

/// Rejet des valeurs trop basses et trop hautes, en sigmas.
pub fn rejection(name: &str) -> Option<(f32, f32)> {
    Some(match name {
        "soft" => (4.5, 4.0),
        "normal" => (3.5, 3.0),
        "strong" => (3.0, 2.4),
        _ => return None,
    })
}

// --------------------------------------------------------------- une pose

/// Couleur (0 rouge, 1 vert, 2 bleu) de chaque pixel d'un carré 2 x 2, ligne 0 en haut.
pub type Pattern = [u8; 4];

/// Motif de Bayer de l'image telle qu'elle est affichée.
pub fn bayer_pattern(h: &Header, height: usize, flipped: bool) -> Option<Pattern> {
    let raw = h.text("BAYERPAT").trim().to_uppercase();
    let colours: Vec<u8> = raw.chars().filter_map(|c| "RGB".find(c)).map(|c| c as u8).collect();
    if raw.chars().count() != 4 || colours.len() != 4 {
        return None;
    }
    let shift = |k: &str| h.int(k).unwrap_or(0).rem_euclid(2) as usize;
    let (dx, mut dy) = (shift("XBAYROFF"), shift("YBAYROFF"));
    if flipped {
        dy = (dy + height - 1) % 2;
    }
    Some(std::array::from_fn(|i| colours[(i / 2 + dy) % 2 * 2 + (i % 2 + dx) % 2]))
}

/// Matrice de Bayer -> 3 couleurs (moyenne des voisins de même couleur, pondérée par la distance).
pub fn demosaic(a: &Plane, pattern: &Pattern, y0: usize, x0: usize) -> Vec<Plane> {
    let (w, h) = (a.width as i64, a.height as i64);
    let colour = |x: i64, y: i64| pattern[((y + y0 as i64).rem_euclid(2) * 2 + (x + x0 as i64).rem_euclid(2)) as usize];
    (0..3u8)
        .into_par_iter()
        .map(|c| {
            // Voisins utiles, selon la place du pixel dans le motif
            let near: [Vec<(i64, i64, f32)>; 4] = std::array::from_fn(|k| {
                let (x, y) = ((k % 2) as i64, (k / 2) as i64);
                (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
                    .filter(|(dx, dy)| colour(x + dx, y + dy) == c)
                    .map(|(dx, dy)| (dx, dy, [4.0, 2.0, 1.0][(dx.abs() + dy.abs()) as usize])).collect()
            });
            let mut out = Plane::new(a.width, a.height);
            out.data.par_chunks_mut(a.width.max(1)).with_min_len(16).enumerate().for_each(|(y, row)| {
                let y = y as i64;
                for (x, o) in row.iter_mut().enumerate() {
                    let x = x as i64;
                    let (mut sum, mut weight) = (0.0, 0.0);
                    for &(dx, dy, k) in &near[(y % 2 * 2 + x % 2) as usize] {
                        let (u, v) = (x + dx, y + dy);
                        if u >= 0 && v >= 0 && u < w && v < h {
                            sum += k * a.data[(v * w + u) as usize];
                            weight += k;
                        }
                    }
                    *o = if weight > 0.0 { sum / weight } else { 0.0 };
                }
            });
            out
        })
        .collect()
}

#[derive(Clone)]
pub struct Frame {
    pub photo: Photo,
    pub calibration: Arc<Calibration>,
    pub stars: Vec<[f64; 3]>,
    /// Pose -> référence ; None tant que la pose n'est pas alignée
    pub place: Option<Matrix>,
    pub noise: Vec<f64>,
    /// Grille de fond, une par couleur
    pub sky: Vec<Vec<f64>>,
    pub trails: Vec<Trail>,
    /// Pixels morts du capteur, laissés aux autres poses (positions croissantes)
    pub stuck: Arc<Vec<i64>>,
    /// Pixels défectueux : positions croissantes, valeurs
    pub odd: (Vec<i64>, Vec<f32>),
    pub clouds: Option<Plane<u8>>,
    /// Éclat qui reste aux étoiles sous ce nuage
    pub veil: f64,
    /// Corrige la transparence du ciel
    pub gain: f64,
    /// Fond à ajouter, une surface par couleur
    pub offset: Vec<[f64; 6]>,
}

impl Frame {
    pub fn new(photo: Photo, calibration: Arc<Calibration>, stuck: Arc<Vec<i64>>) -> Frame {
        Frame { photo, calibration, stars: Vec::new(), place: None, noise: Vec::new(), sky: Vec::new(),
                trails: Vec::new(), stuck, odd: Default::default(), clouds: None, veil: 1.0, gain: 1.0, offset: Vec::new() }
    }

    pub fn matrix(&self) -> Matrix {
        self.place.unwrap_or(IDENTITY)
    }

    pub fn open(&self) -> Result<Open> {
        let image = FitsImage::open(&self.photo.path)?;
        let pattern = if image.channels == 1 { bayer_pattern(&image.header, image.height, image.flip) } else { None };
        Ok(Open { image, pattern })
    }

    fn mean_noise(&self) -> f64 {
        self.noise.iter().sum::<f64>() / self.noise.len().max(1) as f64
    }

    /// Zone calibrée, en couleurs s'il y a lieu.
    pub fn read(&self, open: &Open, y0: usize, y1: usize, x0: usize, x1: usize) -> Result<Vec<Plane>> {
        let im = &open.image;
        if im.channels >= 3 {
            return (0..3).map(|c| im.read_part(c, y0, y1, x0, x1)).collect();
        }
        let mut a = im.read_part(0, y0, y1, x0, x1)?;
        self.calibration.apply(&mut a, y0, x0);
        let (places, values) = &self.odd;
        for i in rows_of(places, y0, y1, im.width) {
            let (x, y) = (places[i] as usize % im.width, places[i] as usize / im.width);
            if x >= x0 && x < x1 {
                a.set(x - x0, y - y0, values[i]);
            }
        }
        Ok(open.colours(a, y0, x0))
    }

    /// La couleur la plus nette : le vert, ou la seule.
    fn main_plane(&self) -> Result<Plane> {
        let open = self.open()?;
        let mut a = self.read(&open, 0, open.image.height, 0, open.image.width)?;
        let n = if a.len() == 3 { 1 } else { 0 };
        Ok(a.swap_remove(n))
    }
}

/// Fichier d'une pose, ouvert le temps d'un calcul.
pub struct Open {
    pub image: FitsImage,
    pub pattern: Option<Pattern>,
}

impl Open {
    fn colours(&self, a: Plane, y0: usize, x0: usize) -> Vec<Plane> {
        match &self.pattern {
            Some(p) => demosaic(&a, p, y0, x0),
            None => vec![a],
        }
    }
}

/// Rangs des positions qui tombent dans les lignes `y0..y1`.
fn rows_of(places: &[i64], y0: usize, y1: usize, width: usize) -> std::ops::Range<usize> {
    let at = |y: usize| places.partition_point(|&p| p < (y * width) as i64);
    at(y0)..at(y1)
}

/// Remplit `odd` : pixels morts du capteur et pixels isolés de cette pose. Rend la pose entière
/// corrigée, comme `Frame::read`, sans relire le fichier, et les valeurs d'origine de ces pixels.
pub fn find_defects(frame: &mut Frame, open: &Open) -> Result<(Vec<Plane>, Vec<f32>)> {
    let im = &open.image;
    if im.channels != 1 {
        return Ok((frame.read(open, 0, im.height, 0, im.width)?, Vec::new()));
    }
    let mut raw = im.read(0)?;
    frame.calibration.apply(&mut raw, 0, 0);
    let colours = open.pattern.is_some();
    let mut found: Vec<(i64, f32)> = Vec::new();
    let mut before = Vec::new();
    if !frame.stuck.is_empty() {
        let values = register::fill(&raw, &frame.stuck, colours);
        for (&p, v) in frame.stuck.iter().zip(values) {
            before.push((p, raw.data[p as usize]));
            raw.data[p as usize] = v;
            found.push((p, v));
        }
    }
    let (places, values) = register::odd_pixels(&raw, colours);
    found.extend(places.into_iter().zip(values));
    found.sort_by_key(|f| f.0); // tri stable : pour un pixel mort, la première valeur reste
    found.dedup_by_key(|f| f.0);
    let mut original: Vec<f32> = found.iter().map(|f| raw.data[f.0 as usize]).collect();
    for (p, v) in before {
        if let Ok(i) = found.binary_search_by_key(&p, |f| f.0) {
            original[i] = v;
        }
    }
    found.iter().for_each(|&(p, v)| raw.data[p as usize] = v);
    frame.odd = found.into_iter().unzip();
    Ok((open.colours(raw, 0, 0), original))
}

/// Retire les corrections refusées. L'analyse, elle, les ignore toujours : un point chaud ne doit
/// jamais passer pour une étoile au moment d'aligner.
pub fn choose_fixes(frame: &mut Frame, choice: &Fixes) {
    if choice.usual() {
        return;
    }
    let width = frame.photo.width as i64;
    let mut stuck = Vec::new();
    let (places, values) = std::mem::take(&mut frame.odd);
    for (p, v) in places.into_iter().zip(values) {
        let (x, y) = (p % width, p / width);
        let dead = frame.stuck.binary_search(&p).is_ok();
        let kept = choice.keep.iter().any(|[x0, y0, x1, y1]| x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1);
        if !kept && if dead { choice.dead } else { choice.isolated } {
            frame.odd.0.push(p);
            frame.odd.1.push(v);
            if dead {
                stuck.push(p);
            }
        }
    }
    frame.stuck = Arc::new(stuck);
}

pub fn analyse(frame: &mut Frame) -> Result<()> {
    let open = frame.open()?;
    let (planes, _) = find_defects(frame, &open)?;
    drop(open);
    let main = &planes[if planes.len() == 3 { 1 } else { 0 }];
    frame.stars = register::find_stars(main);
    frame.trails = find_trails(main);
    // Bruit : différence entre pixels voisins (insensible aux étoiles et à la nébuleuse)
    frame.noise = planes.iter().map(|c| {
        let (right, left) = (c.every(0, 7, 4, 9), c.every(0, 7, 2, 9));
        let gaps: Vec<f32> = (0..right.height)
            .flat_map(|y| right.row(y).iter().zip(left.row(y)).map(|(a, b)| a - b).collect::<Vec<_>>()).collect();
        mad(&gaps) / std::f64::consts::SQRT_2
    }).collect();
    let (gy, gx) = GRID;
    frame.sky = planes.iter().map(|c| {
        (0..gy * gx).map(|n| {
            let (i, j) = (n / gx, n % gx);
            let part = c.cut(i * c.height / gy, (i + 1) * c.height / gy, j * c.width / gx, (j + 1) * c.width / gx);
            median(&part.every(0, 5, 0, 5).data)
        }).collect()
    }).collect();
    Ok(())
}

// --------------------------------------------------------------- normalisation

fn terms(u: f64, v: f64) -> [f64; 6] {
    [1.0, u, v, u * u, u * v, v * v]
}

fn centres(width: usize, height: usize) -> Vec<[f64; 2]> {
    let (gy, gx) = GRID;
    (0..gy * gx).map(|n| [((n % gx) as f64 + 0.5) * width as f64 / gx as f64,
                          ((n / gx) as f64 + 0.5) * height as f64 / gy as f64]).collect()
}

/// Lit une grille de fond aux points `p` de l'image.
fn read_sky(sky: &[f64], p: &[[f64; 2]], width: usize, height: usize) -> Vec<f64> {
    let (gy, gx) = GRID;
    let grid = Plane::from_vec(gx, gy, sky.iter().map(|v| *v as f32).collect());
    p.iter().map(|[x, y]| {
        let (u, v) = (x * gx as f64 / width as f64 - 0.5, y * gy as f64 / height as f64 - 0.5);
        cv::sample(&grid, u as f32, v as f32, Inter::Linear, Border::Replicate) as f64
    }).collect()
}

/// Fond de la pose -> fond de la référence (`target`), avec une différence lisse sur le champ.
///
/// Après un retournement au méridien le gradient change de côté : une simple constante ferait
/// rejeter de bons pixels.
fn match_background(f: &mut Frame, target: &[Vec<f64>], width: usize, height: usize) {
    let (gy, gx) = GRID;
    let p = apply(&f.matrix(), &centres(width, height));
    let mut inside: Vec<bool> = p.iter().map(|[x, y]| {
        let (u, v) = (x * gx as f64 / width as f64 - 0.5, y * gy as f64 / height as f64 - 0.5);
        u >= 0.0 && u <= gx as f64 - 1.0 && v >= 0.0 && v <= gy as f64 - 1.0
    }).collect();
    if let Some(zones) = &f.clouds {
        // La lueur du nuage fausserait le fond du reste de la pose
        let mut veiled = Plane::new(gx, gy);
        clouds::mark(zones, gy, gx, &mut veiled, 0, 0);
        let clear: Vec<bool> = inside.iter().zip(&veiled.data).map(|(i, v)| *i && *v == 0).collect();
        if clear.iter().filter(|c| **c).count() >= 20 {
            inside = clear;
        }
    }
    let rows: Vec<Vec<f64>> = p.iter().map(|[x, y]| terms(2.0 * x / width as f64 - 1.0, 2.0 * y / height as f64 - 1.0).to_vec()).collect();
    f.offset = f.sky.iter().zip(target).map(|(sky, target)| {
        let wanted = read_sky(target, &p, width, height);
        let delta: Vec<f64> = wanted.iter().zip(sky).map(|(t, s)| t - f.gain * s).collect();
        let pick = |ok: &[bool], v: &[f64]| -> Vec<f64> { v.iter().zip(ok).filter(|(_, o)| **o).map(|(v, _)| *v).collect() };
        let mut ok = inside.clone();
        let mut out = [0.0; 6];
        for _ in 0..3 {
            let few = ok.iter().filter(|o| **o).count() < 20;
            let some: Vec<Vec<f64>> = rows.iter().zip(&ok).filter(|(_, o)| **o).map(|(r, _)| r.clone()).collect();
            let found = if few { None } else { least_squares(&some, &pick(&ok, &delta), 0.0) };
            let Some(k) = found else {
                let known = pick(&inside, &delta);
                out = [0.0; 6];
                out[0] = if known.is_empty() { 0.0 } else { median64(&known) };
                break;
            };
            out.copy_from_slice(&k);
            let rest: Vec<f64> = rows.iter().zip(&delta).map(|(r, d)| d - r.iter().zip(&out).map(|(a, b)| a * b).sum::<f64>()).collect();
            let limit = 3.0 * mad64(&pick(&inside, &rest)).max(1e-9);
            ok = inside.iter().zip(&rest).map(|(i, r)| *i && r.abs() <= limit).collect();
        }
        out
    }).collect();
}

// --------------------------------------------------------------- empilement

/// Moyenne pondérée après rejet des valeurs aberrantes, pixel par pixel. NaN = pas de donnée.
/// `used` reçoit le nombre de poses gardées.
pub fn clipped_mean(planes: &[&[f32]], weights: &[f32], floor: f32, limits: (f32, f32), out: &mut [f32], used: &mut [u16]) {
    let limits = astrocraft_native::combine::Limits { low: limits.0, high: limits.1, floor };
    let pairs = astrocraft_native::combine::network(planes.len());
    astrocraft_native::combine::combine(planes, weights, &limits, &pairs, out, used);
}

/// Écrit dans `out` (couleurs à la suite) la partie de la pose qui tombe dans les lignes `y0..` de la
/// référence. Rend les pixels à laisser aux autres poses (trace, nuage, pixel mort), s'il y en a.
fn warp_strip(f: &Frame, open: &Open, y0: usize, rows: usize, width: usize, out: &mut [f32]) -> Result<Option<Plane<u8>>> {
    let im = &open.image;
    let back = invert(&f.matrix());
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for y in [y0 as f64, (y0 + rows) as f64] {
        for x in linspace(0.0, width as f64, 9) {
            let (u, v) = project(&back, x, y);
            low = [low[0].min(u), low[1].min(v)];
            high = [high[0].max(u), high[1].max(v)];
        }
    }
    let clip = |v: f64, n: usize| v.clamp(0.0, n as f64) as usize;
    let (sx0, sx1) = (clip(low[0].floor() - 6.0, im.width), clip(high[0].ceil() + 6.0, im.width));
    let (sy0, sy1) = (clip(low[1].floor() - 6.0, im.height), clip(high[1].ceil() + 6.0, im.height));
    if sx1 < sx0 + 8 || sy1 < sy0 + 8 {
        out.fill(f32::NAN);
        return Ok(None);
    }
    let source = f.read(open, sy0, sy1, sx0, sx1)?;
    // Point de la bande -> point de la zone lue
    let shift = |x: f64, y: f64| [1.0, 0.0, x, 0.0, 1.0, y, 0.0, 0.0, 1.0];
    let matrix = multiply(&multiply(&shift(-(sx0 as f64), -(sy0 as f64)), &back), &shift(0.0, y0 as f64));

    let mut mask = Plane::<u8>::new(sx1 - sx0, sy1 - sy0);
    let mut any = trails::mark(&f.trails, &mut mask, sy0, sx0);
    if let Some(zones) = &f.clouds {
        clouds::mark(zones, im.height, im.width, &mut mask, sy0, sx0);
        any = true;
    }
    for i in rows_of(&f.stuck, sy0, sy1, im.width) {
        let (x, y) = (f.stuck[i] as usize % im.width, f.stuck[i] as usize / im.width);
        if x >= sx0 && x < sx1 {
            mark_square(&mut mask, x - sx0, y - sy0);
            any = true;
        }
    }
    let mut streak = None;
    if any {
        let mut turned = Plane::<u8>::new(width, rows);
        let mut touched = false;
        for y in 0..rows {
            for (x, o) in turned.row_mut(y).iter_mut().enumerate() {
                let (u, v) = project(&matrix, x as f64, y as f64);
                let (u, v) = (u.round_ties_even(), v.round_ties_even());
                if u >= 0.0 && v >= 0.0 && u < mask.width as f64 && v < mask.height as f64 && mask.at(u as usize, v as usize) != 0 {
                    *o = 1;
                    touched = true;
                }
            }
        }
        streak = touched.then_some(turned);
    }
    // Zone vraiment couverte par la pose (3 px de retrait : bords de l'interpolation)
    let edge = |n: usize, start: usize| ((3 - start as i32).max(0), n as i32 - 3 - start as i32);
    let ((top, end), (left, right)) = (edge(im.height, sy0), edge(im.width, sx0));
    let target = astrocraft_native::warp::Target {
        matrix, width, first: y0, tall: im.height, inside: [top, end, left, right],
        limit: (15.0 * f.mean_noise()) as f32, gain: f.gain as f32,
    };
    for ((plane, out), sky) in source.iter().zip(out.chunks_exact_mut(rows * width)).zip(&f.offset) {
        let source = astrocraft_native::warp::Source { data: &plane.data, height: plane.height, width: plane.width };
        astrocraft_native::warp::warp(&source, &target, &sky.map(|v| v as f32), out);
    }
    Ok(streak)
}

/// Un pixel mort et ses huit voisins.
fn mark_square(mask: &mut Plane<u8>, x: usize, y: usize) {
    for v in y.saturating_sub(1)..(y + 2).min(mask.height) {
        for u in x.saturating_sub(1)..(x + 2).min(mask.width) {
            mask.set(u, v, 1);
        }
    }
}

/// Une bande du résultat : ses lignes dans chaque couleur, et le nombre de poses utilisées.
type Strip<'a> = (Vec<&'a mut [f32]>, &'a mut [u16]);

fn integrate(frames: &[Frame], width: usize, height: usize, job: &Job, report: &(dyn Fn(f64) -> Result<()> + Sync),
             limits: (f32, f32)) -> Result<(Vec<Plane>, Plane<u16>)> {
    let channels = frames[0].sky.len();
    let noise: Vec<Vec<f64>> = (0..channels).map(|c| frames.iter().map(|f| f.noise[c] * f.gain).collect()).collect();
    let weights: Vec<Vec<f32>> = noise.iter().map(|n| {
        let w: Vec<f64> = n.iter().map(|v| v.max(1e-9).powi(-2)).collect();
        let most = w.iter().copied().fold(0.0, f64::max);
        w.iter().map(|v| (v / most) as f32).collect()
    }).collect();
    let floors: Vec<f32> = noise.iter().map(|n| (0.8 * median64(n)) as f32).collect();
    let mut out: Vec<Plane> = (0..channels).map(|_| Plane::new(width, height)).collect();
    let mut used = Plane::<u16>::new(width, height);
    // Assez de lignes pour être rapide, assez peu pour que chaque fil tienne en mémoire. Leur nombre change un peu
    // l'image (bords des bandes, arrondis) : le même qu'en Python, il ne dépend jamais de la mémoire libre ni des cœurs.
    let line = (width * channels * (frames.len() * 4 + 8)) as u64;
    let rows = ((1 << 27) / (4 * width * channels * frames.len())).clamp(32, 512);
    let threads = memory::workers(line * rows as u64);
    let opened: Vec<Open> = frames.iter().map(Frame::open).collect::<Result<_>>()?;

    let mut parts: Vec<Strip> = used.data.chunks_mut(rows * width).map(|u| (Vec::new(), u)).collect();
    for plane in &mut out {
        parts.iter_mut().zip(plane.data.chunks_mut(rows * width)).for_each(|(p, o)| p.0.push(o));
    }
    let parts: Vec<Mutex<Strip>> = parts.into_iter().map(Mutex::new).collect();
    let done = std::sync::atomic::AtomicUsize::new(0);
    memory::share(parts.len(), threads, |n| {
        let mut part = parts[n].lock().unwrap();
        let (outs, used) = &mut *part;
        let size = used.len();
        let mut cube = vec![0.0f32; frames.len() * channels * size];
        let mut streaks: Vec<Option<Plane<u8>>> = Vec::with_capacity(frames.len());
        for ((f, open), values) in frames.iter().zip(&opened).zip(cube.chunks_exact_mut(channels * size)) {
            job.check()?;
            streaks.push(warp_strip(f, open, n * rows, size / width, width, values)?);
        }
        if streaks.iter().any(Option::is_some) {
            // Un pixel sous une trace est laissé aux autres poses... s'il y en a d'autres
            let mut others = vec![false; size];
            for (values, streak) in cube.chunks_exact(channels * size).zip(&streaks) {
                for i in 0..size {
                    others[i] |= values[i].is_finite() && streak.as_ref().is_none_or(|s| s.data[i] == 0);
                }
            }
            for (values, streak) in cube.chunks_exact_mut(channels * size).zip(&streaks) {
                let Some(streak) = streak else { continue };
                for plane in values.chunks_exact_mut(size) {
                    (0..size).filter(|&i| streak.data[i] != 0 && others[i]).for_each(|i| plane[i] = f32::NAN);
                }
            }
        }
        used.fill(u16::MAX);
        let mut count = vec![0u16; size];
        for c in 0..channels {
            let planes: Vec<&[f32]> = cube.chunks_exact(channels * size).map(|v| &v[c * size..(c + 1) * size]).collect();
            clipped_mean(&planes, &weights[c], floors[c], limits, outs[c], &mut count);
            used.iter_mut().zip(&count).for_each(|(u, c)| *u = (*u).min(*c));
        }
        report((done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1) as f64 / parts.len() as f64)
    })?;
    drop(parts);
    Ok((out, used))
}

/// Photos gardées par filtre, dans l'ordre, et filtres laissés de côté.
pub type Groups = Vec<(String, Vec<Graded>)>;

pub fn group_lights(frames: &[Graded]) -> Result<(Groups, Value)> {
    let mut groups: Groups = Vec::new();
    for f in frames.iter().filter(|f| f.photo.kind == "light" && f.keep) {
        match groups.iter_mut().find(|g| g.0 == f.photo.filter) {
            Some(g) => g.1.push(f.clone()),
            None => groups.push((f.photo.filter.clone(), vec![f.clone()])),
        }
    }
    let mixed = |groups: &Groups| groups.len() > 1 && groups.iter().any(|g| g.0 == "RGB");
    if groups.iter().any(|g| g.1.iter().any(|f| f.photo.finished)) {
        if mixed(&groups) {
            return Err(Error::user("mixed_cameras"));
        }
        // Une image déjà empilée par filtre : celle qui a reçu le plus de lumière
        for g in &mut groups {
            let light = |f: &Graded| (f.photo.exposure, f.photo.width * f.photo.height);
            let best = g.1.iter().max_by(|a, b| light(a).partial_cmp(&light(b)).unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.photo.id.cmp(&b.photo.id))).cloned();
            g.1 = best.into_iter().collect();
        }
        return Ok((groups, json!({})));
    }
    let skipped: serde_json::Map<String, Value> = groups.iter().filter(|g| g.1.len() < 2).map(|g| (g.0.clone(), json!(g.1.len()))).collect();
    groups.retain(|g| g.1.len() >= 2);
    if groups.is_empty() {
        return Err(Error::user("not_enough_frames"));
    }
    if mixed(&groups) {
        return Err(Error::user("mixed_cameras")); // l'interface propose d'écarter l'un des deux
    }
    let size = |f: &Graded| (f.photo.width, f.photo.height);
    let first = size(&groups[0].1[0]);
    if groups.iter().any(|g| g.1.iter().any(|f| size(f) != first)) {
        return Err(Error::user("mixed_sizes"));
    }
    Ok((groups, Value::Object(skipped)))
}

/// La meilleure pose du filtre principal : beaucoup d'étoiles, et fines.
pub fn choose_reference(groups: &Groups) -> Photo {
    let everything = || groups.iter().flat_map(|g| &g.1);
    if everything().any(|f| f.photo.finished) {
        let largest = everything().max_by_key(|f| (f.photo.width * f.photo.height, f.photo.id.clone()));
        return largest.expect("au moins une photo").photo.clone();
    }
    let rank = |g: &str| ORDER.iter().position(|o| *o == g).unwrap_or(99);
    let group = groups.iter().min_by_key(|g| rank(&g.0)).expect("au moins un filtre");
    let score = |f: &Graded| f.measure.as_ref().map_or(0.0, |m| m.stars as f64 / m.hfd.filter(|v| *v != 0.0).unwrap_or(5.0).powi(2));
    group.1.iter().max_by(|a, b| score(a).total_cmp(&score(b)).then_with(|| a.photo.id.cmp(&b.photo.id)))
        .expect("au moins une photo").photo.clone()
}

/// Homographie entre deux images, d'après les coordonnées célestes de leurs en-têtes.
fn sky_matrix(source: &FitsImage, target: &FitsImage) -> Option<Matrix> {
    let (first, second) = (wcs::Wcs::read(&source.header)?, wcs::Wcs::read(&target.header)?);
    let line = |y: f64, im: &FitsImage| if im.flip { im.height as f64 - 1.0 - y } else { y };
    let (mut from, mut to) = (Vec::new(), Vec::new());
    for y in linspace(0.0, source.height as f64 - 1.0, 9) {
        for x in linspace(0.0, source.width as f64 - 1.0, 9) {
            let (ra, dec) = first.to_sky(x, line(y, source));
            let (u, v) = second.to_pixel(ra, dec);
            if u.is_finite() && v.is_finite() {
                from.push([x, y]);
                to.push([u, line(v, target)]);
            }
        }
    }
    if from.len() < 20 { None } else { geometry::fit(&from, &to) }
}

/// Pile d'un filtre, nombre de poses utilisées par pixel, et description pour l'interface.
pub struct Stack {
    pub planes: Vec<Plane>,
    pub used: Plane<u16>,
    pub about: Value,
}

/// Prend une image déjà empilée comme pile d'un filtre, dans le cadre de la référence.
pub fn adopt(photo: &Photo, reference: &Photo) -> Result<Stack> {
    let (width, height) = (reference.width, reference.height);
    let failed = || Error::with("align_failed", json!({"filter": photo.filter}));
    let im = FitsImage::open(&photo.path)?;
    let mut planes: Vec<Plane> = (0..im.channels).map(|c| im.read(c)).collect::<Result<_>>()?;
    let moved = photo.id != reference.id;
    let mut matrix = IDENTITY;
    if moved {
        let target = FitsImage::open(&reference.path)?;
        matrix = match sky_matrix(&im, &target) {
            Some(m) => m,
            None => {
                let mine = register::find_stars(&planes[planes.len() / 2]);
                let theirs = register::find_stars(&target.read(target.channels / 2)?);
                find_match(&mine, &theirs).ok_or_else(failed)?.matrix
            }
        };
    }
    let mut seen = Plane::filled(width, height, 1u16);
    for a in &mut planes {
        a.data.iter_mut().for_each(|v| if *v == 0.0 { *v = f32::NAN }); // hors du champ : les mosaïques sont remplies de zéros
        if moved {
            let shrink = 1.0 / (matrix[0] * matrix[4] - matrix[1] * matrix[3]).abs().sqrt().max(1e-6);
            if shrink > 1.5 {
                *a = cv::gaussian(a, 0.4 * shrink); // vers une image moins fine : on lisse avant, sinon ça crénelle
            }
            *a = cv::warp(a, &matrix, width, height, Inter::Cubic, Border::Constant(f32::NAN));
        }
        let mut good = 0usize;
        a.data.iter().zip(&mut seen.data).for_each(|(v, s)| if v.is_finite() { good += 1 } else { *s = 0 });
        if (good as f64) < 0.02 * a.data.len() as f64 {
            return Err(failed());
        }
        let mut some = a.every(0, 4, 0, 4).data;
        some.retain(|v| v.is_finite());
        let (level, top) = (percentile_mut(&mut some, 50.0), percentile_mut(&mut some, 99.95));
        // Chaque observatoire a son unité : l'éclat des étoiles vives est ramené vers 0,5
        let scale = (0.5 / (top - level).max(1e-12)) as f32;
        a.data.iter_mut().for_each(|v| *v = if v.is_finite() { 0.01 + (*v - level as f32) * scale } else { 0.01 });
    }
    let about = json!({"count": 1, "coverage": 1.0, "exposure": photo.exposure, "margin": 0, "trails": 0,
                       "streaks": [], "clouds": [], "lost": [], "finished": true});
    Ok(Stack { planes, used: seen, about })
}

/// Remplit place et gain des poses d'un filtre ; rend les noms des poses perdues.
fn align(frames: &mut [Frame], reference: &Frame) -> Vec<String> {
    // Les flux se comparent à l'intérieur du filtre ; la géométrie, à la référence commune
    let score = |f: &Frame| f.stars.len() as f64 / f.mean_noise();
    let mut best = 0;
    (1..frames.len()).for_each(|i| if score(&frames[i]) > score(&frames[best]) { best = i });
    let local = frames[best].stars.clone();
    let bridge = find_match(&local, &reference.stars);
    let found: Vec<(Option<Match>, Option<Match>)> = frames.par_iter()
        .map(|f| (find_match(&f.stars, &local), find_match(&f.stars, &reference.stars))).collect();
    let mut lost = Vec::new();
    for (f, (near, direct)) in frames.iter_mut().zip(found) {
        if let Some(near) = &near {
            let ratio: Vec<f64> = near.pairs.iter().map(|&(i, j)| local[j][2] / f.stars[i][2]).collect();
            f.gain = median64(&ratio).clamp(0.2, 5.0);
        }
        f.place = match (direct, near, &bridge) {
            (Some(d), _, _) => Some(d.matrix),
            (None, Some(n), Some(b)) => Some(multiply(&b.matrix, &n.matrix)),
            _ => None,
        };
        if f.place.is_none() {
            lost.push(f.photo.name.clone());
        }
    }
    lost
}

/// Oublie les « traces » vues au même endroit du ciel dans plusieurs poses.
///
/// Un satellite ne repasse pas exactement au même endroit : ce qui revient est l'aigrette d'une étoile
/// brillante. La masquer partout ne laisserait presque plus de poses à cet endroit.
fn keep_moving_trails(group: &mut [Frame]) {
    let mut lines = Vec::new(); // pose, rang, extrémités dans la référence, demi-largeur
    for (i, f) in group.iter().enumerate() {
        for (k, t) in f.trails.iter().enumerate() {
            lines.push((i, k, apply(&f.matrix(), &[[t[0], t[1]], [t[2], t[3]]]), t[4]));
        }
    }
    let fixed: Vec<bool> = lines.iter().map(|(i, _, ends, half)| {
        let (dx, dy) = (ends[1][0] - ends[0][0], ends[1][1] - ends[0][1]);
        let length = math::hypot(dx, dy).max(1.0);
        let (ux, uy) = (dx / length, dy / length);
        lines.iter().any(|(j, _, other, other_half)| {
            if i == j {
                return false;
            }
            let mut p: Vec<(f64, f64)> = other.iter().map(|q| {
                let (x, y) = (q[0] - ends[0][0], q[1] - ends[0][1]);
                (x * ux + y * uy, y * ux - x * uy)
            }).collect();
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (low, high) = (p[0].0.max(0.0), p[1].0.min(length));
            if high - low < 0.3 * length {
                return false; // pas la même portion de droite
            }
            let (t, across) = ([p[0].0, p[1].0], [p[0].1, p[1].1]);
            let gap = interp(low, &t, &across).abs().max(interp(high, &t, &across).abs());
            gap < half.max(*other_half).max(20.0)
        })
    }).collect();
    let mut fixed = fixed.into_iter();
    group.iter_mut().for_each(|f| f.trails.retain(|_| !fixed.next().unwrap_or(false)));
}

/// À quel point une trace est présente dans une pose et absente d'une autre, en sigmas.
fn lone_score(plane: &Plane, other: &Plane, to_other: &Matrix, trail: &Trail, gains: (f64, f64)) -> f64 {
    let [x0, y0, x1, y1, half] = *trail;
    let length = math::hypot(x1 - x0, y1 - y0).max(1.0);
    let (ux, uy) = ((x1 - x0) / length, (y1 - y0) / length);
    let along = linspace(0.0, length, length.min(4000.0) as usize);
    // Même densité de points que l'image en travers, jusqu'à deux fois la largeur du couloir
    let across = linspace(-2.4 * half, 2.4 * half, 2 * (2.4 * half) as usize + 1);
    let n = across.len();
    let nan = Border::Constant(f32::NAN);
    let mut gap: Vec<f32> = along.iter().flat_map(|t| across.iter().map(move |d| (t, d))).map(|(t, d)| {
        let (x, y) = (x0 + t * ux - d * uy, y0 + t * uy + d * ux);
        let (u, v) = project(to_other, x, y);
        cv::sample(plane, x as f32, y as f32, Inter::Linear, nan) * gains.0 as f32
            - cv::sample(other, u as f32, v as f32, Inter::Linear, nan) * gains.1 as f32
    }).collect();
    let known = |v: &[f32]| v.iter().filter(|v| v.is_finite()).count() as f64 / v.len().max(1) as f64;
    if known(&gap) < 0.3 {
        return f64::INFINITY; // hors du champ de l'autre pose : rien à comparer, on garde le doute
    }
    let finite = |v: &[f32]| -> Vec<f32> { v.iter().copied().filter(|v| v.is_finite()).collect() };
    let middle = median(&finite(&gap)) as f32;
    gap.iter_mut().for_each(|v| *v -= middle);
    let limit = (3.0 * 1.4826 * median(&finite(&gap).iter().map(|v| v.abs()).collect::<Vec<_>>())) as f32;
    gap.iter_mut().for_each(|v| if v.is_finite() { *v = v.clamp(-limit, limit) }); // restes d'étoiles
    let mut rows = Vec::new();
    let (size, extra) = (along.len() / 24, along.len() % 24);
    let mut at = 0;
    for b in 0..24 {
        let rows_here = size + (b < extra) as usize;
        let part = &gap[at * n..(at + rows_here) * n];
        at += rows_here;
        if known(part) > 0.3 {
            rows.extend((0..n).map(|x| {
                let (mut sum, mut count) = (0.0f64, 0);
                for v in part.iter().skip(x).step_by(n).filter(|v| v.is_finite()) {
                    sum += *v as f64;
                    count += 1;
                }
                if count > 0 { (sum / count as f64) as f32 } else { 0.0 } // colonne hors du champ
            }));
        }
    }
    let count = rows.len() / n;
    if count < 2 {
        return f64::INFINITY;
    }
    let blocks = cv::box_blur(&Plane::from_vec(n, count, rows), 3, 1, false);
    let flank: Vec<bool> = across.iter().map(|d| d.abs() > 1.3 * half).collect();
    let level: Vec<Vec<f64>> = (0..count).map(|r| {
        let row = blocks.row(r);
        let side: Vec<f64> = row.iter().zip(&flank).filter(|(_, f)| **f).map(|(v, _)| *v as f64).collect();
        let base = side.iter().sum::<f64>() / side.len().max(1) as f64;
        row.iter().map(|v| *v as f64 - base).collect()
    }).collect();
    let (mean, error): (Vec<f64>, Vec<f64>) = (0..n).map(|x| {
        let mean = level.iter().map(|r| r[x]).sum::<f64>() / count as f64;
        let var = level.iter().map(|r| (r[x] - mean).powi(2)).sum::<f64>() / (count - 1) as f64;
        (mean, (var / count as f64).sqrt())
    }).unzip();
    let usual = median64(&error);
    (0..n).filter(|&x| !flank[x]).map(|x| mean[x] / error[x].max(usual)).fold(f64::NEG_INFINITY, f64::max)
}

/// Vérifie chaque trace dans une autre pose : un satellite n'y est plus.
///
/// Dans un champ très dense, des étoiles alignées au hasard ressemblent à une trace pâle ; mais elles
/// sont dans toutes les poses.
fn keep_lone_trails(group: &mut [Frame]) -> Result<()> {
    let calm = argsort(&group.iter().map(|f| f.mean_noise() * f.gain).collect::<Vec<_>>());
    let todo: Vec<usize> = (0..group.len()).filter(|&i| !group[i].trails.is_empty()).collect();
    let Some(&first) = todo.first() else { return Ok(()) };
    let pixels = (group[first].photo.width * group[first].photo.height) as u64;
    let kept = memory::share(todo.len(), memory::workers(pixels * 28), |n| {
        let frame = &group[todo[n]];
        let other = &group[if calm[0] != todo[n] { calm[0] } else { calm[1] }];
        let to_other = multiply(&invert(&other.matrix()), &frame.matrix());
        let (mine, theirs) = (frame.main_plane()?, other.main_plane()?);
        Ok(frame.trails.iter().copied()
            .filter(|t| lone_score(&mine, &theirs, &to_other, t, (frame.gain, other.gain)) > LONE).collect::<Vec<_>>())
    })?;
    todo.into_iter().zip(kept).for_each(|(i, t)| group[i].trails = t);
    Ok(())
}

fn trail_name(t: &Trail) -> [i64; 4] {
    std::array::from_fn(|i| t[i].round_ties_even() as i64)
}

fn rows3(m: &Matrix) -> Value {
    json!([[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]])
}

pub fn matrix_from(v: &Value) -> Option<Matrix> {
    let flat: Vec<f64> = v.as_array()?.iter().flat_map(|r| r.as_array().into_iter().flatten()).filter_map(Value::as_f64).collect();
    flat.try_into().ok()
}

/// Empile un filtre dont les poses sont déjà analysées.
#[allow(clippy::too_many_arguments)]
pub fn stack_filter(mut frames: Vec<Frame>, reference: &Frame, limits: (f32, f32), job: &Job,
                    report: &(dyn Fn(f64) -> Result<()> + Sync), choice: &TrailChoice, cloud_choice: &CloudChoice) -> Result<Stack> {
    let (width, height) = (reference.photo.width, reference.photo.height);
    let filter = frames[0].photo.filter.clone();
    let lost = align(&mut frames, reference);
    let mut group: Vec<Frame> = frames.into_iter().filter(|f| f.place.is_some()).collect();
    if group.len() < 2 {
        return Err(Error::with("align_failed", json!({"filter": filter})));
    }
    clouds::find_clouds(&mut group);
    let veiled: Vec<Value> = group.iter().filter_map(|f| {
        let zones: Vec<String> = f.clouds.as_ref().map(|c| (0..c.height).map(|y| c.row(y).iter().map(|v| if *v > 0 { '1' } else { '0' }).collect()).collect())?;
        Some(json!({"id": f.photo.id, "matrix": rows3(&f.matrix()), "veil": (f.veil * 1e3).round() / 1e3, "gain": f.gain, "zones": zones}))
    }).collect();
    keep_moving_trails(&mut group);
    keep_lone_trails(&mut group)?;
    let found: Vec<Value> = group.iter().filter(|f| !f.trails.is_empty()).map(|f| {
        let trails: Vec<Value> = f.trails.iter().map(|t| {
            let e = trail_name(t);
            json!([e[0], e[1], e[2], e[3], (t[4] * 10.0).round_ties_even() / 10.0])
        }).collect();
        json!({"id": f.photo.id, "matrix": rows3(&f.matrix()), "trails": trails})
    }).collect();
    // Laisse dans l'empilement les traces que l'utilisateur ne veut pas retirer
    for f in &mut group {
        let id = f.photo.id.clone();
        f.trails.retain(|t| choice.mask && !choice.keep.iter().any(|k| k.0 == id && k.1 == trail_name(t)));
    }
    // Fond de référence : la pose la moins bruitée du filtre
    let noisy = |f: &Frame| (f.clouds.is_some(), f.mean_noise() * f.gain);
    let mut anchor = 0;
    (1..group.len()).for_each(|i| if noisy(&group[i]) < noisy(&group[anchor]) { anchor = i });
    for f in &mut group {
        if !cloud_choice.mask || cloud_choice.keep.contains(&f.photo.id) {
            f.clouds = None;
        }
    }
    // Sa grille de fond, réexprimée dans le repère de la référence
    let p = apply(&invert(&group[anchor].matrix()), &centres(width, height));
    let target: Vec<Vec<f64>> = group[anchor].sky.iter()
        .map(|s| read_sky(&s.iter().map(|v| v * group[anchor].gain).collect::<Vec<_>>(), &p, width, height)).collect();
    group.iter_mut().for_each(|f| match_background(f, &target, width, height));
    let (planes, used) = integrate(&group, width, height, job, report, limits)?;
    let edge = register::margin(&group.iter().map(Frame::matrix).collect::<Vec<_>>(), width, height);
    let inner = used.cut(edge, height - edge, edge, width - edge);
    let mean = inner.data.iter().map(|v| *v as f64).sum::<f64>() / inner.data.len().max(1) as f64;
    let about = json!({
        "count": group.len(),
        // Part moyenne des poses qui a servi, là où toutes se recouvrent
        "coverage": mean / group.len() as f64,
        "exposure": group.iter().map(|f| f.photo.exposure).sum::<f64>(),
        "margin": edge,
        "trails": found.len(),
        "streaks": found,
        "clouds": veiled,
        "lost": lost,
    });
    Ok(Stack { planes, used, about })
}

/// La dizaine de poses, réparties dans le dossier, d'après lesquelles `find_stuck` juge. Vide : rien à chercher.
pub fn stuck_sample<'a>(photos: &[&'a Photo]) -> Vec<&'a Photo> {
    if photos.len() < 5 || photos.iter().any(|p| p.finished) {
        return Vec::new();
    }
    let mut ranked = photos.to_vec();
    ranked.sort_by(|a, b| a.id.cmp(&b.id)); // le choix ne dépend pas des poses gardées
    let step = (ranked.len() / 10).max(1);
    ranked.into_iter().step_by(step).take(10).collect()
}

/// Pixels morts de la caméra.
pub fn find_stuck(photos: &[&Photo]) -> Result<Vec<i64>> {
    let sample = stuck_sample(photos);
    if sample.is_empty() {
        return Ok(Vec::new());
    }
    let images: Vec<FitsImage> = sample.iter().map(|p| FitsImage::open(&p.path)).collect::<Result<_>>()?;
    Ok(if images[0].channels != 1 { Vec::new() } else { register::stuck_pixels(&images) })
}

// --------------------------------------------------------------- analyses gardées sur disque

/// Analyse une pose, ou relit l'analyse déjà faite.
pub fn analyse_cached(frame: &mut Frame, calibration_key: &str, folder: &Path) -> Result<()> {
    let path = folder.join(format!("{}-{calibration_key}-r{ANALYSIS}.bin", frame.photo.id));
    if std::fs::read(&path).ok().and_then(|bytes| recall(frame, &bytes)).is_some() {
        return Ok(());
    }
    analyse(frame)?;
    let partial = path.with_extension("tmp");
    std::fs::write(&partial, remember(frame))?;
    std::fs::rename(partial, path)?;
    Ok(())
}

/// Listes de nombres à la suite : longueur, puis valeurs.
fn remember(f: &Frame) -> Vec<u8> {
    let lists: [Vec<f64>; 6] = [
        f.stars.concat(),
        f.noise.clone(),
        f.sky.concat(),
        f.trails.concat(),
        f.odd.0.iter().map(|v| *v as f64).collect(),
        f.odd.1.iter().map(|v| *v as f64).collect(),
    ];
    lists.iter().flat_map(|l| (l.len() as u64).to_le_bytes().into_iter().chain(l.iter().flat_map(|v| v.to_le_bytes()))).collect()
}

fn recall(f: &mut Frame, bytes: &[u8]) -> Option<()> {
    let mut at = 0;
    let mut next = || -> Option<Vec<f64>> {
        let size = u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?) as usize;
        let part = bytes.get(at + 8..at + 8 + size.checked_mul(8)?)?;
        at += 8 + size * 8;
        Some(part.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).collect())
    };
    let lists: [Vec<f64>; 6] = [next()?, next()?, next()?, next()?, next()?, next()?];
    let [stars, noise, sky, trails, places, values] = lists;
    let cells = GRID.0 * GRID.1;
    if noise.is_empty() || sky.len() != noise.len() * cells || places.len() != values.len() {
        return None;
    }
    f.stars = stars.chunks_exact(3).map(|c| c.try_into().unwrap()).collect();
    f.noise = noise;
    f.sky = sky.chunks_exact(cells).map(|c| c.to_vec()).collect();
    f.trails = trails.chunks_exact(5).map(|c| c.try_into().unwrap()).collect();
    f.odd = (places.iter().map(|v| *v as i64).collect(), values.iter().map(|v| *v as f32).collect());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une droite revue au même endroit du ciel est gardée, un vrai passage est masqué.
    #[test]
    fn une_aigrette_n_est_pas_un_satellite() {
        let (spike, pass) = ([100.0, 0.0, 110.0, 400.0, 12.0], [0.0, 50.0, 600.0, 300.0, 12.0]);
        let mut group: Vec<Frame> = [0.0, 30.0, 60.0].into_iter().map(|shift| {
            let mut f = Frame::new(Photo::default(), Arc::default(), Arc::default());
            f.place = Some([1.0, 0.0, shift, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
            f.trails = vec![[spike[0] - shift, spike[1], spike[2] - shift, spike[3], spike[4]]];
            f
        }).collect();
        group[1].trails.push(pass);
        keep_moving_trails(&mut group);
        assert_eq!(group.iter().map(|f| f.trails.len()).collect::<Vec<_>>(), [0, 1, 0]);
        assert_eq!(group[1].trails[0], pass);
    }
}
