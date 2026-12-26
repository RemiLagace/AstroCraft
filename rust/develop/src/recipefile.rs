//! Recette : tout ce qu'il faut pour refaire l'image finale à partir des photos brutes.
//!
//! C'est un JSON lisible, enregistré à côté des exports ET dans les métadonnées de chaque image. Il ne
//! contient ni chemin de dossier ni position GPS : l'image est faite pour être partagée. Les photos
//! sont reconnues par leur empreinte, même renommées ou déplacées.

use crate::settings::{cut_text, sanitize};
use astrocraft_core::{json, Error, Map, Result, Value};
use std::path::Path;

pub const FORMAT: &str = "astrocraft-recipe";
pub const FORMAT_VERSION: i64 = 1;
const KEYWORD: &[u8] = b"AstroCraft";
/// Forces de rejet connues (`stacking.REJECTION`).
const REJECTION: [&str; 3] = ["soft", "normal", "strong"];

/// Versions des calculs, pour savoir si une recette redonnera exactement la même image.
#[derive(Clone, Copy, Debug)]
pub struct Algorithms {
    pub stack: i64,
    pub optics: i64,
    pub starless: i64,
    /// Repérage dans le catalogue d'étoiles, s'il sert : l'autre méthode donne une image différente
    pub sky: Option<i64>,
    /// Vitesse d'abord : l'image ne se refait pas à l'identique ailleurs
    pub fast: bool,
}

impl Algorithms {
    fn value(&self) -> Value {
        let mut out = json!({"stack": self.stack, "optics": self.optics, "starless": self.starless});
        if let Some(sky) = self.sky {
            out["sky"] = json!(sky);
        }
        if self.fast {
            out["fast"] = json!(true);
        }
        out["develop"] = json!(crate::VERSION);
        out
    }
}

/// Document complet. `project` : contenu de `project.json` ; `frames` : photos triées, avec `keep` ;
/// `recipe` : réglages d'« Embellir », ceux du projet si None ; `software` :
/// « AstroCraft », sa version et son commit.
pub fn build(project: &Value, frames: &[Value], recipe: Option<&Value>, algorithms: Algorithms, software: &str) -> Value {
    let pick = |from: &Value, keys: &[&str]| -> Map<String, Value> {
        keys.iter().map(|k| (k.to_string(), from[*k].clone())).collect()
    };
    let reference = frames.iter().find(|f| f["id"] == project["reference"]).map_or(Value::Null, |f| f["id"].clone());
    let inputs: Vec<Value> = frames.iter().filter(|f| f["kind"] != "stacked").map(|f| {
        let mut out = pick(f, &["id", "name", "kind", "filter", "exposure", "date", "size"]);
        out.insert("used".into(), f["keep"].clone());
        Value::Object(out)
    }).collect();
    let built = project["built"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    json!({
        "format": FORMAT,
        "format_version": FORMAT_VERSION,
        "software": software,
        "algorithms": algorithms.value(),
        "saved": now(),
        "name": project["name"],
        "stack": {"rejection": project["rejection"], "reference": reference, "pixels": project["pixels"],
                  "trails": project["trails"], "clouds": project["clouds"]},
        "develop": recipe.unwrap_or(&project["recipe"]),
        "result": built.iter().map(|b| pick(b, &["filter", "count", "exposure"])).collect::<Vec<_>>(),
        "inputs": inputs,
    })
}

/// Date et heure universelles, comme « 2026-12-21T19:12:05Z ».
fn now() -> String {
    let seconds = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Calendrier grégorien, années commençant en mars (Howard Hinnant)
    let z = days + 719_468;
    let era = z / 146_097;
    let day = z % 146_097;
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (d, m) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let y = year + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

/// JSON compact, en ASCII seulement : il entre dans n'importe quelle image.
pub fn dumps(recipe: &Value) -> Result<Vec<u8>> {
    let text = serde_json::to_string(recipe)?;
    let mut out = Vec::with_capacity(text.len());
    let mut units = [0u16; 2];
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c as u8);
        } else {
            c.encode_utf16(&mut units).iter().for_each(|u| out.extend(format!("\\u{u:04x}").bytes()));
        }
    }
    Ok(out)
}

