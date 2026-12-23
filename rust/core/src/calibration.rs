//! Darks, flats et bias : quels fichiers vont avec quelles photos, et leur moyenne.

use crate::fits::FitsImage;
use crate::library::Photo;
use crate::quality::Graded;
use crate::stats::{median, median_mut};
use crate::{memory, stacking, Job, Plane, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Calibration {
    /// Dark, ou bias s'il n'y a pas de dark
    pub dark: Option<Plane>,
    /// Flat ramené à 1
    pub flat: Option<Plane>,
}

impl Calibration {
    /// `a` : zone de la photo dont le premier pixel est en `x0`, `y0`.
    pub fn apply(&self, a: &mut Plane, y0: usize, x0: usize) {
        let w = a.width;
        for y in 0..a.height {
            let row = a.row_mut(y);
            if let Some(dark) = &self.dark {
                row.iter_mut().zip(&dark.row(y0 + y)[x0..x0 + w]).for_each(|(v, d)| *v -= d);
            }
            if let Some(flat) = &self.flat {
                row.iter_mut().zip(&flat.row(y0 + y)[x0..x0 + w]).for_each(|(v, f)| *v /= f);
            }
        }
    }
}

/// Fichiers choisis pour une photo, par sorte.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chosen {
    pub dark: Vec<usize>,
    pub flat: Vec<usize>,
    pub bias: Vec<usize>,
    pub flatdark: Vec<usize>,
}

/// Moyenne avec rejet, sans alignement. `normalise` : la lumière des flats varie d'une pose à l'autre.
fn combine_plain(paths: &[&str], job: &Job, normalise: bool, subtract: Option<&Plane>) -> Result<Plane> {
    let images: Vec<FitsImage> = paths.iter().map(FitsImage::open).collect::<Result<_>>()?;
    let (w, h) = (images[0].width, images[0].height);
    let mut gains = vec![1.0f32; images.len()];
    if normalise {
        // Le bias ne suit pas la lumière : on le retire avant de comparer les poses
        let base = subtract.map(|s| s.every(0, 8, 0, 8));
        let levels: Vec<f64> = images.iter().map(|im| {
            let mut a = im.read_step(0, 8)?;
            if let Some(base) = &base {
                a.data.iter_mut().zip(&base.data).for_each(|(v, b)| *v -= b);
            }
            Ok(median_mut(&mut a.data))
        }).collect::<Result<_>>()?;
        gains = levels.iter().map(|v| (levels[0] / v.max(1e-6)) as f32).collect();
    }
    let rows = ((memory::budget() / 4) as usize / (4 * w * images.len())).clamp(16, 512);
    let threads = memory::workers((rows * w * images.len() * 4) as u64);
    let weights = vec![1.0f32; images.len()];
    let parts = memory::share(h.div_ceil(rows), threads, |n| {
        job.check()?;
        let y = n * rows;
        let cube: Vec<Plane> = images.iter().zip(&gains).map(|(im, g)| {
            let mut a = im.read_part(0, y, y + rows, 0, w)?;
            for r in 0..a.height {
                let line = a.row_mut(r);
                match subtract {
                    Some(s) => line.iter_mut().zip(s.row(y + r)).for_each(|(v, b)| *v = (*v - b) * g),
                    None => line.iter_mut().for_each(|v| *v *= g),
                }
            }
            Ok(a)
        }).collect::<Result<_>>()?;
        let planes: Vec<&[f32]> = cube.iter().map(|p| &p.data[..]).collect();
        let mut out = vec![0.0; planes[0].len()];
        stacking::clipped_mean(&planes, &weights, 0.0, stacking::rejection("normal").unwrap(), &mut out, &mut vec![0; planes[0].len()]);
        Ok(out)
    })?;
    Ok(Plane::from_vec(w, h, parts.concat()))
}

/// Réglages compatibles ; un réglage que le fichier ne dit pas ne bloque rien.
fn near(a: Option<f64>, b: Option<f64>, tolerance: f64) -> bool {
    a.zip(b).is_none_or(|(a, b)| (a - b).abs() <= tolerance)
}

fn same_exposure(a: &Photo, b: &Photo) -> bool {
    (a.exposure - b.exposure).abs() <= 0.1 * b.exposure.max(0.1)
}

fn same_size(a: &Photo, b: &Photo) -> bool {
    (a.width, a.height) == (b.width, b.height)
}

fn same_camera(a: &Photo, b: &Photo) -> bool {
    near(a.gain, b.gain, 0.5) && near(a.offset, b.offset, 0.5)
}

/// Raison pour laquelle un fichier de calibration ne va pas avec une photo.
fn misfit(frame: &Photo, light: &Photo) -> Option<&'static str> {
    if !same_size(frame, light) {
        return Some("size");
    }
    if frame.kind == "flat" {
        return (frame.filter != light.filter).then_some("filter"); // un flat ne dépend que de l'optique et du filtre
    }
    if !same_camera(frame, light) {
        return Some("gain");
    }
    if frame.kind == "dark" {
        if !same_exposure(frame, light) {
            return Some("exposure");
        }
        if !near(frame.temperature, light.temperature, 5.0) {
            return Some("temperature");
        }
    }
    None
}

