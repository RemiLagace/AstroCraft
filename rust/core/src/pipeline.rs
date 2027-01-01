//! Étapes lourdes, en graphe avec cache sur disque.
//!
//! ```text
//! poses ──► analyse ──► empilement ──► netteté optique ──► sans étoiles
//!           (par pose)  (par filtre)   (par filtre)        (par filtre)
//! ```
//!
//! Chaque résultat porte une signature : le condensé de ses réglages ET de la signature de ce dont il
//! dépend. Changer un réglage change la signature de cette étape et des suivantes seulement ; tout le
//! reste est relu. Revenir à un ancien réglage retrouve l'ancien résultat.

use crate::calibration::{self, Calibration, Chosen};
use crate::choices::{CloudChoice, Fixes, TrailChoice};
use crate::fits::{self, Card, FitsImage};
use crate::library::{Ignored, Photo};
use crate::project::{read_json, write_json, Project};
use crate::quality::{grade, Graded, Measure};
use crate::stacking::{self, Frame, Groups};
use crate::stats::{mad, median};
use crate::{cv, drives, memory, pictures, skymap, stars, Error, Job, Plane, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const OPTICS_VERSION: i64 = 7;
pub const STARLESS_VERSION: i64 = 17; // retrait d'après la forme ; d'après le catalogue : `skymap::VERSION`
const STEPS: [&str; 3] = ["stack", "optics", "starless"];

/// Photos lues et mesurées, gardées dans photos.json.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Stored {
    pub frames: Vec<Photo>,
    #[serde(default)]
    pub ignored: Ignored,
    #[serde(default)]
    pub measures: BTreeMap<String, Measure>,
}

pub fn load(project: &Project) -> Stored {
    let read = std::fs::read(project.path.join("photos.json"));
    let mut stored: Stored = read.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    stored.frames.iter_mut().for_each(|f| f.path = drives::current(&f.path));
    stored
}

pub fn save(project: &Project, stored: &Stored) -> Result<()> {
    write_json(&project.path.join("photos.json"), &serde_json::to_value(stored)?)
}

pub fn graded(project: &Project, stored: &Stored) -> Vec<Graded> {
    let (lights, others): (Vec<Photo>, Vec<Photo>) = stored.frames.iter().cloned().partition(|f| f.kind == "light");
    let overrides: HashMap<String, bool> = project.get("overrides").as_object().into_iter().flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?))).collect();
    let mut out = grade(&lights, &stored.measures, &project.text("picky"), &overrides);
    out.extend(others.into_iter().map(|photo| Graded { photo, keep: true, ..Graded::default() }));
    out
}

pub fn signature(parts: &Value) -> String {
    // L'ancienne version, en Python, gardait ses résultats dans le même dossier : ce mot les distingue encore
    let mut digest = Sha256::new();
    digest.update("rust");
    digest.update(parts.to_string());
    digest.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Ce que la recette demande aux étapes lourdes, et de quoi reconnaître le ciel.
#[derive(Clone)]
pub struct Wish {
    /// Netteté optique, de 0 à 100
    pub optics: f64,
    /// Netteté plus rapide, mais qui change un peu d'un processeur à l'autre
    pub fast: bool,
    /// Catalogue d'étoiles, s'il est installé et choisi ; sinon, elles sont reconnues à leur forme
    pub catalogue: Option<PathBuf>,
    /// Position d'une cible d'après son nom
    pub named: fn(&str) -> Option<(f64, f64)>,
}

impl Default for Wish {
    fn default() -> Wish {
        Wish { optics: 0.0, fast: false, catalogue: None, named: |_| None }
    }
}

impl Wish {
    /// Comment reconnaître les étoiles : catalogue | shape.
    fn method(&self) -> &'static str {
        if self.catalogue.is_some() { "catalogue" } else { "shape" }
    }
}

pub struct Node {
    pub filter: String,
    pub group: Vec<Graded>,
    /// Fichiers de calibration, par clé ; clé de chaque photo
    calibrations: Vec<(String, Chosen)>,
    keys: HashMap<String, String>,
    pub calibration: Value,
    /// Signature de la pile rendue plus nette
    sharp: String,
    pub stack: PathBuf,
    pub optics: PathBuf,
    pub starless: PathBuf,
}

impl Node {
    fn paths(&self) -> [&PathBuf; 3] {
        [&self.stack, &self.optics, &self.starless]
    }

