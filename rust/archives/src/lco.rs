//! Las Cumbres Observatory : des poses calibrées, à empiler.

use crate::net::{allowed, ask, connect, fetch_json, parallel, query, unreachable, Ask, Net};
use crate::sets::{rounded, separation, FileRef, Filter, Set, Target, PER_FILTER};
use crate::text::{days_from_civil, float, number, round, short, text};
use crate::MAX_FILE;
use astrocraft_core::{Result, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const FRAMES: &str = "https://archive-api.lco.global/frames/";
pub const THUMB: &str = "https://thumbnails.lco.global/";
const MAX_SETS: usize = 8;
pub const MIN_COUNT: usize = 3; // moins de poses que cela ne s'empile pas vraiment

/// Filtres dont le nom d'origine a un équivalent chez nous ; les autres gardent leur nom.
const NAMES: [(&str, &str); 13] = [
    ("h-alpha", "Ha"), ("halpha", "Ha"), ("ha", "Ha"), ("o-iii", "OIII"), ("oiii", "OIII"), ("s-ii", "SII"), ("sii", "SII"),
    ("b", "B"), ("v", "G"), ("rp", "R"), ("r", "R"), ("w", "L"), ("clear", "L"),
];
const OTHERS: [&str; 8] = ["gp", "ip", "i", "zs", "up", "u", "h-beta", "y"];

fn wave(original: &str) -> Option<i64> {
    let waves = [("B", 445), ("V", 551), ("up", 354), ("gp", 475), ("rp", 622), ("ip", 755), ("zs", 870)];
    waves.iter().find(|(k, _)| *k == original).map(|(_, v)| *v)
}

/// Nom chez nous de chaque filtre d'un ensemble.
///
/// B, V et R ont un équivalent direct. Les filtres Sloan g', r', i' sont décalés vers le rouge : sans
/// B ni V, l'usage est i' en rouge, r' en vert et g' en bleu.
pub fn names(originals: &BTreeSet<String>) -> HashMap<String, String> {
    let low: HashSet<String> = originals.iter().map(|o| o.to_lowercase()).collect();
    let has = |k: &str| low.contains(k);
    let mut table: HashMap<&str, &str> = NAMES.into_iter().collect();
    if has("gp") && has("rp") && has("ip") && !has("b") && !has("v") {
        table.extend([("ip", "R"), ("rp", "G"), ("gp", "B")]);
    } else if !has("v") {
        table.insert("gp", "G");
    }
    let mut used = HashSet::new();
    let mut out = HashMap::new();
    for o in originals {
        let own: String = o.chars().filter(char::is_ascii_alphanumeric).take(12).collect();
        let name = table.get(o.to_lowercase().as_str()).map_or(own.clone(), |n| n.to_string());
        let name = if used.contains(&name) { own } else { name };
        used.insert(name.clone());
        out.insert(o.clone(), name);
    }
    out
}

/// Centre et hauteur du champ, en degrés.
fn footprint(area: Option<&Value>) -> Option<(f64, f64, f64)> {
    let points = area?.get("coordinates")?.get(0)?.as_array()?;
    let points: Vec<(f64, f64)> = points.iter().map(|p| {
        let p = p.as_array().filter(|p| p.len() == 2)?;
        float(p.first()).zip(float(p.get(1)))
    }).collect::<Option<_>>()?;
    let ra0 = points.first()?.0;
    let ends = |v: Vec<f64>| v.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    let ra = ends(points.iter().map(|p| (p.0 - ra0 + 180.0).rem_euclid(360.0) - 180.0).collect());
    let dec = ends(points.iter().map(|p| p.1).collect());
    Some(((ra0 + (ra.0 + ra.1) / 2.0).rem_euclid(360.0), (dec.0 + dec.1) / 2.0, dec.1 - dec.0))
}

fn page(net: &dyn Net, target: &Target, offset: u32, element: &str) -> Result<Vec<Value>> {
    let point = format!("POINT({:.5} {:.5})", target.ra, target.dec);
    let offset = offset.to_string();
    let mut pairs = vec![("public", "true"), ("reduction_level", "91"), ("configuration_type", "EXPOSE"),
                         ("covers", &point), ("limit", "100"), ("offset", &offset)]; // 100 : maximum sans compte
    if !element.is_empty() {
        pairs.push(("primary_optical_element", element));
    }
    let mut answer = fetch_json(net, ask(&format!("{FRAMES}?{}", query(&pairs)), 45))?;
    Ok(answer.get_mut("results").and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default())
}

pub fn search(net: &dyn Net, target: &Target) -> Result<Vec<Set>> {
    // Sans compte : 1000 demandes par jour. Une recherche en coûte sept.
    let pages = [(0, ""), (100, ""), (200, ""), (300, ""), (0, "H-Alpha"), (0, "OIII"), (0, "SII")];
    let mut frames: Vec<Value> = Vec::new();
    let mut place: HashMap<i64, usize> = HashMap::new();
    for answer in parallel(4, &pages, |(offset, element)| page(net, target, *offset, element)) {
        for f in answer? {
            let Some(id) = f.get("id").and_then(Value::as_i64) else { continue };
            match place.get(&id) {
                Some(i) => frames[*i] = f,
                None => {
                    place.insert(id, frames.len());
                    frames.push(f);
                }
            }
        }
    }
    let mut groups = group(target, &frames);
    groups.truncate(MAX_SETS);
    let sizes = parallel(8, &groups, |(_, g)| remote_size(net, &g.filters[0].files[0].url));
    let sized = groups.into_iter().zip(sizes).filter(|(_, size)| size.is_none_or(|s| s <= MAX_FILE));
    Ok(sized.map(|((key, mut set), size)| {
        set.filters.iter_mut().for_each(|f| f.bytes = size);
        set.finish(&key)
    }).collect())
}

struct Item {
    file: FileRef,
    original: String,
    exposure: f64,
    ra: f64,
    dec: f64,
    date: String,
    camera: String,
}

/// Les poses de même durée (à 5 % près) qui donnent le plus de lumière en tout, les récentes d'abord.
fn same_exposure<'a>(items: &[&'a Item]) -> Option<Vec<&'a Item>> {
    let mut starts: Vec<f64> = items.iter().map(|i| rounded(i.exposure)).collect();
    starts.sort_by(|a, b| b.total_cmp(a)); // à lumière égale, les poses longues : moins de fichiers
    starts.dedup();
    let mut best: Option<(f64, Vec<&Item>)> = None;
    for start in starts {
        let same: Vec<&Item> = items.iter().copied().filter(|i| (i.exposure - start).abs() <= 0.05 * start).collect();
        let light = same.len().min(PER_FILTER) as f64 * start;
        if same.len() >= MIN_COUNT && best.as_ref().is_none_or(|b| light > b.0) {
            best = Some((light, same));
        }
    }
    let mut same = best?.1;
    same.sort_by(|a, b| b.date.cmp(&a.date));
    Some(same)
}

