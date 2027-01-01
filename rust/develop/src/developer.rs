//! Étape « Embellir » : une chaîne de petites étapes, chacune en cache.
//!
//! cadrage ► gradient ► palette ► lumière ► bruit ► détails ► couleurs ► contraste ► étoiles
//!
//! L'aperçu, la loupe 1:1 et l'export utilisent les mêmes mesures et les mêmes fonctions (`stages.rs`) :
//! ce que l'utilisateur voit est ce qu'il obtient. L'angle et le cadre choisis s'appliquent tout à la
//! fin : les changer ne recalcule rien et ne modifie pas les couleurs.

use crate::border::auto_border;
use crate::cache::{lock, Cache};
use crate::filters::{resize, warp, Resize, Rgb};
use crate::output::{jpeg, Image, Image16};
use crate::settings::{self, available_palettes, palette_mix, part, place, start_mix, Recipe};
use crate::settings::{BURNT, CAN_SKIP, DUO_SOURCES, GLOW, HEAVY, MASK, STEPS};
use crate::stages::{self, names, packets, pixel_noise, shares, star_light, Together, Colour, Curve, Linear, Stack, Surfaces, Units};
use crate::surface::{advise, doubtful};
use crate::view::{kept, Area, Region, View};
use astrocraft_core::fits::{self, FitsImage};
use astrocraft_core::{cv, stats, Error, Plane, Result, Value};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

const PREVIEW: usize = 1600; // plus grand côté de l'aperçu
const OVERLAP: usize = 96; // recouvrement des tuiles : plus que la portée du plus grand filtre
const WIDER: usize = 160; // le même, quand le cœur est protégé : son relief se lit de plus loin
const REACH: usize = 24; // portée de `star_light`
const TILE: usize = 1024; // côté d'une tuile de l'export
const BARS: usize = 64; // barres de l'histogramme
const WHITE: f32 = 62.0 / BARS as f32; // éclat, moyenne des trois couleurs, où l'œil ne distingue plus rien : deux barres
const BURNT_SHARE: f64 = 0.0005; // part de l'image blanchie par une étape, à partir de laquelle on le signale
const HALO: f32 = 0.35; // gris du masque là où l'étoile elle-même ne se voit pas

/// Image FITS et numéro de sa couleur.
type Channel = (Arc<FitsImage>, usize);

/// Une pile à chaque étape lourde.
struct Source {
    name: String,
    stack: Channel,
    optics: Channel,
    starless: Channel,
    /// Fichier de chacune, sans son extension : il change avec son contenu
    files: [String; 3],
}

impl Source {
    fn at(&self, view: &str) -> &Channel {
        match view {
            "stack" => &self.stack,
            "starless" => &self.starless,
            _ => &self.optics,
        }
    }

    /// Nom d'une image réduite de cette pile. La version du rendu en fait partie.
    fn reduced(&self, view: &str) -> String {
        let [stack, optics, starless] = &self.files;
        let from = if view == "stack" { stack } else { optics };
        format!("reduit-{}-{PREVIEW}-{view}-{from}-{starless}-{}.fit", crate::VERSION, self.stack.1)
    }
}

/// Mesures globales, toujours tirées de l'aperçu (sauf le grain 1:1).
struct Measures {
    gradient: Arc<Surfaces>,
    palette: Arc<Units>,
    light: Arc<Vec<Curve>>,
    denoise: Option<Arc<Vec<f64>>>,
    tone: Option<Arc<f64>>,
    /// Bruit d'un pixel d'origine, pour chaque pile
    noise: Vec<(String, f64)>,
}

/// Résultat d'une étape de l'aperçu.
#[derive(Clone)]
enum State {
    Linear(Linear),
    Colour(Colour),
}

impl State {
    fn linear(&self) -> Result<Linear> {
        match self {
            State::Linear(x) => Ok(x.clone()),
            State::Colour(_) => Err(Error::data("étape inattendue")),
        }
    }

    fn colour(&self) -> Result<Colour> {
        match self {
            State::Colour(x) => Ok(x.clone()),
            State::Linear(_) => Err(Error::data("étape inattendue")),
        }
    }

    /// Octets que cette étape ajoute à celle d'avant.
    fn size(&self, before: Option<&State>) -> usize {
        let plane = |a: &Plane| a.data.len() * 4;
        match (self, before) {
            (State::Linear(x), Some(_)) => x.stacks.iter().map(|s| plane(&s.sky)).sum(),
            (State::Colour(x), before) => {
                let same = matches!(before, Some(State::Colour(b)) if Arc::ptr_eq(&b.sky, &x.sky));
                let sky = if same { 0 } else { 3 * plane(&x.sky[0]) };
                let stars = if matches!(before, Some(State::Colour(_))) { 0 } else { x.stars.len() * 6 * x.sky[0].data.len() };
                sky + stars
            }
            _ => 0,
        }
    }
}

/// Aperçu prêt à montrer.
pub struct Preview {
    pub image: Image,
    /// Largeur et hauteur de l'image finale, en pixels
    pub size: (usize, usize),
    /// Point de l'aperçu -> point de l'image d'origine, en parts de chacune : matrice 2 x 3 ligne par
    /// ligne, puis largeur de l'image d'origine en largeurs d'aperçu
    pub place: [f64; 7],
    /// Étapes recalculées ; vide = tout en cache
    pub computed: Vec<&'static str>,
    pub ms: u64,
    /// Fond « auto » : s'est-il contenté d'une correction douce ? Et le cercle à proposer
    pub auto: Option<(bool, [f64; 3])>,
    /// Pixels de l'objet et du ciel, sans les étoiles, du noir au blanc ; vide pour une vue calculée à part
    pub histogram: Vec<usize>,
}

/// Piles d'un projet, ouvertes et prêtes à être rendues.
pub struct Developer {
    folder: PathBuf,
    sources: Vec<Source>,
    names: Vec<String>,
    filters: Vec<String>,
    pub width: usize,
    pub height: usize,
    margin: usize,
    /// Pixels d'origine par pixel d'aperçu
    pub scale: usize,
    /// Un seul aperçu à la fois : deux calculs identiques ne se font pas en double
    turn: Mutex<()>,
    small: Mutex<Option<Arc<Vec<Stack>>>>,
    cache: Cache,
    computed: Mutex<Vec<&'static str>>,
    workers: usize,
    /// Peu de mémoire : l'export oublie d'abord les étapes de l'aperçu
    frugal: bool,
}

/// Mémoire de l'appareil, en octets ; 4 Go si on ne sait pas la lire.
fn total_memory() -> usize {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let size = text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<usize>().ok());
    size.map_or(4 << 30, |kb| kb * 1024)
}

/// Vue calculée à part, et non l'image après une étape légère.
fn apart(view: &str) -> bool {
    [GLOW, MASK, BURNT].contains(&view) || HEAVY.contains(&view)
}

fn is_neutral(step: &str) -> bool {
    step == "gradient" // « sauter » le gradient = n'enlever qu'une constante
}

impl Developer {
    /// `built` : champ `built` du projet ; `folder` : son dossier `cache`.
    pub fn new(built: &[Value], folder: &Path) -> Result<Developer> {
        let memory = total_memory();
        // Les fils se partagent déjà chaque tuile : en calculer beaucoup à la fois n'irait guère plus vite
        let workers = if memory > 8 << 30 { 4 } else { 2 };
        Developer::with_limits(built, folder, (memory / 8).clamp(300 << 20, 1 << 30), workers)
    }

    /// `cache` : octets gardés pour les étapes déjà calculées ; `workers` : tuiles d'export à la fois.
    pub fn with_limits(built: &[Value], folder: &Path, cache: usize, workers: usize) -> Result<Developer> {
        let missing = || Error::user("not_stacked");
        let mut sources = Vec::new();
        for b in built {
            let open = |key: &str| -> Result<Arc<FitsImage>> {
                let path = folder.join(b[key].as_str().ok_or_else(missing)?);
                if !path.is_file() {
                    return Err(missing());
                }
                Ok(Arc::new(FitsImage::open(path)?))
            };
            let (stack, optics, starless) = (open("stack")?, open("full")?, open("starless")?);
            let files = ["stack", "full", "starless"].map(|k| b[k].as_str().unwrap_or("").trim_end_matches(".fit").to_string());
            let filter = b["filter"].as_str().unwrap_or("");
            let names: Vec<&str> = if optics.channels == 3 { DUO_SOURCES.to_vec() } else { vec![filter] };
            sources.extend(names.iter().enumerate().map(|(c, name)| Source {
                name: name.to_string(),
                stack: (stack.clone(), c),
                optics: (optics.clone(), c),
                starless: (starless.clone(), c),
                files: files.clone(),
            }));
        }
        let first = &sources.first().ok_or_else(missing)?.starless.0;
        let (width, height) = (first.width, first.height);
        let other = |c: &Channel| (c.0.width, c.0.height) != (width, height);
        if sources.iter().any(|s| other(&s.stack) || other(&s.optics) || other(&s.starless)) {
            return Err(missing());
        }
        Ok(Developer {
            folder: folder.into(),
            names: sources.iter().map(|s| s.name.clone()).collect(),
            filters: built.iter().filter_map(|b| b["filter"].as_str().map(String::from)).collect(),
            margin: built.iter().filter_map(|b| b["margin"].as_f64()).fold(0.0, f64::max) as usize,
            scale: width.max(height).div_ceil(PREVIEW).max(1),
            width, height, sources,
            turn: Mutex::default(),
            small: Mutex::default(),
            cache: Cache::new(cache),
            computed: Mutex::default(),
            workers: workers.max(1),
            frugal: cache < 1 << 30,
        })
    }