    fn about(&self) -> Result<Value> {
        read_json(&self.stack.with_extension("json"))
    }
}

type Size = (usize, usize);
type Stuck = HashMap<Size, Arc<Vec<i64>>>;

/// Pixels morts d'une taille d'image. Ils se cherchent dans les photos de tous les filtres : ajouter un filtre peut donc
/// changer les piles des autres. Leur condensé est gardé dans le cache, pour ne refaire ces piles que s'ils ont changé.
struct Dead {
    note: PathBuf,
    key: String,
}

impl Dead {
    fn photos(frames: &[Graded], size: Size) -> Vec<&Photo> {
        frames.iter().map(|f| &f.photo).filter(|p| p.kind == "light" && (p.width, p.height) == size).collect()
    }

    /// None : trop peu de photos, il n'y a rien à chercher.
    fn new(cache: &Path, frames: &[Graded], size: Size) -> Option<Dead> {
        let sample = stacking::stuck_sample(&Dead::photos(frames, size));
        if sample.is_empty() {
            return None;
        }
        let key = signature(&json!(["stuck", stacking::ANALYSIS, sample.iter().map(|p| &p.id).collect::<Vec<_>>()]));
        Some(Dead { note: cache.join(format!("morts-{key}.json")), key })
    }

    fn known(&self) -> Option<Value> {
        read_json(&self.note).ok().map(|v| v["pixels"].clone()).filter(|v| !v.is_null())
    }

    /// Ce que la signature d'une pile en retient.
    fn mark(cache: &Path, frames: &[Graded], size: Size) -> Value {
        match Dead::new(cache, frames, size) {
            None => json!([]),
            // Pas encore cherchés : aucune pile du cache ne correspond
            Some(dead) => dead.known().unwrap_or_else(|| json!(["?", dead.key])),
        }
    }

    /// Cherche ceux qui ne l'ont pas été. Rend vrai s'il a fallu en chercher.
    fn search(project: &Project, plan: &Plan, frames: &[Graded], stuck: &mut Stuck, job: &Job) -> Result<bool> {
        let cache = project.dir("cache")?;
        for n in &plan.nodes {
            let size = (n.group[0].photo.width, n.group[0].photo.height);
            let Some(dead) = Dead::new(&cache, frames, size).filter(|d| d.known().is_none()) else { continue };
            job.check()?;
            let found = stacking::find_stuck(&Dead::photos(frames, size))?;
            let mark = if found.is_empty() { json!([]) } else { json!(signature(&json!(found))) };
            write_json(&dead.note, &json!({"count": found.len(), "pixels": mark}))?;
            stuck.insert(size, Arc::new(found));
        }
        Ok(!stuck.is_empty())
    }
}

/// Ce qu'il faut pour chaque filtre, et ce qui est déjà dans le cache.
pub struct Plan {
    pub reference: Photo,
    pub nodes: Vec<Node>,
    pub skipped: Value,
    wish: Wish,
    fixes: Fixes,
    trails: TrailChoice,
    clouds: CloudChoice,
    rejection: String,
}

