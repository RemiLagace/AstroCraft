//! Les étapes, dans l'ordre : gradient, palette, lumière, bruit, détails, couleurs, contraste, étoiles.
//!
//! Chacune a deux parties : une mesure (`measure_...`), prise sur l'aperçu, et l'application,
//! identique pour l'aperçu, la loupe et l'export.
//!
//! Avant « lumière », tout est linéaire (`Linear`) : pour chaque pile, le ciel sans étoiles et la
//! lumière que les étoiles y ajoutent. Un gradient ne change que le ciel : la lumière des étoiles,
//! elle, est partagée d'une étape à l'autre sans copie.
//!
//! Éclaircir une moyenne donne plus que la moyenne des pixels éclaircis : réduites d'abord, les
//! petites étoiles seraient bien plus blanches dans l'aperçu qu'à l'export. L'aperçu réduit garde donc
//! une image par paquet de pixels (voir `packets`), chacune avec sa couche d'étoiles, et `stars`
//! en fait la moyenne.

use crate::filters::{separable, gaussian, median5, wavelet, Rgb, LAYERS};
use crate::measure::percentile;
use crate::pixel::{between, clip, ln, pack, pow, ramp, unpack};
use crate::settings::{broad, mono, palette_mix, part, Recipe, BLUEGOLD, DUO_SOURCES, HUES, HYDROGEN, PALETTES};
use crate::surface::{fit, fit_glow, fit_together, Found, Surface};
use crate::view::{Area, Region};
use astrocraft_core::{stats, Plane};
use astrocraft_native::dispatch;
use astrocraft_native::math;
use rayon::prelude::*;
use std::sync::Arc;

/// Aperçu : parts des pixels les plus vifs, étirées séparément.
const PACKETS: [f64; 2] = [0.06, 0.22];
/// Lissage du ciel sous les étoiles, en pixels d'origine.
const SOFT: f64 = 3.0;

#[derive(Clone)]
pub struct Stack {
    pub name: String,
    pub sky: Arc<Plane>,
    /// Lumière des étoiles : d'abord la complète, puis une par paquet si l'aperçu est réduit.
    /// Vide : aucune étoile.
    pub lights: Arc<Vec<Plane>>,
    /// La lumière est à diviser par ce nombre
    pub unit: f32,
}

/// Piles linéaires. `sky_at`, `light_at` : coin (y, x) de la zone dans ces images.
#[derive(Clone)]
pub struct Linear {
    pub width: usize,
    pub height: usize,
    pub stacks: Vec<Stack>,
    pub sky_at: (usize, usize),
    pub light_at: (usize, usize),
}

impl Linear {
    /// Piles dont la zone est exactement l'image.
    pub fn whole(stacks: Vec<Stack>) -> Linear {
        let (width, height) = stacks.first().map_or((0, 0), |s| (s.sky.width, s.sky.height));
        Linear { width, height, stacks, sky_at: (0, 0), light_at: (0, 0) }
    }

    /// Zone de l'image, sans rien copier.
    pub fn cut(&self, [y0, y1, x0, x1]: Region) -> Linear {
        let shift = |(y, x): (usize, usize)| (y + y0, x + x0);
        Linear { width: x1 - x0, height: y1 - y0, stacks: self.stacks.clone(), sky_at: shift(self.sky_at),
                 light_at: shift(self.light_at) }
    }

    fn row<'a>(&self, a: &'a Plane, (y0, x0): (usize, usize), y: usize) -> &'a [f32] {
        &a.row(y0 + y)[x0..x0 + self.width]
    }

    fn sky_row<'a>(&self, s: &'a Stack, y: usize) -> &'a [f32] {
        self.row(&s.sky, self.sky_at, y)
    }

    /// Ciel d'une pile, copié seulement si la zone n'est pas toute l'image.
    pub fn sky(&self, s: &Stack) -> Arc<Plane> {
        if (s.sky.width, s.sky.height) == (self.width, self.height) {
            return s.sky.clone();
        }
        let (y, x) = self.sky_at;
        Arc::new(s.sky.cut(y, y + self.height, x, x + self.width))
    }

    fn get(&self, name: &str) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.name == name)
    }

    /// Lumière complète des étoiles d'une pile, dans la zone.
    fn light(&self, s: &Stack) -> Vec<f32> {
        match s.lights.first() {
            Some(a) => (0..self.height).flat_map(|y| self.row(a, self.light_at, y)).map(|v| v / s.unit).collect(),
            None => vec![0.0; self.width * self.height],
        }
    }
}

/// Image en couleurs après « lumière » : le ciel et ses couches d'étoiles.
#[derive(Clone)]
pub struct Colour {
    pub sky: Arc<Rgb>,
    pub stars: Arc<Vec<[Plane<u16>; 3]>>,
}

fn above_zero(v: f64) -> f64 {
    if v > 0.0 { v } else { 1e-9 }
}

/// Bruit d'un pixel, lu dans ses différences avec un voisin. `rows` : une ligne sur cinq.
pub fn pixel_noise<'a>(rows: impl Iterator<Item = &'a [f32]>) -> f64 {
    let gaps: Vec<f32> = rows.flat_map(|row| {
        row.get(2..).unwrap_or(&[]).iter().step_by(3).zip(row.iter().step_by(3)).map(|(a, b)| a - b)
    }).collect();
    above_zero(stats::mad(&gaps)) / std::f64::consts::SQRT_2
}

fn zip_rows(a: &mut Plane, b: &Plane, f: impl Fn(&mut f32, f32) + Sync) {
    a.data.par_chunks_mut(1 << 14).zip(b.data.par_chunks(1 << 14))
        .for_each(|(a, b)| a.iter_mut().zip(b).for_each(|(a, b)| f(a, *b)));
}

/// Lumière des étoiles sans le grain : seul ce qui dépasse du bruit compte. Chaque pixel dépend de ses
/// voisins jusqu'à 24 pixels. `full` : image avec étoiles.
///
/// `together` : l'avis des trois couleurs, pour une caméra ; sinon, chaque pile décide seule.
pub fn star_light(sky: &Plane, full: Plane, noise: f64, together: Option<Together>) -> Plane {
    let mut light = full;
    zip_rows(&mut light, sky, |a, b| *a -= b);
    let limits = |low: f64, high: f64| between(low * noise, high * noise);
    let (sure, faint) = match together {
        Some(t) => (t.sure, Some((t.alone, t.grey))),
        None => (star_share(&light, noise), None),
    };
    // Dans les halos, le grain se verrait autour de l'étoile une fois celui du ciel adouci : la
    // lumière n'y garde que les détails qui dépassent nettement du bruit
    let mut soft = median5(&light); // une médiane : un flou ferait déborder le cœur en anneau
    let mut smooth = gaussian(&soft, 3.0);
    zip_rows(&mut soft, &smooth, |a, b| *a -= b);
    let (low, scale) = limits(0.6, 1.8);
    let size = gaussian(&soft, 0.9);
    zip_rows(&mut soft, &size, |a, b| *a *= ramp(b.abs(), low, scale));
    drop(size);
    zip_rows(&mut smooth, &soft, |a, b| *a += b);
    drop(soft);
    zip_rows(&mut light, &smooth, |a, b| *a -= b);
    let (low, scale) = limits(2.0, 6.0);
    let size = gaussian(&light, 0.9);
    zip_rows(&mut light, &size, |a, b| *a *= ramp(b.abs(), low, scale));
    drop(size);
    zip_rows(&mut light, &smooth, |a, b| *a += b);
    if let Some((mut alone, grey)) = faint {
        // La part grise d'abord, puis celle qui garde sa couleur
        let kept = noise as f32;
        zip_rows(&mut light, &alone, |a, b| *a *= 1.0 - b);
        zip_rows(&mut alone, &grey, |a, b| *a *= kept * b);
        zip_rows(&mut light, &alone, |a, b| *a += b);
    }
    zip_rows(&mut light, &sure, |a, b| *a *= b);
    light
}

/// Taille des paquets de pixels d'origine d'un pixel d'aperçu, du plus vif au reste.
pub fn shares(step: usize) -> Vec<usize> {
    let (mut sizes, mut left) = (Vec::new(), step * step);
    for part in PACKETS {
        if left > 1 {
            let size = ((part * (step * step) as f64).round_ties_even() as usize).max(1);
            sizes.push(size);
            left -= size;
        }
    }
    sizes.push(left);
    sizes
}

/// Moyenne de chaque paquet dans un bloc de pixels ; l'ordre de `block` est changé.
pub fn packets(block: &mut [f32], sizes: &[usize], out: &mut [f32]) {
    if block.iter().all(|v| *v == 0.0) {
        out.fill(0.0);
        return;
    }
    let mut end = block.len();
    for (size, out) in sizes.iter().zip(out) {
        let rest = &mut block[..end];
        if *size < end {
            rest.select_nth_unstable_by(end - size, f32::total_cmp);
        }
        *out = rest[end - size..].iter().sum::<f32>() / *size as f32;
        end -= size;
    }
}

// --------------------------------------------------------------- gradient

pub type Surfaces = Vec<(String, Surface, Option<Found>)>;
pub const AUTO_SKY: f64 = 5.0; // valeur de « gradient » pour un fond choisi sans aide