fn rank(name: &str) -> usize {
    ["L", "R", "G", "B", "Ha", "OIII", "SII"].iter().position(|n| *n == name).unwrap_or(7)
}

/// Regroupe les poses par télescope, caméra, programme et champ, puis par filtre.
/// Rend aussi la clé de chaque ensemble, d'où vient son numéro.
pub fn group(target: &Target, frames: &[Value]) -> Vec<(String, Set)> {
    type Key = (String, String, String, String, usize);
    let mut groups: Vec<(Key, f64, Vec<Item>)> = Vec::new();
    for f in frames {
        let get = |k: &str| text(f.get(k));
        let (original, exposure, url) = (get("primary_optical_element"), number(f.get("exposure_time")), get("url"));
        let low = original.to_lowercase();
        let known = NAMES.iter().any(|(k, _)| *k == low) || OTHERS.contains(&low.as_str());
        let Some((ra, dec, field)) = footprint(f.get("area")) else { continue };
        if !known || exposure <= 0.0 || !allowed(&url) {
            continue;
        }
        let id = f.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = Some(get("basename")).filter(|n| !n.is_empty()).unwrap_or(id.to_string());
        let camera = short(&get("instrument_id"), 12);
        let width = rounded(field);
        let base = (short(&get("telescope_id"), 3).to_lowercase(), short(&camera, 2), short(&get("proposal_id"), 30), format!("{width:?}"));
        let mut item = Some(Item { file: FileRef { url, name, id, place: None }, original, exposure, ra, dec,
                                   date: short(&get("observation_date"), 19), camera });
        // Même programme mais cadrage différent (mosaïque) : ensembles différents
        for n in 0..6 {
            let key = (base.0.clone(), base.1.clone(), base.2.clone(), base.3.clone(), n);
            match groups.iter_mut().find(|(k, ..)| *k == key) {
                Some((.., group)) if separation(ra, dec, group[0].ra, group[0].dec) < field * 0.2 => group.extend(item.take()),
                Some(_) => continue,
                None => groups.push((key, width, item.take().into_iter().collect())),
            }
            break;
        }
    }

    let mut out: Vec<(f64, String, Set)> = groups.iter().filter_map(|(key, field, items)| {
        let mut by_filter: Vec<Vec<&Item>> = Vec::new();
        for i in items {
            match by_filter.iter_mut().find(|v| v[0].original == i.original) {
                Some(v) => v.push(i),
                None => by_filter.push(vec![i]),
            }
        }
        let chosen: Vec<Vec<&Item>> = by_filter.iter().filter_map(|v| same_exposure(v)).collect();
        let first = *chosen.first()?.first()?;
        let ours = names(&chosen.iter().map(|c| c[0].original.clone()).collect());
        let used = || chosen.iter().flatten();
        let mut filters: Vec<Filter> = chosen.iter().map(|c| Filter {
            name: ours[&c[0].original].clone(),
            original: c[0].original.clone(),
            wavelength: wave(&c[0].original),
            exposure: rounded(c[0].exposure),
            bytes: None,
            chosen: false,
            files: c.iter().map(|i| i.file.clone()).collect(),
        }).collect();
        filters.sort_by_key(|f| rank(&f.name));
        let (telescope, _, programme, ..) = key;
        let aperture = match telescope.as_str() {
            "0m4" => "0.4 m",
            "1m0" => "1 m",
            "2m0" => "2 m",
            other => other,
        };

        let usable: usize = chosen.iter().map(|c| c.len().min(PER_FILTER)).sum();
        let offset = separation(target.ra, target.dec, first.ra, first.dec);
        // Une couleur demande trois filtres ; un champ bien plus petit que l'objet déçoit
        let mut score = (usable * (1 + chosen.len().min(3))) as f64 * (0.6 + 0.4 * (offset < field / 4.0) as u8 as f64);
        score *= (field / target.size.unwrap_or(*field)).min(1.0).powf(0.5);
        score *= if *field > 1.0 { 0.1 } else { 1.0 }; // 140 Mo par photo
        // Dix fois plus de lumière compte, mais moins que la variété des filtres
        score *= chosen.iter().map(|c| c.len().min(PER_FILTER) as f64 * c[0].exposure).sum::<f64>().powf(0.3);

        let colours: BTreeSet<String> = used().map(|i| i.original.to_lowercase()).collect();
        let cameras: BTreeSet<&str> = used().map(|i| i.camera.as_str()).collect();
        let dates: BTreeSet<&str> = used().map(|i| i.date.as_str()).collect();
        let mut previews = vec![format!("{THUMB}{}/?width=480", first.file.id)];
        if ["b", "v", "rp"].iter().all(|k| colours.contains(*k)) {
            previews.insert(0, format!("{}&color=true", previews[0]));
        }
        // Un même programme photographie plusieurs objets : la position fait partie de la clé
        let number = [&key.0, &key.1, &key.2, &key.3, &key.4.to_string(), &format!("{:?}", round(target.ra, 2)),
                      &format!("{:?}", round(target.dec, 2))].map(String::as_str).join("|");
        Some((score, number, Set {
            source: "lco",
            kind: "exposures",
            license: Some("CC BY-NC 4.0"),
            title: target.name.clone(),
            telescope: format!("Las Cumbres Observatory {aperture}"),
            instrument: cameras.into_iter().take(4).collect::<Vec<_>>().join("/"),
            date: dates.first().map(|d| short(d, 10)),
            date_end: dates.last().map(|d| short(d, 10)),
            field: Some(round(*field, 2)),
            filters,
            credit: format!("Images taken with the {aperture} telescopes operated by Las Cumbres Observatory, \
                             program {programme}. CC BY-NC 4.0"),
            previews,
            ..Set::default()
        }))
    }).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, key, set)| (key, set)).collect()
}

