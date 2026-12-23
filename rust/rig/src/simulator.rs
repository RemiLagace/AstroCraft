//! Télescope simulé : essayer toute l'application sans matériel ni ciel dégagé.
//!
//! Le ciel est toujours le même au même endroit : deux poses d'une cible montrent les mêmes
//! étoiles, légèrement décalées et tournées, comme avec un vrai télescope. Ce sont aussi celles de
//! la version Python.

use crate::base::{lock, Camera, Driver, Event, Focuser, Frame, Mount, Names, State};
use crate::random::Random;
use crate::sky::{self, dot, norm, separation, unit};
use astrocraft_core::cv::{resize_cubic, warp, Border, Inter};
use astrocraft_core::fits::Card;
use astrocraft_core::{Plane, Result};
use rayon::prelude::*;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

pub const WIDTH: usize = 1600;
pub const HEIGHT: usize = 1064;
const SCALE: f64 = 2.0 / 3600.0; // degrés par pixel

struct Glass {
    name: &'static str,
    sky: f64,   // fond du ciel, électrons/s
    stars: f64, // lumière des étoiles, électrons/s
    mix: [f32; 4], // part de chaque raie (Ha, OIII, SII) et de lumière continue
}

const fn glass(name: &'static str, sky: f64, stars: f64, mix: [f32; 4]) -> Glass {
    Glass { name, sky, stars, mix }
}

const FILTERS: [Glass; 7] = [
    glass("L", 6.0, 1.0, [1.0, 1.0, 0.6, 1.0]),
    glass("R", 2.0, 0.36, [0.9, 0.0, 0.6, 0.35]),
    glass("G", 2.2, 0.36, [0.0, 0.6, 0.0, 0.33]),
    glass("B", 1.6, 0.32, [0.05, 0.5, 0.0, 0.32]),
    glass("Ha", 0.12, 0.2, [0.9, 0.0, 0.0, 0.03]),
    glass("OIII", 0.16, 0.18, [0.0, 0.9, 0.0, 0.03]),
    glass("SII", 0.12, 0.16, [0.0, 0.0, 0.9, 0.03]),
];
const OFFSET: f32 = 500.0;
const READ_NOISE: f32 = 2.5;
const BEST_FOCUS: i64 = 25000;
const FOCUS_MAX: i64 = 50000;
const STARS_PER_DEG2: f64 = 4500.0;
const CELL: f64 = 0.5; // le ciel est découpé en cases ; chacune a son propre tirage d'étoiles
const MAP: usize = 768; // côté de la carte de nébuleuse
const SLEW_RATE: f64 = 25.0; // degrés par seconde

fn crc32(text: &str) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(text.as_bytes());
    c.sum()
}

struct Star {
    ra: f64,
    dec: f64,
    flux: f64,
}

/// Étoiles autour d'un point, identiques à chaque appel.
fn stars(ra: f64, dec: f64, radius: f64) -> Vec<Star> {
    let mut out = Vec::new();
    for i in ((dec - radius) / CELL).floor() as i64..=((dec + radius) / CELL).floor() as i64 {
        let (low, high) = ((i as f64 * CELL).max(-90.0), ((i + 1) as f64 * CELL).min(90.0));
        if low >= high {
            continue;
        }
        // Moins de cases près des pôles, pour garder des cases à peu près carrées
        let middle = ((low + high) / 2.0).to_radians().cos();
        let count = ((360.0 * middle / CELL).round_ties_even() as i64).max(1);
        let width = 360.0 / count as f64;
        let near = (radius / low.abs().max(high.abs()).to_radians().cos().max(1e-3)).min(180.0);
        let (first, last) = (((ra - near) / width).floor() as i64, ((ra + near) / width).floor() as i64);
        for j in first..=last.min(first + count - 1) {
            let j = j.rem_euclid(count);
            let mut rng = Random::new(&[crc32("etoiles"), (i + 1000) as u32, j as u32]);
            let n = ((STARS_PER_DEG2 * CELL * width * middle).round_ties_even() as usize).max(1);
            // Beaucoup de faibles, peu de brillantes
            let flux: Vec<f64> = (0..n).map(|_| 30.0 / rng.unit().max(1e-3)).collect();
            let ra: Vec<f64> = (0..n).map(|_| (j as f64 + rng.unit()) * width).collect();
            let dec = (0..n).map(|_| rng.uniform(low, high));
            out.extend(dec.zip(ra).zip(flux).map(|((dec, ra), flux)| Star { ra, dec, flux }));
        }
    }
    out
}

