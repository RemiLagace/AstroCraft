//! Webb et Hubble, par l'archive MAST : des images déjà empilées.

use crate::cards::{data_size, has_end, BLOCK};
use crate::convert::check_image;
use crate::net::{ask, connect, mast, parallel, quote, unreachable, Ask, Net, MAST};
use crate::sets::{day, rounded, separation, FileRef, Filter, Place, Set, Target};
use crate::text::{number, short, text, tidy};
use crate::MAX_FILE;
use astrocraft_core::fits::Header;
use astrocraft_core::{json, Error, Result, Value};
use regex_lite::Regex;
use std::collections::HashMap;
use std::sync::Arc;

pub const FILE: &str = "https://mast.stsci.edu/api/v0.1/Download/file?uri=";
const MAX_SETS: usize = 8;
const COLUMNS: &str = "obs_collection,provenance_name,instrument_name,filters,target_name,obs_id,\
                       proposal_id,t_exptime,t_min,dataURL,jpegURL,s_ra,s_dec,dataRights";

/// Filtres de Hubble qui ont un équivalent chez nous.
fn hubble_name(original: &str) -> &str {
    match original {
        "F656N" | "F657N" | "F658N" => "Ha",
        "F502N" => "OIII",
        "F673N" => "SII",
        "F435W" | "F438W" | "F439W" => "B",
        "F555W" => "G",
        "F625W" | "F675W" => "R",
        other => other,
    }
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("expression correcte")
}

pub fn search(net: &dyn Net, target: &Target, source: &'static str) -> Result<Vec<Set>> {
    let collection = if source == "jwst" { "JWST" } else { "HST" };
    let mut criteria = vec![("obs_collection", json!([collection])), ("dataproduct_type", json!(["image"])),
                            ("calib_level", json!([3])), ("dataRights", json!(["PUBLIC"]))];
    if source == "hst" {
        criteria.push(("project", json!(["HAP"]))); // mosaïques « Hubble Advanced Products » : filtres déjà superposés
    }
    let filters: Vec<Value> = criteria.into_iter().map(|(k, v)| json!({"paramName": k, "values": v})).collect();
    let params = json!({"columns": COLUMNS, "position": format!("{:.5}, {:.5}, 0.05", target.ra, target.dec), "filters": filters});
    let answer = mast(net, "Mast.Caom.Filtered.Position", params, json!({"pagesize": 2000, "page": 1}))?;
    let rows = match (answer.get("data").and_then(Value::as_array), answer.get("status").and_then(Value::as_str)) {
        (Some(rows), Some("COMPLETE" | "EXECUTING")) => rows,
        _ => return Err(unreachable(MAST)),
    };
    let mut groups = group(target, rows, source);
    let mut files: Vec<&mut Filter> = groups.iter_mut().flat_map(|(_, s)| &mut s.filters).collect();
    let urls: Vec<String> = files.iter().map(|f| f.files[0].url.clone()).collect();
    for (f, place) in files.iter_mut().zip(parallel(8, &urls, |url| locate(net, url).ok())) {
        f.bytes = place.as_ref().map(|p| p.header + p.data);
        f.files[0].place = place.map(Arc::new);
    }
    Ok(groups.into_iter().filter_map(|(key, mut set)| {
        set.filters.retain(|f| f.bytes.is_some_and(|b| b > 0 && b <= MAX_FILE));
        (!set.filters.is_empty()).then(|| set.finish(&key))
    }).collect())
}

/// Nom et longueur d'onde (nm) d'un filtre spatial ; « F444W;F470N » -> F470N.
///
/// Le nombre est en nanomètres, sauf dans l'infrarouge où il est en dizaines (`tens`).
pub fn filter(raw: &str, tens: bool) -> Option<(String, i64)> {
    let shape = pattern(r"^F(\d{3,4})([A-Z]+)\d?$");
    let raw = raw.to_uppercase();
    // Rien : images combinées, prismes, filtres couvrant un quart du champ
    let parts = raw.split([';', ',', '/', ' ']).filter_map(|p| shape.captures(p));
    // Deux filtres l'un derrière l'autre : c'est le plus étroit des deux qui décide
    let best = parts.min_by_key(|c| "NMW".find(&c[2][..1]).unwrap_or(8))?;
    let wave: i64 = best[1].parse().ok()?;
    Some((best[0].to_string(), if tens { wave * 10 } else { wave }))
}