pub fn measure_gradient(x: &Linear, r: &Recipe, area: &Area) -> Surfaces {
    let (u, v) = area.uv();
    if r.get("gradient") == AUTO_SKY {
        let skies: Vec<Arc<Plane>> = x.stacks.iter().map(|s| x.sky(s)).collect();
        return x.stacks.iter().zip(fit_together(&skies, &u, &v)).map(|(s, (surface, found))| (s.name.clone(), surface, Some(found))).collect();
    }
    let degree = r.get("gradient") as usize;
    x.stacks.par_iter().map(|s| {
        let sky = x.sky(s);
        let surface = if degree == 4 { fit_glow(&sky, &u, &v, &r.zones) } else { fit(&sky, &u, &v, degree) };
        (s.name.clone(), surface, None)
    }).collect()
}

/// L'image si personne d'autre ne s'en sert, sinon une copie.
fn owned(a: Arc<Plane>) -> Plane {
    Arc::try_unwrap(a).unwrap_or_else(|a| (*a).clone())
}

pub fn gradient(mut x: Linear, surfaces: &Surfaces, area: &Area) -> Linear {
    let (u, v) = area.uv();
    x.stacks = std::mem::take(&mut x.stacks).into_iter().map(|mut s| {
        let sky = x.sky(&s);
        s.sky = Arc::default();
        let mut sky = owned(sky);
        if let Some((_, surface, _)) = surfaces.iter().find(|(n, ..)| *n == s.name) {
            surface.subtract(&mut sky, &u, &v);
        }
        Stack { sky: Arc::new(sky), ..s }
    }).collect();
    x.sky_at = (0, 0);
    x
}

// --------------------------------------------------------------- palette

/// Piles dont une palette se sert, dans l'ordre de ses calculs.
pub fn names(r: &Recipe, available: &[String]) -> Vec<String> {
    let used = |n: &String| r.mix.as_ref().and_then(|m| part(m, n)).is_some_and(|v| v.iter().any(|v| *v != 0.0));
    let palette = r.palette.as_deref().unwrap_or("");
    if palette == "CUSTOM" {
        if let Some(base) = &r.base {
            let mut own = fixed_names(base, available);
            let more: Vec<String> = available.iter().filter(|n| !own.contains(n) && used(n)).cloned().collect();
            own.extend(more);
            return own;
        }
        // Une pile à zéro partout ne compte pas, pas même dans les mesures de lumière
        let found: Vec<String> = available.iter().filter(|n| used(n)).cloned().collect();
        let mixed = |n: &&String| r.mix.as_ref().is_some_and(|m| part(m, n).is_some());
        return if found.is_empty() { available.iter().filter(mixed).cloned().collect() } else { found };
    }
    fixed_names(palette, available)
}

fn fixed_names(palette: &str, available: &[String]) -> Vec<String> {
    match palette {
        "RGB" | "DUO" => DUO_SOURCES.map(String::from).to_vec(),
        "MONO" => mono(available).into_iter().collect(),
        _ => PALETTES.iter().find(|(p, _)| *p == palette)
            .map(|(_, need)| need.iter().map(|n| n.to_string()).collect()).unwrap_or_default(),
    }
}

/// Ce qui ramène chaque pile au même éclat ; `added` : part d'hydrogène à ajouter aux vraies couleurs.
#[derive(Clone, Debug)]
pub struct Units {
    units: Vec<(String, f64)>,
    added: Option<f64>,
}

impl Units {
    fn get(&self, name: &str) -> f64 {
        self.units.iter().find(|(n, _)| n == name).map_or(1.0, |(_, v)| *v)
    }
}

pub fn measure_palette(x: &Linear, r: &Recipe, available: &[String]) -> Units {
    let names = names(r, available);
    let stacks: Vec<&Stack> = names.iter().filter_map(|n| x.get(n)).collect();
    if !broad(r.model()) {
        // Chaque gaz est ramené au même éclat, mesuré sur la nébuleuse sans les étoiles
        let mut units: Vec<f64> = stacks.par_iter().map(|s| {
            let sky = x.sky(s);
            let mut calm = median5(&sky);
            let gaps: Vec<f32> = sky.data.iter().zip(&calm.data).map(|(a, b)| a - b).collect();
            let noise = above_zero(stats::mad(&gaps));
            percentile(&mut calm.data, 99.5).max(6.0 * noise).max(1e-9)
        }).collect();
        let strongest = units.iter().copied().fold(0.0, f64::max);
        // Un filtre presque vide ne doit pas devenir du bruit coloré
        units.iter_mut().for_each(|u| *u = u.max(strongest / 10.0));
        return Units { units: names.into_iter().zip(units).collect(), added: None };
    }
    // Couleurs naturelles : en moyenne, les étoiles brillantes sont blanches
    let natural = |n: &str| ["R", "G", "B"].contains(&n) || DUO_SOURCES.contains(&n);
    let lights: Vec<Vec<f32>> = stacks.par_iter().map(|s| x.light(s)).collect();
    let mut total = vec![0.0f32; x.width * x.height];
    for (_, light) in names.iter().zip(&lights).filter(|(n, _)| natural(n)) {
        total.iter_mut().zip(light).for_each(|(t, v)| *t += v);
    }
    let limit = percentile(&mut total.clone(), 99.5) as f32;
    let bright: Vec<bool> = total.iter().map(|v| *v >= limit).collect();
    drop(total);
    let mean = |light: &[f32]| {
        let (sum, n) = light.iter().zip(&bright).filter(|(_, b)| **b).fold((0.0, 0), |(s, n), (v, _)| (s + *v as f64, n + 1));
        sum / n as f64
    };
    let mut units: Vec<f64> = lights.iter().map(|l| mean(l).max(1e-9)).collect();
    // Même échelle générale que la bande étroite : l'objet vers 1
    let scale = stacks.par_iter().zip(&units).filter(|(s, _)| natural(&s.name))
        .map(|(s, u)| percentile(&mut x.sky(s).data.clone(), 99.5) / u).reduce(|| f64::NEG_INFINITY, f64::max).max(1e-6);
    units.iter_mut().for_each(|u| *u *= scale);
    let at = |name: &str| names.iter().position(|n| n == name);
    let mut added = None;
    if let (Some(ha), Some(red)) = (at("Ha"), at("R")) {
        let (unit, part) = hydrogen(x, (stacks[red], &lights[red], units[red]), (stacks[ha], &lights[ha]), &bright);
        units[ha] = unit;
        added = Some(part);
    }
    Units { units: names.into_iter().zip(units).collect(), added }
}

/// Échelle du Ha où les étoiles valent autant que dans le rouge, et part à ajouter.
///
/// Le filtre Ha laisse aussi passer la lumière ordinaire des étoiles et des galaxies (le
/// continuum). À cette échelle, « Ha - R » l'annule et ne garde que l'hydrogène.
fn hydrogen(x: &Linear, (red_stack, red, red_unit): (&Stack, &[f32], f64), (ha_stack, ha): (&Stack, &[f32]),
            bright: &[bool]) -> (f64, f64) {
    let top = 0.5 * red.iter().copied().fold(f32::MIN, f32::max);
    let shining = red.iter().zip(ha).zip(bright).filter(|(_, b)| **b).map(|(v, _)| v);
    // Sans les étoiles saturées
    let clear: Vec<f32> =
        shining.clone().filter(|(r, h)| **r < top && **r > 0.0 && **h > 0.0).map(|(r, h)| h / r).collect();
    let ratio = if clear.len() > 20 {
        stats::median(&clear)
    } else {
        let (r, h, n) = shining.fold((0.0, 0.0, 0.0), |(r, h, n), (a, b)| (r + *a as f64, h + *b as f64, n + 1.0));
        h / n / (r / n).max(1e-9)
    };
    let unit = (red_unit * ratio).max(1e-9);
    let mut pure = owned(x.sky(ha_stack));
    let (ha_unit, red_unit) = (unit as f32, red_unit as f32);
    zip_rows(&mut pure, &x.sky(red_stack), |h, r| *h = *h / ha_unit - r / red_unit);
    // L'hydrogène le plus vif atteint 0,6 fois l'éclat de l'objet, sans jamais le noyer
    (unit, (0.6 / percentile(&mut median5(&pure).data, 99.5).max(1e-6)).min(1.0))
}

pub fn palette(mut x: Linear, r: &Recipe, units: &Units, available: &[String]) -> Linear {
    let mut all = std::mem::take(&mut x.stacks);
    for name in names(r, available) {
        let Some(at) = all.iter().position(|s| s.name == name) else { continue };
        let mut s = all.swap_remove(at);
        let sky = x.sky(&s);
        s.sky = Arc::default();
        let mut sky = owned(sky);
        let unit = units.get(&name) as f32;
        sky.data.par_chunks_mut(1 << 14).for_each(|a| a.iter_mut().for_each(|v| *v /= unit));
        x.stacks.push(Stack { sky: Arc::new(sky), unit: s.unit * unit, ..s });
    }
    x.sky_at = (0, 0);
    if let (Some(added), Some(ha)) = (units.added, x.stacks.iter().position(|s| s.name == "Ha")) {
        // Ajouté avant l'étirement, et pris dans l'image sans étoiles : elles ne rougissent pas
        let mut pure = owned(x.stacks.remove(ha).sky);
        if let Some(red) = x.get("R") {
            let added = added as f32;
            zip_rows(&mut pure, &red.sky, |h, r| *h = added * (*h - r));
        }
        let own = r.mix.as_ref().filter(|_| r.is("CUSTOM")).and_then(|m| part(m, "Ha"));
        for (n, part) in ["R", "G", "B"].iter().zip(own.unwrap_or(&HYDROGEN)) {
            if let Some(s) = x.stacks.iter_mut().find(|s| s.name == *n).filter(|_| *part != 0.0) {
                let part = *part as f32;
                zip_rows(Arc::make_mut(&mut s.sky), &pure, |a, h| *a += part * h);
            }
        }
    }
    x
}