/// Projection sur le plan de l'image : décalages (est, nord) en degrés.
fn project(ra: f64, dec: f64, ra0: f64, dec0: f64) -> Option<(f64, f64)> {
    let v = unit(ra, dec);
    let ((sa, ca), (sd, cd)) = (ra0.to_radians().sin_cos(), dec0.to_radians().sin_cos());
    let depth = dot(v, unit(ra0, dec0));
    (depth > 0.5).then(|| {
        ((dot(v, [-sa, ca, 0.0]) / depth).to_degrees(), (dot(v, [-sd * ca, -sd * sa, cd]) / depth).to_degrees())
    })
}

struct Object {
    key: String,
    ra: f64,
    dec: f64,
    size: f64,
    kind: String,
}

/// Ce qu'on voit dans cette direction : une cible du catalogue, sinon un objet inventé.
fn object_near(ra: f64, dec: f64) -> Object {
    let place = |c: &serde_json::Value| (sky::number(c, "ra"), sky::number(c, "dec"));
    let far = |c: &serde_json::Value| separation(ra, dec, place(c).0, place(c).1);
    let best = sky::catalogue().iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    if let Some(c) = best.filter(|c| far(c) < 1.0) {
        let text = |k: &str| c[k].as_str().unwrap_or("").to_string();
        return Object { key: text("id"), ra: place(c).0, dec: place(c).1, size: sky::number(c, "size"), kind: text("kind") };
    }
    let (ra, dec) = (ra.round_ties_even(), dec.round_ties_even().clamp(-90.0, 90.0));
    Object { key: format!("{},{}", ra as i64, dec as i64), ra, dec, size: 40.0, kind: "nebula".into() }
}

/// Volutes : somme de bruits lissés, de plus en plus fins.
fn clouds(rng: &mut Random, finest: f64) -> Vec<f32> {
    let mut total = vec![0f32; MAP * MAP];
    let (mut sigma, mut weight) = (MAP as f64 / 6.0, 1.0);
    while sigma >= finest {
        let small = ((MAP as f64 / sigma * 3.0) as usize).max(8);
        let noise = Plane::from_vec(small, small, (0..small * small).map(|_| rng.standard() as f32).collect());
        let layer = resize_cubic(&noise, MAP, MAP);
        total.iter_mut().zip(&layer.data).for_each(|(t, v)| *t += weight as f32 * v);
        (sigma, weight) = (sigma / 2.0, weight * 0.6);
    }
    let n = total.len() as f64;
    let mean = total.iter().map(|v| *v as f64).sum::<f64>() / n;
    let spread = (total.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>() / n).sqrt();
    total.iter().map(|v| ((*v as f64 - mean) / spread) as f32).collect()
}

/// Cartes (Ha, OIII, SII, continu) d'un objet, et degrés par pixel de carte.
struct Maps {
    planes: [Vec<f32>; 4],
    step: f64,
}