    /// Oublie tout ce qui peut se recalculer, quand le téléphone manque de mémoire.
    pub fn release(&self) {
        let _turn = lock(&self.turn);
        self.cache.clear();
        *lock(&self.small) = None;
    }

    fn source(&self, name: &str) -> Result<&Source> {
        self.sources.iter().find(|s| s.name == name).ok_or_else(|| Error::data("pile absente"))
    }

    /// Recette complète, valide et possible avec les piles de ce projet.
    pub fn recipe(&self, raw: &Value) -> Recipe {
        let mut r = Recipe::read(raw);
        let choices = available_palettes(&self.filters);
        if !r.palette.as_deref().is_some_and(|p| choices.contains(&p)) {
            r.palette = Some(choices[0].into());
        }
        if !r.is("CUSTOM") {
            // Sans effet : ne doit pas invalider le cache
            (r.mix, r.base) = (None, None);
            r.vivid.clear();
            return r;
        }
        r.base = r.base.filter(|b| choices.contains(&b.as_str()));
        let mut own = r.mix.take().unwrap_or_default();
        own.retain(|(n, _)| self.names.contains(n));
        let mut mix = own.clone();
        if let Some(base) = &r.base {
            // Une pile absente du mélange garde sa part d'origine
            mix = palette_mix(base, &self.names);
            mix.iter_mut().for_each(|(n, v)| if let Some(p) = part(&own, n) { *v = *p });
        }
        if mix.is_empty() {
            mix = start_mix(&self.names); // point de départ : une couleur par pile
        }
        r.mix = Some(mix);
        r
    }

    // ------------------------------------------------- piles réduites

