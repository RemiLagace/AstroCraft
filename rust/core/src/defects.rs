//! Montre ce qu'AstroCraft a trouvé à corriger, pour que l'utilisateur accepte ou refuse.
//!
//! Trois sortes : défauts du capteur, traces de satellites, nuages partiels.

use crate::choices::{CloudChoice, Fixes, TrailChoice};
use crate::cv::{self, invert, multiply, Border, Inter};
use crate::fits::FitsImage;
use crate::library::Photo;
use crate::pipeline::{self, Plan};
use crate::project::Project;
use crate::stacking::{self, Frame};
use crate::stats::{argsort_down, linspace, mad, median, percentile};
use crate::{calibration, pictures, Error, Job, Plane, Result};
use astrocraft_native::math;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const SHOWN: usize = 60; // défauts entourés de chaque sorte : les plus marqués, sinon l'image est illisible

/// La photo de référence avec ses défauts, et leurs valeurs d'origine.
pub struct Examined {
    frame: Frame,
    original: Vec<f32>,
}

static LAST: Mutex<Option<(String, Arc<Examined>)>> = Mutex::new(None);

fn missing() -> Error {
    Error::user("not_found")
}

pub fn examine(project: &Project) -> Result<Arc<Examined>> {
    let frames = pipeline::graded(project, &pipeline::load(project));
    let info = Plan::new(project, &frames, &pipeline::Wish::default())?.reference;
    if info.finished || FitsImage::open(&info.path)?.channels != 1 {
        return Err(missing());
    }
    let chosen = calibration::pick(&frames, &info);
    let same: Vec<&Photo> = frames.iter().map(|f| &f.photo)
        .filter(|p| p.kind == "light" && (p.width, p.height) == (info.width, info.height)).collect();
    let mut ids: Vec<&str> = same.iter().map(|p| p.id.as_str()).collect();
    ids.sort_unstable();
    let used: Vec<&str> = [&chosen.dark, &chosen.flat, &chosen.bias, &chosen.flatdark].into_iter().flatten()
        .map(|&i| frames[i].photo.id.as_str()).collect();
    let key = pipeline::signature(&json!([project.id, info.id, used, ids]));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, found)) = last.as_ref().filter(|l| l.0 == key) {
        return Ok(found.clone());
    }
    let stuck = Arc::new(stacking::find_stuck(&same)?);
    let mut frame = Frame::new(info, Arc::default(), stuck);
    let open = frame.open()?;
    frame.calibration = Arc::new(calibration::build(&frames, &chosen, open.pattern.is_some(), &Job::new("pixels", &project.id))?);
    let (_, original) = stacking::find_defects(&mut frame, &open)?;
    let found = Arc::new(Examined { frame, original });
    *last = Some((key, found.clone()));
    Ok(found)
}

/// Pixels morts voisins réunis en un seul défaut : une colonne se juge d'un coup.
fn groups(places: &[i64], width: usize, height: usize) -> Vec<([usize; 4], usize)> {
    let mut mask = Plane::<u8>::new(width, height);
    places.iter().for_each(|&p| mask.data[p as usize] = 1);
    let (label, count) = cv::components(&mask, true);
    let mut out = vec![([usize::MAX, usize::MAX, 0, 0], 0); count];
    for &p in places {
        let (x, y) = (p as usize % width, p as usize / width);
        let (b, n) = &mut out[label.data[p as usize] as usize - 1];
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        *n += 1;
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.1));
    out
}

pub fn describe(project: &Project) -> Result<Value> {
    let found = examine(project)?;
    let frame = &found.frame;
    let (width, height) = (frame.photo.width, frame.photo.height);
    let lone: Vec<(usize, f64)> = frame.odd.0.iter().zip(&frame.odd.1).zip(&found.original)
        .filter(|((p, _), _)| frame.stuck.binary_search(p).is_err())
        .map(|((&p, v), o)| (p as usize, (o - v) as f64)).collect();
    let order = argsort_down(&lone.iter().map(|l| l.1.abs()).collect::<Vec<_>>());
    let isolated: Vec<Value> = order.iter().take(SHOWN).map(|&i| {
        let (p, gap) = lone[i];
        let (x, y) = (p % width, p / width);
        json!({"box": [x, y, x, y], "count": 1, "kind": if gap > 0.0 { "hot" } else { "cold" }})
    }).collect();
    let dead: Vec<Value> = groups(&frame.stuck, width, height).into_iter().take(SHOWN)
        .map(|(b, n)| json!({"box": b, "count": n, "kind": "dead"})).collect();
    Ok(json!({"photo": frame.photo.name, "width": width, "height": height, "dead": dead, "isolated": isolated,
              "total": {"dead": frame.stuck.len(), "isolated": lone.len()}, "choice": Fixes::clean(&project.get("pixels")).as_value()}))
}