fn draw_maps(key: &str, size: f64, kind: &str) -> Maps {
    let mut rng = Random::new(&[crc32(key)]);
    let radius = (size / 2.0).max(3.0).min(20.0) / 60.0; // l'objet doit tenir dans le champ
    let span = radius * 4.5;
    let axis = |i: usize| ((-1.0 + 2.0 * i as f64 / (MAP - 1) as f64) * span / 2.0 / radius) as f32;
    let (sin, cos) = rng.uniform(0.0, PI).sin_cos();
    let (sin, cos) = (sin as f32, cos as f32);
    // (x, y) droits et (u, v) tournés de chaque point
    let place = |i: usize| {
        let (x, y) = (axis(i % MAP), axis(i / MAP));
        (x, y, x * cos + y * sin, y * cos - x * sin)
    };
    let fill = |f: &(dyn Fn(usize) -> f32 + Sync)| (0..MAP * MAP).into_par_iter().map(f).collect::<Vec<f32>>();
    let nothing = || vec![0f32; MAP * MAP];
    let planes = match kind {
        "galaxy" => {
            let (dust, pink) = (clouds(&mut rng, 3.0), clouds(&mut rng, 3.0));
            let disc = fill(&|i| {
                let (_, _, u, v) = place(i);
                let v = v * 2.2; // disque vu de biais
                let (r, phi) = (u.hypot(v), v.atan2(u));
                let arms = 1.0 + 0.6 * (2.0 * phi - 7.0 * (r + 0.08).ln()).cos();
                (-3.0 * r).exp() * arms * (0.25 * dust[i]).exp()
            });
            let light = fill(&|i| {
                let (_, _, u, v) = place(i);
                14.0 * disc[i] + 40.0 * (-14.0 * u.hypot(v * 2.2)).exp()
            });
            [fill(&|i| 1.2 * disc[i] * pink[i].max(0.0)), nothing(), nothing(), light] // régions roses
        }
        "cluster" => {
            let light = fill(&|i| {
                let (x, y, _, _) = place(i);
                2.5 * (-6.0 * x.hypot(y)).exp()
            });
            [nothing(), nothing(), nothing(), light]
        }
        _ => {
            let (edge, wisps) = (clouds(&mut rng, 12.0), clouds(&mut rng, 2.5));
            let (lanes, veil) = (clouds(&mut rng, 6.0), clouds(&mut rng, 4.0));
            let r = fill(&|i| {
                let (_, _, u, v) = place(i);
                u.hypot(v * 1.25) + 0.16 * edge[i]
            });
            let wisps = fill(&|i| (0.45 * wisps[i]).exp());
            // Poussières sombres
            let lanes = fill(&|i| 1.0 - 0.75 / (1.0 + (-(lanes[i] - 1.0) * 5.0).exp()));
            let body = fill(&|i| 1.0 / (1.0 + ((r[i] - 0.9) * 7.0).exp()));
            [
                fill(&|i| 3.0 * body[i] * wisps[i] * lanes[i]), // hydrogène : partout
                fill(&|i| 2.2 * (-(r[i] / 0.5).powi(2)).exp() * (0.3 * veil[i]).exp() * lanes[i]),
                // Soufre : au bord
                fill(&|i| 1.8 * (-((r[i] - 0.85) / 0.17).powi(2)).exp() * wisps[i] * lanes[i]),
                fill(&|i| 0.5 * body[i]),
            ]
        }
    };
    Maps { planes, step: span / MAP as f64 }
}

fn object_maps(o: &Object) -> Arc<Maps> {
    static RECENT: Mutex<Vec<(String, Arc<Maps>)>> = Mutex::new(Vec::new());
    if let Some((_, maps)) = lock(&RECENT).iter().find(|(k, _)| *k == o.key) {
        return maps.clone();
    }
    let maps = Arc::new(draw_maps(&o.key, o.size, &o.kind));
    let mut recent = lock(&RECENT);
    recent.insert(0, (o.key.clone(), maps.clone()));
    recent.truncate(4);
    maps
}

/// Toujours les mêmes, comme sur un vrai capteur : place et électrons/s.
fn hot_pixels() -> &'static [(usize, f32)] {
    static LIST: OnceLock<Vec<(usize, f32)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut rng = Random::new(&[4242]);
        let n = WIDTH * HEIGHT / 15000;
        let places: Vec<u32> = (0..n).map(|_| rng.below((WIDTH * HEIGHT) as u32)).collect();
        places.into_iter().map(|p| (p as usize, 10f64.powf(rng.uniform(-1.0, 1.3)) as f32)).collect()
    })
}