impl Plan {
    pub fn new(project: &Project, frames: &[Graded], wish: &Wish) -> Result<Plan> {
        let optics = wish.optics;
        let cache = project.dir("cache")?;
        let (groups, skipped): (Groups, Value) = stacking::group_lights(frames)?;
        // On garde la référence d'une fois à l'autre, même écartée de l'empilement : elle ne fixe que le
        // cadrage, et en changer obligerait à tout réempiler
        let all = || groups.iter().flat_map(|g| &g.1);
        let wanted = project.text("reference");
        let known = frames.iter().find(|f| f.photo.kind == "light" && f.photo.id == wanted).map(|f| &f.photo);
        let fits = |p: &&Photo| all().any(|f| (f.photo.width, f.photo.height) == (p.width, p.height));
        // Images déjà empilées, de tailles diverses : la plus grande fixe le cadre
        let finished = all().any(|f| f.photo.finished);
        let reference = known.filter(fits).filter(|_| !finished).cloned().unwrap_or_else(|| stacking::choose_reference(&groups));
        let rejection = project.text("rejection");
        let (fixes, trails, clouds) = (Fixes::clean(&project.get("pixels")), TrailChoice::clean(&project.get("trails")),
                                       CloudChoice::clean(&project.get("clouds")));
        let mut nodes: Vec<Node> = groups.into_iter().map(|(filter, group)| {
            // Chaque photo reçoit les fichiers pris avec ses réglages (durée, gain, température)
            let mut calibrations: Vec<(String, Chosen)> = Vec::new();
            let mut keys = HashMap::new();
            for f in &group {
                let chosen = calibration::pick(frames, &f.photo);
                let ids = |v: &[usize]| {
                    let mut ids: Vec<&str> = v.iter().map(|&i| frames[i].photo.id.as_str()).collect();
                    ids.sort_unstable();
                    json!(ids)
                };
                let key = signature(&json!([ids(&chosen.dark), ids(&chosen.flat), ids(&chosen.bias), ids(&chosen.flatdark)]));
                if !calibrations.iter().any(|c| c.0 == key) {
                    calibrations.push((key.clone(), chosen));
                }
                keys.insert(f.photo.id.clone(), key);
            }
            let sorted: BTreeMap<&String, &String> = keys.iter().collect();
            let dead = Dead::mark(&cache, frames, (group[0].photo.width, group[0].photo.height));
            let stack = signature(&json!(["stack", stacking::VERSION, stacking::ANALYSIS, filter, sorted, rejection, reference.id, dead, fixes.as_value(),
                trails.only(|id| keys.contains_key(id)).as_value(), clouds.only(|id| keys.contains_key(id)).as_value()]));
            let sharp = match (optics > 0.0, wish.fast) {
                (false, _) => stack.clone(),
                (true, false) => signature(&json!(["optics", OPTICS_VERSION, stack, optics])),
                (true, true) => signature(&json!(["optics", OPTICS_VERSION, stack, optics, "fast"])),
            };
            Node {
                calibration: calibration::describe(frames, &group),
                stack: cache.join(format!("stack-{stack}.fit")),
                optics: cache.join(format!("{}-{sharp}.fit", if optics > 0.0 { "optics" } else { "stack" })),
                starless: PathBuf::new(),
                filter, group, calibrations, keys, sharp,
            }
        }).collect();
        // Les filtres s'accordent sur ce qui est une étoile : chacun dépend de tous
        let all: Vec<String> = nodes.iter().map(|n| n.sharp.clone()).collect();
        for n in &mut nodes {
            let bare = signature(&if wish.method() == "catalogue" {
                json!(["sky", skymap::VERSION, STARLESS_VERSION, n.sharp, all])
            } else {
                json!(["starless", STARLESS_VERSION, n.sharp, all])
            });
            n.starless = cache.join(format!("starless-{bare}.fit"));
        }
        Ok(Plan { reference, nodes, skipped, wish: wish.clone(), fixes, trails, clouds, rejection })
    }

    pub fn status(&self) -> Vec<Value> {
        self.nodes.iter().map(|n| json!({
            "filter": n.filter, "count": n.group.len(), "calibration": n.calibration,
            "stack": n.stack.is_file(), "optics": n.optics.is_file(), "starless": n.starless.is_file(),
        })).collect()
    }

    pub fn ready(&self) -> bool {
        self.nodes.iter().all(|n| n.paths().iter().all(|p| p.is_file()))
    }
}

/// État des étapes lourdes pour l'interface, sans rien calculer.
pub fn status(project: &Project, frames: &[Graded], wish: &Wish) -> Value {
    match Plan::new(project, frames, wish) {
        Err(e) => json!({"ready": false, "filters": [], "error": e.as_value()}),
        Ok(plan) => json!({"ready": plan.ready(), "filters": plan.status(), "error": null,
                           "skipped": plan.skipped, "reference": plan.reference.name}),
    }
}

pub fn read_planes(path: &Path) -> Result<Vec<Plane>> {
    let im = FitsImage::open(path)?;
    (0..im.channels).map(|c| im.read(c)).collect()
}

/// Carte du nombre de poses utilisées par pixel : blanc = toutes, sombre = moins.
fn write_coverage(path: &Path, used: &Plane<u16>, count: usize) -> Result<()> {
    let small = cv::shrink(&used.map(|v| v as f32), 0.25);
    let pixels: Vec<u8> = small.data.iter().map(|v| (v * 255.0 / count as f32 + 0.5) as u8).collect();
    Ok(std::fs::write(path, pictures::png(&pixels, small.width, small.height)?)?)
}