    /// Moyenne de chaque bloc de `scale` pixels, lue par bandes : la pile n'est jamais toute en mémoire.
    fn shrink(&self, (im, c): &Channel) -> Result<Plane> {
        let s = self.scale;
        if s == 1 {
            return im.read(*c);
        }
        let (width, height) = (self.width / s, self.height / s);
        let mut out = Plane::new(width, height);
        out.data.par_chunks_mut(width).enumerate().with_min_len(4).try_for_each(|(y, out)| -> Result<()> {
            let part = im.read_part(*c, y * s, y * s + s, 0, width * s)?;
            for (x, o) in out.iter_mut().enumerate() {
                *o = block_mean(&part.data[x * s..], width * s, s);
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// Images réduites d'une pile, gardées sur le disque : les tirer de la pleine taille prend des
    /// secondes, les relire presque rien.
    fn reduced(&self, source: &Source, view: &str, compute: impl FnOnce() -> Result<Vec<Plane>>) -> Result<Vec<Plane>> {
        if self.scale == 1 {
            return compute(); // petite image, vite refaite
        }
        let path = self.folder.join(source.reduced(view));
        let read = || -> Result<Vec<Plane>> {
            let im = FitsImage::open(&path)?;
            if (im.width, im.height) != (self.width / self.scale, self.height / self.scale) {
                return Err(Error::data("autre taille"));
            }
            (0..im.channels).map(|c| im.read(c)).collect()
        };
        if let Ok(found) = read() {
            return Ok(found);
        }
        let made = compute()?;
        if fits::write(&path, &made, &[]).is_err() {
            let _ = std::fs::remove_file(path.with_extension("tmp")); // disque plein : on s'en passe
        }
        Ok(made)
    }

    /// Prépare d'avance ce que l'ouverture d'« Embellir » demande de plus long. `go` peut arrêter.
    pub fn prepare(&self, go: impl Fn() -> Result<()>) -> Result<()> {
        let _turn = lock(&self.turn);
        self.small()?;
        for source in &self.sources {
            for view in ["optics", "stack"] {
                go()?;
                self.heavy_small(source, view)?;
            }
        }
        Ok(())
    }

    fn small(&self) -> Result<Arc<Vec<Stack>>> {
        let mut small = lock(&self.small);
        if let Some(found) = &*small {
            return Ok(found.clone());
        }
        let stacks = self.sources.iter().map(|s| {
            let mut lights = self.reduced(s, "apercu", || {
                let (sky, full) = (self.shrink(&s.starless)?, self.shrink(&s.optics)?);
                let noise = |a: &Plane| pixel_noise((0..a.height).step_by(5).map(|y| a.row(y)));
                let own = noise(&full);
                let light = self.star_layer(s, "optics", &sky, full, own, |c| self.shrink(c), |_, full| Ok(noise(full)))?;
                let mut out = vec![sky, light];
                if self.scale > 1 {
                    out.extend(self.packets(s, "optics")?);
                }
                Ok(out)
            })?;
            let sky = lights.remove(0);
            Ok(Stack { name: s.name.clone(), sky: Arc::new(sky), lights: Arc::new(lights), unit: 1.0 })
        }).collect::<Result<Vec<_>>>()?;
        Ok(small.insert(Arc::new(stacks)).clone())
    }

    /// Piles réduites ; dans les cercles de l'utilisateur, la photo d'avant le retrait des étoiles.
    fn small_kept(&self, r: &Recipe) -> Result<Vec<Stack>> {
        let mut stacks = self.small()?.to_vec();
        if let Some(part) = kept(&r.keep, &self.small_area()) {
            for (s, source) in stacks.iter_mut().zip(&self.sources) {
                give_back(s, &*self.entire(source)?, &part);
            }
        }
        Ok(stacks)
    }

    /// Lumière des étoiles d'une pile. Les trois couleurs d'une caméra décident ensemble de ce qui est une étoile.
    /// `read` lit la même zone dans une autre couleur, et `noise` en donne le bruit.
    #[allow(clippy::too_many_arguments)]
    fn star_layer(&self, source: &Source, view: &str, sky: &Plane, full: Plane, own: f64, read: impl Fn(&Channel) -> Result<Plane>,
                  noise: impl Fn(&Source, &Plane) -> Result<f64>) -> Result<Plane> {
        let camera: Vec<&Source> = self.sources.iter().filter(|s| s.files == source.files).collect();
        let together = if camera.len() > 1 {
            Some(Together::new(camera.into_iter().map(|s| {
                let full = read(s.at(view))?;
                let noise = noise(s, &full)?;
                Ok((read(&s.starless)?, full, noise))
            }).collect::<Result<_>>()?))
        } else {
            None
        };
        Ok(star_light(sky, full, own, together))
    }

    /// Toute l'image, réduite.
    fn small_area(&self) -> Area {
        let s = self.scale;
        Area { region: [0, self.height / s, 0, self.width / s], step: s, width: self.width, height: self.height }
    }

    /// Pile réduite, étoiles comprises.
    fn entire(&self, source: &Source) -> Result<Arc<Plane>> {
        self.cache.get(&format!("entire {}", source.name), || {
            let full = self.reduced(source, "entiere", || Ok(vec![self.shrink(&source.optics)?]))?.remove(0);
            let size = full.data.len() * 4;
            Ok((full, size))
        })
    }

    /// Lumière des étoiles prise à pleine taille, comme à l'export, puis rangée en paquets.
    fn packets(&self, source: &Source, view: &str) -> Result<Vec<Plane>> {
        let ((full, k), (starless, c)) = (source.at(view), &source.starless);
        let (noise, s, sizes) = (self.noise(&source.name, view)?, self.scale, shares(self.scale));
        let (height, width) = (self.height / s, self.width / s);
        let side = (512 / s).max(1);
        let tiles: Vec<(usize, usize)> =
            (0..height).step_by(side).flat_map(|y| (0..width).step_by(side).map(move |x| (y, x))).collect();
        let parts = tiles.par_iter().map(|&(y, x)| {
            let (yy, xx) = ((y + side).min(height), (x + side).min(width));
            let (y0, x0) = ((y * s).saturating_sub(REACH), (x * s).saturating_sub(REACH));
            let (y1, x1) = ((yy * s + REACH).min(self.height), (xx * s + REACH).min(self.width));
            let read = |(im, c): &Channel| im.read_part(*c, y0, y1, x0, x1);
            let (sky, full) = (starless.read_part(*c, y0, y1, x0, x1)?, full.read_part(*k, y0, y1, x0, x1)?);
            let light = self.star_layer(source, view, &sky, full, noise, read, |s, _| self.noise(&s.name, view))?;
            let mut out = vec![Plane::new(xx - x, yy - y); sizes.len()];
            let (mut block, mut means) = (vec![0.0f32; s * s], vec![0.0f32; sizes.len()]);
            for v in y..yy {
                for u in x..xx {
                    for (i, row) in block.chunks_exact_mut(s).enumerate() {
                        let at = u * s - x0;
                        row.copy_from_slice(&light.row(v * s - y0 + i)[at..at + s]);
                    }
                    packets(&mut block, &sizes, &mut means);
                    out.iter_mut().zip(&means).for_each(|(o, m)| o.set(u - x, v - y, *m));
                }
            }
            Ok(out)
        }).collect::<Result<Vec<_>>>()?;
        let mut out = vec![Plane::new(width, height); sizes.len()];
        for ((y, x), parts) in tiles.into_iter().zip(parts) {
            for (out, part) in out.iter_mut().zip(parts) {
                for v in 0..part.height {
                    out.row_mut(y + v)[x..x + part.width].copy_from_slice(part.row(v));
                }
            }
        }
        Ok(out)
    }

    /// Bruit d'un pixel d'origine dans une pile, mesuré au centre.
    fn noise(&self, name: &str, view: &str) -> Result<f64> {
        let found = self.cache.get(&format!("noise {name} {view}"), || {
            let (im, c) = self.source(name)?.at(view);
            let (y, x) = (self.height / 4, self.width / 4);
            let rows: Vec<Plane> =
                (y..3 * y).step_by(5).map(|y| im.read_part(*c, y, y + 1, x, 3 * x)).collect::<Result<_>>()?;
            Ok((pixel_noise(rows.iter().map(|a| a.row(0))), 0))
        })?;
        Ok(*found)
    }

    // ------------------------------------------------- cadrage

    /// Zone utile en pixels d'origine, alignée sur la grille d'aperçu.
    fn useful(&self, r: &Recipe) -> Result<Region> {
        let mut cut = Arc::new([0usize; 4]);
        if r.get("autocrop") != 0.0 {
            cut = self.cache.get("border", || {
                let skies: Vec<Arc<Plane>> = self.small()?.iter().map(|s| s.sky.clone()).collect();
                Ok((auto_border(&skies, (self.margin / self.scale + 1).max(1)).map(|v| v * self.scale), 0))
            })?;
        }
        let s = self.scale;
        let limits = |a: usize, b: usize, size: usize| {
            let most = (size as f64 * 0.45) as usize;
            (a.min(most).div_ceil(s) * s, (size - b.min(most)) / s * s)
        };
        let [top, bottom, left, right] = *cut;
        let m = self.margin;
        let ((y0, y1), (x0, x1)) = (limits(m + top, m + bottom, self.height), limits(m + left, m + right, self.width));
        Ok([y0, y1, x0, x1])
    }

    fn preview_area(&self, r: &Recipe) -> Result<Area> {
        let region = self.useful(r)?.map(|v| v / self.scale);
        Ok(Area { region, step: self.scale, width: self.width, height: self.height })
    }

    fn view(&self, r: &Recipe) -> Result<View> {
        Ok(View::build(r, self.useful(r)?))
    }

    // ------------------------------------------------- calcul de l'aperçu

    fn state(&self, step: &str, r: &Recipe) -> Result<Arc<State>> {
        let at = place(step);
        self.cache.get(&format!("state {}", r.key(step)), || {
            let area = self.preview_area(r)?;
            let before = if at > 0 { Some(self.state(STEPS[at - 1], r)?) } else { None };
            let after = match &before {
                None => State::Linear(Linear::whole(self.small_kept(r)?).cut(area.region)),
                Some(before) => self.apply(step, r, before, &area)?,
            };
            lock(&self.computed).push(STEPS[at]);
            let size = match &after {
                // Copies propres à ces cercles
                State::Linear(x) if before.is_none() && !r.keep.is_empty() => {
                    x.stacks.iter().map(|s| 4 * s.sky.data.len() * (1 + s.lights.len())).sum()
                }
                _ => after.size(before.as_deref()),
            };
            Ok((after, size))
        })
    }

    fn apply(&self, step: &str, r: &Recipe, x: &State, area: &Area) -> Result<State> {
        if r.is_off(step) && !is_neutral(step) {
            return Ok(if step == "stars" { State::Colour(plain_stars(x.colour()?, area.step)) } else { x.clone() });
        }
        let step_size = area.step;
        Ok(match step {
            "gradient" => State::Linear(stages::gradient(x.linear()?, &*self.surfaces(r)?, area)),
            "palette" => State::Linear(stages::palette(x.linear()?, r, &*self.units(r)?, &self.names)),
            "light" => State::Colour(stages::light(x.linear()?, r, &self.curves(r)?, step_size)),
            "denoise" => State::Colour(stages::denoise(x.colour()?, r, &self.grain(r, step_size)?, step_size)),
            "detail" => State::Colour(stages::detail(x.colour()?, r, step_size)),
            "colour" => State::Colour(stages::colour(x.colour()?, r)),
            "tone" => State::Colour(stages::tone(x.colour()?, r, *self.level(r)?)),
            _ => State::Colour(stages::stars(x.colour()?, r.get("stars"), r.get("starcolour"), step_size)),
        })
    }

    // Mesures. Celles du bruit et du contraste ne dépendent pas de leur propre réglage.

    fn surfaces(&self, r: &Recipe) -> Result<Arc<Surfaces>> {
        self.cache.get(&format!("stats {}", r.key("gradient")), || {
            let mut r = r.clone();
            if r.is_off("gradient") {
                r.set("gradient", 0.0);
            }
            Ok((stages::measure_gradient(&self.state("crop", &r)?.linear()?, &r, &self.preview_area(&r)?), 0))
        })
    }

    fn units(&self, r: &Recipe) -> Result<Arc<Units>> {
        self.cache.get(&format!("stats {}", r.key("palette")), || {
            Ok((stages::measure_palette(&self.state("gradient", r)?.linear()?, r, &self.names), 0))
        })
    }

    fn curves(&self, r: &Recipe) -> Result<Arc<Vec<Curve>>> {
        self.cache.get(&format!("stats {}", r.key("light")), || {
            Ok((stages::measure_light(&self.state("palette", r)?.linear()?, r), 0))
        })
    }

    fn level(&self, r: &Recipe) -> Result<Arc<f64>> {
        self.cache.get(&format!("level {}", r.key("colour")), || {
            Ok((stages::measure_tone(&self.state("colour", r)?.colour()?.sky), 0))
        })
    }

    /// Bruit par taille de détail, sur l'aperçu ou à l'échelle 1:1.
    fn grain(&self, r: &Recipe, step: usize) -> Result<Arc<Vec<f64>>> {
        let real = step == 1 && self.scale > 1;
        self.cache.get(&format!("grain {real} {}", r.key("light")), || {
            let sky = self.state("light", r)?.colour()?.sky;
            Ok((stages::measure_denoise(if real { self.darkest(r, &sky)? } else { sky }.as_ref()), 0))
        })
    }

    /// Zone 1:1 la plus sombre de l'image : le grain y est réel.
    fn darkest(&self, r: &Recipe, sky: &Rgb) -> Result<Arc<Rgb>> {
        let [red, green, blue] = sky;
        let y = red.zip(green, |a, b| a + b).zip(blue, |a, b| (a + b) / 3.0);
        let smooth = cv::box_blur(&y, 75, 75, false);
        let off = if smooth.width.min(smooth.height) > 160 { 40 } else { 0 };
        let mut best = (f32::INFINITY, 0, 0);
        for y in off..smooth.height - off {
            for (x, v) in smooth.row(y).iter().enumerate().take(smooth.width - off).skip(off) {
                if *v < best.0 {
                    best = (*v, y, x);
                }
            }
        }
        let [y0, y1, x0, x1] = self.useful(r)?;
        let side = 512;
        let start = |at: usize, low: usize, high: usize| {
            (low + at * self.scale).saturating_sub(side / 2).max(low).min(high.saturating_sub(side).max(low))
        };
        let (cy, cx) = (start(best.1, y0, y1), start(best.2, x0, x1));
        let region = [cy, (cy + side).min(y1), cx, (cx + side).min(x1)];
        let m = self.measures(r, "light")?;
        Ok(self.region_colour(r, region, &m, "light")?.sky)
    }

    /// Toutes les mesures globales qu'il faut pour rendre une zone 1:1.
    fn measures(&self, r: &Recipe, last: &str) -> Result<Measures> {
        let wanted = |step: &str| place(step) <= place(last) && !r.is_off(step);
        Ok(Measures {
            gradient: self.surfaces(r)?,
            palette: self.units(r)?,
            light: self.curves(r)?,
            denoise: if wanted("denoise") { Some(self.grain(r, 1)?) } else { None },
            tone: if wanted("tone") { Some(self.level(r)?) } else { None },
            noise: names(r, &self.names).into_iter().map(|n| {
                let noise = self.noise(&n, "optics")?;
                Ok((n, noise))
            }).collect::<Result<_>>()?,
        })
    }

    // ------------------------------------------------- zones 1:1

    fn region_colour(&self, r: &Recipe, region: Region, m: &Measures, last: &str) -> Result<Colour> {
        let area = Area { region, step: 1, width: self.width, height: self.height };
        let [y0, y1, x0, x1] = region;
        let part = kept(&r.keep, &area);
        let stacks = m.noise.iter().map(|(name, noise)| {
            let source = self.source(name)?;
            let read = |(im, c): &Channel| im.read_part(*c, y0, y1, x0, x1);
            let sky = read(&source.starless)?;
            let full = read(&source.optics)?;
            let copy = part.as_ref().map(|part| (full.clone(), part));
            let light = self.star_layer(source, "optics", &sky, full, *noise, read, |s, _| self.noise(&s.name, "optics"))?;
            let mut stack = Stack { name: name.clone(), sky: Arc::new(sky), lights: Arc::new(vec![light]), unit: 1.0 };
            if let Some((full, part)) = copy {
                give_back(&mut stack, &full, part);
            }
            Ok(stack)
        }).collect::<Result<Vec<_>>>()?;
        let x = stages::gradient(Linear::whole(stacks), &m.gradient, &area);
        let x = stages::palette(x, r, &m.palette, &self.names);
        let mut x = stages::light(x, r, &m.light, 1);
        for step in &STEPS[place("denoise")..=place(last).max(place("light"))] {
            if r.is_off(step) {
                if *step == "stars" {
                    x = plain_stars(x, 1);
                }
                continue;
            }
            x = match *step {
                "denoise" => stages::denoise(x, r, m.denoise.as_ref().map_or(&[], |v| v), 1),
                "detail" => stages::detail(x, r, 1),
                "colour" => stages::colour(x, r),
                "tone" => stages::tone(x, r, m.tone.as_ref().map_or(0.0, |v| **v)),
                _ => stages::stars(x, r.get("stars"), r.get("starcolour"), 1),
            };
        }
        Ok(x)
    }

    /// Zone 1:1, calculée avec une bordure pour les filtres locaux.
    fn region(&self, r: &Recipe, zone: Region, m: &Measures, view: Option<&str>) -> Result<Rgb> {
        let [y0, y1, x0, x1] = zone;
        let around = if stages::Shelter::new(r, &m.light).is_some() { WIDER } else { OVERLAP };
        let (a, c) = (y0.saturating_sub(around), x0.saturating_sub(around));
        let wide = [a, (y1 + around).min(self.height), c, (x1 + around).min(self.width)];
        let sky = match view {
            Some(GLOW) => self.glow(r, &Area { region: wide, step: 1, width: self.width, height: self.height })?,
            Some(MASK) => {
                let area = Area { region: wide, step: 1, width: self.width, height: self.height };
                self.mask(r, &area, |source| self.mask_part(source, wide, 1))?
            }
            Some(BURNT) => {
                let x = self.region_colour(r, wide, m, "tone")?;
                Arc::new(paint_burnt(&x.sky, &self.apply_stars(r, x.clone(), 1).sky))
            }
            Some(view) => self.heavy_region(r, view, wide, m)?,
            None => self.region_colour(r, wide, m, "stars")?.sky,
        };
        Ok(std::array::from_fn(|k| sky[k].cut(y0 - a, y1 - a, x0 - c, x1 - c)))
    }

    // Étapes lourdes : même palette et même lumière que l'image finale, mêmes mesures, même chemin. D'une
    // étape à l'autre, seul change ce que l'étape a fait. Les étoiles ont leur couche ici aussi :
    // l'étirement du ciel, lu sur un voisinage lissé, les trouerait.

    fn heavy_region(&self, r: &Recipe, view: &str, region: Region, m: &Measures) -> Result<Arc<Rgb>> {
        let [y0, y1, x0, x1] = region;
        let area = Area { region, step: 1, width: self.width, height: self.height };
        let part = kept(&r.keep, &area);
        let stacks = m.noise.iter().map(|(name, _)| {
            let source = self.source(name)?;
            let read = |(im, c): &Channel| im.read_part(*c, y0, y1, x0, x1);
            let full = read(source.at(view))?;
            if view == "starless" {
                let mut stack = Stack { name: name.clone(), sky: Arc::new(full), lights: Arc::default(), unit: 1.0 };
                if let Some(part) = &part {
                    give_back(&mut stack, &read(&source.optics)?, part);
                }
                return Ok(stack);
            }
            let light = self.star_layer(source, view, &read(&source.starless)?, full.clone(), self.noise(name, view)?, read,
                                        |s, _| self.noise(&s.name, view))?;
            let sky = Arc::new(full.zip(&light, |a, b| a - b));
            Ok(Stack { name: name.clone(), sky, lights: Arc::new(vec![light]), unit: 1.0 })
        }).collect::<Result<Vec<_>>>()?;
        Ok(self.finish_heavy(r, Linear::whole(stacks), &area, m))
    }

    fn finish_heavy(&self, r: &Recipe, x: Linear, area: &Area, m: &Measures) -> Arc<Rgb> {
        let x = stages::gradient(x, &m.gradient, area);
        let x = stages::palette(x, r, &m.palette, &self.names);
        plain_stars(stages::light(x, r, &m.light, area.step), area.step).sky
    }

    /// Aperçu d'une étape lourde.
    fn heavy_preview(&self, r: &Recipe, view: &str) -> Result<Arc<Rgb>> {
        let part = kept(&r.keep, &self.small_area()).filter(|_| view == "starless");
        let stacks = names(r, &self.names).iter().map(|n| {
            let small = self.cache.get(&format!("small {view} {n}"), || {
                let stack = self.heavy_small(self.source(n)?, view)?;
                let size = stack.sky.data.len() * 4 * (1 + if view == "stack" { stack.lights.len() } else { 0 });
                Ok((stack, size))
            })?;
            let mut stack = (*small).clone();
            if let Some(part) = &part {
                give_back(&mut stack, &*self.entire(self.source(n)?)?, part);
            }
            Ok(stack)
        }).collect::<Result<Vec<_>>>()?;
        let area = self.preview_area(r)?;
        Ok(self.finish_heavy(r, Linear::whole(stacks).cut(area.region), &area, &self.measures(r, "light")?))
    }

    /// Pile réduite d'une étape lourde, grain compris.
    fn heavy_small(&self, source: &Source, view: &str) -> Result<Stack> {
        let name = source.name.clone();
        let done = |sky: Plane, lights: Arc<Vec<Plane>>| Ok(Stack { name, sky: Arc::new(sky), lights, unit: 1.0 });
        // Déjà réduits pour l'aperçu normal
        let small = self.small()?;
        let usual = small.iter().find(|s| s.name == source.name).ok_or_else(|| Error::data("pile absente"))?;
        if view == "starless" {
            return done((*usual.sky).clone(), Arc::default());
        }
        if self.scale == 1 {
            let sky = self.shrink(source.at(view))?;
            let light = self.star_layer(source, view, &self.shrink(&source.starless)?, sky.clone(), self.noise(&source.name, view)?,
                                        |c| self.shrink(c), |s, _| self.noise(&s.name, view))?;
            return done(sky.zip(&light, |a, b| a - b), Arc::new(vec![light]));
        }
        // Le ciel avec son grain, puis la lumière des étoiles en paquets
        let mut made = self.reduced(source, view, || {
            let mut sky = self.shrink(source.at(view))?;
            let own = if view == "stack" { self.packets(source, view)? } else { Vec::new() };
            let lights = if view == "stack" { &own[..] } else { &usual.lights[1..] };
            let total = (self.scale * self.scale) as f64;
            for (n, light) in shares(self.scale).iter().zip(lights) {
                let k = (*n as f64 / total) as f32;
                sky.data.iter_mut().zip(&light.data).for_each(|(a, b)| *a -= k * b);
            }
            Ok([vec![sky], own].concat())
        })?;
        if view == "optics" {
            return done(made.remove(0), usual.lights.clone());
        }
        // La première image, la lumière complète, ne sert qu'aux mesures : absente ici
        let sky = std::mem::take(&mut made[0]);
        done(sky, Arc::new(made))
    }

    /// Ce que « gradient » a enlevé, posé sur un ciel uni.
    ///
    /// Même palette et même lumière que la photo : la lueur a l'éclat qu'elle y avait. L'étirer davantage
    /// ferait paraître grave une correction minuscule.
    fn glow(&self, r: &Recipe, area: &Area) -> Result<Arc<Rgb>> {
        let (names, surfaces) = (names(r, &self.names), self.surfaces(r)?);
        // Une image nulle, moins la surface : l'opposé de ce qui a été enlevé
        let removed = |area: &Area| {
            let [y0, y1, x0, x1] = area.region;
            let stacks = names.iter().map(|name| {
                let sky = Arc::new(Plane::new(x1 - x0, y1 - y0));
                Stack { name: name.clone(), sky, lights: Arc::default(), unit: 1.0 }
            }).collect();
            stages::gradient(Linear::whole(stacks), &surfaces, area)
        };
        // Pour chaque pile : ce qui amène le point le plus bas de la surface à l'éclat du ciel corrigé
        let levels = self.cache.get(&format!("glow {} {names:?}", r.key("gradient")), || {
            let sky = self.state("gradient", r)?.linear()?;
            let levels = removed(&self.preview_area(r)?).stacks.iter().map(|s| {
                let highest = s.sky.data.iter().copied().fold(f32::MIN, f32::max);
                let own = sky.stacks.iter().find(|o| o.name == s.name).ok_or_else(|| Error::data("pile absente"))?;
                Ok(highest + stats::median(&sky.sky(own).data) as f32)
            }).collect::<Result<Vec<f32>>>()?;
            Ok((levels, 0))
        })?;
        let mut x = removed(area);
        for (s, level) in x.stacks.iter_mut().zip(levels.iter()) {
            Arc::make_mut(&mut s.sky).data.iter_mut().for_each(|v| *v = level - *v);
        }
        let x = stages::palette(x, r, &*self.units(r)?, &self.names);
        Ok(stages::light(x, r, &self.curves(r)?, area.step).sky)
    }

    // ------------------------------------------------- masque des étoiles

    /// Ce qui a été retiré avec les étoiles, dans un filtre au moins : noir, rien ; gris, la zone refaite autour
    /// d'une étoile ; blanc, sa lumière. Noir aussi dans les cercles de l'utilisateur : rien n'y est retiré.
    fn mask(&self, r: &Recipe, area: &Area, one: impl Fn(&Source) -> Result<Plane>) -> Result<Arc<Rgb>> {
        let mut most: Option<Plane> = None;
        for name in names(r, &self.names) {
            let own = one(self.source(&name)?)?;
            most = Some(match most {
                Some(most) => most.zip(&own, |a, b| a.max(b)),
                None => own,
            });
        }
        let mut most = most.ok_or_else(|| Error::data("pile absente"))?;
        if let Some(part) = kept(&r.keep, area) {
            most = most.zip(&part, |a, w| a * (1.0 - w));
        }
        Ok(Arc::new([most.clone(), most.clone(), most]))
    }

    fn mask_preview(&self, r: &Recipe) -> Result<Arc<Rgb>> {
        let area = self.preview_area(r)?;
        let [y0, y1, x0, x1] = area.region;
        self.mask(r, &area, |source| {
            let small = self.cache.get(&format!("mask {}", source.name), || {
                let made = self.reduced(source, MASK, || Ok(vec![self.small_mask(source)?]))?.remove(0);
                let size = made.data.len() * 4;
                Ok((made, size))
            })?;
            Ok(small.cut(y0, y1, x0, x1))
        })
    }

    /// Masque de toute la pile, lu par tuiles à la taille de l'aperçu.
    fn small_mask(&self, source: &Source) -> Result<Plane> {
        let s = self.scale;
        let mut out = Plane::new(self.width / s, self.height / s);
        let (width, height, side) = (out.width, out.height, (512 / s).max(1));
        let tiles: Vec<(usize, usize)> =
            (0..height).step_by(side).flat_map(|y| (0..width).step_by(side).map(move |x| (y, x))).collect();
        let parts = tiles.par_iter().map(|&(y, x)| {
            self.mask_part(source, [y * s, (y + side).min(height) * s, x * s, (x + side).min(width) * s], s)
        }).collect::<Result<Vec<_>>>()?;
        for ((y, x), part) in tiles.into_iter().zip(parts) {
            for v in 0..part.height {
                out.row_mut(y + v)[x..x + part.width].copy_from_slice(part.row(v));
            }
        }
        Ok(out)
    }

    /// Masque d'une zone, réduit `s` fois. Il se lit dans les piles : hors des trous laissés par les étoiles, la pile
    /// sans étoiles est identique au bit près.
    fn mask_part(&self, source: &Source, [y0, y1, x0, x1]: Region, s: usize) -> Result<Plane> {
        // Le raccord d'un trou s'étend un peu autour : un point ne compte que si tout change jusqu'à 2 pixels de lui
        const NEAR: usize = 2;
        let (top, left) = (y0.saturating_sub(NEAR), x0.saturating_sub(NEAR));
        let (bottom, right) = ((y1 + NEAR).min(self.height), (x1 + NEAR).min(self.width));
        let read = |(im, c): &Channel| im.read_part(*c, top, bottom, left, right);
        let (full, sky) = (read(&source.optics)?, read(&source.starless)?);
        let changed = |x: usize, y: usize| full.at(x, y) != sky.at(x, y);
        let hole = |x: usize, y: usize| (0..=2 * NEAR).all(|v| {
            let across = NEAR - v.abs_diff(NEAR);
            let row = (y + v).checked_sub(NEAR).filter(|row| *row < full.height);
            row.is_none_or(|row| (x.saturating_sub(across)..=(x + across).min(full.width - 1)).all(|u| changed(u, row)))
        });
        // Blanc dès que l'étoile sort nettement du grain
        let bright = (20.0 * self.noise(&source.name, "optics")?).max(1e-12) as f32;
        let count = (s * s) as f32;
        Ok(Plane::from_fn((x1 - x0) / s, (y1 - y0) / s, |x, y| {
            let (mut holes, mut light) = (0, 0.0f32);
            for v in y * s + y0 - top..(y + 1) * s + y0 - top {
                for u in x * s + x0 - left..(x + 1) * s + x0 - left {
                    if hole(u, v) {
                        holes += 1;
                        // La plus vive, et non la moyenne : une petite étoile resterait invisible dans l'aperçu
                        light = light.max((full.at(u, v) - sky.at(u, v)) / bright);
                    }
                }
            }
            HALO * holes as f32 / count + (1.0 - HALO) * light.min(1.0)
        }))
    }

    // ------------------------------------------------- zones brûlées

    fn apply_stars(&self, r: &Recipe, x: Colour, step: usize) -> Colour {
        if r.is_off("stars") { plain_stars(x, step) } else { stages::stars(x, r.get("stars"), r.get("starcolour"), step) }
    }

    /// Étape et réglage à changer, si une zone bien visible de l'objet est toute blanche : protéger le cœur (`core`) si
    /// cela peut encore aider, sinon baisser le réglage qui l'a le plus blanchie.
    ///
    /// Les étoiles ont leur couche à part : il est normal qu'elles soient blanches, elles ne comptent pas.
    pub fn burnt(&self, raw: &Value) -> Result<Option<(&'static str, &'static str)>> {
        let r = self.recipe(raw);
        let _turn = lock(&self.turn);
        let white = |step: &str| Ok::<_, Error>(whiteness(&*self.state(step, &r)?.colour()?.sky));
        let last = white("tone")?;
        let total = last.data.iter().filter(|v| **v > 0.0).count();
        if total == 0 {
            return Ok(None);
        }
        // Dans le cadre choisi : une zone coupée ne gêne plus
        let shown = self.frame_small(&r, Arc::new([last.clone(), last.clone(), last.clone()]))?;
        let visible = largest_spot(&shown[0]) as f64 / shown[0].data.len() as f64;
        if visible < BURNT_SHARE {
            return Ok(None);
        }
        if r.get("core") < 90.0 {
            let mut more = r.clone();
            more.set("core", r.get("core").max(1.0)); // à zéro, l'éclat du cœur n'est pas mesuré
            if stages::Shelter::useful(&self.curves(&more)?) {
                return Ok(Some(("light", "core")));
            }
        }
        let (mut before, mut worst) = (0, (0, None));
        // À la moitié de sa valeur de départ, un réglage est déjà bas : ne plus insister
        for (step, setting, low) in [("light", "brightness", 25.0), ("detail", "detail", 17.0), ("tone", "contrast", 17.0)] {
            // Ce qui est blanc à la fin et l'était déjà ici
            let now = white(step)?.data.iter().zip(&last.data).filter(|(a, b)| **a > 0.0 && **b > 0.0).count();
            let gain = now.saturating_sub(before);
            if gain > worst.0 && !r.is_off(step) && r.get(setting) > low {
                worst = (gain, Some((step, setting)));
            }
            before = now;
        }
        Ok(worst.1.filter(|_| visible * worst.0 as f64 / total as f64 >= BURNT_SHARE))
    }

    // ------------------------------------------------- sorties

    /// Pour voir l'image à une étape : les étapes suivantes sont neutralisées.
    fn until(mut r: Recipe, view: Option<&str>) -> Recipe {
        if let Some(at) = view.and_then(|v| STEPS.iter().position(|s| *s == v)) {
            // La lumière reste toujours active : sans elle, l'image linéaire paraît noire
            r.off = CAN_SKIP.into_iter().filter(|s| r.is_off(s) || place(s) > at).collect();
        }
        r
    }

    fn framed_preview(&self, r: &Recipe, view: Option<&str>) -> Result<Arc<Rgb>> {
        let image = match view.filter(|v| apart(v)) {
            Some(GLOW) => self.glow(r, &self.preview_area(r)?)?,
            Some(MASK) => self.mask_preview(r)?,
            Some(BURNT) => {
                let done = self.state("stars", r)?.colour()?.sky;
                Arc::new(paint_burnt(&*self.state("tone", r)?.colour()?.sky, &done))
            }
            Some(view) => self.heavy_preview(r, view)?,
            None => self.state("stars", r)?.colour()?.sky,
        };
        self.frame_small(r, image)
    }

    /// Image réduite dans le cadre et l'angle choisis.
    fn frame_small(&self, r: &Recipe, image: Arc<Rgb>) -> Result<Arc<Rgb>> {
        let zone = self.useful(r)?;
        let (out, s) = (View::build(r, zone), self.scale as f64);
        let size = |n: usize| ((n as f64 / s).round_ties_even() as usize).max(1);
        let (width, height) = (size(out.width), size(out.height));
        // Du pixel d'aperçu vers le pixel d'aperçu source, centres de pixels compris
        let corner = [zone[2] as f64, zone[0] as f64];
        let m = out.matrix();
        let m = [0, 1].map(|i| [m[i][0], m[i][1], (m[i][2] - corner[i]) / s + (m[i][0] + m[i][1]) * 0.5 - 0.5]);
        let same = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let still = m.iter().flatten().zip(same.iter().flatten()).all(|(a, b): (&f64, &f64)| (a - b).abs() <= 1e-6 + 1e-5 * b);
        if (width, height) == (image[0].width, image[0].height) && still {
            return Ok(image);
        }
        Ok(Arc::new(warp(&image, &m, width, height, false)))
    }

    /// Aperçu ; `view` : l'image telle qu'elle est à cette étape.
    pub fn preview(&self, raw: &Value, view: Option<&str>) -> Result<Preview> {
        let r = Developer::until(self.recipe(raw), view);
        let _turn = lock(&self.turn);
        let started = Instant::now();
        lock(&self.computed).clear();
        let image = self.framed_preview(&r, view)?;
        let out = self.view(&r)?;
        let auto = self.advice(&r)?;
        let histogram = if view.is_some_and(|v| v != BURNT && apart(v)) {
            Vec::new()
        } else {
            histogram(&*self.frame_small(&r, self.state("tone", &r)?.colour()?.sky)?)
        };
        let mut computed = Vec::new();
        for step in lock(&self.computed).drain(..) {
            if !computed.contains(&step) {
                computed.push(step);
            }
        }
        Ok(Preview {
            image: Image::from_rgb(&image),
            size: (out.width, out.height),
            place: self.place(&out),
            computed,
            auto,
            histogram,
            ms: started.elapsed().as_millis() as u64,
        })
    }

    fn advice(&self, r: &Recipe) -> Result<Option<(bool, [f64; 3])>> {
        if r.get("gradient") != stages::AUTO_SKY || r.is_off("gradient") {
            return Ok(None);
        }
        let names = names(r, &self.names);
        let found = self.cache.get(&format!("advice {} {names:?}", r.key("gradient")), || {
            let surfaces = self.surfaces(r)?;
            let used: Vec<_> = surfaces.iter().filter(|(n, ..)| names.contains(n)).filter_map(|(.., found)| found.as_ref()).collect();
            let (u, v) = self.preview_area(r)?.uv();
            // Le doute d'un filtre change le fond de tous, même si la palette ne s'en sert pas
            Ok(((doubtful(surfaces.iter().filter_map(|s| s.2.as_ref())), advise(&used, &u, &v)), 0))
        })?;
        Ok(Some(*found))
    }

    fn place(&self, view: &View) -> [f64; 7] {
        let m = view.matrix();
        let full = [self.width as f64, self.height as f64];
        let part = |i: usize| {
            let size = [view.width as f64, view.height as f64, 1.0][i % 3];
            m[i / 3][i % 3] * size / full[i / 3]
        };
        std::array::from_fn(|i| settings::rounded(if i < 6 { part(i) } else { full[0] / view.width as f64 }, 7))
    }

    fn thumbnail(&self, r: &Recipe, view: Option<&str>, width: usize, quality: u8) -> Result<Vec<u8>> {
        let image = {
            let _turn = lock(&self.turn);
            self.framed_preview(r, view)?
        };
        let height = ((image[0].height * width) as f64 / image[0].width as f64).round_ties_even().max(1.0) as usize;
        let small: Rgb = std::array::from_fn(|c| resize(&image[c], width, height, Resize::Area));
        jpeg(&Image::from_rgb(&small), quality)
    }

    /// L'image dans chaque palette, en petit et sans les filtres fins, pour choisir : (palette, JPEG).
    pub fn palettes(&self, raw: &Value, width: usize) -> Result<Vec<(String, Vec<u8>)>> {
        available_palettes(&self.filters).into_iter().map(|name| {
            let mut wanted = Recipe::read(raw);
            wanted.palette = Some(name.into());
            let mut r = self.recipe(&wanted.value());
            r.off = CAN_SKIP.into_iter().filter(|s| r.is_off(s) || ["denoise", "detail"].contains(s)).collect();
            Ok((name.to_string(), self.thumbnail(&r, None, width, 85)?))
        }).collect()
    }

    /// Une vignette par étape, l'image telle qu'elle est après cette étape : (étape, JPEG).
    pub fn steps(&self, raw: &Value, width: usize) -> Result<Vec<(String, Vec<u8>)>> {
        let r = self.recipe(raw);
        HEAVY.iter().chain(&STEPS).map(|view| {
            let r = Developer::until(r.clone(), Some(view));
            Ok((view.to_string(), self.thumbnail(&r, Some(view), width, 82)?))
        }).collect()
    }

    /// Zone 1:1 du cadre de sortie, tourné ou non.
    fn framed(&self, r: &Recipe, view: &View, [y0, y1, x0, x1]: Region, m: &Measures, step: Option<&str>) -> Result<Rgb> {
        let turn = view.matrix();
        let at = |i: usize, x: f64, y: f64| turn[i][0] * x + turn[i][1] * y + turn[i][2];
        let straight = view.angle % 90.0 == 0.0;
        let pad = if straight { 0.0 } else { 4.0 };
        let reach = |i: usize, size: usize| {
            let corners = [(x0, y0), (x0, y1), (x1, y0), (x1, y1)].map(|(x, y)| at(i, x as f64, y as f64));
            let low = (corners.iter().copied().fold(f64::MAX, f64::min) + 1e-6).floor() - pad;
            let high = (corners.iter().copied().fold(f64::MIN, f64::max) - 1e-6).ceil() + pad;
            (low.max(0.0) as usize, (high.max(0.0) as usize).min(size))
        };
        let ((sx0, sx1), (sy0, sy1)) = (reach(0, self.width), reach(1, self.height));
        let source = self.region(r, [sy0, sy1, sx0, sx1], m, step)?;
        if straight {
            return Ok(source.map(|a| quarter_turns(a, (view.angle / 90.0) as i64, view.mirror)));
        }
        let corner = [sx0 as f64, sy0 as f64];
        let back = [0, 1].map(|i| [turn[i][0], turn[i][1], at(i, x0 as f64 + 0.5, y0 as f64 + 0.5) - corner[i] - 0.5]);
        Ok(warp(&source, &back, x1 - x0, y1 - y0, true))
    }

    /// Partie de l'image finale à l'échelle 1:1, centrée sur (`fx`, `fy`), en parts de l'image.
    pub fn loupe(&self, raw: &Value, fx: f64, fy: f64, width: usize, height: usize, view: Option<&str>) -> Result<Image> {
        let r = Developer::until(self.recipe(raw), view);
        let _turn = lock(&self.turn);
        let out = self.view(&r)?;
        let (width, height) = (width.min(out.width), height.min(out.height));
        let start = |f: f64, full: usize, size: usize| {
            (f * full as f64 - size as f64 / 2.0).max(0.0).min((full - size) as f64) as usize
        };
        let (x, y) = (start(fx, out.width, width), start(fy, out.height, height));
        let view = view.filter(|v| apart(v));
        let m = self.measures(&r, if view.is_some_and(|v| v != BURNT) { "light" } else { "stars" })?;
        Ok(Image::from_rgb(&self.framed(&r, &out, [y, y + height, x, x + width], &m, view)?))
    }

    /// Image complète en 16 bits, calculée par tuiles. `report` reçoit l'avancement et peut annuler.
    pub fn full(&self, raw: &Value, report: impl Fn(f64) -> Result<()>) -> Result<Image16> {
        let r = self.recipe(raw);
        let (m, view) = {
            let _turn = lock(&self.turn);
            let found = (self.measures(&r, "stars")?, self.view(&r)?);
            if self.frugal {
                self.cache.lighten();
            }
            found
        };
        let (width, height) = (view.width, view.height);
        let mut out = Image16 { width, height, data: vec![0; width * height * 3] };
        let tiles: Vec<(usize, usize)> =
            (0..height).step_by(TILE).flat_map(|y| (0..width).step_by(TILE).map(move |x| (y, x))).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            // Chaque fil rend sa tuile entière et attend qu'elle soit rangée : peu de mémoire à la fois
            let (send, receive) = mpsc::sync_channel(0);
            for _ in 0..self.workers.min(tiles.len()) {
                let send = send.clone();
                let (next, tiles, r, m, view) = (&next, &tiles, &r, &m, &view);
                scope.spawn(move || {
                    while let Some(&(y, x)) = tiles.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let zone = [y, (y + TILE).min(height), x, (x + TILE).min(width)];
                        let tile = self.framed(r, view, zone, m, None).map(|a| (y, x, Image16::from_rgb(&a)));
                        if send.send(tile).is_err() {
                            return; // annulé
                        }
                    }
                });
            }
            drop(send);
            for (n, tile) in receive.iter().enumerate() {
                let (y, x, tile) = tile?;
                for (i, row) in tile.data.chunks_exact(tile.width * 3).enumerate() {
                    let at = ((y + i) * width + x) * 3;
                    out.data[at..at + row.len()].copy_from_slice(row);
                }
                report((n + 1) as f64 / tiles.len() as f64)?;
            }
            // Une tuile manquante : son fil s'est arrêté sur un défaut, que `scope` signale
            Ok::<(), Error>(())
        })?;
        Ok(out)
    }
}

/// Moyenne d'un bloc de `s` pixels de côté. Additions dans l'ordre d'OpenCV : le dernier chiffre d'une
/// mesure peut suffire à changer les zones retenues pour le fond du ciel.
#[inline]
fn block_mean(a: &[f32], width: usize, s: usize) -> f32 {
    let mut sum = 0.0f32;
    if s == 2 {
        sum = (a[0] + a[1]) + (a[width] + a[width + 1]);
    } else {
        let (mut four, mut n) = (0.0f32, 0);
        for row in a.chunks(width) {
            for v in &row[..s] {
                four = if n % 4 == 0 { *v } else { four + v };
                n += 1;
                if n % 4 == 0 {
                    sum += four;
                    four = 0.0;
                } else if n > s * s / 4 * 4 {
                    sum += v; // les derniers, un par un
                }
            }
        }
    }
    sum * (1.0 / (s * s) as f32)
}

/// Rend à une pile la photo d'avant le retrait des étoiles, dans la part voulue. Là, plus d'étoiles à part : tout est du ciel.
fn give_back(s: &mut Stack, full: &Plane, part: &Plane) {
    let blend = |a: &mut Plane, f: &(dyn Fn(f32, usize, f32) -> f32 + Sync)| {
        a.data.par_iter_mut().zip(&part.data).enumerate().with_min_len(1 << 14).filter(|(_, (_, w))| **w > 0.0)
            .for_each(|(i, (v, w))| *v = f(*v, i, *w));
    };
    // Une part entière redonne la photo au bit près
    blend(Arc::make_mut(&mut s.sky), &|v, i, w| if w == 1.0 { full.data[i] } else { v + w * (full.data[i] - v) });
    if !s.lights.is_empty() {
        Arc::make_mut(&mut s.lights).iter_mut().for_each(|a| blend(a, &|v, _, w| v * (1.0 - w)));
    }
}

/// 1 là où l'objet est tout blanc, 0 ailleurs.
fn whiteness(sky: &Rgb) -> Plane {
    let [r, g, b] = sky;
    Plane::from_fn(r.width, r.height, |x, y| (brightness([r.at(x, y), g.at(x, y), b.at(x, y)]) >= WHITE) as u8 as f32)
}

/// Éclat d'un pixel tel qu'il sera montré, de 0 à 1.
fn brightness(rgb: [f32; 3]) -> f32 {
    rgb.iter().map(|v| v.clamp(0.0, 1.0)).sum::<f32>() / 3.0
}

fn histogram(sky: &Rgb) -> Vec<usize> {
    let [r, g, b] = sky;
    let mut bars = vec![0; BARS];
    for ((r, g), b) in r.data.iter().zip(&g.data).zip(&b.data) {
        bars[((brightness([*r, *g, *b]) * BARS as f32) as usize).min(BARS - 1)] += 1;
    }
    bars
}

/// Pixels de la plus grande tache d'un seul tenant, sans les points ni les fils.
fn largest_spot(white: &Plane) -> usize {
    let mask = Plane::from_fn(white.width, white.height, |x, y| (white.at(x, y) > 0.5) as u8);
    let (labels, count) = cv::components(&cv::dilate(&cv::erode(&mask, 1), 1), false);
    let mut sizes = vec![0usize; count + 1];
    labels.data.iter().for_each(|l| sizes[*l as usize] += 1);
    sizes.into_iter().skip(1).max().unwrap_or(0)
}

/// La photo en gris sombre, et les zones brûlées en orange.
fn paint_burnt(sky: &Rgb, done: &Rgb) -> Rgb {
    const ORANGE: [f32; 3] = [1.0, 0.45, 0.0];
    let white = whiteness(sky);
    std::array::from_fn(|c| Plane::from_fn(white.width, white.height, |x, y| {
        let grey = brightness([0, 1, 2].map(|k: usize| done[k].at(x, y)));
        if white.at(x, y) > 0.0 { ORANGE[c] } else { 0.6 * grey }
    }))
}

/// Étoiles telles quelles : étape sautée.
fn plain_stars(x: Colour, step: usize) -> Colour {
    stages::stars(x, 100.0, 50.0, step)
}

/// Quarts de tour dans le sens horaire, après un miroir éventuel : aucun pixel n'est interpolé.
fn quarter_turns(a: Plane, turns: i64, mirror: bool) -> Plane {
    let turns = turns.rem_euclid(4);
    if turns == 0 && !mirror {
        return a;
    }
    let (w, h) = (a.width, a.height);
    let get = |x: usize, y: usize| a.at(if mirror { w - 1 - x } else { x }, y);
    match turns {
        0 => Plane::from_fn(w, h, get),
        1 => Plane::from_fn(h, w, |x, y| get(y, h - 1 - x)),
        2 => Plane::from_fn(w, h, |x, y| get(w - 1 - x, h - 1 - y)),
        _ => Plane::from_fn(h, w, |x, y| get(w - 1 - y, x)),
    }
}

/// Un seul projet ouvert à la fois : les aperçus sont volumineux.
#[derive(Default)]
pub struct Open {
    current: Mutex<Option<(String, String, Arc<Developer>)>>,
}

impl Open {
    /// Projet prêt à rendre, rouvert seulement si ses piles ont changé.
    pub fn get(&self, project: &str, built: &[Value], folder: &Path) -> Result<Arc<Developer>> {
        let stamp = serde_json::to_string(built)?;
        let mut current = lock(&self.current);
        if let Some((id, old, dev)) = &*current {
            let there = |name: &Value| name.as_str().is_some_and(|n| folder.join(n).is_file());
            let kept = built.iter().all(|b| there(&b["full"]) && there(&b["starless"]) && there(&b["stack"]));
            if id == project && *old == stamp && kept {
                return Ok(dev.clone());
            }
        }
        *current = None;
        let dev = Arc::new(Developer::new(built, folder)?);
        *current = Some((project.into(), stamp, dev.clone()));
        Ok(dev)
    }