/// Dessine les étoiles (x, y, éclat) ; profil de Moffat, plus réaliste qu'une gaussienne.
fn add_stars(image: &mut [f32], list: &[(f64, f64, f64)], sigma: f64, trail: Option<(f64, f64)>) {
    let (count, trail) = (if trail.is_some() { 9 } else { 1 }, trail.unwrap_or_default());
    let alpha2 = (sigma * 1.75).powi(2);
    let top = 2.0 / (PI * alpha2) / count as f64;
    let mut light = vec![0f64; image.len()];
    for &(x, y, flux) in list {
        // Seules les brillantes méritent un grand timbre
        let half = (sigma * if flux > 2000.0 { 11.0 } else { 5.0 }).ceil();
        if x <= -half || x >= WIDTH as f64 + half || y <= -half || y >= HEIGHT as f64 + half {
            continue;
        }
        for i in 0..count {
            let step = if count > 1 { i as f64 / 8.0 - 0.5 } else { 0.0 };
            let (sx, sy) = (x + step * trail.0, y + step * trail.1);
            let (ix, iy, half) = (sx.round_ties_even() as i64, sy.round_ties_even() as i64, half as i64);
            for py in (iy - half).max(0)..(iy + half + 1).min(HEIGHT as i64) {
                for px in (ix - half).max(0)..(ix + half + 1).min(WIDTH as i64) {
                    let r2 = (px as f64 - sx).powi(2) + (py as f64 - sy).powi(2);
                    light[py as usize * WIDTH + px as usize] += flux * top * (1.0 + r2 / alpha2).powi(-3);
                }
            }
        }
    }
    image.iter_mut().zip(light).for_each(|(p, v)| *p += v as f32);
}

/// Une pose de `seconds` secondes ; `number` règle la dérive, le bruit et les accidents.
pub fn render(ra: f64, dec: f64, filter: usize, seconds: f64, number: u32, defocus: f64) -> Vec<u16> {
    let mut rng = Random::new(&[crc32("pose"), number]);
    let (cloudy, trailed) = (number % 11 == 7, number % 17 == 12);
    let glass = &FILTERS[filter];
    let n = number as f64;
    // Petite dérive d'une pose à l'autre, plus une légère rotation du champ
    let dx = 14.0 * (n / 9.0).sin() + rng.normal(0.0, 1.5);
    let dy = 10.0 * (n / 13.0 + 1.0).sin() + rng.normal(0.0, 1.5);
    let (sin, cos) = (0.25 * (n / 40.0).sin() + rng.normal(0.0, 0.01)).to_radians().sin_cos();
    let clear = if cloudy { 0.2 } else { rng.uniform(0.94, 1.0) };

    // Nord en haut, est à gauche, première ligne en haut
    let to_pixel = |east: f64, north: f64| {
        let (u, v) = (-east / SCALE, -north / SCALE);
        (cos * u - sin * v + WIDTH as f64 / 2.0 + dx, sin * u + cos * v + HEIGHT as f64 / 2.0 + dy)
    };

    let object = object_near(ra, dec);
    let maps = object_maps(&object);
    let mut glow = Plane::new(MAP, MAP);
    for (plane, k) in maps.planes.iter().zip(glass.mix).filter(|(_, k)| *k > 0.0) {
        glow.data.iter_mut().zip(plane).for_each(|(g, v)| *g += v * k);
    }
    let (e0, n0) = project(object.ra, object.dec, ra, dec).unwrap_or_default();
    let (middle, step) = (MAP as f64 / 2.0, maps.step);
    let corner = |x: f64, y: f64| to_pixel(e0 - (x - middle) * step, n0 - (y - middle) * step);
    let (o, a, b) = (corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0));
    let matrix = [a.0 - o.0, b.0 - o.0, o.0, a.1 - o.1, b.1 - o.1, o.1, 0.0, 0.0, 1.0];
    let mut image = warp(&glow, &matrix, WIDTH, HEIGHT, Inter::Linear, Border::Constant(0.0)).data;
    let gain = (0.35 * clear * seconds) as f32;
    image.iter_mut().for_each(|v| *v *= gain);

    let mut list = stars(ra, dec, 0.55);
    if object.kind == "cluster" {
        let mut local = Random::new(&[crc32(&object.key).wrapping_add(1)]);
        let spread = (object.size / 2.0).max(4.0).min(18.0) / 60.0 * 0.4;
        let wide = object.dec.to_radians().cos().max(0.05);
        let east: Vec<f64> = (0..900).map(|_| object.ra + local.normal(0.0, spread) / wide).collect();
        let north: Vec<f64> = (0..900).map(|_| (object.dec + local.normal(0.0, spread)).clamp(-90.0, 90.0)).collect();
        list.extend(east.into_iter().zip(north).map(|(ra, dec)| Star { ra, dec, flux: 25.0 / local.unit().max(0.01) }));
    }
    let light = glass.stars * clear * seconds;
    let placed: Vec<_> = list
        .iter()
        .filter_map(|s| {
            let (east, north) = project(s.ra, s.dec, ra, dec)?;
            let (x, y) = to_pixel(east, north);
            Some((x, y, s.flux * light))
        })
        .collect();
    let sigma = (1.2 * rng.uniform(0.97, 1.1)).hypot(defocus);
    let (s, c) = rng.uniform(0.0, 2.0 * PI).sin_cos();
    add_stars(&mut image, &placed, sigma.min(6.0), trailed.then_some((14.0 * c, 14.0 * s)));

    // Pollution lumineuse : plus forte vers le bas
    let base = (glass.sky * seconds * if cloudy { 1.7 } else { 1.0 }) as f32;
    for (y, row) in image.chunks_mut(WIDTH).enumerate() {
        let ramp = (0.9 + 0.25 * y as f64 / (HEIGHT - 1) as f64) as f32;
        row.iter_mut().for_each(|v| *v += ramp * base + (0.005 * seconds) as f32);
    }
    for (place, rate) in hot_pixels() {
        image[*place] += rate * seconds as f32;
    }
    image
        .into_iter()
        .map(|v| {
            let v = v + (rng.standard32() * (v + READ_NOISE * READ_NOISE).sqrt() + OFFSET);
            v.round_ties_even().clamp(0.0, 65535.0) as u16
        })
        .collect()
}