// --------------------------------------------------------------- lumière

/// Courbe des tons moyens d'une pile : noir, blanc, et courbure `m`.
#[derive(Clone, Debug)]
pub struct Curve {
    name: String,
    black: f64,
    white: f64,
    m: f64,
    /// Éclat du plus vif de l'objet une fois étiré, pour protéger son cœur ; 0 = pas demandé
    peak: f64,
}

/// Éclat donné au ciel par l'étirement.
fn sky_target(r: &Recipe) -> f64 {
    0.05 + 0.22 * r.get("brightness") / 100.0
}

fn midtone(level: f64, target: f64) -> f64 {
    let level = level.clamp(1e-6, 0.999);
    level * (target - 1.0) / (2.0 * target * level - target - level)
}

pub fn measure_light(x: &Linear, r: &Recipe) -> Vec<Curve> {
    let limits: Vec<(f64, f64, f64)> = x.stacks.par_iter().map(|s| {
        let mut sky = x.sky(s).data.clone();
        let middle = stats::median_mut(&mut sky) as f32;
        // Le bruit se lit du côté sombre, sans la nébuleuse
        let mut low: Vec<f32> = sky.iter().filter(|v| **v <= middle).map(|v| middle - v).collect();
        let sigma = match 1.4826 * stats::median_mut(&mut low) {
            v if v > 0.0 => v,
            _ => 1e-6,
        };
        (middle as f64 - 2.8 * sigma, percentile(&mut sky, 99.95), middle as f64)
    }).collect();
    // Marge au-dessus du plus brillant de l'objet : son cœur garde du détail
    let white = (2.5 * limits.iter().map(|l| l.1).fold(f64::MIN, f64::max)).max(2.0);
    x.stacks.iter().zip(limits).map(|(s, (black, _, middle))| {
        let m = midtone((middle - black) / (white - black), sky_target(r));
        let peak = if r.get("core") > 0.0 {
            // Lissé, comme la lumière d'ensemble que la courbe étire
            let mut calm = gaussian(&x.sky(s), SOFT / 2.0).data;
            let top = ((percentile(&mut calm, 99.99) - black) / (white - black)).clamp(0.0, 1.0);
            (m - 1.0) * top / ((2.0 * m - 1.0) * top - m)
        } else {
            0.0
        };
        Curve { name: s.name.clone(), black, white, m, peak }
    }).collect()
}

/// Pixels calculés d'un coup.
const LANES: usize = 64;
type Lane = [f32; LANES];

#[derive(Clone, Copy, PartialEq)]
enum Blend {
    Mono,
    /// Simple somme de parts
    Sum,
    /// Une pile par couleur
    Direct([usize; 3]),
    Duo([usize; 3]),
    /// Ha, OIII
    Hoo([usize; 2]),
    // SII, Ha, OIII
    Gold([usize; 3]),
    Foraxx([usize; 3]),
    Natural([usize; 3]),
    BlueGold([usize; 3]),
}

/// Comment passer des piles étirées aux couleurs.
struct Composer {
    blend: Blend,
    /// Parts de chaque pile (`Sum`), ou écarts avec la palette de départ ; vide = aucun
    parts: Vec<[f32; 3]>,
    /// Pile de luminance
    luminance: Option<usize>,
    /// Éclat du ciel
    sky: f32,
}

impl Composer {
    fn new(palette: &str, r: &Recipe, stacks: &[String], custom: bool) -> Composer {
        let at = |n: &str| stacks.iter().position(|s| s == n).unwrap_or(0);
        let gases = [at("SII"), at("Ha"), at("OIII")];
        let mix_of = |n: &String| r.mix.as_ref().and_then(|m| part(m, n)).copied().unwrap_or([0.0; 3]);
        let blend = match palette {
            "MONO" => Blend::Mono,
            "CUSTOM" => Blend::Sum,
            "RGB" => Blend::Direct(DUO_SOURCES.map(at)),
            "DUO" => Blend::Duo(DUO_SOURCES.map(at)),
            "HOO" => Blend::Hoo([gases[1], gases[2]]),
            "GOLD" => Blend::Gold(gases),
            "FORAXX" => Blend::Foraxx(gases),
            "NATURAL" => Blend::Natural(gases),
            "BLUEGOLD" => Blend::BlueGold(gases),
            _ if broad(palette) => Blend::Direct([at("R"), at("G"), at("B")]),
            letters => {
                let mut order = letters.chars().map(|c| gases["SHO".find(c).unwrap_or(0)]);
                Blend::Direct(std::array::from_fn(|_| order.next().unwrap_or(0)))
            }
        };
        let mut parts = Vec::new();
        if blend == Blend::Sum {
            parts = stacks.iter().map(|n| mix_of(n).map(|v| v as f32)).collect();
        } else if custom && blend != Blend::Mono {
            // Écarts avec la palette de départ, comptés depuis le ciel : il reste neutre
            let start = palette_mix(palette, stacks);
            parts = start.iter().map(|(n, s)| {
                let own = mix_of(n);
                std::array::from_fn(|c| (own[c] - s[c]) as f32)
            }).collect();
            if parts.iter().flatten().all(|v: &f32| v.abs() <= 1e-6) {
                parts.clear();
            }
        }
        let alone = matches!(blend, Blend::Mono | Blend::Sum);
        let luminance = stacks.iter().position(|s| s == "L").filter(|_| !alone);
        Composer { blend, parts, luminance, sky: sky_target(r) as f32 }
    }

    /// Couleurs de LANES pixels. Les valeurs sous zéro sont gardées jusqu'à la réduction du bruit :
    /// les couper ici ne laisserait que la moitié positive du grain, qui teinterait le ciel en pleine
    /// taille. `gain` : rapport luminance / couleur, calculé ici ou déjà connu.
    #[inline(always)]
    fn compose(&self, p: &[Lane], gain: &mut Lane, known: bool, out: &mut [Lane; 3]) {
        let [r, g, b] = out;
        match self.blend {
            Blend::Mono => (*r, *g, *b) = (p[0], p[0], p[0]),
            Blend::Sum => {
                (*r, *g, *b) = ([0.0; LANES], [0.0; LANES], [0.0; LANES]);
                for (a, k) in p.iter().zip(&self.parts) {
                    for i in 0..LANES {
                        r[i] += k[0] * a[i];
                        g[i] += k[1] * a[i];
                        b[i] += k[2] * a[i];
                    }
                }
            }
            Blend::Direct([x, y, z]) => (*r, *g, *b) = (p[x], p[y], p[z]),
            Blend::Duo([x, y, z]) => {
                // Le Ha n'atteint que le rouge ; l'OIII, le vert et le bleu
                for i in 0..LANES {
                    let (h, o) = (p[x][i], (p[y][i] + p[z][i]) / 2.0);
                    (r[i], g[i], b[i]) = (h, 0.2 * h + 0.8 * o, o);
                }
            }
            Blend::Hoo([x, y]) => {
                for i in 0..LANES {
                    let (h, o) = (p[x][i], p[y][i]);
                    (r[i], g[i], b[i]) = (h, 0.2 * h + 0.8 * o, o);
                }
            }
            Blend::Gold([x, y, z]) => {
                for i in 0..LANES {
                    let (s, h, o) = (p[x][i], p[y][i], p[z][i]);
                    (r[i], g[i], b[i]) = (s.max(0.3 * s + 0.7 * h), 0.6 * h + 0.2 * s + 0.2 * o, o);
                }
            }
            Blend::Foraxx([x, y, z]) => {
                for i in 0..LANES {
                    let (s, h, o) = (p[x][i], p[y][i], p[z][i]);
                    let a = pow(o.max(1e-4), 1.0 - o);
                    let c = pow((o * h).max(1e-4), 1.0 - o * h);
                    (r[i], g[i], b[i]) = (a * s + (1.0 - a) * h, c * h + (1.0 - c) * o, o);
                }
            }
            Blend::Natural([x, y, z]) => {
                for i in 0..LANES {
                    let (s, h, o) = (p[x][i], p[y][i], p[z][i]);
                    (r[i], g[i], b[i]) = (0.75 * h + 0.25 * s, 0.85 * o + 0.05 * h, 0.9 * o + 0.1 * h);
                }
            }
            Blend::BlueGold([x, y, z]) => {
                // L'hydrogène brille partout : c'est le soufre en trop qui fait l'orangé des bords,
                // et l'oxygène en trop, le bleu du centre. Les écarts se comptent depuis le ciel,
                // qui reste ainsi neutre.
                let k = BLUEGOLD.map(|row| row.map(|v| v as f32));
                for i in 0..LANES {
                    let (s, h, o) = (p[x][i] - self.sky, p[y][i] - self.sky, p[z][i] - self.sky);
                    let colour = |k: &[f32; 3]| 0.5 * self.sky + k[0] * s + k[1] * h + k[2] * o;
                    (r[i], g[i], b[i]) = (colour(&k[0]), colour(&k[1]), colour(&k[2]));
                }
            }
        }
        if self.blend != Blend::Sum {
            for (a, k) in p.iter().zip(&self.parts) {
                for i in 0..LANES {
                    let more = a[i] - self.sky;
                    r[i] += more * k[0];
                    g[i] += more * k[1];
                    b[i] += more * k[2];
                }
            }
        }
        if let Some(l) = self.luminance {
            for i in 0..LANES {
                let (l, mean) = (p[l][i], (r[i] + g[i] + b[i]) / 3.0);
                if !known {
                    gain[i] = (l / mean.max(0.02)).max(0.0).min(5.0);
                }
                r[i] = l + (r[i] - mean) * gain[i];
                g[i] = l + (g[i] - mean) * gain[i];
                b[i] = l + (b[i] - mean) * gain[i];
            }
        }
        for c in [r, g, b] {
            c.iter_mut().for_each(|v| *v = v.min(1.0));
        }
    }
}