struct Group<'a> {
    key: String,
    first: &'a Value,
    colour: Option<String>,
    rows: Vec<(String, i64, &'a Value)>,
}

/// Un ensemble par programme, cible et caméra ; un filtre, un fichier.
pub fn group(target: &Target, rows: &[Value], source: &'static str) -> Vec<(String, Set)> {
    let webb = source == "jwst";
    let names = pattern(if webb { r"^(jw\d{5}-[a-z]\d+_t\d+_(?:nircam|miri|niriss))_.+$" }
                        else { r"^(hst_\d+_\w+?_(?:acs|wfc3|wfpc2)_[a-z0-9]+)_.+$" });
    let time = |r: &Value| number(r.get("t_exptime"));
    let mut groups: Vec<Group> = Vec::new();
    for r in rows {
        let get = |k: &str| text(r.get(k));
        let (obs, uri, jpeg) = (get("obs_id"), get("dataURL"), get("jpegURL"));
        let good = if webb { uri.starts_with("mast:JWST/product/") && uri.ends_with("_i2d.fits") }
                   else { uri.starts_with("mast:HST/product/") && (uri.ends_with("_drz.fits") || uri.ends_with("_drc.fits")) };
        let Some(key) = names.captures(&obs).filter(|_| good && get("dataRights") == "PUBLIC").map(|c| c[1].to_string()) else { continue };
        let at = groups.iter().position(|g| g.key == key).unwrap_or_else(|| {
            groups.push(Group { key, first: r, colour: None, rows: vec![] });
            groups.len() - 1
        });
        let g = &mut groups[at];
        if jpeg.ends_with("_color.jpg") {
            g.colour = Some(jpeg);
        }
        let instrument = get("instrument_name");
        let Some((name, wave)) = filter(&get("filters"), webb || instrument.contains("/IR") || instrument.contains("NIC")) else { continue };
        match g.rows.iter_mut().find(|(n, ..)| *n == name) {
            Some(old) if time(r) > time(old.2) => *old = (name, wave, r),
            Some(_) => {}
            None => g.rows.push((name, wave, r)),
        }
    }

    let mut out: Vec<(f64, (String, String), String, Set)> = groups.into_iter().filter_map(|mut g| {
        // Les poses d'essai, bien plus courtes que les autres, n'apportent que du bruit
        let longest = g.rows.iter().map(|r| time(r.2)).fold(0.0, f64::max);
        g.rows.retain(|r| time(r.2) >= 0.05 * longest);
        if g.rows.is_empty() {
            return None;
        }
        let get = |k: &str| text(g.first.get(k));
        let offset = separation(target.ra, target.dec, number(g.first.get("s_ra")), number(g.first.get("s_dec")));
        let jpegs = g.colour.iter().cloned().chain(g.rows.iter().map(|r| text(r.2.get("jpegURL"))));
        let previews: Vec<String> = jpegs.filter(|p| p.starts_with("mast:HST/product/") || p.starts_with("mast:JWST/product/"))
            .map(|p| format!("{FILE}{}", quote(&p))).take(3).collect();
        let mut rows = g.rows.clone();
        rows.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
        let mut filters: Vec<Filter> = Vec::new();
        for (original, wave, r) in rows {
            let name = if webb { &original } else { hubble_name(&original) };
            let name = if filters.iter().any(|f| f.name == name) { &original } else { name };
            filters.push(Filter {
                name: name.to_string(),
                wavelength: Some(wave),
                exposure: rounded(time(r)),
                bytes: None,
                chosen: false,
                files: vec![FileRef { url: format!("{FILE}{}", quote(&text(r.get("dataURL")))), name: original.clone(), ..FileRef::default() }],
                original,
            });
        }
        let all = |names: [&str; 3]| names.iter().all(|n| filters.iter().any(|f| f.name == *n));
        let lines = all(["Ha", "OIII", "SII"]) || all(["R", "G", "B"]);
        let score = filters.len().min(6) as f64 + 3.0 * lines as u8 as f64 - 40.0 * offset;
        let programme = short(&get("proposal_id"), 12);
        let instrument = get("instrument_name");
        let (telescope, agencies) = if webb { ("James Webb Space Telescope", "NASA, ESA, CSA, STScI") }
                                    else { ("Hubble Space Telescope", "NASA, ESA, STScI") };
        Some((score, (programme.clone(), instrument.clone()), g.key.clone(), Set {
            source,
            kind: "finished",
            title: target.name.clone(),
            place: Some(short(&tidy(&get("target_name")), 60)),
            telescope: telescope.into(),
            instrument: short(instrument.strip_suffix("/IMAGE").unwrap_or(&instrument), 24),
            date: day(number(g.first.get("t_min"))),
            filters,
            credit: format!("{agencies}; {telescope}, program {programme}, data from the MAST archive"),
            previews,
            ..Set::default()
        }))
    }).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen: HashMap<(String, String), u32> = HashMap::new();
    out.into_iter().filter(|(_, programme, ..)| {
        let n = seen.entry(programme.clone()).or_default();
        *n += 1;
        *n <= 2 // au plus deux cadrages par programme
    }).map(|(_, _, key, set)| (key, set)).take(MAX_SETS).collect()
}