struct Inside {
    mount: Mount,
    focus: i64,
    focusing: bool,
    filter: usize,
    number: u32,
}

pub struct Simulator {
    speed: f64,
    real: bool,
    inside: Mutex<Inside>,
}

impl Simulator {
    pub fn new(speed: f64) -> Simulator {
        Simulator {
            speed,
            real: false,
            inside: Mutex::new(Inside {
                mount: Mount { ra: 0.0, dec: 89.0, tracking: false, slewing: false, parked: false },
                focus: BEST_FOCUS + 250, // presque net : il reste un réglage à apprendre
                focusing: false,
                filter: 0,
                number: 0,
            }),
        }
    }

    /// Se dit fait de vrai matériel : pour essayer les protections.
    #[cfg(test)]
    pub fn like_real(speed: f64) -> Simulator {
        Simulator { real: true, ..Simulator::new(speed) }
    }

    fn pause(&self, seconds: f64, cancel: &Event) -> Result<()> {
        cancel.wait(seconds);
        cancel.check()
    }

    fn travel(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        let start = {
            let mut inside = lock(&self.inside);
            inside.mount.slewing = true;
            unit(inside.mount.ra, inside.mount.dec)
        };
        let end = unit(ra, dec);
        let far = dot(start, end).clamp(-1.0, 1.0).acos().to_degrees();
        let duration = (far / SLEW_RATE).max(0.4) * 60.0 / self.speed.max(60.0);
        let began = Instant::now();
        let outcome = loop {
            let done = began.elapsed().as_secs_f64() / duration;
            if done >= 1.0 {
                break Ok(());
            }
            let v: sky::Vector = std::array::from_fn(|i| start[i] + (end[i] - start[i]) * done);
            let length = norm(v).max(1e-6);
            {
                let mut inside = lock(&self.inside);
                inside.mount.ra = v[1].atan2(v[0]).to_degrees().rem_euclid(360.0);
                inside.mount.dec = (v[2] / length).clamp(-1.0, 1.0).asin().to_degrees();
            }
            if let Err(e) = self.pause((duration / 5.0).min(0.05), cancel) {
                break Err(e);
            }
        };
        let mut inside = lock(&self.inside);
        inside.mount.slewing = false;
        if outcome.is_ok() {
            (inside.mount.ra, inside.mount.dec) = (ra, dec);
        }
        outcome
    }
}