fn read(frame: &Frame, fixed: bool, [y0, y1, x0, x1]: [usize; 4]) -> Result<Vec<Plane>> {
    let mut view = Frame::new(frame.photo.clone(), frame.calibration.clone(), Arc::default());
    if fixed {
        view.odd = frame.odd.clone();
    }
    view.read(&view.open()?, y0, y1, x0, x1)
}

/// Vue réduite, éclaircie, en JPEG.
fn small(a: &Plane, width: usize) -> Result<Vec<u8>> {
    let a = cv::shrink(a, (width as f64 / a.width as f64).min(1.0));
    pictures::jpeg(&pictures::autostretch(&a), a.width, a.height, 85)
}

/// La photo telle quelle, réduite : c'est sur elle que les défauts sont entourés.
pub fn photo(project: &Project) -> Result<Vec<u8>> {
    let found = examine(project)?;
    let p = &found.frame.photo;
    let planes = read(&found.frame, true, [0, p.height, 0, p.width])?;
    let n = planes.len() as f32;
    let mut grey = Plane::new(p.width, p.height);
    planes.iter().for_each(|a| grey.data.iter_mut().zip(&a.data).for_each(|(g, v)| *g += v / n));
    small(&grey, 1400)
}

fn spread(a: &[f32]) -> f64 {
    match mad(a) {
        v if v > 0.0 => v,
        _ => 1e-6,
    }
}

/// Deux vues grises ou en couleurs, côte à côte.
fn beside(views: [Vec<u8>; 2], width: usize, height: usize, colours: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(height * (2 * width + 12) * colours);
    for y in 0..height {
        let row = y * width * colours..(y + 1) * width * colours;
        out.extend_from_slice(&views[0][row.clone()]);
        out.extend(std::iter::repeat_n(255, 12 * colours));
        out.extend_from_slice(&views[1][row]);
    }
    pictures::png(&out, 2 * width + 12, height)
}

/// Un défaut de près : tel quel à gauche, corrigé à droite, avec le même contraste.
pub fn zoom(project: &Project, x: i64, y: i64) -> Result<Vec<u8>> {
    const SIDE: usize = 30;
    const SCALE: usize = 10;
    let found = examine(project)?;
    let (width, height) = (found.frame.photo.width, found.frame.photo.height);
    let start = |v: i64, n: usize| (v - SIDE as i64 / 2).clamp(0, n.saturating_sub(SIDE) as i64) as usize;
    let (y0, x0) = (start(y, height), start(x, width));
    let part = [y0, height.min(y0 + SIDE), x0, width.min(x0 + SIDE)];
    let [before, after] = [read(&found.frame, false, part)?, read(&found.frame, true, part)?];
    let all: Vec<f32> = after.iter().flat_map(|a| a.data.iter().copied()).collect();
    let (level, spread) = (median(&all) as f32, spread(&all) as f32);
    let (w, h) = (after[0].width * SCALE, after[0].height * SCALE);
    let views = [before, after].map(|a| {
        (0..w * h).flat_map(|i| {
            let (x, y) = (i % w / SCALE, i / w / SCALE);
            [0, 1, 2].map(|c| (((a[c.min(a.len() - 1)].at(x, y) - level) / (16.0 * spread) + 0.25).clamp(0.0, 1.0) * 255.0) as u8)
        }).collect::<Vec<u8>>()
    });
    beside(views, w, h, 3)
}

// --------------------------------------------------------------- traces de satellites