/// Où se trouve l'image dans un fichier distant, sans le télécharger.
///
/// Un fichier Webb contient aussi l'erreur, le poids et la variance de chaque pixel : l'image n'en est
/// qu'une petite partie, et c'est la seule que nous demandons.
pub fn locate(net: &dyn Net, url: &str) -> Result<Place> {
    let (mut at, mut primary) = (0, None);
    for _ in 0..12 {
        let (header, length) = remote_header(net, url, at)?;
        let size = data_size(&header)?;
        let name = header.text("EXTNAME").trim().to_uppercase();
        let first = primary.get_or_insert_with(|| header.clone());
        if header.int("NAXIS") == Some(2) && (name == "SCI" || (at == 0 && size > 0)) {
            check_image(&header)?;
            return Ok(Place { start: at, header: length, data: size, primary: first.clone() });
        }
        at = size.checked_next_multiple_of(BLOCK as u64).and_then(|s| s.checked_add(at + length))
            .ok_or_else(|| Error::data("image démesurée"))?;
    }
    Err(Error::data("aucune image"))
}

fn remote_header(net: &dyn Net, url: &str, at: u64) -> Result<(Header, u64)> {
    let mut data = Vec::new();
    while data.len() < 1_500_000 {
        let step = BLOCK * if data.is_empty() { 24 } else { 100 };
        let from = at.checked_add(data.len() as u64).filter(|v| *v < 1 << 60).ok_or_else(|| Error::data("place démesurée"))?;
        let answer = connect(net, Ask { span: Some((from, from + step as u64)), ..ask(url, 30) })?;
        if from > 0 && answer.status != 206 {
            return Err(Error::data("le serveur n'envoie pas de morceaux"));
        }
        let piece = answer.read(step)?;
        let start = data.len() / BLOCK;
        data.extend_from_slice(&piece);
        if let Some(n) = data.chunks_exact(BLOCK).skip(start).position(has_end) {
            let end = (start + n + 1) * BLOCK;
            return Ok((Header::parse(&data[..end])?.0, end as u64));
        }
        if piece.len() < step {
            break;
        }
    }
    Err(Error::data("en-tête FITS incomplet"))
}
