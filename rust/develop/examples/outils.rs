//! Calculs du moteur, un par un, pour les tests : `tests/rusttools.py` les appelle par leur nom.
//!
//! Une bibliothèque à part, jamais livrée avec l'application. Une demande et sa réponse ont la même forme :
//! longueur de l'en-tête (4 octets), en-tête JSON, puis les images à la suite, en nombres `f32`. L'en-tête
//! donne la taille de chacune : `{"args": {...}, "images": [[couleurs, hauteur, largeur]]}`.

use astrocraft_core::calibration::{self, Calibration};
use astrocraft_core::choices::{CloudChoice, TrailChoice};
use astrocraft_core::fits::{self, Card, FitsImage, Header};
use astrocraft_core::library::{self, Photo};
use astrocraft_core::quality::{self, Graded};
use astrocraft_core::skymap::{self, Catalogue, Hint};
use astrocraft_core::stacking::{self, Frame};
use astrocraft_core::{json, register, stars, trails, Error, Job, Plane, Result, Value};
use astrocraft_develop::{self as develop, Developer};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Une image : ses couleurs, de même taille.
type Picture = Vec<Plane>;
type Answer = Result<(Value, Vec<Picture>)>;

/// Projets ouverts à l'étape « Embellir », par numéro.
static OPEN: Mutex<BTreeMap<u64, Arc<Developer>>> = Mutex::new(BTreeMap::new());

fn missing(what: &str) -> Error {
    Error::data(format!("il manque « {what} »"))
}

fn list<'a>(args: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    args[key].as_array().ok_or_else(|| missing(key))
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().ok_or_else(|| missing(key))
}

fn number(args: &Value, key: &str) -> Result<f64> {
    args[key].as_f64().ok_or_else(|| missing(key))
}