    pub fn close(&self) {
        *lock(&self.current) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrocraft_core::json;

    #[test]
    fn quatre_quarts_de_tour_ne_changent_rien() {
        let a = Plane::from_fn(3, 2, |x, y| (x + 3 * y) as f32);
        let once = quarter_turns(a.clone(), 1, false);
        assert_eq!((once.width, once.height, once.data.clone()), (2, 3, vec![3.0, 0.0, 4.0, 1.0, 5.0, 2.0]));
        let mut b = a.clone();
        (0..4).for_each(|_| b = quarter_turns(b.clone(), 1, false));
        assert_eq!(a, b);
        assert_eq!(quarter_turns(a.clone(), -1, false), quarter_turns(a, 3, false));
    }

    /// Une pile de 300 x 200 : du ciel, une nébuleuse et une étoile.
    fn sample(name: &str) -> (PathBuf, Vec<Value>) {
        sample_of(name, 300, 200)
    }

    fn sample_of(name: &str, width: usize, height: usize) -> (PathBuf, Vec<Value>) {
        let folder = std::env::temp_dir().join(format!("astrocraft-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let distance = |x: usize, y: usize, u: f32, v: f32| (x as f32 - u).powi(2) + (y as f32 - v).powi(2);
        let sky = Plane::from_fn(width, height, |x, y| {
            0.01 + 0.05 * (-distance(x, y, 150.0, 90.0) / 2000.0).exp() + 1e-4 * ((x * 7 + y * 13) % 11) as f32
        });
        let full = Plane::from_fn(width, height, |x, y| sky.at(x, y) + 0.5 * (-distance(x, y, 60.0, 50.0) / 6.0).exp());
        for (kind, plane) in [("starless", &sky), ("full", &full), ("stack", &full)] {
            astrocraft_core::fits::write(&folder.join(format!("{kind}.fit")), std::slice::from_ref(plane), &[]).unwrap();
        }
        let built = json!([{"filter": "Ha", "margin": 3, "stack": "stack.fit", "full": "full.fit",
                            "starless": "starless.fit"}]);
        (folder, built.as_array().unwrap().clone())
    }

    #[test]
    fn un_export_annule_s_arrete() {
        let (folder, built) = sample("annule");
        let dev = Developer::new(&built, &folder).unwrap();
        let stopped = dev.full(&json!({}), |_| Err(Error::Cancelled));
        assert!(matches!(stopped, Err(Error::Cancelled)));
        assert_eq!(dev.full(&json!({}), |_| Ok(())).unwrap().width, dev.preview(&json!({}), None).unwrap().size.0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn un_projet_n_est_rouvert_que_si_ses_piles_changent() {
        let (folder, built) = sample("ouvert");
        let open = Open::default();
        let first = open.get("p", &built, &folder).unwrap();
        assert_eq!(first.preview(&json!({}), None).unwrap().computed, STEPS);
        assert!(first.preview(&json!({}), None).unwrap().computed.is_empty());
        first.release();
        assert_eq!(first.preview(&json!({}), None).unwrap().computed, STEPS);
        assert!(Arc::ptr_eq(&first, &open.get("p", &built, &folder).unwrap()));
        assert!(!Arc::ptr_eq(&first, &open.get("q", &built, &folder).unwrap()));
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(open.get("q", &built, Path::new("/absent")).err().unwrap().as_value()["code"], "not_stacked");
    }

    /// Rouvrir un projet relit les images réduites ; abîmées, elles sont refaites. L'image ne change pas.
    #[test]
    fn les_images_reduites_sont_gardees() {
        let (folder, built) = sample_of("reduites", 1700, 300);
        let views = [None, Some("stack"), Some("optics"), Some("starless")];
        let look = || {
            let dev = Developer::new(&built, &folder).unwrap();
            assert_eq!(dev.scale, 2);
            views.map(|v| dev.preview(&json!({}), v).unwrap().image.data)
        };
        let kept = || {
            let mut found: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path())
                .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("reduit-")).collect();
            found.sort();
            found
        };
        Developer::new(&built, &folder).unwrap().prepare(|| Ok(())).unwrap();
        let files = kept();
        assert_eq!(files.len(), 3);
        let dates = || files.iter().map(|p| p.metadata().unwrap().modified().unwrap()).collect::<Vec<_>>();
        let (first, before) = (look(), dates());
        assert_eq!(dates(), before, "rien n'est refait");
        files.iter().for_each(|p| std::fs::write(p, b"abime").unwrap());
        assert!(look() == first);
        assert!(kept().iter().all(|p| p.metadata().unwrap().len() > 5));
        files.iter().for_each(|p| std::fs::remove_file(p).unwrap());
        assert!(look() == first);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Le masque montre chaque étoile retirée, et elle seule ; en réduit comme à la loupe.
    #[test]
    fn le_masque_montre_les_etoiles_retirees() {
        let (folder, built) = sample_of("masque", 1700, 600);
        let mut state = 7u32;
        let mut unit = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32
        };
        let mut full = Plane::from_fn(1700, 600, |x, y| {
            let far = (x as f32 - 1200.0).powi(2) + (y as f32 - 300.0).powi(2);
            0.05 + 0.02 * (-far / 20000.0).exp() + 0.0005 * ((0..6).map(|_| unit()).sum::<f32>() - 3.0)
        });
        let stars: Vec<(usize, usize)> = (0..40).map(|i| (60 + 160 * (i % 10), 60 + 150 * (i / 10))).collect();
        for &(x, y) in &stars {
            for v in y - 12..=y + 12 {
                for u in x - 12..=x + 12 {
                    let far = (u as f32 - x as f32).powi(2) + (v as f32 - y as f32).powi(2);
                    full.set(u, v, full.at(u, v) + 0.1 * (-far / 6.0).exp());
                }
            }
        }
        let sky = astrocraft_core::stars::starless(&[(&full, "Ha/0")], &[]).unwrap().remove(0);
        for (kind, plane) in [("starless", &sky), ("full", &full), ("stack", &full)] {
            fits::write(&folder.join(format!("{kind}.fit")), std::slice::from_ref(plane), &[]).unwrap();
        }
        let dev = Developer::new(&built, &folder).unwrap();
        assert_eq!(dev.scale, 2);
        let recipe = json!({"autocrop": 0});
        let small = dev.preview(&recipe, Some(MASK)).unwrap().image;
        let large = dev.loupe(&recipe, 0.5, 0.5, 1700, 600, Some(MASK)).unwrap();
        let margin = 1700 - large.width; // la marge de la pile, coupée des deux côtés
        for (image, scale) in [(small, 2), (large, 1)] {
            let away = |x: usize, y: usize| {
                let (x, y) = (x * scale + margin / 2, y * scale + margin / 2);
                stars.iter().map(|(u, v)| x.abs_diff(*u).max(y.abs_diff(*v))).min().unwrap()
            };
            let (mut hearts, mut halos, mut lost, mut sky) = (Vec::new(), 0, 0, 0);
            for (i, pixel) in image.data.chunks_exact(3).enumerate() {
                assert!(pixel[0] == pixel[1] && pixel[1] == pixel[2]);
                match away(i % image.width, i / image.width) {
                    0 => hearts.push(pixel[0]),
                    1..=4 => halos += (pixel[0] < 80) as usize,
                    30.. => {
                        sky += 1;
                        lost += (pixel[0] > 0) as usize;
                    }
                    _ => {}
                }
            }
            assert!(hearts.len() == stars.len() && hearts.iter().all(|v| *v == 255), "{hearts:?}");
            assert_eq!(halos, 0, "la zone autour de l'étoile est grise");
            assert!(lost * 200 < sky, "{lost} points sur {sky} loin des étoiles");
        }
        // Rien de retiré : tout est noir
        fits::write(&folder.join("starless.fit"), std::slice::from_ref(&full), &[]).unwrap();
        std::fs::read_dir(&folder).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("reduit-"))
            .for_each(|e| std::fs::remove_file(e.path()).unwrap());
        let none = Developer::new(&built, &folder).unwrap().preview(&recipe, Some(MASK)).unwrap().image;
        assert!(none.data.iter().all(|v| *v == 0));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Dans un cercle, l'objet effacé revient entier, à l'aperçu comme à l'export ; le reste ne change pas.
    #[test]
    fn un_cercle_garde_un_objet() {
        for (name, width, height) in [("garder", 900, 600), ("garder-reduit", 1800, 1200)] {
            let (folder, built) = sample_of(name, width, height);
            // L'étoile du modèle est en (60, 50) ; un « objet » plus large, retiré à tort, au milieu
            let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
            let read = |kind: &str| FitsImage::open(&folder.join(format!("{kind}.fit"))).unwrap().read(0).unwrap();
            let full = read("full");
            let full = Plane::from_fn(width, height, |x, y| {
                full.at(x, y) + 0.1 * (-((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) / 200.0).exp()
            });
            fits::write(&folder.join("full.fit"), std::slice::from_ref(&full), &[]).unwrap();
            let dev = Developer::new(&built, &folder).unwrap();
            // Même fond, sans quoi il se remesure autour de l'objet revenu ; ni étoiles
            let usual = json!({"autocrop": 0, "gradient": 0, "stars": 0});
            let mut kept = usual.clone();
            kept["keep"] = json!([[0.5, 0.5, 0.06]]);
            let at = |image: &Image, x: f64, y: f64| {
                let (u, v) = ((x * image.width as f64) as usize, (y * image.height as f64) as usize);
                image.data[3 * (v * image.width + u)] as i32
            };
            let small = |r: &Value, view: Option<&str>| dev.preview(r, view).unwrap().image;
            let large = |r: &Value, view: Option<&str>| dev.loupe(r, 0.5, 0.5, width, height, view).unwrap();
            for view in [None, Some("starless")] {
                for look in [&small as &dyn Fn(&Value, Option<&str>) -> Image, &large] {
                    let (before, after) = (look(&usual, view), look(&kept, view));
                    assert!(at(&after, 0.5, 0.5) > at(&before, 0.5, 0.5) + 40, "{name} {view:?}");
                    assert!((at(&after, 0.8, 0.8) - at(&before, 0.8, 0.8)).abs() < 25, "{name} {view:?}");
                }
            }
            // Le masque ne montre plus rien dans le cercle
            for look in [&small as &dyn Fn(&Value, Option<&str>) -> Image, &large] {
                assert_eq!(at(&look(&usual, Some(MASK)), 0.5, 0.5), 255);
                assert_eq!(at(&look(&kept, Some(MASK)), 0.5, 0.5), 0);
            }
            // L'aperçu et l'export se ressemblent, objet compris
            let (a, b) = (small(&kept, None), large(&kept, None));
            assert!((at(&a, 0.5, 0.5) - at(&b, 0.5, 0.5)).abs() < 12);
            // Un cercle ailleurs, puis plus de cercle : l'image d'avant revient
            assert!(small(&usual, None).data == Developer::new(&built, &folder).unwrap().preview(&usual, None).unwrap().image.data);
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn partageable_entre_fils() {
        fn check<T: Send + Sync>() {}
        check::<Developer>();
        check::<Open>();
    }
}