/// Une photo avant et après calibration, côte à côte.
fn write_calibration_view(path: &Path, group: &[Frame]) -> Result<()> {
    let Some(frame) = group.iter().find(|f| f.calibration.dark.is_some() || f.calibration.flat.is_some()) else { return Ok(()) };
    let raw = FitsImage::open(&frame.photo.path)?.read(0)?;
    let mut fixed = raw.clone();
    frame.calibration.apply(&mut fixed, 0, 0);
    let step = (raw.width as f64 / 700.0).round_ties_even().max(1.0);
    let views = [raw, fixed].map(|a| {
        let small = cv::shrink(&a, 1.0 / step);
        let (middle, spread) = (median(&small.data) as f32, mad(&small.data).max(1e-6) as f32);
        // Chaque vue est réglée sur son propre bruit de fond : les défauts restants ressortent
        small.map(|v| ((((v - middle) / spread) / 9.0 + 0.35).clamp(0.0, 1.0) * 255.0) as u8)
    });
    let mut pixels = Vec::new();
    for y in 0..views[0].height {
        pixels.extend_from_slice(views[0].row(y));
        pixels.extend_from_slice(&[255; 6]);
        pixels.extend_from_slice(views[1].row(y));
    }
    Ok(std::fs::write(path, pictures::jpeg(&pixels, 2 * views[0].width + 6, views[0].height, 95)?)?)
}

/// Annonce l'avancement d'une partie du calcul : (part faite, code, paramètres).
type Tell<'a> = &'a (dyn Fn(f64, &str, Value) -> Result<()> + Sync);

/// Refuse si des photos ont disparu : disque débranché, dossier déplacé, fichier effacé.
fn check_photos<'a>(photos: impl Iterator<Item = &'a Photo>) -> Result<()> {
    // Un partage réseau éteint met longtemps à répondre : une seule question par dossier absent
    let mut folders: HashMap<&Path, bool> = HashMap::new();
    for path in photos.map(|p| Path::new(&p.path)) {
        let folder = path.parent().unwrap_or(path);
        if !*folders.entry(folder).or_insert_with(|| folder.is_dir()) || !path.is_file() {
            return Err(Error::with("photos_missing", json!({"path": folder})));
        }
    }
    Ok(())
}

/// Photos à relire pour les piles qui manquent, celles qui montrent les pixels morts comprises. Pas la référence, si
/// elle est écartée : son analyse gardée suffit.
fn needed<'a>(plan: &'a Plan, frames: &'a [Graded]) -> Vec<&'a Photo> {
    let mut out = Vec::new();
    for n in plan.nodes.iter().filter(|n| !n.stack.is_file()) {
        out.extend(n.group.iter().map(|f| &f.photo));
        out.extend(n.calibrations.iter().flat_map(|(_, c)| [&c.dark, &c.flat, &c.bias, &c.flatdark]).flatten().map(|&i| &frames[i].photo));
        out.extend(stacking::stuck_sample(&Dead::photos(frames, (n.group[0].photo.width, n.group[0].photo.height))));
    }
    out
}

/// Calcule seulement ce qui manque.
pub fn build(project: &Project, wish: &Wish, job: &Job) -> Result<Value> {
    let frames = graded(project, &load(project));
    build_missing(project, &frames, wish, job).map_err(|e| match &e {
        // Le disque a pu être débranché en plein calcul
        Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound => check_photos(frames.iter().map(|f| &f.photo)).err().unwrap_or(e),
        _ => e,
    })
}