// --------------------------------------------------------------- dans une image

// Chaque format a aussi un champ standard, « Software », que montrent les autres logiciels.

/// Segment EXIF avec une seule étiquette, « Software » (305).
fn exif(software: &str) -> Vec<u8> {
    let count = software.len() as u32 + 1;
    let mut body = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x31\0\x02".to_vec();
    body.extend([count, 26, 0].iter().flat_map(|v| v.to_be_bytes()));
    body.extend(software.bytes().chain([0]));
    [&[0xff, 0xe1], &(body.len() as u16 + 2).to_be_bytes()[..], &body].concat()
}

/// Segments « commentaire » (COM), limités à 64 Ko chacun, placés après JFIF et EXIF.
pub fn embed_jpeg(jpeg: &[u8], recipe: &[u8], software: &str) -> Vec<u8> {
    let parts: Vec<&[u8]> = recipe.chunks(65000).collect();
    let mut at = 2;
    while jpeg.len() >= at + 4 && jpeg[at] == 0xff && (0xe0..=0xef).contains(&jpeg[at + 1]) {
        at += 2 + u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize;
    }
    let at = at.min(jpeg.len());
    let mut out = Vec::with_capacity(jpeg.len() + recipe.len() + 32 * parts.len());
    out.extend_from_slice(&jpeg[..at]);
    out.extend(exif(software));
    for (i, part) in parts.iter().enumerate() {
        let head = format!("AstroCraft {}/{}\n", i + 1, parts.len());
        out.extend([0xff, 0xfe]);
        out.extend(((head.len() + part.len() + 2) as u16).to_be_bytes());
        out.extend(head.bytes());
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&jpeg[at..]);
    out
}

/// Contenu du bloc « iTXt » qui porte la recette.
pub fn png_text(recipe: &[u8]) -> Vec<u8> {
    [KEYWORD, &[0; 5], recipe].concat()
}

/// Ajoute la recette à un PNG déjà écrit, juste après son en-tête.
pub fn embed_png(png: &[u8], recipe: &[u8]) -> Vec<u8> {
    let body = [b"iTXt", png_text(recipe).as_slice()].concat();
    let end = (8 + 12 + 13).min(png.len());
    let mut sum = flate2::Crc::new();
    sum.update(&body);
    [&png[..end], &((body.len() - 4) as u32).to_be_bytes(), &body, &sum.sum().to_be_bytes(), &png[end..]].concat()
}

/// Contenu du bloc « tEXt » qui nomme le logiciel.
pub fn png_software(software: &str) -> Vec<u8> {
    [b"Software\0", software.as_bytes()].concat()
}

fn from_jpeg(data: &[u8]) -> Vec<u8> {
    let (mut at, mut parts) = (2, Vec::new());
    while at + 4 <= data.len() && data[at] == 0xff && data[at + 1] != 0xda {
        let size = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        let body = data.get(at + 4..(at + 2 + size).min(data.len())).unwrap_or(&[]);
        if data[at + 1] == 0xfe {
            // « AstroCraft 1/3 », puis un morceau de la recette
            let line = body.iter().take(40).position(|c| *c == b'\n');
            let number = line.and_then(|n| {
                let head = std::str::from_utf8(&body[..n]).ok()?.strip_prefix("AstroCraft ")?;
                head.split_once('/')?.0.parse::<u32>().ok()
            });
            if let (Some(line), Some(number)) = (line, number) {
                parts.retain(|(n, _)| *n != number);
                parts.push((number, &body[line + 1..]));
            }
        }
        at += 2 + size;
    }
    parts.sort_by_key(|p| p.0);
    parts.into_iter().flat_map(|p| p.1).copied().collect()
}