/// Protège le cœur : adoucit le haut de la courbe, pour qu'un objet très vif garde ses détails et ses couleurs.
///
/// La même courbe pour toute l'image : ce qui est plus clair le reste, sans anneau ni tache sombre autour.
#[derive(Clone, Copy)]
pub struct Shelter {
    force: f32,
    /// Éclat du plus vif de l'objet au-dessus du seuil, sur l'échelle de `rise`
    end: f32,
    /// De combien la montée est freinée
    brake: f32,
}

impl Shelter {
    /// Éclat à partir duquel la courbe change, et celui que le plus vif ne dépasse guère.
    const KNEE: f32 = 0.5;
    const TOP: f32 = 0.86;
    /// Place gardée aux détails du plus vif. Davantage durcit le centre des galaxies en un point (NGC 5078, M 31).
    const EVEN: f32 = 0.15;
    /// Taille des nuages creusés, en pixels d'origine : voir `overlap` dans `developer.rs`
    const WIDE: f64 = 28.0;
    const RELIEF: f32 = 1.5;

    /// L'objet est-il assez vif pour que ce réglage y change quelque chose ?
    pub fn useful(curves: &[Curve]) -> bool {
        curves.iter().any(|c| c.peak > Shelter::TOP as f64 + 0.03)
    }

    /// None : réglage à zéro, ou objet trop pâle pour en avoir besoin.
    pub fn new(r: &Recipe, curves: &[Curve]) -> Option<Shelter> {
        let peak = curves.iter().map(|c| c.peak).fold(0.0, f64::max).min(0.9999) as f32;
        let end = Shelter::rise(peak);
        let brake = (1.0 - Shelter::KNEE) * end / (Shelter::TOP - Shelter::KNEE);
        // Entre un objet qui n'en a pas besoin et un autre, l'effet vient peu à peu
        let force = (r.get("core") / 100.0) as f32 * ramp(peak, Shelter::TOP, 10.0);
        (force > 0.0).then_some(Shelter { force, end, brake })
    }

    /// Distance au seuil, étirée vers le blanc : là, des écarts infimes portent encore du détail.
    #[inline(always)]
    fn rise(v: f32) -> f32 {
        ln((1.0 - Shelter::KNEE) / (1.0 - v).max(1e-5))
    }

    /// Part de l'effet pour un éclat d'ensemble : rien sous le seuil.
    #[inline(always)]
    fn part(&self, calm: f32) -> f32 {
        self.force * ramp(calm, Shelter::KNEE, 5.0)
    }

    /// Dans la zone adoucie, creuse un peu les nuages : la lumière d'ensemble baisse, eux non.
    fn relief(&self, sky: &mut Rgb, step: usize) {
        let light = grey(sky, 0.0);
        let base = gaussian(&light, Shelter::WIDE / step as f64);
        each_row(sky, |y, rgb| {
            let (light, base) = (light.row(y), base.row(y));
            let [r, g, b] = rgb;
            for i in 0..r.len() {
                let more = self.force * Shelter::RELIEF * ramp(base[i], 0.55, 5.0) * (light[i] - base[i]);
                let more = if more > 0.0 { more * (2.0 * (1.0 - light[i])).clamp(0.0, 1.0) } else { more }; // éclaircir moins près du blanc
                let k = (light[i] + more).max(0.0) / light[i].max(1e-3);
                (r[i], g[i], b[i]) = ((r[i] * k).min(1.0), (g[i] * k).min(1.0), (b[i] * k).min(1.0));
            }
        });
    }

    #[inline(always)]
    fn soften(&self, v: f32) -> f32 {
        let s = Shelter::rise(v).max(0.0) / self.end;
        // La première part prolonge la courbe d'avant ; la seconde garde de la place pour les détails du plus vif
        let rise = (1.0 - Shelter::EVEN) * self.brake * s / (1.0 + (self.brake - 1.0) * s) + Shelter::EVEN * s;
        v.min(Shelter::KNEE + (Shelter::TOP - Shelter::KNEE) * rise)
    }
}

/// Étirement d'une pile, prêt à calculer.
struct Stretch {
    black: f32,
    range: f32,
    m: f32,
    a: f32, // m - 1
    c: f32, // 2 m - 1
    slope: f32,
    unit: f32,
}

impl Stretch {
    #[inline(always)]
    fn curve(&self, x: f32) -> f32 {
        let x = clip(x);
        self.a * x / (self.c * x - self.m)
    }

    /// Courbe appliquée au ciel lissé ; le détail fin s'y ajoute selon la pente locale. Appliquée
    /// pixel par pixel, elle creuserait le bruit du côté sombre : des points noirs que la réduction
    /// du bruit prendrait ensuite pour du détail.
    #[inline(always)]
    fn fine(&self, x: f32, calm: f32) -> f32 {
        let at = clip(calm);
        let k = self.c * at - self.m;
        self.curve(calm) + (x - calm) * self.slope / (k * k)
    }

    #[inline(always)]
    fn level(&self, x: f32) -> f32 {
        (x - self.black) / self.range
    }
}

struct LightPlan {
    curves: Vec<Stretch>,
    shelter: Option<Shelter>,
    main: Composer,
    /// Couleurs des étoiles ; None = comme le ciel
    plain: Option<Composer>,
    /// Part de chaque pile dans l'éclat du détail fin, si la couleur se lit sur le ciel lissé
    grain: Option<Vec<f32>>,
    /// Liseré magenta typique des étoiles en bande étroite, à retirer
    magenta: bool,
}