fn build_missing(project: &Project, frames: &[Graded], wish: &Wish, job: &Job) -> Result<Value> {
    let start = Instant::now();
    let mut plan = Plan::new(project, frames, wish)?;
    check_photos(needed(&plan, frames).into_iter())?;
    let mut stuck = Stuck::new();
    if Dead::search(project, &plan, frames, &mut stuck, job)? {
        plan = Plan::new(project, frames, wish)?; // le nom des piles en dépend
    }
    let reused: Vec<&str> = plan.nodes.iter().filter(|n| n.stack.is_file()).map(|n| n.filter.as_str()).collect();
    project.update(json!({"reference": plan.reference.id}))?;
    check_disk(project, &plan)?;

    let missing: Vec<&Node> = plan.nodes.iter().filter(|n| !n.stack.is_file()).collect();
    let heavy: Vec<&Node> = plan.nodes.iter().filter(|n| !(n.optics.is_file() && n.starless.is_file())).collect();
    let split = if missing.is_empty() { 0.0 } else { 0.75 }; // part de la barre de progression pour l'empilement
    if !missing.is_empty() {
        build_stacks(project, &plan, frames, &missing, stuck, job, &|p, code, params| job.report(p * split, code, params))?;
    }
    if !heavy.is_empty() {
        build_star_steps(&plan, &heavy, &|p, code, params| job.report(split + p * (1.0 - split), code, params))?;
    }

    let (mut built, mut lost) = (Vec::new(), Vec::new());
    for n in &plan.nodes {
        let about = n.about()?;
        lost.extend(about["lost"].as_array().cloned().unwrap_or_default());
        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        built.push(json!({"filter": n.filter, "count": about["count"], "exposure": about["exposure"], "margin": about["margin"],
                          "coverage": about["coverage"], "trails": about["trails"], "map": name(&n.stack.with_extension("png")),
                          "stack": name(&n.stack), "full": name(&n.optics), "starless": name(&n.starless),
                          "stars": how_removed(&plan, &n.starless)}));
    }
    project.update(json!({"built": built}))?;
    prune(project, &plan)?;
    Ok(json!({"built": built, "lost": lost, "skipped": plan.skipped, "reused": reused,
              "seconds": (start.elapsed().as_secs_f64() * 10.0).round() / 10.0}))
}

/// shape | catalogue | unsolved (ciel non reconnu : retirées d'après leur forme).
fn how_removed(plan: &Plan, starless: &Path) -> String {
    let method = plan.wish.method();
    let noted = || read_json(&starless.with_extension("json")).ok()?["stars"].as_str().map(String::from);
    if method == "catalogue" { noted().unwrap_or_else(|| method.into()) } else { method.into() }
}

/// Reconnaît le ciel une fois pour tous les filtres : leurs piles sont superposées. Un catalogue abîmé
/// compte comme un ciel non reconnu : l'ancienne méthode prend la suite.
fn find_sky(plan: &Plan) -> Option<skymap::Sky> {
    let header = fits::read_header(Path::new(&plan.reference.path)).ok()?;
    let hint = skymap::place(&header, &plan.wish.named)?;
    let mut catalogue = skymap::Catalogue::open(plan.wish.catalogue.as_ref()?).ok()?;
    let mut nodes: Vec<&Node> = plan.nodes.iter().collect();
    nodes.sort_by_key(|n| std::cmp::Reverse(n.group.len()));
    for n in nodes {
        let image = FitsImage::open(&n.stack).and_then(|im| im.read(if im.channels == 3 { 1 } else { 0 })).ok()?;
        if let Some(sky) = skymap::locate(&image, &hint, &mut catalogue).ok()? {
            return Some(sky);
        }
    }
    None
}

/// Place libre sur le disque du projet, en octets, si le système la dit.
fn free_disk(path: &Path) -> Option<u64> {
    fs4::available_space(path).ok()
}

fn check_disk(project: &Project, plan: &Plan) -> Result<()> {
    let r = &plan.reference;
    let size = (r.width * r.height * 4 * if r.filter == "RGB" { 3 } else { 1 }) as f64;
    let todo = plan.nodes.iter().flat_map(|n| n.paths()).filter(|p| !p.is_file()).count() as f64;
    let giga = |v: f64| (v / 1e8).round() / 10.0;
    match free_disk(&project.path) {
        Some(free) if todo * size * 1.1 > free as f64 => Err(Error::with("disk_full", json!({"need": giga(todo * size), "free": giga(free as f64)}))),
        _ => Ok(()),
    }
}

fn write_stack(node: &Node, stack: &stacking::Stack, date: &str) -> Result<()> {
    let count = stack.about["count"].as_u64().unwrap_or(1) as usize;
    write_coverage(&node.stack.with_extension("png"), &stack.used, count)?;
    write_json(&node.stack.with_extension("json"), &stack.about)?;
    let mut keys: Vec<(&str, Card)> = vec![("FILTER", node.filter.as_str().into()), ("STACKCNT", count.into()),
                                           ("LIVETIME", stack.about["exposure"].as_f64().unwrap_or(0.0).into())];
    if !date.is_empty() {
        keys.push(("DATE-OBS", date.into()));
    }
    fits::write(&node.stack, &stack.planes, &keys)
}