fn whole(args: &Value, key: &str) -> Result<usize> {
    args[key].as_u64().map(|v| v as usize).ok_or_else(|| missing(key))
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>> {
    Ok(list(args, key)?.iter().filter_map(|v| v.as_str().map(String::from)).collect())
}

/// Lignes de nombres : étoiles (x, y, flux), traces (x0, y0, x1, y1, demi-largeur)...
fn rows<const N: usize>(args: &Value, key: &str) -> Result<Vec<[f64; N]>> {
    list(args, key)?.iter().map(|row| {
        let row: Vec<f64> = row.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        row.try_into().map_err(|_| missing(key))
    }).collect()
}

fn header(args: &Value) -> Result<Header> {
    let mut h = Header::default();
    for (key, value) in args["header"].as_object().ok_or_else(|| missing("header"))? {
        h.set(key, match value {
            Value::Bool(v) => Card::Bool(*v),
            Value::Number(v) => v.as_i64().map_or(Card::Real(v.as_f64().unwrap_or(0.0)), Card::Int),
            other => Card::Text(other.as_str().unwrap_or("").into()),
        });
    }
    Ok(h)
}

fn photos(args: &Value, key: &str) -> Result<Vec<Photo>> {
    Ok(list(args, key)?.iter().map(|p| serde_json::from_value(p.clone())).collect::<std::result::Result<_, _>>()?)
}

/// Des photos toutes gardées, avec leurs mesures s'il y en a.
fn graded(args: &Value, key: &str) -> Result<Vec<Graded>> {
    Ok(photos(args, key)?.into_iter().map(|photo| Graded { photo, keep: true, ..Graded::default() }).collect())
}

/// Analyse et empile des poses ; la pose `reference` fixe le cadrage. `cancel` : après combien de bandes annuler.
fn stack(args: &Value) -> Answer {
    let lights = photos(args, "lights")?;
    let job = Job::new("essai", "essai");
    let files = graded(args, "files")?;
    let chosen = calibration::pick(&files, &lights[0]);
    let calibration = Arc::new(calibration::build(&files, &chosen, lights[0].bayer, &job)?);
    let stuck = Arc::new(list(args, "stuck")?.iter().filter_map(Value::as_i64).collect::<Vec<_>>());
    let mut frames: Vec<Frame> =
        lights.into_iter().map(|p| Frame::new(p, calibration.clone(), stuck.clone())).collect();
    frames.iter_mut().try_for_each(stacking::analyse)?;
    let reference = frames[whole(args, "reference")?].clone();
    let limits = stacking::rejection(text(args, "rejection")?).ok_or_else(|| missing("rejection"))?;
    let (done, cancel) = (AtomicUsize::new(0), args["cancel"].as_u64());
    let report = |_| {
        if cancel == Some(done.fetch_add(1, Ordering::Relaxed) as u64 + 1) {
            job.cancel();
        }
        job.check()
    };
    let every = json!({});
    let made = stacking::stack_filter(frames, &reference, limits, &job, &report, &TrailChoice::clean(&every),
                                      &CloudChoice::clean(&every));
    if cancel.is_some() {
        let cancelled = matches!(made, Err(Error::Cancelled));
        return Ok((json!({"cancelled": cancelled, "reports": done.into_inner()}), Vec::new()));
    }
    let made = made?;
    Ok((made.about, vec![made.planes, vec![made.used.map(|v| v as f32)]]))
}

/// Darks, flats et bias qui vont avec une photo, et les images moyennes qu'ils donnent.
fn calibrate(args: &Value) -> Answer {
    let (files, light) = (graded(args, "files")?, graded(args, "light")?);
    let chosen = calibration::pick(&files, &light[0].photo);
    let paths = |places: &[usize]| places.iter().map(|&i| files[i].photo.path.clone()).collect::<Vec<_>>();
    let about = json!({"dark": paths(&chosen.dark), "flat": paths(&chosen.flat), "bias": paths(&chosen.bias),
                       "flatdark": paths(&chosen.flatdark), "about": calibration::describe(&files, &light)});
    if args["build"] != true {
        return Ok((about, Vec::new()));
    }
    let Calibration { dark, flat } = calibration::build(&files, &chosen, light[0].photo.bayer, &Job::new("essai", "essai"))?;
    Ok((about, [dark, flat].map(|a| a.into_iter().collect()).into()))
}

/// Images déjà empilées, une par filtre, toutes dans le cadre de la plus grande.
fn adopt(args: &Value) -> Answer {
    let (groups, _) = stacking::group_lights(&graded(args, "photos")?)?;
    let reference = stacking::choose_reference(&groups);
    let made = groups.iter().map(|g| Ok(stacking::adopt(&g.1[0].photo, &reference)?.planes)).collect::<Result<_>>()?;
    Ok((json!({"reference": reference.filter, "filters": groups.iter().map(|g| &g.0).collect::<Vec<_>>()}), made))
}

fn locate(args: &Value, image: &Plane) -> Answer {
    let mut catalogue = Catalogue::open(Path::new(text(args, "path")?))?;
    let hint = Hint { ra: number(args, "ra")?, dec: number(args, "dec")?, scale: args["scale"].as_f64() };
    let found = skymap::locate(image, &hint, &mut catalogue)?;
    let found = found.map(|s| json!({"stars": s.stars, "pairs": s.pairs, "error": s.error, "scale": s.scale}));
    Ok((json!(found), Vec::new()))
}

/// Une image de 8 ou 16 bits, comme l'écran ou le fichier exporté la montre, de 0 à 1.
fn shown(width: usize, height: usize, data: impl Fn(usize) -> f32) -> Picture {
    (0..3).map(|c| Plane::from_fn(width, height, |x, y| data((y * width + x) * 3 + c))).collect()
}

fn embellish(name: &str, args: &Value) -> Answer {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if name == "open" {
        let dev = Developer::with_limits(list(args, "built")?, Path::new(text(args, "folder")?), 1 << 30, 4)?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let about = json!({"id": id, "scale": dev.scale, "width": dev.width, "height": dev.height});
        OPEN.lock().unwrap().insert(id, Arc::new(dev));
        return Ok((about, Vec::new()));
    }
    let id = whole(args, "id")? as u64;
    if name == "close" {
        OPEN.lock().unwrap().remove(&id);
        return Ok((Value::Null, Vec::new()));
    }
    let dev = OPEN.lock().unwrap().get(&id).cloned().ok_or_else(|| missing("id"))?;
    let (recipe, view) = (&args["recipe"], args["view"].as_str());
    Ok(match name {
        "recipe" => (dev.recipe(recipe).value(), Vec::new()),
        "preview" => {
            let p = dev.preview(recipe, view)?;
            let about = json!({"size": [p.size.0, p.size.1], "place": p.place, "computed": p.computed,
                               "auto": p.auto.map(|(doubt, circle)| json!({"doubt": doubt, "circle": circle}))});
            (about, vec![shown(p.image.width, p.image.height, |i| p.image.data[i] as f32 / 255.0)])
        }
        "loupe" => {
            let (x, y) = (number(args, "x")?, number(args, "y")?);
            let a = dev.loupe(recipe, x, y, whole(args, "width")?, whole(args, "height")?, view)?;
            (Value::Null, vec![shown(a.width, a.height, |i| a.data[i] as f32 / 255.0)])
        }
        _ => {
            let a = dev.full(recipe, |_| Ok(()))?;
            (Value::Null, vec![shown(a.width, a.height, |i| a.data[i] as f32 / 65535.0)])
        }
    })
}

fn run(name: &str, args: &Value, images: &[Picture]) -> Answer {
    let first = || images.first().and_then(|a| a.first()).ok_or_else(|| missing("image"));
    let quiet = |_| Ok(());
    let said = |v: Value| Ok((v, Vec::new()));
    let drawn = |a: Plane| Ok((Value::Null, vec![vec![a]]));
    match name {
        // Fichiers
        "scan" => {
            let (frames, ignored) = library::scan(&strings(args, "folders")?, &|_, _| Ok(()))?;
            said(json!({"frames": frames, "ignored": ignored}))
        }
        "read_photo" => said(json!(library::read_photo(Path::new(text(args, "path")?))?)),
        "classify" => said(json!(library::classify(&header(args)?, text(args, "name")?, text(args, "folder")?))),
        "canonical_filter" => said(json!(library::canonical_filter(text(args, "name")?, args["colour"] == true))),
        "bottom_up" => said(json!(fits::bottom_up(&header(args)?))),
        "measure" => {
            let mut known = BTreeMap::new();
            quality::measure_all(&photos(args, "photos")?, &mut known, &|_, _| Ok(()))?;
            said(json!(known))
        }
        "read_fits" => {
            let im = FitsImage::open(text(args, "path")?)?;
            let all = (0..im.channels).map(|c| im.read(c)).collect::<Result<_>>()?;
            Ok((Value::Null, vec![all]))
        }
        "read_part" => {
            let im = FitsImage::open(text(args, "path")?)?;
            let [y0, y1, x0, x1] = ["y0", "y1", "x0", "x1"].map(|k| whole(args, k));
            drawn(im.read_part(0, y0?, y1?, x0?, x1?)?)
        }
        "read_step" => drawn(FitsImage::open(text(args, "path")?)?.read_step(0, whole(args, "step")?)?),
        "write_fits" => {
            let keys = header(args)?.cards;
            let keys: Vec<(&str, Card)> = keys.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            fits::write(Path::new(text(args, "path")?), &images[0], &keys)?;
            said(Value::Null)
        }
        // Alignement et empilement
        "find_stars" => said(json!(register::find_stars(first()?))),
        "match" => {
            let found = register::find_match(&rows::<3>(args, "stars")?, &rows::<3>(args, "reference")?);
            said(json!(found.map(|m| json!({"matrix": m.matrix, "error": m.error, "pairs": m.pairs.len()}))))
        }
        "odd_pixels" => {
            let (places, values) = register::odd_pixels(first()?, args["colours"] == true);
            said(json!([places, values]))
        }
        "find_stuck" => said(json!(stacking::find_stuck(&photos(args, "photos")?.iter().collect::<Vec<_>>())?)),
        "clipped_mean" => {
            let planes: Vec<&[f32]> = images.iter().map(|a| &a[0].data[..]).collect();
            let limits = stacking::rejection("normal").ok_or_else(|| missing("rejection"))?;
            let (mut out, mut used) = (first()?.clone(), vec![0u16; planes[0].len()]);
            stacking::clipped_mean(&planes, &vec![1.0; planes.len()], number(args, "floor")? as f32, limits, &mut out.data, &mut used);
            let used = Plane::from_vec(out.width, out.height, used.iter().map(|v| *v as f32).collect());
            Ok((Value::Null, vec![vec![out], vec![used]]))
        }
        "stack" => stack(args),
        "calibrate" => calibrate(args),
        "group_lights" => said(stacking::group_lights(&graded(args, "photos")?)?.1),
        "adopt" => adopt(args),
        // Traces de satellites
        "find_trails" => said(json!(trails::find_trails(first()?))),
        "trail_mask" => {
            let [y0, y1, x0, x1] = ["y0", "y1", "x0", "x1"].map(|k| whole(args, k));
            let (y0, x0) = (y0?, x0?);
            let mut mask = Plane::<u8>::new(x1? - x0, y1? - y0);
            let any = trails::mark(&rows::<5>(args, "trails")?, &mut mask, y0, x0);
            Ok((json!(any), vec![vec![mask.map(|v| v as f32)]]))
        }
        // Étoiles
        "remove_stars" => drawn(stars::remove_stars(first()?, text(args, "name")?, &quiet)?),
        // Une image par filtre
        "remove_known_stars" => {
            let known = rows::<3>(args, "known")?;
            let planes: Vec<&Plane> = images.iter().filter_map(|a| a.first()).collect();
            let mut surveys = planes.iter().map(|a| stars::Survey::new(a, &known)).collect::<Option<Vec<_>>>().ok_or_else(|| missing("known"))?;
            stars::agree(&mut surveys);
            surveys.iter_mut().zip(&planes).for_each(|(s, a)| s.measure(a, &known));
            stars::widen(&mut surveys);
            let name = text(args, "name")?;
            let all = planes.iter().zip(&surveys).enumerate().map(|(n, (a, survey))| {
                let name = if n == 0 { name.to_string() } else { format!("{name}/{n}") };
                Ok(vec![stars::remove_known_stars(a, &name, &known, survey, &quiet)?])
            }).collect::<Result<_>>()?;
            Ok((Value::Null, all))
        }
        "sharpen_optics" => {
            let sharp = stars::sharpen_optics(first()?, number(args, "amount")?, false, &quiet)?;
            Ok((json!(sharp.is_some()), sharp.into_iter().map(|a| vec![a]).collect()))
        }
        // Ciel
        "around" => {
            let mut catalogue = Catalogue::open(Path::new(text(args, "path")?))?;
            let found = catalogue.around(number(args, "ra")?, number(args, "dec")?, number(args, "radius")?)?;
            said(json!(found.iter().map(|s| [s.ra, s.dec, s.mag]).collect::<Vec<_>>()))
        }
        "place" => {
            let known = |name: &str| (name == "M 42").then_some((83.82, -5.39));
            let found = skymap::place(&header(args)?, &known);
            said(json!(found.map(|h| json!({"ra": h.ra, "dec": h.dec, "scale": h.scale}))))
        }
        "locate" => locate(args, first()?),
        // Réglages
        "sanitize" => said(develop::sanitize(&args["recipe"])),
        "describe" => said(develop::describe()),
        "available_palettes" => said(json!(develop::available_palettes(&strings(args, "filters")?))),
        "start_mix" => said(develop::mix_value(&develop::start_mix(&strings(args, "names")?))),
        "palette_mix" => said(develop::mix_value(&develop::palette_mix(text(args, "palette")?, &strings(args, "names")?))),
        "open" | "close" | "recipe" | "preview" | "loupe" | "full" => embellish(name, args),
        other => Err(Error::data(format!("outil inconnu : {other}"))),
    }
}

/// Lit une demande : en-tête, puis images.
fn unpack(bytes: &[u8]) -> Result<(Value, Vec<Picture>)> {
    let short = || Error::data("demande trop courte");
    let size = u32::from_le_bytes(bytes.get(..4).ok_or_else(short)?.try_into().map_err(|_| short())?) as usize;
    let head: Value = serde_json::from_slice(bytes.get(4..4 + size).ok_or_else(short)?)?;
    let mut rest = &bytes[4 + size..];
    let images = rows::<3>(&head, "images")?.into_iter().map(|shape| {
        let [colours, height, width] = shape.map(|v| v as usize);
        (0..colours).map(|_| {
            let (now, after) = rest.split_at_checked(width * height * 4).ok_or_else(short)?;
            rest = after;
            Ok(Plane::from_vec(width, height, now.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()))
        }).collect()
    }).collect::<Result<_>>()?;
    Ok((head, images))
}

fn pack(answer: Answer) -> Vec<u8> {
    let (head, images) = match answer {
        Ok((value, images)) => {
            let shapes: Vec<[usize; 3]> = images.iter().map(|a| [a.len(), a.first().map_or(0, |p| p.height), a.first().map_or(0, |p| p.width)]).collect();
            (json!({"value": value, "images": shapes}), images)
        }
        Err(e) => (json!({"error": e.as_value(), "images": []}), Vec::new()),
    };
    let head = head.to_string();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend(head.as_bytes());
    out.extend(images.iter().flatten().flat_map(|a| &a.data).flat_map(|v| v.to_le_bytes()));
    out
}

/// Fait un calcul. Rend la réponse, à libérer avec `outil_free`, et sa longueur dans `length`.
///
/// # Safety
/// `data` pointe vers `size` octets, et `length` vers un entier modifiable.
#[no_mangle]
pub unsafe extern "C" fn outil_run(data: *const u8, size: usize, length: *mut usize) -> *mut u8 {
    // SAFETY : promis par l'appelant
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    // Un défaut du moteur fait échouer un test, pas toute la série
    let answer = std::panic::catch_unwind(|| {
        let (head, images) = unpack(bytes)?;
        run(text(&head, "name")?, &head["args"], &images)
    });
    let out = pack(answer.unwrap_or_else(|_| Err(Error::data("panique")))).into_boxed_slice();
    // SAFETY : promis par l'appelant
    unsafe { *length = out.len() };
    Box::into_raw(out).cast()
}

/// # Safety
/// `data` et `length` viennent d'un même appel de `outil_run`, et ne servent plus ensuite.
#[no_mangle]
pub unsafe extern "C" fn outil_free(data: *mut u8, length: usize) {
    // SAFETY : promis par l'appelant
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, length)) });
}