/// Fichiers de calibration qui vont avec cette photo (rangs dans `all`) ; rien si elle est déjà calibrée.
pub fn pick(all: &[Graded], light: &Photo) -> Chosen {
    if light.calibrated {
        return Chosen::default();
    }
    let of = |kind: &str| -> Vec<usize> {
        (0..all.len()).filter(|&i| all[i].photo.kind == kind && misfit(&all[i].photo, light).is_none()).collect()
    };
    let (dark, flat, bias) = (of("dark"), of("flat"), of("bias"));
    // Un flat contient lui aussi du signal d'obscurité : les darks pris à sa durée l'enlèvent
    let flatdark = flat.first().map_or(Vec::new(), |&f| {
        let flat = &all[f].photo;
        (0..all.len()).filter(|&i| {
            let p = &all[i].photo;
            p.kind == "dark" && same_size(p, light) && same_exposure(p, flat) && same_camera(p, flat)
        }).collect()
    });
    Chosen { dark, flat, bias, flatdark }
}

/// Ce qui sera corrigé, et les fichiers laissés de côté avec leur raison.
pub fn describe(all: &[Graded], lights: &[Graded]) -> Value {
    let raw: Vec<&Photo> = lights.iter().map(|f| &f.photo).filter(|p| !p.calibrated).collect();
    if raw.is_empty() {
        return json!({"state": "done", "dark": 0, "flat": 0, "bias": 0, "notes": []});
    }
    let mut used: [BTreeSet<usize>; 3] = Default::default();
    let mut notes = BTreeSet::new();
    let mut seen = Vec::new();
    for light in raw {
        let key = (light.exposure.to_bits(), light.gain.map(f64::to_bits), light.offset.map(f64::to_bits),
                   light.temperature.map(f64::to_bits), light.width, light.height);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let chosen = pick(all, light);
        for (n, (kind, places)) in [("dark", &chosen.dark), ("flat", &chosen.flat), ("bias", &chosen.bias)].into_iter().enumerate() {
            used[n].extend(places);
            if places.is_empty() && kind != "bias" {
                let reasons: Vec<&str> = all.iter().filter(|f| f.photo.kind == kind).filter_map(|f| misfit(&f.photo, light)).collect();
                // La raison la plus utile : celle du fichier qui a failli convenir
                let best = ["temperature", "exposure", "gain", "filter", "size"].into_iter().filter(|r| reasons.contains(r));
                notes.extend(best.map(|r| format!("{kind}_{r}")));
            }
        }
        if !chosen.flat.is_empty() && chosen.dark.is_empty() && chosen.bias.is_empty() {
            notes.insert("flat_alone".into());
        }
    }
    let state = if used.iter().any(|u| !u.is_empty()) { "auto" } else { "none" };
    json!({"state": state, "dark": used[0].len(), "flat": used[1].len(), "bias": used[2].len(), "notes": notes})
}

pub fn build(all: &[Graded], chosen: &Chosen, bayer: bool, job: &Job) -> Result<Calibration> {
    let mean = |places: &[usize], normalise: bool, subtract: Option<&Plane>| -> Result<Option<Plane>> {
        let paths: Vec<&str> = places.iter().map(|&i| all[i].photo.path.as_str()).collect();
        if paths.is_empty() { Ok(None) } else { combine_plain(&paths, job, normalise, subtract).map(Some) }
    };
    let bias = mean(&chosen.bias, false, None)?;
    let mut flat = None;
    if !chosen.flat.is_empty() {
        let own = mean(&chosen.flatdark, false, None)?;
        let mut a = mean(&chosen.flat, true, own.as_ref().or(bias.as_ref()))?.expect("au moins un flat");
        // Chaque couleur est ramenée à 1 séparément : le flat ne teinte pas l'image
        let step = if bayer { 2 } else { 1 };
        for y in 0..step {
            for x in 0..step {
                let level = median(&a.every(y, step, x, step).data).max(1e-6) as f32;
                for row in (y..a.height).step_by(step) {
                    a.row_mut(row).iter_mut().skip(x).step_by(step).for_each(|v| *v = (*v / level).max(0.05));
                }
            }
        }
        flat = Some(a);
    }
    Ok(Calibration { dark: mean(&chosen.dark, false, None)?.or(bias), flat })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graded(kind: &str, exposure: f64, temperature: f64) -> Graded {
        let photo = Photo { kind: kind.into(), exposure, temperature: Some(temperature), filter: "Ha".into(), width: 10, height: 10, ..Photo::default() };
        Graded { photo, keep: true, ..Graded::default() }
    }

    #[test]
    fn un_dark_trop_chaud_est_explique() {
        let light = graded("light", 60.0, -10.0);
        let all = vec![light.clone(), graded("dark", 60.0, 20.0), graded("flat", 1.0, 0.0)];
        assert_eq!(pick(&all, &light.photo), Chosen { flat: vec![2], ..Chosen::default() });
        assert_eq!(describe(&all, &all[..1]), json!({"state": "auto", "dark": 0, "flat": 1, "bias": 0, "notes": ["dark_temperature", "flat_alone"]}));
    }
}