pub fn describe_trails(project: &Project) -> Value {
    let stored = pipeline::load(project);
    let (mut photos, mut trails) = (serde_json::Map::new(), Vec::new());
    for (built, s) in pipeline::found(project, "streaks") {
        let Some(f) = stored.frames.iter().find(|f| f.id == s["id"]) else { continue };
        photos.insert(f.id.clone(), json!({"name": f.name, "width": f.width, "height": f.height, "filter": built["filter"]}));
        for t in s["trails"].as_array().into_iter().flatten() {
            trails.push(json!({"photo": f.id, "line": [t[0], t[1], t[2], t[3]], "half": t[4]}));
        }
    }
    json!({"photos": photos, "trails": trails, "choice": TrailChoice::clean(&project.get("trails")).as_value()})
}

fn whole_photo(project: &Project, id: &str) -> Result<Plane> {
    let stored = pipeline::load(project);
    let info = stored.frames.iter().find(|f| f.id == id).ok_or_else(missing)?;
    let im = FitsImage::open(&info.path)?;
    let a = im.read(if im.channels == 3 { 1 } else { 0 })?;
    Ok(if info.bayer { cv::box_blur(&a, 2, 2, false) } else { a }) // efface la grille de Bayer
}

pub fn trail_photo(project: &Project, id: &str) -> Result<Vec<u8>> {
    small(&whole_photo(project, id)?, 1400)
}

fn stack_of(project: &Project, built: &Value) -> Result<Plane> {
    let im = FitsImage::open(project.dir("cache")?.join(built["stack"].as_str().ok_or_else(missing)?))?;
    im.read(im.channels / 2)
}

/// Couloir redressé, sans son dégradé ni l'éclat des étoiles, puis réduit dans sa longueur.
///
/// Additionner des dizaines de pixels le long de la trace la fait sortir du bruit.
fn strip(a: &Plane, along: usize, across: usize, at: impl Fn(usize, usize) -> (f64, f64) + Sync) -> Plane {
    let mut s = cv::remap(a, along, across, Inter::Linear, Border::Constant(f32::NAN), at);
    let known: Vec<f32> = s.data.iter().copied().filter(|v| v.is_finite()).collect();
    let (level, limit) = (median(&known) as f32, 4.0 * spread(&known) as f32);
    s.data.iter_mut().for_each(|v| *v = if v.is_finite() { (*v - level).clamp(-limit, limit) } else { 0.0 });
    let edge = (across / 6).max(2);
    for x in 0..along {
        let side = (0..edge).chain(across - edge..across).map(|y| s.at(x, y)).sum::<f32>() / (2 * edge) as f32;
        (0..across).for_each(|y| s.data[y * along + x] -= side);
    }
    cv::resize_area(&s, 600, 90)
}

/// Le couloir d'une trace : sur la photo en haut, au même endroit de la pile en bas.
pub fn trail_zoom(project: &Project, id: &str, line: [i64; 4]) -> Result<Vec<u8>> {
    let (built, streak, t) = pipeline::found(project, "streaks").into_iter().filter(|(_, s)| s["id"] == id)
        .find_map(|(b, s)| {
            let t = s["trails"].as_array()?.iter().find(|t| (0..4).all(|i| t[i].as_i64() == Some(line[i])))?.clone();
            Some((b, s, t))
        }).ok_or_else(missing)?;
    let [x0, y0, x1, y1] = line.map(|v| v as f64);
    let half = t[4].as_f64().unwrap_or(2.0);
    let length = math::hypot(x1 - x0, y1 - y0).max(1.0);
    let (ux, uy) = ((x1 - x0) / length, (y1 - y0) / length);
    let along = linspace(0.0, length, length.clamp(600.0, 6000.0) as usize);
    let across = linspace(-4.0 * half, 4.0 * half, ((8.0 * half) as usize).max(90));
    let here = |x: usize, y: usize| (x0 + along[x] * ux - across[y] * uy, y0 + along[x] * uy + across[y] * ux);
    let top = strip(&whole_photo(project, id)?, along.len(), across.len(), here);
    let matrix = stacking::matrix_from(&streak["matrix"]).ok_or_else(missing)?;
    let bottom = strip(&stack_of(project, &built)?, along.len(), across.len(), |x, y| {
        let (u, v) = here(x, y);
        cv::project(&matrix, u, v)
    });
    // Le contraste de la photo sert aux deux : ce qui manque en bas a vraiment disparu
    let scale = 9.0 * spread(&top.data) as f32;
    let mut out = Vec::new();
    for (n, a) in [top, bottom].iter().enumerate() {
        out.extend(std::iter::repeat_n(255, 8 * 600 * n));
        out.extend(a.data.iter().map(|v| ((v / scale + 0.3).clamp(0.0, 1.0) * 255.0) as u8));
    }
    pictures::png(&out, 600, 188)
}


