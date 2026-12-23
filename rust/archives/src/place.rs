//! Du nom d'un objet, ou de coordonnées, à une position dans le ciel.

use crate::net::{mast, Net};
use crate::sets::Target;
use crate::text::{float, invisible, number, short, simple, text, tidy};
use astrocraft_core::{json, Error, Result, Value};
use regex_lite::Regex;
use std::sync::OnceLock;

/// Cibles dont les ensembles ont été vérifiés.
const SUGGESTIONS: [&str; 6] = ["M51", "M16", "M42", "NGC7293", "M83", "M1"];

fn catalogue() -> &'static [Value] {
    static LIST: OnceLock<Vec<Value>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../../../astrocraft/rig/targets.json")).expect("catalogue"))
}

pub fn suggestions() -> Vec<Value> {
    let find = |id: &&str| catalogue().iter().find(|t| t["id"] == **id);
    SUGGESTIONS.iter().filter_map(find).map(|t| json!({"id": t["id"], "name": t["name"]})).collect()
}

pub fn clean(q: &str) -> String {
    let seen: String = q.chars().map(|c| if invisible(c) { ' ' } else { c }).collect();
    short(&tidy(&seen), 80)
}

/// « 202.47 47.2 » en degrés, ou « 13:29:52 +47:11:43 » en heures puis degrés.
fn coordinates(text: &str) -> Result<Option<(f64, f64)>> {
    static SHAPES: OnceLock<[Regex; 2]> = OnceLock::new();
    let [degrees, hours] = SHAPES.get_or_init(|| {
        let part = r#"(\d{1,3})[\s:hd°]+(\d{1,2})[\s:m'′]+(\d{1,2}(?:\.\d+)?)[s"″]?"#;
        [r"^(\d+(?:\.\d+)?)[\s,;]+([+-]?)(\d+(?:\.\d+)?)$".to_string(), format!(r"^{part}[\s,;]+([+\-−]?)\s*{part}$")]
            .map(|r| Regex::new(&r).expect("expression correcte"))
    });
    let (ra, dec, sign) = if let Some(c) = degrees.captures(text) {
        let n = |i: usize| c[i].parse::<f64>().unwrap_or(f64::NAN);
        (n(1), n(3), c[2].to_string())
    } else if let Some(c) = hours.captures(text) {
        let n = |i: usize| c[i].parse::<f64>().unwrap_or(f64::NAN);
        (15.0 * (n(1) + n(2) / 60.0 + n(3) / 3600.0), n(5) + n(6) / 60.0 + n(7) / 3600.0, c[4].to_string())
    } else {
        return Ok(None);
    };
    let dec = if matches!(sign.as_str(), "-" | "−") { -dec } else { dec };
    if !((0.0..360.0).contains(&ra) && (-90.0..=90.0).contains(&dec)) {
        return Err(Error::user("invalid_coordinates"));
    }
    Ok(Some((ra, dec)))
}

/// Coordonnées ou cible connue, en français comme en anglais, sans rien demander à personne.
pub fn local(name: &str) -> Result<Option<Target>> {
    if name.is_empty() {
        return Err(Error::with("archive_not_found", json!({"name": ""})));
    }
    if let Some((ra, dec)) = coordinates(name)? {
        return Ok(Some(Target { name: name.into(), ra, dec, size: None }));
    }
    let wanted = simple(name);
    let same = |v: &Value| v.as_str().is_some_and(|n| simple(n) == wanted);
    let found = catalogue().iter().find(|t| same(&t["id"]) || t["name"].as_object().is_some_and(|n| n.values().any(same)));
    Ok(found.map(|t| Target {
        name: text(t.get("id")),
        ra: number(t.get("ra")),
        dec: number(t.get("dec")),
        size: Some(number(t.get("size")) / 60.0),
    }))
}

pub fn online(net: &dyn Net, name: &str) -> Result<Target> {
    let answer = mast(net, "Mast.Name.Lookup", json!({"input": name}), Value::Null)?;
    let found = answer.get("resolvedCoordinate").and_then(|l| l.get(0));
    let place = found.and_then(|f| float(f.get("ra")).zip(float(f.get("decl"))));
    let ((ra, dec), found) = place.zip(found).ok_or_else(|| Error::with("archive_not_found", json!({"name": name})))?;
    let size = 2.0 * number(found.get("radius"));
    let official = Some(text(found.get("canonicalName"))).filter(|n| !n.is_empty()).unwrap_or(name.into());
    Ok(Target { name: short(&tidy(&official), 60), ra, dec, size: (size > 0.0 && size < 10.0).then_some(size) })
}
