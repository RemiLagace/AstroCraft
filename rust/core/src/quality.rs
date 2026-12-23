//! Contrôle de qualité : mesure chaque pose et explique pourquoi l'écarter.

use crate::fits::FitsImage;
use crate::library::Photo;
use crate::register::{detect, odd_pixels};
use crate::stats::{argsort, median64};
use crate::{aperture, cv, pictures, Plane, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const WINDOW: usize = 2048; // les étoiles sont mesurées dans un carré central de cette taille

/// Limites par rapport à la médiane des poses du même filtre.
pub struct Limits {
    blur: f64,
    clouds: f64,
    sky: f64,
    trail: f64,
}

pub fn limits(picky: &str) -> Option<Limits> {
    Some(match picky {
        "tolerant" => Limits { blur: 1.8, clouds: 0.35, sky: 3.0, trail: 0.45 },
        "normal" => Limits { blur: 1.4, clouds: 0.55, sky: 2.0, trail: 0.6 },
        "strict" => Limits { blur: 1.2, clouds: 0.75, sky: 1.5, trail: 0.7 },
        _ => return None,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Measure {
    pub stars: usize,
    /// Taille des étoiles en pixels
    pub hfd: Option<f64>,
    pub round: Option<f64>,
    pub sky: f64,
    pub noise: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub damaged: bool,
}

/// Une photo avec ses mesures, les problèmes trouvés, et si elle est gardée.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Graded {
    #[serde(flatten)]
    pub photo: Photo,
    pub measure: Option<Measure>,
    pub problems: Vec<String>,
    pub keep: bool,
    #[serde(default)]
    pub manual: bool,
}

pub fn measure_plane(a: &Plane) -> Measure {
    let found = detect(a, &[(6.0, 6), (40.0, 9)]);
    let mut out = Measure { sky: found.level, noise: found.noise, ..Measure::default() };
    // On ne garde que ce qui ressemble à une étoile non saturée
    let stars: Vec<_> = found.stars.unwrap_or_default().into_iter()
        .filter(|s| s.flag == 0.0 && s.a < 15.0 && s.a > 0.6 && s.b > 0.3).collect();
    out.stars = stars.len();
    if stars.len() < 5 {
        return out;
    }
    let order = argsort(&stars.iter().map(|s| s.flux).collect::<Vec<_>>());
    let bright: Vec<_> = order[order.len().saturating_sub(300)..].iter().map(|&i| stars[i]).collect();
    let radius: Vec<f64> = bright.iter()
        .map(|s| aperture::half_radius(&found.clean, s.x, s.y, 6.0 * s.a, s.flux))
        .filter(|r| r.is_finite() && *r > 0.0).collect();
    if !radius.is_empty() {
        out.hfd = Some(2.0 * median64(&radius));
    }
    out.round = Some(median64(&bright.iter().map(|s| s.b / s.a).collect::<Vec<_>>()));
    out
}

pub fn measure(photo: &Photo) -> Result<Measure> {
    let im = FitsImage::open(&photo.path)?;
    let start = |n: usize| (n.saturating_sub(WINDOW) / 2) & !1;
    let (y0, x0) = (start(im.height), start(im.width));
    let mut a = im.read_part(if im.channels == 3 { 1 } else { 0 }, y0, y0 + WINDOW, x0, x0 + WINDOW)?;
    if im.channels == 1 {
        // Sans darks, des points chauds passeraient pour des étoiles fines
        let (places, values) = odd_pixels(&a, photo.bayer);
        places.iter().zip(values).for_each(|(&p, v)| a.data[p as usize] = v);
    }
    if photo.bayer {
        // Carrés de 2 x 2 : efface la grille de Bayer
        a = Plane::from_fn(a.width / 2, a.height / 2, |x, y| {
            let (x, y) = (2 * x, 2 * y);
            (a.at(x, y) + a.at(x, y + 1) + a.at(x + 1, y) + a.at(x + 1, y + 1)) / 4.0
        });
    }
    Ok(measure_plane(&a))
}

/// Mesure les photos absentes de `known`. `report(fait, total)` peut tout arrêter.
pub fn measure_all(photos: &[Photo], known: &mut BTreeMap<String, Measure>,
                   report: &(dyn Fn(usize, usize) -> Result<()> + Sync)) -> Result<()> {
    let todo: Vec<&Photo> = photos.iter().filter(|p| !known.contains_key(&p.id)).collect();
    let done = AtomicUsize::new(0);
    let found: Vec<(String, Measure)> = todo
        .par_iter()
        .with_max_len(1)
        .map(|p| {
            let m = measure(p).unwrap_or_else(|_| Measure { damaged: true, ..Measure::default() });
            report(done.fetch_add(1, Ordering::Relaxed) + 1, todo.len())?;
            Ok((p.id.clone(), m))
        })
        .collect::<Result<_>>()?;
    known.extend(found);
    Ok(())
}

pub fn grade(photos: &[Photo], measures: &BTreeMap<String, Measure>, picky: &str, overrides: &HashMap<String, bool>) -> Vec<Graded> {
    let limits = limits(picky).unwrap_or_else(|| limits("normal").unwrap());
    let mut groups: Vec<((&str, u64, usize), Vec<&Photo>)> = Vec::new();
    for p in photos {
        let key = (p.filter.as_str(), p.exposure.to_bits(), p.width);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(p),
            None => groups.push((key, vec![p])),
        }
    }
    let mut out = Vec::new();
    for (_, group) in &groups {
        let good: Vec<&Measure> = group.iter().filter_map(|p| measures.get(&p.id)).collect();
        let usual = |value: &dyn Fn(&Measure) -> f64| {
            let v: Vec<f64> = good.iter().map(|m| value(m)).filter(|v| *v != 0.0).collect();
            if v.len() >= 4 { Some(median64(&v)) } else { None } // trop peu pour comparer
        };
        let (hfd, stars, sky) = (usual(&|m| m.hfd.unwrap_or(0.0)), usual(&|m| m.stars as f64), usual(&|m| m.sky));
        for p in group {
            let m = measures.get(&p.id);
            let mut problems: Vec<String> = Vec::new();
            if let Some(m) = m.filter(|_| !p.finished) {
                // Une image déjà empilée est prise telle quelle
                let mut add = |bad: bool, name: &str| if bad { problems.push(name.into()) };
                if m.damaged {
                    add(true, "damaged");
                } else if m.stars < 5 {
                    add(true, "nostars");
                } else {
                    add(hfd.zip(m.hfd).is_some_and(|(usual, v)| v > limits.blur * usual), "blur");
                    add(stars.is_some_and(|usual| (m.stars as f64) < limits.clouds * usual), "clouds");
                    add(sky.is_some_and(|usual| m.sky > limits.sky * usual), "sky");
                    add(m.round.is_some_and(|v| v != 0.0 && v < limits.trail), "trail");
                }
            }
            let choice = overrides.get(&p.id);
            out.push(Graded {
                photo: (*p).clone(),
                measure: m.cloned(),
                keep: choice.copied().unwrap_or(problems.is_empty()),
                manual: choice.is_some(),
                problems,
            });
        }
    }
    out.sort_by(|a, b| (&a.photo.filter, &a.photo.date, &a.photo.name).cmp(&(&b.photo.filter, &b.photo.date, &b.photo.name)));
    out
}

pub fn thumbnail(path: &Path, width: usize) -> Result<Vec<u8>> {
    let im = FitsImage::open(path)?;
    let step = if width < im.width { (im.width / (width * 2)).max(1) } else { 1 };
    let mut a = im.read_step(if im.channels == 3 { 1 } else { 0 }, step)?;
    if a.width > width {
        let height = (a.height as f64 * width as f64 / a.width as f64).round_ties_even() as usize;
        a = cv::resize_area(&a, width, height.max(1));
    }
    pictures::jpeg(&pictures::autostretch(&a), a.width, a.height, 85)
}