// --------------------------------------------------------------- nuages

pub fn describe_clouds(project: &Project) -> Value {
    let stored = pipeline::load(project);
    let clouds: Vec<Value> = pipeline::found(project, "clouds").into_iter().filter_map(|(built, s)| {
        let f = stored.frames.iter().find(|f| f.id == s["id"])?;
        let cells: Vec<char> = s["zones"].as_array()?.iter().filter_map(Value::as_str).flat_map(str::chars).collect();
        let part = cells.iter().filter(|c| **c == '1').count() as f64 / cells.len().max(1) as f64;
        Some(json!({"photo": f.id, "name": f.name, "filter": built["filter"], "width": f.width, "height": f.height,
                    "zones": s["zones"], "veil": s["veil"], "part": part}))
    }).collect();
    json!({"clouds": clouds, "choice": CloudChoice::clean(&project.get("clouds")).as_value()})
}

/// Un carré au cœur du nuage : sur la photo à gauche, dans la pile à droite.
///
/// Même agrandissement et même éclat pour une étoile hors du nuage : la différence est le nuage.
pub fn cloud_zoom(project: &Project, id: &str) -> Result<Vec<u8>> {
    const SIDE: usize = 300;
    let (built, s) = pipeline::found(project, "clouds").into_iter().find(|(_, s)| s["id"] == id).ok_or_else(missing)?;
    let mut a = whole_photo(project, id)?;
    let (width, height) = (a.width as f64, a.height as f64);
    let rows: Vec<&str> = s["zones"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let (gx, gy) = (rows.first().map_or(0, |r| r.len()), rows.len());
    // Une marge vide autour : le bord de l'image compte comme le bord du nuage
    let mut padded = Plane::<u8>::new(gx + 2, gy + 2);
    for (y, row) in rows.iter().enumerate() {
        row.bytes().take(gx).enumerate().for_each(|(x, c)| padded.set(x + 1, y + 1, (c == b'1') as u8));
    }
    let deep = cv::distance(&padded);
    let mut best = gx + 3;
    (0..deep.data.len()).for_each(|i| if deep.data[i] > deep.data[best] { best = i });
    let (column, row) = ((best % (gx + 2)) as f64 - 0.5, (best / (gx + 2)) as f64 - 0.5);
    let reach = (width.max(height) / 12.0).min(width / 2.0).min(height / 2.0);
    let cx = (column * width / gx as f64).clamp(reach, width - reach);
    let cy = (row * height / gy as f64).clamp(reach, height - reach);
    let k = SIDE as f64 / (2.0 * reach);
    let half = SIDE as f64 / 2.0;
    let shift = [k, 0.0, half - cx * k, 0.0, k, half - cy * k, 0.0, 0.0, 1.0];
    let gain = s["gain"].as_f64().unwrap_or(1.0) as f32;
    a.data.iter_mut().for_each(|v| *v *= gain);
    let place = stacking::matrix_from(&s["matrix"]).ok_or_else(missing)?;
    let soft = (reach / SIDE as f64).max(0.5);
    let views = [(a, shift), (stack_of(project, &built)?, multiply(&shift, &invert(&place)))].map(|(mut image, m)| {
        image.data.iter_mut().for_each(|v| if !v.is_finite() { *v = 0.0 });
        let view = cv::warp(&cv::gaussian(&image, soft), &m, SIDE, SIDE, Inter::Linear, Border::Constant(0.0));
        // Sans la lueur du ciel : ce sont les étoiles qu'on compare
        let top = percentile(&view.data, 95.0) as f32;
        let glow = cv::gaussian(&view.map(|v| v.min(top)), 12.0);
        view.zip(&glow, |v, g| v - g)
    });
    let top = percentile(&views[1].data, 99.7).max(1e-6) as f32;
    let grey = views.map(|v| v.data.iter().map(|v| (255.0 * (v / top + 0.04).clamp(0.0, 1.0).sqrt()) as u8).collect());
    beside(grey, SIDE, SIDE, 1)
}