fn from_png(data: &[u8]) -> Vec<u8> {
    let mut at = 8;
    let head = [KEYWORD, &[0; 5]].concat();
    while at + 12 <= data.len() {
        let size = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
        let body = &data[at + 8..(at + 8 + size).min(data.len())];
        if &data[at + 4..at + 8] == b"iTXt" && body.starts_with(&head) {
            return body[head.len()..].to_vec();
        }
        at += 12 + size;
    }
    Vec::new()
}

/// Lit une recette depuis le contenu d'un .json, .jpg, .png ou .tif.
pub fn load(data: &[u8], algorithms: Algorithms) -> Result<Value> {
    let bad = || Error::user("not_a_recipe");
    let raw = if data.starts_with(b"\xff\xd8") {
        from_jpeg(data)
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        from_png(data)
    } else if [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"].iter().any(|m| data.starts_with(*m)) {
        crate::tiff::description(data).map_err(|_| bad())?
    } else {
        data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data).to_vec()
    };
    let recipe: Value = serde_json::from_slice(&raw).map_err(|_| bad())?;
    if recipe["format"] != FORMAT {
        return Err(bad());
    }
    if recipe["format_version"].as_i64().is_none_or(|v| v > FORMAT_VERSION) {
        return Err(Error::user("recipe_too_new"));
    }
    check(&recipe, algorithms).ok_or_else(bad)
}

/// Lit une recette depuis un fichier, sans charger toute l'image en mémoire.
pub fn load_file(path: &Path, algorithms: Algorithms) -> Result<Value> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(Error::user("not_a_recipe"));
    }
    // SAFETY : fichier seulement lu ; s'il change pendant la lecture, la recette est refusée
    let map = unsafe { memmap2::Mmap::map(&file)? };
    load(&map, algorithms)
}

fn text(v: &Value, size: usize) -> String {
    match v {
        Value::String(s) => cut_text(s, size),
        Value::Null | Value::Bool(false) => String::new(),
        other => cut_text(&other.to_string(), size),
    }
}

/// Ce que Python considère comme vrai.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// Corrections de pixels refusées : {dead, isolated, keep: [[x, y, largeur, hauteur]]}.
pub fn clean_fixes(raw: &Value) -> Value {
    let mut keep: Vec<Vec<i64>> = list(raw, "keep").iter().filter_map(|b| {
        let b: Vec<i64> = b.as_array().filter(|b| b.len() == 4)?.iter().map(Value::as_i64).collect::<Option<_>>()?;
        b.iter().all(|v| (0..1_000_000).contains(v)).then_some(b)
    }).collect();
    keep.sort();
    keep.dedup();
    keep.truncate(1000);
    json!({"dead": raw["dead"] != false, "isolated": raw["isolated"] != false, "keep": keep})
}

/// Traces refusées : {mask, keep: [[photo, a, b, c, d]]}.
pub fn clean_trails(raw: &Value) -> Value {
    let mut keep: Vec<(String, Vec<i64>)> = list(raw, "keep").iter().filter_map(|t| {
        let t = t.as_array().filter(|t| t.len() == 5)?;
        let numbers: Vec<i64> = t[1..].iter().map(Value::as_i64).collect::<Option<_>>()?;
        numbers.iter().all(|v| v.abs() < 1_000_000).then_some((cut_text(t[0].as_str()?, 64), numbers))
    }).collect();
    keep.sort();
    keep.dedup();
    let keep: Vec<Value> = keep.into_iter().take(1000)
        .map(|(id, n)| Value::Array(std::iter::once(json!(id)).chain(n.into_iter().map(|v| json!(v))).collect())).collect();
    json!({"mask": raw["mask"] != false, "keep": keep})
}

/// Photos où les nuages ne sont pas masqués : {mask, keep: [photo]}.
pub fn clean_clouds(raw: &Value) -> Value {
    let mut keep: Vec<String> = list(raw, "keep").iter().filter_map(|k| Some(cut_text(k.as_str()?, 64))).collect();
    keep.sort();
    keep.dedup();
    keep.truncate(5000);
    json!({"mask": raw["mask"] != false, "keep": keep})
}