struct LightRow<'a> {
    sky: [&'a mut [f32]; 3],
    stars: Vec<[&'a mut [u16]; 3]>,
}

#[inline(always)]
fn load(from: &[f32], at: usize, n: usize) -> Lane {
    let mut lane = [0.0; LANES];
    lane[..n].copy_from_slice(&from[at..at + n]);
    lane
}

#[inline(always)]
fn light_body(plan: &LightPlan, calm: &[&[f32]], fine: &[&[f32]], lights: &[Vec<&[f32]>], out: &mut LightRow) {
    let width = out.sky[0].len();
    let count = plan.curves.len();
    let zero = [0.0; LANES];
    let (mut soft, mut sharp) = (vec![zero; count], vec![zero; count]);
    let mut bare = soft.clone();
    let mut at = 0;
    while at < width {
        let n = LANES.min(width - at);
        for (s, curve) in plan.curves.iter().enumerate() {
            let (c, x) = (load(calm[s], at, n), load(fine[s], at, n));
            for i in 0..LANES {
                let level = curve.level(c[i]);
                soft[s][i] = curve.curve(level);
                sharp[s][i] = curve.fine(curve.level(x[i]), level);
            }
        }
        let (mut gain, mut smooth, mut sky) = (zero, [zero; 3], [zero; 3]);
        if let Some(shelter) = &plan.shelter {
            bare.copy_from_slice(&soft); // les étoiles gardent la courbe d'origine
            for (s, curve) in plan.curves.iter().enumerate() {
                let x = load(fine[s], at, n);
                for i in 0..LANES {
                    let part = shelter.part(soft[s][i]);
                    // Le grain ne compte pas dans une zone si claire : la courbe s'y lit pixel par pixel
                    let own = shelter.soften(curve.curve(curve.level(x[i])));
                    sharp[s][i] += part * (own - sharp[s][i]);
                    soft[s][i] += part * (shelter.soften(soft[s][i]) - soft[s][i]);
                }
            }
        }
        // Le rapport luminance / couleur se lit sur un ciel lissé : lu pixel par pixel, il grossirait
        // le bruit en grains colorés
        plan.main.compose(&soft, &mut gain, false, &mut smooth);
        if let Some(parts) = &plan.grain {
            let mut grain = zero;
            for (s, k) in parts.iter().enumerate() {
                (0..LANES).for_each(|i| grain[i] += k * (sharp[s][i] - soft[s][i]));
            }
            for (o, a) in sky.iter_mut().zip(&smooth) {
                (0..LANES).for_each(|i| o[i] = a[i] + grain[i]);
            }
        } else {
            plan.main.compose(&sharp, &mut gain, true, &mut sky);
        }
        for (o, a) in out.sky.iter_mut().zip(&sky) {
            o[at..at + n].copy_from_slice(&a[..n]);
        }
        let stars = plan.plain.as_ref().unwrap_or(&plan.main);
        if plan.plain.is_some() || plan.shelter.is_some() {
            stars.compose(if plan.shelter.is_some() { &bare } else { &soft }, &mut gain, false, &mut smooth);
        }
        // Couche d'étoiles telle que « écran(ciel, étoiles) » redonne l'image complète
        for (k, layer) in out.stars.iter_mut().enumerate() {
            let light: Vec<Lane> = lights.iter().map(|s| load(s[k], at, n)).collect();
            if light.iter().flatten().all(|v| *v == 0.0) {
                layer.iter_mut().for_each(|c| c[at..at + n].fill(0));
                continue;
            }
            for (s, curve) in plan.curves.iter().enumerate() {
                let c = load(calm[s], at, n);
                (0..LANES).for_each(|i| sharp[s][i] = curve.curve(curve.level(c[i] + light[s][i] / curve.unit)));
            }
            let mut full = [zero; 3];
            stars.compose(&sharp, &mut gain, false, &mut full);
            for (f, s) in full.iter_mut().zip(&smooth) {
                for i in 0..LANES {
                    let s = s[i].max(0.0);
                    f[i] = clip((f[i].max(0.0) - s) / (1.0 - s).max(0.02));
                }
            }
            if plan.magenta {
                (0..LANES).for_each(|i| full[1][i] = full[1][i].max((full[0][i] + full[2][i]) / 2.0));
            }
            for (o, a) in layer.iter_mut().zip(&full) {
                let mut packed = [0u16; LANES];
                (0..LANES).for_each(|i| packed[i] = pack(a[i]));
                o[at..at + n].copy_from_slice(&packed[..n]);
            }
        }
        at += n;
    }
}

dispatch! {
    fn light_row(plan: &LightPlan, calm: &[&[f32]], fine: &[&[f32]], lights: &[Vec<&[f32]>], out: &mut LightRow) => light_body
}

pub fn light(x: Linear, r: &Recipe, curves: &[Curve], step: usize) -> Colour {
    let stacks: Vec<String> = x.stacks.iter().map(|s| s.name.clone()).collect();
    let custom = r.is("CUSTOM");
    let model = r.model();
    let plan = LightPlan {
        curves: x.stacks.iter().filter_map(|s| curves.iter().find(|c| c.name == s.name).map(|c| Stretch {
            black: c.black as f32,
            range: (c.white - c.black) as f32,
            m: c.m as f32,
            a: (c.m - 1.0) as f32,
            c: (2.0 * c.m - 1.0) as f32,
            slope: (c.m * (1.0 - c.m)) as f32,
            unit: s.unit,
        })).collect(),
        shelter: Shelter::new(r, curves),
        main: Composer::new(model, r, &stacks, custom),
        // Retirer un gaz fausserait la couleur des étoiles
        plain: (model == "BLUEGOLD").then(|| Composer::new("SHO", r, &stacks, false)),
        // Soustraire des filtres ou garder le plus fort des deux transforme leur grain en couleur : elle
        // se lit donc sur le ciel lissé, et seul l'éclat garde ses détails fins
        grain: ["BLUEGOLD", "GOLD", "FORAXX"].contains(&model).then(|| {
            let mix = match &r.mix {
                Some(mix) if custom => mix.clone(),
                _ => palette_mix(model, &stacks),
            };
            stacks.iter().map(|n| (part(&mix, n).map_or(0.0, |v| v.iter().sum::<f64>()) / 3.0) as f32).collect()
        }),
        magenta: !broad(model),
    };
    let sigma = SOFT / step as f64;
    let calm: Vec<Arc<Plane>> =
        x.stacks.iter().map(|s| if sigma > 0.3 { Arc::new(gaussian(&s.sky, sigma)) } else { s.sky.clone() }).collect();
    // L'aperçu réduit a une couche par paquet ; sinon, une seule
    let count = x.stacks.iter().map(|s| s.lights.len()).min().unwrap_or(0);
    let used = if count > 1 { 1..count } else { 0..count };
    let (w, h) = (x.width, x.height);
    let mut sky: Rgb = std::array::from_fn(|_| Plane::new(w, h));
    let mut stars: Vec<[Plane<u16>; 3]> = used.clone().map(|_| std::array::from_fn(|_| Plane::new(w, h))).collect();
    let mut rows: Vec<LightRow> = split(&mut sky).map(|sky| LightRow { sky, stars: Vec::new() }).collect();
    for layer in &mut stars {
        rows.iter_mut().zip(split(layer)).for_each(|(row, layer)| row.stars.push(layer));
    }
    rows.par_iter_mut().enumerate().with_min_len(8).for_each(|(y, out)| {
        let calm: Vec<&[f32]> = calm.iter().map(|a| a.row(y)).collect();
        let fine: Vec<&[f32]> = x.stacks.iter().map(|s| x.sky_row(s, y)).collect();
        let lights: Vec<Vec<&[f32]>> =
            x.stacks.iter().map(|s| used.clone().map(|k| x.row(&s.lights[k], x.light_at, y)).collect()).collect();
        light_row(&plan, &calm, &fine, &lights, out);
    });
    drop(rows);
    if let Some(shelter) = &plan.shelter {
        shelter.relief(&mut sky, step);
    }
    Colour { sky: Arc::new(sky), stars: Arc::new(stars) }
}

/// Lignes des trois couleurs, à remplir ensemble.
fn split<T: Copy + Default>(a: &mut [Plane<T>; 3]) -> impl Iterator<Item = [&mut [T]; 3]> {
    let width = a[0].width.max(1);
    let [r, g, b] = a;
    r.data.chunks_mut(width).zip(g.data.chunks_mut(width)).zip(b.data.chunks_mut(width)).map(|((r, g), b)| [r, g, b])
}

/// Ce que les trois couleurs d'une caméra disent ensemble des étoiles.
///
/// Une étoile brillante se voit dans les trois. Vue dans une seule, c'est une étoile très faible ou un grain pris pour une
/// étoile : sa couleur ne veut rien dire, et ferait un point rouge, vert ou bleu. Elle devient grise.
pub struct Together {
    /// Part de la lumière qui vient bien d'une étoile
    sure: Plane,
    /// 1 là où une seule couleur a de la lumière, 0 ailleurs
    alone: Plane,
    /// Lumière moyenne des couleurs, comptée en bruits
    grey: Plane,
}

impl Together {
    /// `colours` : ciel, image avec étoiles et bruit de chaque couleur.
    pub fn new(colours: Vec<(Plane, Plane, f64)>) -> Together {
        let lights: Vec<Plane> = colours.into_iter().map(|(sky, mut full, noise)| {
            let k = (1.0 / noise.max(1e-12)) as f32;
            zip_rows(&mut full, &sky, |a, b| *a = (*a - b) * k);
            full
        }).collect();
        let sum = |all: &[Plane], k: f64| {
            let mut out = all[0].clone();
            all[1..].iter().for_each(|b| zip_rows(&mut out, b, |a, b| *a += b));
            out.data.par_chunks_mut(1 << 14).for_each(|a| a.iter_mut().for_each(|v| *v *= k as f32));
            out
        };
        let count = lights.len() as f64;
        let soft: Vec<Plane> = lights.iter().map(|a| gaussian(a, 0.9)).collect();
        let mut alone = Plane::new(soft[0].width, soft[0].height);
        let width = alone.width.max(1);
        alone.data.par_chunks_mut(width).enumerate().with_min_len(8).for_each(|(y, out)| {
            for (x, out) in out.iter_mut().enumerate() {
                let (mut first, mut second) = (0.0f32, 0.0f32);
                for a in &soft {
                    let v = a.at(x, y);
                    second = second.max(v.min(first));
                    first = first.max(v);
                }
                // Ce qu'une couleur peut avoir de plus que la suivante. Très forte, elle existe vraiment : un nœud de
                // nébuleuse, par exemple
                let most = 0.4 + 2.5 * second + (first - 12.0).max(0.0);
                *out = ramp((first - most) / first.max(1e-6), 0.2, 2.0);
            }
        });
        // Divisé par la racine du nombre de couleurs, leur bruit reste de 1
        let level = 1.0 / count.sqrt();
        let wide = gaussian(&sum(&lights, level), 4.0);
        Together { sure: share(sum(&soft, level), &wide, 1.0), alone, grey: sum(&lights, 1.0 / count) }
    }
}

/// De 0 (du bruit) à 1 (une étoile, ou son halo).
fn star_share(light: &Plane, noise: f64) -> Plane {
    share(gaussian(light, 0.9), &gaussian(light, 4.0), noise)
}

/// `close`, `wide` : la lumière, un peu et beaucoup floutée.
fn share(mut close: Plane, wide: &Plane, noise: f64) -> Plane {
    let limits = |low: f64, high: f64| between(low * noise, high * noise);
    let (near, far) = (limits(0.8, 3.0), limits(0.15, 1.5));
    // Un halo est pâle mais étendu : vu plus large, il sort du bruit et s'éteint en douceur
    zip_rows(&mut close, wide, |a, b| *a = ramp(*a, near.0, near.1).max(ramp(b, far.0, far.1)));
    close
}

/// Applique `f` à chaque ligne, sur tous les fils.
fn each_row(a: &mut Rgb, f: impl Fn(usize, [&mut [f32]; 3]) + Sync) {
    split(a).collect::<Vec<_>>().into_par_iter().enumerate().with_min_len(8).for_each(|(y, rgb)| f(y, rgb));
}

/// Moyenne des trois couleurs.
fn grey(rgb: &Rgb, low: f32) -> Plane {
    let [r, g, b] = rgb;
    let mut out = Plane::new(r.width, r.height);
    out.data.par_chunks_mut(1 << 14).enumerate().for_each(|(n, out)| {
        let at = n << 14;
        let (r, g, b) = (&r.data[at..at + out.len()], &g.data[at..at + out.len()], &b.data[at..at + out.len()]);
        for i in 0..out.len() {
            out[i] = (r[i].max(low) + g[i].max(low) + b[i].max(low)) / 3.0;
        }
    });
    out
}

/// Ciel à modifier : repris tel quel si plus personne ne s'en sert, sinon copié.
fn take_sky(x: &mut Colour) -> Rgb {
    Arc::try_unwrap(std::mem::take(&mut x.sky)).unwrap_or_else(|a| (*a).clone())
}

// --------------------------------------------------------------- bruit

/// Bruit par taille de détail.
pub fn measure_denoise(sky: &Rgb) -> Vec<f64> {
    let mut layers = Vec::new();
    wavelet(grey(sky, f32::MIN), |_, layer| layers.push(layer));
    layers.par_iter().map(|a| above_zero(stats::mad(&a.data))).collect()
}

/// Force des détails autour de chaque point : moyenne quadratique de 3 x 3 points, écartés de `gap`, fois `k`.
fn neighbours(layer: &Plane, gap: usize, k: f32) -> Plane {
    let mut power = layer.clone();
    power.data.par_chunks_mut(1 << 14).for_each(|a| a.iter_mut().for_each(|v| *v *= *v));
    let mut out = separable(&power, &[1.0 / 3.0, 1.0 / 3.0], gap);
    out.data.par_chunks_mut(1 << 14).for_each(|a| a.iter_mut().for_each(|v| *v = k * v.max(0.0).sqrt()));
    out
}

/// Seuil et force de chaque taille ; force nulle = détail gardé tel quel. Puis le bruit de cette taille.
type Limits = [(f32, f32, f32); LAYERS];

#[inline(always)]
fn denoise_body(layers: &[&[f32]; LAYERS], around: &[&[f32]; LAYERS], limits: &Limits, y: &mut [f32]) {
    let n = y.len();
    let layers = layers.map(|a| &a[..n]);
    let around = around.map(|a| &a[..n]);
    for i in 0..n {
        let bright = ramp(y[i], 0.12, 1.0 / 0.33);
        for j in 0..LAYERS {
            let (limit, strength, noise) = limits[j];
            // Seuil progressif : un détail net dépasse le bruit et reste intact
            let (v, limit, noise) = (layers[j][i], limit * (1.0 - 0.5 * bright), noise * (1.0 - 0.5 * bright));
            // Un vrai détail a des voisins qui lui ressemblent ; un grain plus fort que les autres est seul. Gardé, il ferait
            // un point sur un ciel devenu lisse. Une étoile très faible est seule aussi : un point clair assez fort
            // reste. Il n'y a pas d'étoile noire : un point sombre, lui, est toujours du grain
            let star = 2.5 * (v - 2.5 * noise);
            let size = v.abs().min(around[j][i].max(star));
            let keep = clip((size - limit) / size.max(1e-9));
            let calm = if size < 2.0 * limit { 1.0 - 0.5 * strength } else { 1.0 };
            y[i] += v * keep * calm;
        }
    }
}

dispatch! { fn denoise_row(layers: &[&[f32]; LAYERS], around: &[&[f32]; LAYERS], limits: &Limits, y: &mut [f32]) => denoise_body }

pub fn denoise(mut x: Colour, r: &Recipe, noise: &[f64], step: usize) -> Colour {
    let amount = r.get("denoise") / 100.0;
    let mut rgb = take_sky(&mut x);
    let y = grey(&rgb, f32::MIN);
    for c in &mut rgb {
        zip_rows(c, &y, |a, y| *a -= y);
    }
    let limits: Limits = std::array::from_fn(|j| {
        let strength = amount * (1.5 - math::log2(((1 << j) * step) as f64) / 4.0).clamp(0.0, 1.0);
        let noise = noise.get(j).copied().unwrap_or(0.0);
        ((3.5 * strength * noise) as f32, strength as f32, noise as f32)
    });
    let mut layers = Vec::with_capacity(LAYERS);
    let mut y = wavelet(y, |_, layer| layers.push(layer));
    // De quoi garder un grain isolé sous le seuil, sans plus : quand le seuil monte, il y suffit presque seul
    let k = (1.3 * (2.0 * amount).max(1.0)) as f32;
    let around: Vec<Plane> = layers.iter().enumerate().map(|(j, a)| neighbours(a, 1 << j, k)).collect();
    let width = y.width.max(1);
    y.data.par_chunks_mut(width).enumerate().with_min_len(8).for_each(|(n, y)| {
        denoise_row(&std::array::from_fn(|j| layers[j].row(n)), &std::array::from_fn(|j| around[j].row(n)), &limits, y);
    });
    drop((layers, around));
    let sigma = 9.0 * amount / step as f64;
    for c in &mut rgb {
        if sigma > 0.3 {
            *c = gaussian(c, sigma);
        }
        zip_rows(c, &y, |a, y| *a = clip(y + *a));
    }
    Colour { sky: Arc::new(rgb), ..x }
}

// --------------------------------------------------------------- détails

#[inline(always)]
fn detail_body(rgb: &mut [&mut [f32]; 3], y: &[f32], base: &[f32], added: &[f32]) {
    let n = y.len();
    let (base, added) = (&base[..n], &added[..n]);
    for c in rgb.iter_mut() {
        let c = &mut c[..n];
        for i in 0..n {
            let protect = ramp(base[i], 0.10, 1.0 / 0.25); // accentue l'objet, pas le ciel
            let sharp = (y[i] + protect * added[i]).max(0.0);
            c[i] = clip(c[i].max(0.0) * (sharp / y[i].max(1e-3)));
        }
    }
}

dispatch! { fn detail_row(rgb: &mut [&mut [f32]; 3], y: &[f32], base: &[f32], added: &[f32]) => detail_body }

pub fn detail(mut x: Colour, r: &Recipe, step: usize) -> Colour {
    let amount = r.get("detail") / 100.0;
    let mut rgb = take_sky(&mut x);
    let y = grey(&rgb, 0.0);
    let mut added = Plane::new(y.width, y.height);
    let base = wavelet(y.clone(), |j, layer| {
        let size = (1 << j) * step;
        if size <= 64 {
            let gain = (1.5 * amount * math::exp(-(math::log2(size as f64) - 3.5).powi(2) / 4.0)) as f32;
            zip_rows(&mut added, &layer, |a, v| *a += gain * v / (1.0 + v.abs() / 0.08));
        }
    });
    each_row(&mut rgb, |n, mut rgb| detail_row(&mut rgb, y.row(n), base.row(n), added.row(n)));
    Colour { sky: Arc::new(rgb), ..x }
}

// --------------------------------------------------------------- couleurs

struct ColourPlan {
    /// Exposant de chaque couleur ; 1 = inchangée
    power: [f32; 3],
    degreen: f32,
    boost: f32,
    /// Saturation par couleur : teintes en degrés et facteurs, fermés sur le cercle
    hues: Option<([f32; 8], [f32; 8])>,
}

#[inline(always)]
fn colour_body(plan: &ColourPlan, rgb: &mut [&mut [f32]; 3]) {
    let [r, g, b] = rgb;
    let n = r.len();
    let (g, b) = (&mut g[..n], &mut b[..n]);
    for (c, power) in [&mut r[..], &mut g[..], &mut b[..]].into_iter().zip(plan.power) {
        if power == 1.0 {
            c.iter_mut().for_each(|v| *v = v.max(0.0));
        } else {
            c.iter_mut().for_each(|v| *v = pow(*v, power));
        }
    }
    for i in 0..n {
        g[i] -= (g[i] - (r[i] + b[i]) / 2.0).max(0.0) * plan.degreen;
        let y = (r[i] + g[i] + b[i]) / 3.0;
        // Le ciel presque noir reste neutre : la couleur n'y est que du bruit
        let mut boost = plan.boost * (0.35 + 0.65 * ramp(y, 0.06, 1.0 / 0.22));
        if let Some(hues) = &plan.hues {
            boost *= by_hue(hues, r[i], g[i], b[i]);
        }
        r[i] = clip(y + (r[i] - y) * boost);
        g[i] = clip(y + (g[i] - y) * boost);
        b[i] = clip(y + (b[i] - y) * boost);
    }
}

dispatch! { fn colour_row(plan: &ColourPlan, rgb: &mut [&mut [f32]; 3]) => colour_body }

/// Facteur de saturation d'un pixel. Entre deux couleurs voisines, il passe de l'une à l'autre sans
/// marche visible.
fn by_hue((hues, gains): &([f32; 8], [f32; 8]), r: f32, g: f32, b: f32) -> f32 {
    let hue = math::atan2f(0.866_025_4 * (g - b), r - (g + b) / 2.0).to_degrees();
    let hue = if hue < 0.0 { hue + 360.0 } else { hue };
    let i = hues[1..7].iter().filter(|h| **h <= hue).count();
    gains[i] + (gains[i + 1] - gains[i]) * (hue - hues[i]) / (hues[i + 1] - hues[i])
}

pub fn colour(mut x: Colour, r: &Recipe) -> Colour {
    if r.is("MONO") {
        return x;
    }
    let hues = (!r.vivid.is_empty()).then(|| {
        let gain = |i: usize| {
            let v = r.vivid.iter().find(|(h, _)| *h == HUES[i % 7].0).map_or(0.0, |(_, v)| *v);
            (1.0 + v * if v > 0.0 { 0.015 } else { 0.01 }) as f32 // 0 à -100, 1 à zéro, 2,5 à +100
        };
        (std::array::from_fn(|i| if i < 7 { HUES[i].1 as f32 } else { 360.0 }), std::array::from_fn(gain))
    });
    let plan = ColourPlan {
        power: ["red", "green", "blue"].map(|c| math::pow(2.0, -r.get(c) / 50.0) as f32),
        degreen: (r.get("degreen") / 100.0) as f32,
        boost: (1.5 * math::pow(r.get("saturation") / 50.0, 1.3)) as f32,
        hues,
    };
    let mut rgb = take_sky(&mut x);
    each_row(&mut rgb, |_, mut rgb| colour_row(&plan, &mut rgb));
    Colour { sky: Arc::new(rgb), ..x }
}

// --------------------------------------------------------------- contraste

/// Éclat du ciel.
pub fn measure_tone(sky: &Rgb) -> f64 {
    percentile(&mut grey(sky, f32::MIN).data, 25.0)
}

/// Courbe en S : assombrit sous le pivot, éclaircit au-dessus, fixe 0, pivot et 1.
#[inline(always)]
fn tone_body(pivot: f32, k: f32, rgb: &mut [&mut [f32]; 3]) {
    let [r, g, b] = rgb;
    let n = r.len();
    let (g, b) = (&mut g[..n], &mut b[..n]);
    for i in 0..n {
        let (p, q, s) = (r[i].max(0.0), g[i].max(0.0), b[i].max(0.0));
        let y = (p + q + s) / 3.0;
        let dark = y < pivot;
        let (at, side) = if dark { (y, pivot) } else { (1.0 - y, 1.0 - pivot) };
        let bent = side * pow(at / side, k);
        let ratio = (if dark { bent } else { 1.0 - bent }) / y.max(1e-3);
        (r[i], g[i], b[i]) = (clip(p * ratio), clip(q * ratio), clip(s * ratio));
    }
}

dispatch! { fn tone_row(pivot: f32, k: f32, rgb: &mut [&mut [f32]; 3]) => tone_body }

pub fn tone(mut x: Colour, r: &Recipe, sky: f64) -> Colour {
    let pivot = (1.6 * sky).max(0.12).min(0.45) as f32;
    let k = (1.0 + 1.3 * r.get("contrast") / 100.0) as f32;
    let mut rgb = take_sky(&mut x);
    each_row(&mut rgb, |_, mut rgb| tone_row(pivot, k, &mut rgb));
    Colour { sky: Arc::new(rgb), ..x }
}

// --------------------------------------------------------------- étoiles

struct StarPlan {
    colour: f32,
    /// Exposant et éclat ; None = étoiles entières
    fade: Option<(f32, f32)>,
}

#[inline(always)]
fn star_body(plan: &StarPlan, layers: &[([&[u16]; 3], f32)], rgb: &mut [&mut [f32]; 3]) {
    let width = rgb[0].len();
    let mut at = 0;
    while at < width {
        let n = LANES.min(width - at);
        let mut sum = [[0.0f32; LANES]; 3];
        for (layer, weight) in layers {
            let mut packed = [[0u16; LANES]; 3];
            packed.iter_mut().zip(layer).for_each(|(p, l)| p[..n].copy_from_slice(&l[at..at + n]));
            if packed.iter().flatten().all(|v| *v == 0) {
                continue;
            }
            let mut c = [[0.0f32; LANES]; 3];
            for i in 0..LANES {
                let (r, g, b) = (unpack(packed[0][i]), unpack(packed[1][i]), unpack(packed[2][i]));
                let y = (r + g + b) / 3.0;
                c[0][i] = clip(y + (r - y) * plan.colour);
                c[1][i] = clip(y + (g - y) * plan.colour);
                c[2][i] = clip(y + (b - y) * plan.colour);
            }
            for (sum, c) in sum.iter_mut().zip(&mut c) {
                if let Some((power, light)) = plan.fade {
                    c.iter_mut().for_each(|v| *v = (pow(*v, power) * light).min(1.0));
                }
                (0..LANES).for_each(|i| sum[i] += weight * c[i]);
            }
        }
        for (o, sum) in rgb.iter_mut().zip(&sum) {
            let o = &mut o[at..at + n];
            // Dernière étape : un négatif resté jusqu'ici deviendrait presque blanc en 16 bits
            (0..n).for_each(|i| o[i] = 1.0 - (1.0 - clip(o[i])) * (1.0 - sum[i]));
        }
        at += n;
    }
}

dispatch! { fn star_row(plan: &StarPlan, layers: &[([&[u16]; 3], f32)], rgb: &mut [&mut [f32]; 3]) => star_body }

/// `amount`, `colour` : 0..100 ; 100 et 50 redonnent les étoiles telles quelles.
pub fn stars(mut x: Colour, amount: f64, colour: f64, step: usize) -> Colour {
    let amount = amount / 100.0;
    let mut rgb = take_sky(&mut x);
    let layers: &[[Plane<u16>; 3]] = if amount > 0.0 { &x.stars } else { &[] };
    let weights: Vec<f32> = if layers.len() > 1 {
        shares(step).iter().map(|n| (*n as f64 / (step * step) as f64) as f32).collect()
    } else {
        vec![1.0]
    };
    let plan = StarPlan {
        colour: (colour / 50.0) as f32,
        // Le curseur efface d'abord les petites, puis amincit les grosses
        fade: (amount < 1.0).then(|| ((1.0 + 1.2 * (1.0 - amount)) as f32, math::pow(amount, 0.6) as f32)),
    };
    each_row(&mut rgb, |y, mut rgb| {
        let layers: Vec<([&[u16]; 3], f32)> =
            layers.iter().zip(&weights).map(|(l, w)| (std::array::from_fn(|c| l[c].row(y)), *w)).collect();
        star_row(&plan, &layers, &mut rgb);
    });
    Colour { sky: Arc::new(rgb), stars: Arc::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrocraft_core::json;

    #[test]
    fn les_paquets_couvrent_tout_le_bloc() {
        for step in 1..12 {
            assert_eq!(shares(step).iter().sum::<usize>(), step * step);
        }
        let mut block: Vec<f32> = (0..16).map(|v| (v * 7 % 16) as f32).collect();
        let mut out = [0.0; 3];
        packets(&mut block, &[1, 4, 11], &mut out);
        assert_eq!(out, [15.0, 12.5, 5.0]);
    }

    #[test]
    fn la_teinte_se_referme_sur_le_cercle() {
        let circle = std::array::from_fn(|i| if i < 7 { HUES[i].1 as f32 } else { 360.0 });
        let hues = (circle, [2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0]);
        assert_eq!(by_hue(&hues, 1.0, 0.0, 0.0), 2.0);
        assert!(by_hue(&hues, 1.0, 0.0, 0.2) > 1.0); // un peu vers le magenta
        assert_eq!(by_hue(&hues, 0.0, 1.0, 0.0), 1.0);
    }
    /// D'une teinte à la suivante, même autour du rouge, la saturation varie en douceur.
    #[test]
    fn les_teintes_n_ont_pas_de_marche() {
        let circle = std::array::from_fn(|i| if i < 7 { HUES[i].1 as f32 } else { 360.0 });
        let mut gains = [1.0; 8];
        (gains[0], gains[6], gains[7]) = (2.5, 0.0, 2.5); // rouge à +100, magenta à -100
        let gain: Vec<f32> = (0..360).map(|turn| {
            let [r, g, b] = [0.0, 120.0, 240.0].map(|k| (0.5 + 0.2 * math::cos((turn as f64 - k).to_radians())) as f32);
            by_hue(&(circle, gains), r, g, b)
        }).collect();
        assert!((gain[0] - 2.5).abs() < 0.01 && gain[300].abs() < 0.01);
        assert!((0..360).all(|i| (gain[i] - gain[(i + 1) % 360]).abs() < 0.06));
    }

    fn recipe(raw: astrocraft_core::Value) -> Recipe {
        Recipe::read(&raw)
    }

    fn owned_names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// Couleur d'un pixel d'après l'éclat étiré de chaque pile.
    fn mixed(r: &Recipe, names: &[&str], levels: &[f32]) -> [f32; 3] {
        let lanes: Vec<Lane> = levels.iter().map(|v| [*v; LANES]).collect();
        let mut out = [[0.0; LANES]; 3];
        Composer::new(r.model(), r, &owned_names(names), r.is("CUSTOM")).compose(&lanes, &mut [0.0; LANES], false, &mut out);
        out.map(|c| c[0])
    }

    /// Ha égal partout : le soufre donne l'orangé, l'oxygène le bleu, et le ciel reste neutre.
    #[test]
    fn bleu_et_orange() {
        let r = recipe(json!({"palette": "BLUEGOLD"}));
        let sky = sky_target(&r) as f32;
        let colour = |s: f32, h: f32, o: f32| mixed(&r, &["SII", "Ha", "OIII"], &[sky + s, sky + h, sky + o]);
        let [r0, g0, b0] = colour(0.0, 0.0, 0.0);
        assert!((r0 - g0).abs() < 1e-6 && (g0 - b0).abs() < 1e-6);
        let [red, green, blue] = colour(0.25, 0.3, 0.1);
        assert!(red > green && green > blue);
        let [red, green, blue] = colour(0.1, 0.3, 0.3);
        assert!(blue > green && green > red);
    }

    /// Une part négative retire ; elle est bornée à -4.
    #[test]
    fn une_part_negative_retire() {
        let r = recipe(json!({"palette": "CUSTOM", "mix": {"Ha": [1, 0, -9], "OIII": [-0.5, 0, 1]}}));
        let [red, green, blue] = mixed(&r, &["Ha", "OIII"], &[0.6, 0.4]);
        assert!((red - 0.4).abs() < 1e-6 && green.abs() < 1e-6 && (blue + 2.0).abs() < 1e-6);
    }

    fn plane_of(rgb: &[[f32; 3]]) -> Colour {
        let sky = std::array::from_fn(|c| Plane::from_vec(rgb.len(), 1, rgb.iter().map(|p| p[c]).collect()));
        Colour { sky: Arc::new(sky), stars: Arc::default() }
    }

    /// Chaque curseur de couleur n'agit que sur la sienne ; à zéro, rien ne change.
    #[test]
    fn la_saturation_se_regle_couleur_par_couleur() {
        let spread = |vivid: astrocraft_core::Value| {
            let r = recipe(json!({"palette": "CUSTOM", "degreen": 0, "vivid": vivid}));
            let out = colour(plane_of(&[[0.6, 0.45, 0.3], [0.2, 0.3, 0.7]]), &r);
            [0, 1].map(|i| {
                let v = [0, 1, 2].map(|c| out.sky[c].data[i]);
                v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min)
            })
        };
        let same = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let plain = spread(json!({}));
        assert_eq!(spread(json!({"blue": 0, "orange": 0})), plain);
        let less = spread(json!({"orange": -100}));
        assert!(less[0] < 0.02 && same(less[1], plain[1]));
        let more = spread(json!({"blue": 30, "cyan": 30}));
        assert!(more[1] > 1.1 * plain[1] && same(more[0], plain[0]));
    }

    fn noise(seed: u64, w: usize, h: usize, force: f32) -> Plane {
        let mut a = Plane::new(w, h);
        astrocraft_native::grain::grain(seed, w, &[(0.0, force)], &mut a.data);
        a
    }

    fn stack(name: &str, sky: Plane, light: Option<Plane>) -> Stack {
        Stack { name: name.into(), sky: Arc::new(sky), lights: Arc::new(light.into_iter().collect()), unit: 1.0 }
    }

    /// Bruité ou non, un ciel garde la même couleur moyenne : l'export ressemble à l'aperçu.
    #[test]
    fn le_grain_ne_teinte_pas_le_ciel() {
        let gases = ["SII", "Ha", "OIII"];
        let curves: Vec<Curve> = gases.iter().map(|n| Curve { name: n.to_string(), black: -0.1, white: 2.4, m: 0.2, peak: 0.0 }).collect();
        for (palette, _) in PALETTES.iter().filter(|(_, need)| need.iter().all(|n| gases.contains(n))) {
            let r = recipe(json!({"palette": palette}));
            let colour = |force: f32| {
                let stacks = gases.iter().enumerate()
                    .map(|(i, n)| stack(n, noise(i as u64 + 1, 300, 300, force).map(|v| 0.02 + v), None)).collect();
                let out = light(Linear::whole(stacks), &r, &curves, 1);
                [0, 1, 2].map(|c| out.sky[c].data.iter().map(|v| *v as f64).sum::<f64>() / 90000.0)
            };
            let (clean, grainy) = (colour(0.0), colour(0.06));
            assert!((0..3).all(|c| (clean[c] - grainy[c]).abs() < 0.012), "{palette} {clean:?} {grainy:?}");
        }
    }

    /// Le continuum est soustrait : seule la nébuleuse gagne du rouge, ni les étoiles ni le noyau.
    #[test]
    fn l_hydrogene_ne_rougit_que_la_nebuleuse() {
        let (w, h) = (600, 400);
        let spot = |cx: f64, cy: f64, s: f64, height: f64| {
            Plane::from_fn(w, h, |x, y| {
                (height * math::exp(-((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)) / 2.0 / s / s)) as f32
            })
        };
        let (core, cloud) = (spot(150.0, 200.0, 30.0, 0.03), spot(430.0, 200.0, 40.0, 1.0));
        let mut stars = Plane::new(w, h);
        for i in 0..120usize {
            let (x, y) = (20 + i * 197 % 560, 20 + i * 131 % 360);
            let one = 0.05 + 0.55 * (i as f32 / 120.0);
            for v in y - 8..y + 9 {
                for u in x - 8..x + 9 {
                    let far = ((u as f64 - x as f64).powi(2) + (v as f64 - y as f64).powi(2)) / 2.0 / 2.25;
                    stars.data[v * w + u] += one * math::exp(-far) as f32;
                }
            }
        }
        let names = owned_names(&["R", "G", "B", "Ha"]);
        let stacks: Vec<Stack> = [(1.2, 0.0036, 1.0), (1.0, 0.0, 1.0), (0.7, 0.0, 1.0), (0.072, 0.004, 0.06)].iter().enumerate()
            .map(|(i, &(k, gas, shine))| {
                let mut sky = noise(i as u64 + 1, w, h, 2e-4);
                zip_rows(&mut sky, &core, |a, b| *a += k * b);
                zip_rows(&mut sky, &cloud, |a, b| *a += gas * b);
                stack(&names[i], sky, Some(stars.map(|v| v * shine)))
            }).collect();
        // Éclat moyen, dans le rouge, de l'endroit où `place` dépasse `least`
        let mean = |a: &[f32], place: &Plane, least: f32| {
            let kept: Vec<f64> = a.iter().zip(&place.data).filter(|(_, p)| **p > least).map(|(v, _)| *v as f64).collect();
            kept.iter().sum::<f64>() / kept.len() as f64
        };
        let red = |name: &str| {
            let r = recipe(json!({"palette": name}));
            let x = Linear::whole(stacks.clone());
            let units = measure_palette(&x, &r, &names);
            let out = palette(x, &r, &units, &names);
            let red = out.get("R").expect("le rouge").clone();
            [mean(&red.sky.data, &cloud, 0.6), mean(&red.sky.data, &core, 0.02), mean(&out.light(&red), &stars, 0.05)]
        };
        let (plain, rich) = (red("RGB3"), red("HARGB"));
        assert!(rich[0] > 4.0 * plain[0], "{plain:?} {rich:?}");
        assert!((rich[1] / plain[1] - 1.0).abs() < 0.02, "{plain:?} {rich:?}");
        assert!((rich[2] / plain[2] - 1.0).abs() < 0.01, "{plain:?} {rich:?}");
    }

    /// La couche d'étoiles garde l'éclat du halo, pas son grain.
    #[test]
    fn un_halo_sans_grain() {
        let (size, force) = (400, 0.003f32);
        let far = |x: usize, y: usize| math::hypot(x as f64 - 200.0, y as f64 - 200.0);
        // Grain légèrement flou, comme après l'alignement
        let mut sky = Plane::new(size, size);
        astrocraft_native::grain::grain(1, size, &[(0.7, force)], &mut sky.data);
        let halo = |r: f64| 0.06 * math::exp(-r / 14.0);
        let mut other = Plane::new(size, size); // le grain du ciel reconstruit n'est pas celui de l'image
        astrocraft_native::grain::grain(2, size, &[(0.7, force)], &mut other.data);
        let full = Plane::from_fn(size, size, |x, y| {
            let r = far(x, y);
            sky.at(x, y) + (3.0 * math::exp(-r * r / 60.0) + halo(r)) as f32
        });
        let light = star_light(&other, full, force as f64, None);
        let smooth = gaussian(&light, 2.0);
        let (mut grain, mut gap) = (Vec::new(), Vec::new());
        for y in 0..size {
            for x in 0..size {
                let r = far(x, y);
                if r > 28.0 && r < 45.0 {
                    grain.push(light.at(x, y) - smooth.at(x, y));
                    gap.push(light.at(x, y) - halo(r) as f32);
                }
            }
        }
        assert!(stats::mad(&grain) < 0.25 * force as f64, "{}", stats::mad(&grain) / force as f64);
        assert!(stats::median(&gap).abs() < 0.6 * force as f64, "{}", stats::median(&gap) / force as f64);
    }
}