fn build_stacks(project: &Project, plan: &Plan, frames: &[Graded], nodes: &[&Node], mut stuck: Stuck, job: &Job, tell: Tell) -> Result<()> {
    if plan.reference.finished {
        for (i, n) in nodes.iter().enumerate() {
            tell(i as f64 / nodes.len() as f64, "stack.stack", json!({"filter": n.filter, "count": 1}))?;
            write_stack(n, &stacking::adopt(&n.group[0].photo, &plan.reference)?, "")?;
        }
        return Ok(());
    }
    let folder = project.dir("cache/poses")?;
    let mut calibrations: HashMap<&str, Arc<Calibration>> = HashMap::new();
    let mut todo: Vec<(Frame, String)> = Vec::new();
    let mut sizes = Vec::new();
    for n in nodes {
        tell(0.0, "stack.calibrate", json!({"filter": n.filter}))?;
        for (key, chosen) in &n.calibrations {
            if !calibrations.contains_key(key.as_str()) {
                let im = FitsImage::open(&n.group[0].photo.path)?;
                let bayer = stacking::bayer_pattern(&im.header, im.height, im.flip).is_some();
                calibrations.insert(key, Arc::new(calibration::build(frames, chosen, bayer, job)?));
            }
        }
        let size = (n.group[0].photo.width, n.group[0].photo.height);
        if let std::collections::hash_map::Entry::Vacant(e) = stuck.entry(size) {
            e.insert(Arc::new(stacking::find_stuck(&Dead::photos(frames, size))?));
        }
        let dead = &stuck[&size];
        let group: Vec<Frame> = n.group.iter()
            .map(|f| Frame::new(f.photo.clone(), calibrations[n.keys[&f.photo.id].as_str()].clone(), dead.clone())).collect();
        write_calibration_view(&n.stack.with_extension("jpg"), &group)?;
        sizes.push(group.len());
        todo.extend(group.into_iter().map(|f| {
            let key = signature(&json!([n.keys[&f.photo.id], **dead]));
            (f, key)
        }));
    }
    let inside = todo.iter().position(|t| t.0.photo.id == plan.reference.id);
    if inside.is_none() {
        let frame = Frame::new(plan.reference.clone(), Arc::default(), Arc::default());
        todo.push((frame, "reference".into()));
    }
    let pixels = (plan.reference.width * plan.reference.height) as u64;
    let colours = if plan.reference.filter == "RGB" { 3 } else { 1 };
    let threads = memory::workers(pixels * 4 * (3 + 3 * colours));
    let (total, done) = (todo.len(), std::sync::atomic::AtomicUsize::new(0));
    let cells: Vec<Mutex<(Frame, String)>> = todo.into_iter().map(Mutex::new).collect();
    memory::share(total, threads, |i| {
        job.check()?;
        let mut cell = cells[i].lock().unwrap();
        let (frame, key) = &mut *cell;
        stacking::analyse_cached(frame, key, &folder)?;
        stacking::choose_fixes(frame, &plan.fixes);
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        tell(0.25 * n as f64 / total as f64, "stack.stars", json!({"done": n, "total": total}))
    })?;
    let mut all: Vec<Frame> = cells.into_iter().map(|c| c.into_inner().unwrap().0).collect();
    let reference = all[inside.unwrap_or(total - 1)].clone();
    let limits = stacking::rejection(&plan.rejection).unwrap_or((3.5, 3.0));
    let count: usize = sizes.iter().sum();
    let mut before = 0;
    for (n, size) in nodes.iter().zip(sizes) {
        let group: Vec<Frame> = all.drain(..size).collect();
        let date = group[0].photo.date.clone();
        let (base, share) = (0.25 + 0.75 * before as f64 / count as f64, 0.75 * size as f64 / count as f64);
        let progress = |p: f64| tell(base + share * p, "stack.stack", json!({"filter": n.filter, "count": size}));
        progress(0.0)?;
        write_stack(n, &stacking::stack_filter(group, &reference, limits, job, &progress, &plan.trails, &plan.clouds)?, &date)?;
        before += size;
    }
    Ok(())
}

/// Applique `work` aux avis de tous les filtres à la fois.
fn together(surveys: &Mutex<BTreeMap<String, stars::Survey>>, work: fn(&mut [stars::Survey])) {
    let mut all = surveys.lock().unwrap();
    let (names, mut own): (Vec<_>, Vec<_>) = std::mem::take(&mut *all).into_iter().unzip();
    work(&mut own);
    all.extend(names.into_iter().zip(own));
}