/// Taille d'un fichier distant, en ne demandant que son premier octet.
fn remote_size(net: &dyn Net, url: &str) -> Option<u64> {
    connect(net, Ask { span: Some((0, 1)), ..ask(url, 20) }).ok()?.total()
}

/// L'adresse signée expire après deux jours : on en redemande une si elle est vieille.
pub fn fresh_url(net: &dyn Net, file: &FileRef) -> Result<String> {
    let fields: BTreeMap<&str, &str> = file.url.split(['?', '&']).skip(1).filter_map(|p| p.split_once('=')).collect();
    let end = || -> Option<i64> {
        let t = fields.get("X-Amz-Date").filter(|t| t.len() == 16 && t.is_ascii())?;
        let n = |from: usize, to: usize| t[from..to].parse::<i64>().ok();
        let start = days_from_civil(n(0, 4)?, n(4, 6)?, n(6, 8)?) * 86400 + n(9, 11)? * 3600 + n(11, 13)? * 60 + n(13, 15)?;
        Some(start + fields.get("X-Amz-Expires")?.parse::<i64>().ok()?)
    };
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64);
    if end().is_some_and(|e| e - now > 3600) {
        return Ok(file.url.clone());
    }
    let url = format!("{FRAMES}{}/", file.id);
    let answer = fetch_json(net, ask(&url, 30))?;
    answer.get("url").and_then(Value::as_str).map(String::from).ok_or_else(|| unreachable(&url))
}