/// Ne garde que ce qu'on comprend : une recette peut venir de n'importe qui.
fn check(recipe: &Value, algorithms: Algorithms) -> Option<Value> {
    let mut inputs = Vec::new();
    match &recipe["inputs"] {
        Value::Array(all) => {
            for f in all {
                if let Some(id) = f["id"].as_str() {
                    inputs.push(json!({"id": cut_text(id, 64), "name": text(&f["name"], 200), "used": truthy(&f["used"])}));
                }
            }
        }
        Value::Number(_) | Value::Bool(true) if truthy(&recipe["inputs"]) => return None,
        _ => {}
    }
    let stack = &recipe["stack"];
    let reference = text(&stack["reference"], 64);
    let develop = if recipe["develop"].is_object() { recipe["develop"].clone() } else { json!({}) };
    Some(json!({
        "name": text(&recipe["name"], 80),
        "rejection": stack["rejection"].as_str().filter(|r| REJECTION.contains(r)).unwrap_or("normal"),
        "pixels": clean_fixes(&stack["pixels"]),
        "trails": clean_trails(&stack["trails"]),
        "clouds": clean_clouds(&stack["clouds"]),
        "reference": if reference.is_empty() { Value::Null } else { json!(reference) },
        "develop": develop,
        "inputs": inputs,
        "same_algorithms": recipe["algorithms"] == algorithms.value() && !algorithms.fast,
        "fast": algorithms.fast || recipe["algorithms"]["fast"] == true,
    }))
}

/// Champs du projet à remplacer pour suivre une recette lue par `load`.
pub fn changes(loaded: &Value) -> Value {
    let inputs = list(loaded, "inputs");
    let overrides: Map<String, Value> =
        inputs.iter().filter_map(|f| Some((f["id"].as_str()?.to_string(), f["used"].clone()))).collect();
    json!({
        "rejection": loaded["rejection"],
        "reference": loaded["reference"],
        "pixels": loaded["pixels"],
        "trails": loaded["trails"],
        "clouds": loaded["clouds"],
        "recipe": sanitize(&loaded["develop"]),
        "overrides": overrides,
        "wanted": inputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Algorithms = Algorithms { stack: 13, optics: 7, starless: 8, sky: None, fast: false };

    #[test]
    fn la_recette_se_relit_dans_un_jpeg_et_un_png() {
        let input = |i: usize| json!({"id": format!("{i:020}"), "name": "pose é", "used": i % 2 == 0});
        let inputs: Vec<Value> = (0..3000).map(input).collect();
        let note = json!({"format": FORMAT, "format_version": 1, "name": "Nébuleuse 🔭", "inputs": inputs,
                          "algorithms": NOW.value()});
        let data = dumps(&note).unwrap();
        assert!(data.is_ascii() && data.len() > 130_000);
        let image = crate::Image { width: 20, height: 10, data: vec![90; 600] };
        let direct = load(&data, NOW).unwrap();
        assert_eq!(direct["name"], "Nébuleuse 🔭");
        assert_eq!(direct["same_algorithms"], true);
        assert_eq!(load(&embed_jpeg(&crate::jpeg(&image, 90).unwrap(), &data, "AstroCraft"), NOW).unwrap(), direct);
        let png = astrocraft_core::pictures::png(&image.data, 20, 10).unwrap();
        assert_eq!(load(&embed_png(&png, &data), NOW).unwrap(), direct);
    }

    #[test]
    fn un_fichier_quelconque_est_refuse() {
        for data in [&b""[..], b"{", b"[1]", b"null", b"\xff\xd8\xff", b"\x89PNG\r\n\x1a\n", b"II*\0rien", b"{\"format\": 3}"] {
            assert_eq!(load(data, NOW).unwrap_err().as_value()["code"], "not_a_recipe");
        }
        let note = format!("{{\"format\": \"{FORMAT}\", \"format_version\": 99}}");
        assert_eq!(load(note.as_bytes(), NOW).unwrap_err().as_value()["code"], "recipe_too_new");
    }
}