fn build_star_steps(plan: &Plan, nodes: &[&Node], tell: Tell) -> Result<()> {
    let known = plan.wish.method() == "catalogue";
    let sky = if known && nodes.iter().any(|n| !n.starless.is_file()) {
        tell(0.0, "stars.locate", json!({}))?;
        find_sky(plan)
    } else {
        None
    };
    let pixels = (plan.reference.width * plan.reference.height) as u64;
    // Images menées ensemble : plusieurs filtres, ou les trois couleurs d'un même filtre
    let room = memory::workers(pixels * 4 * 7).min(3);
    // Applique `work` à chaque couleur de chaque filtre ; `from` et `part` : la place de cette étape dans l'avancement
    let every = |nodes: &[&Node], code: &str, from: f64, part: f64, source: &(dyn Fn(&Node) -> &Path + Sync),
                 work: &(dyn Fn(&Plane, &Node, usize, stars::Report) -> Result<Option<Plane>> + Sync),
                 keep: &(dyn Fn(&Node, Vec<Plane>) -> Result<()> + Sync)| {
        let progress = Mutex::new(vec![0.0; nodes.len()]);
        let filters = room.min(nodes.len()).max(1);
        memory::share(nodes.len(), filters, |i| {
            let n = nodes[i];
            let planes = read_planes(source(n))?;
            let done = Mutex::new(vec![0.0; planes.len()]);
            let out = memory::share(planes.len(), room / filters, |c| {
                work(&planes[c], n, c, &|p| {
                    let value = {
                        let mut done = done.lock().unwrap();
                        done[c] = p;
                        done.iter().sum::<f64>() / done.len() as f64
                    };
                    let sum: f64 = {
                        let mut all = progress.lock().unwrap();
                        all[i] = value;
                        all.iter().sum()
                    };
                    tell(from + part * sum / nodes.len() as f64, code, json!({"filter": n.filter}))
                })
            })?;
            keep(n, out.into_iter().zip(planes).map(|(new, old)| new.unwrap_or(old)).collect())
        }).map(|_| ())
    };
    let write = |n: &Node, target: &Path, planes: Vec<Plane>| fits::write(target, &planes, &[("FILTER", Card::from(n.filter.as_str()))]);

    // La netteté optique de tous d'abord : les filtres décident ensemble de ce qui est une étoile
    let blurred: Vec<&Node> = nodes.iter().copied().filter(|n| !n.optics.is_file()).collect();
    every(&blurred, "stars.optics", 0.0, 0.4, &|n| &n.stack,
          &|a, _, _, report| stars::sharpen_optics(a, plan.wish.optics, plan.wish.fast, report), &|n, planes| write(n, &n.optics, planes))?;
    let full: Vec<&Node> = nodes.iter().copied().filter(|n| !n.starless.is_file()).collect();
    // Tous les filtres, même déjà faits : ils décident ensemble de ce qui part, et du rayon de chaque trou
    let surveys = Mutex::new(BTreeMap::new());
    let listed: &[[f64; 3]] = sky.as_ref().map_or(&[], |s| &s.stars); // vide : d'après la forme
    if !full.is_empty() {
        let all: Vec<&Node> = plan.nodes.iter().collect();
        every(&all, "stars.remove", 0.4, 0.1, &|n| &n.optics, &|a, n, c, report| {
            if let Some(survey) = stars::Survey::new(a, listed) {
                surveys.lock().unwrap().insert(format!("{}/{c}", n.filter), survey);
            }
            report(1.0)?;
            Ok(None)
        }, &|_, _| Ok(()))?;
        // Chaque filtre relit son image pour compléter son avis
        let visit = |from: f64, work: &(dyn Fn(&mut stars::Survey, &Plane) + Sync)| {
            every(&all, "stars.remove", from, 0.05, &|n| &n.optics, &|a, n, c, report| {
                let name = format!("{}/{c}", n.filter);
                let own = surveys.lock().unwrap().remove(&name);
                if let Some(mut survey) = own {
                    work(&mut survey, a);
                    surveys.lock().unwrap().insert(name, survey);
                }
                report(1.0)?;
                Ok(None)
            }, &|_, _| Ok(()))
        };
        if surveys.lock().unwrap().len() > 1 {
            together(&surveys, stars::gather);
            visit(0.5, &|s, a| s.probe(a))?;
        }
        together(&surveys, stars::agree);
        visit(0.55, &|s, a| s.measure(a, listed))?;
        together(&surveys, stars::widen);
    }
    let surveys = surveys.into_inner().unwrap();
    every(&full, "stars.remove", 0.6, 0.4, &|n| &n.optics, &|a, n, c, report| {
        let name = format!("{}/{c}", n.filter);
        surveys.get(&name).map(|survey| stars::remove_stars(a, &name, listed, survey, report)).transpose()
    }, &|n, planes| {
        if known {
            write_json(&n.starless.with_extension("json"), &sky.as_ref().map_or(json!({"stars": "unsolved"}), |s| {
                json!({"stars": "catalogue", "pairs": s.pairs, "error": s.error, "ra": s.ra, "dec": s.dec, "scale": s.scale})
            }))?;
        }
        write(n, &n.starless, planes)
    })
}