impl Driver for Simulator {
    fn name(&self) -> &'static str {
        "simulator"
    }

    fn real(&self) -> bool {
        self.real
    }

    fn speed(&self) -> f64 {
        self.speed
    }

    fn names(&self) -> Names {
        let name = || Some("AstroCraft Simulator".to_string());
        Names { mount: name(), camera: name(), wheel: name(), focuser: name() }
    }

    fn filters(&self) -> Vec<String> {
        FILTERS.iter().map(|f| f.name.into()).collect()
    }

    fn status(&self) -> State {
        let inside = lock(&self.inside);
        State {
            mount: Some(inside.mount.clone()),
            camera: Some(Camera { width: Some(WIDTH as i64), height: Some(HEIGHT as i64), temperature: Some(-10.0) }),
            filter: Some(inside.filter as i64),
            focuser: Some(Focuser { position: Some(inside.focus), max: Some(FOCUS_MAX), moving: inside.focusing }),
        }
    }

    fn abort(&self) -> Result<()> {
        // Les boucles s'arrêtent d'elles-mêmes : `cancel` est levé avant cet appel.
        self.stop_tracking()
    }

    fn stop_tracking(&self) -> Result<()> {
        lock(&self.inside).mount.tracking = false;
        Ok(())
    }

    fn slew(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        self.travel(ra, dec, cancel)?;
        // `stop()` a pu passer juste avant : ne pas relancer le suivi derrière son dos
        let mut inside = lock(&self.inside);
        inside.mount.tracking = !cancel.is_set();
        Ok(())
    }

    fn park(&self, cancel: &Event) -> Result<()> {
        self.stop_tracking()?;
        self.travel(0.0, 89.0, cancel)?;
        lock(&self.inside).mount.parked = true;
        Ok(())
    }

    fn unpark(&self, _: &Event) -> Result<()> {
        lock(&self.inside).mount.parked = false;
        Ok(())
    }

    fn move_focus(&self, position: i64, cancel: &Event) -> Result<()> {
        lock(&self.inside).focusing = true;
        let outcome = loop {
            if lock(&self.inside).focus == position {
                break Ok(());
            }
            if let Err(e) = self.pause(0.02, cancel) {
                break Err(e);
            }
            let mut inside = lock(&self.inside);
            inside.focus += (position - inside.focus).clamp(-400, 400);
        };
        lock(&self.inside).focusing = false;
        outcome
    }

    fn select_filter(&self, index: usize, cancel: &Event) -> Result<()> {
        if index != lock(&self.inside).filter {
            self.pause(0.3 * 60.0 / self.speed.max(60.0), cancel)?;
            lock(&self.inside).filter = index;
        }
        Ok(())
    }

    fn expose(&self, seconds: f64, cancel: &Event) -> Result<Frame> {
        let began = Instant::now();
        let (ra, dec, filter, number, defocus) = {
            let mut i = lock(&self.inside);
            i.number += 1;
            (i.mount.ra, i.mount.dec, i.filter, i.number - 1, (i.focus - BEST_FOCUS) as f64 / 400.0)
        };
        let data = render(ra, dec, filter, seconds, number, defocus);
        self.pause(seconds / self.speed - began.elapsed().as_secs_f64(), cancel)?;
        let name = Card::Text("AstroCraft Simulator".into());
        let header = [("INSTRUME", name.clone()), ("TELESCOP", name), ("CCD-TEMP", (-10.0).into()),
                      ("GAIN", 1.0.into()), ("ROWORDER", "TOP-DOWN".into())];
        Ok(Frame { width: WIDTH, height: HEIGHT, planes: 1, data,
                   header: header.map(|(k, v)| (k.to_string(), v)).into() })
    }
}