/// Oublie les plus vieux résultats quand le cache dépasse sa limite.
fn prune(project: &Project, plan: &Plan) -> Result<()> {
    let limit = std::env::var("ASTROCRAFT_CACHE_GB").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(15.0) * 1e9;
    let current: Vec<&PathBuf> = plan.nodes.iter().flat_map(|n| n.paths()).collect();
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(project.dir("cache")?)?.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "fit"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.metadata().ok()?.len(), e.path()))).collect();
    files.sort();
    let mut total: f64 = files.iter().map(|f| f.1 as f64).sum();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if !current.contains(&&path) {
            total -= size as f64;
            std::fs::remove_file(&path)?;
            ["json", "png", "jpg"].iter().for_each(|x| { let _ = std::fs::remove_file(path.with_extension(x)); });
        }
    }
    // Un résultat encore utile ne doit pas passer pour ancien plus tard
    for path in current {
        if let Ok(f) = std::fs::File::options().append(true).open(path) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
    Ok(())
}

/// Après chaque empilement d'un suivi : efface ceux des tours d'avant. Une nuit en ferait des centaines, de plusieurs
/// centaines de mégaoctets chacun. L'avant-dernier reste, car un aperçu peut encore le lire ; ceux que l'utilisateur a
/// lancés lui-même ne sont jamais dans cette liste.
pub fn forget_rounds(project: &Project, before: &Value) -> Result<()> {
    let names = |built: &Value| -> BTreeSet<String> {
        built.as_array().into_iter().flatten().flat_map(|b| ["stack", "full", "starless"].map(|k| b[k].as_str().map(String::from)))
            .flatten().collect()
    };
    let (note, cache) = (project.path.join("cache/suivi.json"), project.dir("cache")?);
    let mut rounds: Vec<BTreeSet<String>> = read_json(&note).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let (old, now) = (names(before), names(&project.get("built")));
    rounds.push(now.difference(&old).cloned().collect());
    let gone = rounds.len().saturating_sub(2);
    let past: Vec<String> = rounds.drain(..gone).flatten().filter(|n| !now.contains(n)).collect();
    write_json(&note, &json!(rounds))?;
    let stems: Vec<&str> = past.iter().filter_map(|n| n.strip_suffix(".fit")).collect();
    for e in std::fs::read_dir(&cache)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // L'image elle-même, ce qui la décrit, et les images réduites qui en viennent
        if stems.iter().any(|s| name.strip_prefix(s).is_some_and(|rest| rest.starts_with('.')) || name.starts_with("reduit-") && name.contains(s)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// Ce que montrent les étapes lourdes dans l'aperçu.
pub fn is_heavy(step: &str) -> bool {
    STEPS.contains(&step)
}

/// Descriptions gardées avec chaque pile : (pile, objets trouvés) pour `what` = streaks ou clouds.
pub fn found(project: &Project, what: &str) -> Vec<(Value, Value)> {
    let Ok(cache) = project.dir("cache") else { return Vec::new() };
    let built = project.get("built");
    built.as_array().into_iter().flatten().filter_map(|b| {
        let about: Map<String, Value> = serde_json::from_value(read_json(&cache.join(b["stack"].as_str()?).with_extension("json")).ok()?).ok()?;
        let list = about.get(what)?.as_array()?.clone();
        Some(list.into_iter().map(|s| (b.clone(), s)).collect::<Vec<_>>())
    }).flatten().collect()
}
