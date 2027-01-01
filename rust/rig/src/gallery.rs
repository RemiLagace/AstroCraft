//! Photos gardées dans un télescope intelligent : les voir, puis les copier dans un projet.
//!
//! Le Seestar partage sa mémoire sur le réseau, sans mot de passe : un dossier par objet, et à côté un dossier
//! « OBJET_sub » pour les photos brutes. Rien n'y est jamais écrit ni effacé ; les chemins restent ici, l'interface ne
//! manipule que des numéros d'ensembles déjà trouvés.

use crate::clock::civil;
use crate::note;
use crate::smb::{Fault, Share, PORT};
use crate::sys::free_space;
use astrocraft_core::library::{has_suffix, FITS_SUFFIXES, MAX_FILES};
use astrocraft_core::project::slugify;
use astrocraft_core::{json, Error, Result, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const SHARE: &str = "EMMC Images";
const ROOT: &str = "MyWorks";
const LOCAL_NAME: &str = "seestar.local"; // annoncé par le télescope, si le système sait le demander
const SUBS: &str = "_sub"; // fin du nom d'un dossier de photos brutes
const THUMBNAIL: &str = "_thn.jpg";
const KINDS: [&str; 4] = ["stacked", "photos", "pictures", "videos"];
const PICTURES: [&str; 5] = ["jpg", "jpeg", "png", "tif", "tiff"];
const VIDEOS: [&str; 4] = ["mp4", "avi", "mov", "ser"];
const DEPTH: usize = 3; // sous-dossiers d'un objet
const MAX_PREVIEW: u64 = 5_000_000;
const MISSING: [u32; 2] = [0xC000_0034, 0xC000_003A]; // fichier ou dossier absent
/// Interdit, en cours d'écriture, en cours d'effacement : comme absent, ce fichier seulement est perdu.
const REFUSED: [u32; 3] = [0xC000_0022, 0xC000_0043, 0xC000_0056];

#[derive(Clone)]
struct Item {
    path: String,   // dans le partage, avec des « \ »
    local: PathBuf, // sous le dossier de l'ensemble
    kind: &'static str,
    size: u64,
    modified: f64,
}

struct Set {
    host: String,
    name: String,
    files: Vec<Item>,
    thumbnail: Option<(bool, f64, String)>, // préférée, date, chemin
}

impl Set {
    fn id(&self) -> String {
        let mut hasher = DefaultHasher::new();
        (&self.host, &self.name).hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    fn newest(&self) -> f64 {
        self.files.iter().map(|f| f.modified).fold(f64::MIN, f64::max)
    }

    /// (sorte, nombre, octets, cochée d'emblée)
    fn kinds(&self) -> Vec<(&'static str, usize, u64, bool)> {
        let mut out: Vec<_> = KINDS.iter().filter_map(|kind| {
            let sizes: Vec<u64> = self.files.iter().filter(|f| f.kind == *kind).map(|f| f.size).collect();
            // Les vidéos sont lourdes et ne s'empilent pas ici
            (!sizes.is_empty()).then(|| (*kind, sizes.len(), sizes.iter().sum(), *kind != "videos"))
        }).collect();
        if let [only] = &mut out[..] {
            only.3 = true;
        }
        out
    }

    fn public(&self) -> Value {
        let [year, month, day, h, m, s] = civil(self.newest());
        let kinds: Vec<Value> = self.kinds().iter()
            .map(|k| json!({"name": k.0, "count": k.1, "bytes": k.2, "chosen": k.3})).collect();
        json!({"id": self.id(), "name": self.name, "date": format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z"),
               "preview": self.thumbnail.is_some(), "kinds": kinds})
    }
}

/// Ce qu'il faut copier, déjà vérifié.
pub struct Choice {
    set: Arc<Set>,
    files: Vec<Item>,
}

fn folder_of(name: &str, project: &Path) -> PathBuf {
    project.join("telechargements").join(format!("telescope-{}", slugify(name)))
}

impl Choice {
    pub fn folder(&self, project: &Path) -> PathBuf {
        folder_of(&self.set.name, project)
    }

    /// Fichiers qui ne sont pas encore, ou pas entiers, dans `folder`.
    fn missing(&self, folder: &Path) -> Vec<&Item> {
        let here = |f: &Item| fs::metadata(folder.join(&f.local)).is_ok_and(|m| m.is_file() && m.len() == f.size);
        self.files.iter().filter(|f| !here(f)).collect()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn received(&self, folder: &Path) -> usize {
        self.files.len() - self.missing(folder).len()
    }
}

/// « 192.168.1.20 », « seestar.local » ou « hôte:port ».
fn address(text: &str) -> Result<(String, u16)> {
    let text = text.trim();
    let text = text.split_once("://").map_or(text, |(_, rest)| rest);
    let text = text.split(['/', '\\']).next().unwrap_or("");
    let (host, port) = match text.split_once(':') {
        Some((host, port)) => (host, port.parse().ok().filter(|p| *p > 0)),
        None => (text, Some(PORT)),
    };
    let known = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    match port {
        Some(port) if (1..=253).contains(&host.len()) && host.chars().all(known) => Ok((host.into(), port)),
        _ => Err(Error::user("invalid_address")),
    }
}

/// Nom accepté par tous les systèmes, et qui ne peut pas sortir du dossier.
fn safe(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c < ' ' || "<>:\"/\\|?*\x7f".contains(c) { '_' } else { c }).collect();
    let clean: String = clean.trim_end_matches(['.', ' ']).chars().take(150).collect();
    let stem = clean.split('.').next().unwrap_or("").to_ascii_lowercase();
    let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
        || ["com", "lpt"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit()));
    if clean.is_empty() || device { format!("_{clean}") } else { clean }
}

fn thumbnail(name: &str) -> bool {
    name.to_lowercase().ends_with(THUMBNAIL)
}

fn kind_of(name: &str, folder: &str) -> Option<&'static str> {
    if has_suffix(name, &FITS_SUFFIXES) {
        return Some(if name.to_lowercase().contains("stacked") { "stacked" } else { "photos" });
    }
    if has_suffix(name, &PICTURES) {
        // À côté de chaque photo brute, le télescope garde la même en JPEG : inutile ici
        return (!thumbnail(name) && !folder.ends_with(SUBS)).then_some("pictures");
    }
    has_suffix(name, &VIDEOS).then_some("videos")
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name.contains(['/', '\\'])
}

/// Ce qui peut mal tourner pendant une visite ou une copie.
enum Trouble {
    Share(Fault),
    User(Error),
}

impl From<Fault> for Trouble {
    fn from(e: Fault) -> Trouble {
        Trouble::Share(e)
    }
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Trouble {
        Trouble::User(e)
    }
}

fn connect(host: &str) -> std::result::Result<Share, Trouble> {
    let (name, port) = address(host)?;
    Ok(Share::open(&name, SHARE, port)?)
}

fn walk(share: &mut Share, set: &mut Set, path: &str, local: &Path, depth: usize, total: &mut usize)
        -> std::result::Result<(), Trouble> {
    let folder = path.rsplit('\\').next().unwrap_or("");
    for e in share.entries(path)? {
        if hidden(&e.name) {
            continue;
        }
        let inside = format!("{path}\\{}", e.name);
        if e.folder {
            if depth > 0 {
                walk(share, set, &inside, &local.join(safe(&e.name)), depth - 1, total)?;
            }
            continue;
        }
        if thumbnail(&e.name) && e.size <= MAX_PREVIEW {
            let new = (!folder.ends_with(SUBS), e.modified);
            if set.thumbnail.as_ref().is_none_or(|t| new > (t.0, t.1)) {
                set.thumbnail = Some((new.0, new.1, inside.clone()));
            }
        }
        if let Some(kind) = kind_of(&e.name, folder).filter(|_| e.size > 0) {
            *total += 1;
            if *total > MAX_FILES {
                return Err(Error::with("too_many_files", json!({"limit": MAX_FILES})).into());
            }
            set.files.push(Item { path: inside, local: local.join(safe(&e.name)), kind, size: e.size, modified: e.modified });
        }
    }
    Ok(())
}

/// Relit les dossiers d'un seul objet : parcourir toute la mémoire prend de longues secondes.
fn look_again(old: &Set) -> std::result::Result<Set, Trouble> {
    let mut share = connect(&old.host)?;
    let (mut set, mut total) = (Set { host: old.host.clone(), name: old.name.clone(), files: Vec::new(), thumbnail: None }, 0);
    for folder in [old.name.clone(), format!("{}{SUBS}", old.name)] {
        match walk(&mut share, &mut set, &format!("{ROOT}\\{folder}"), Path::new(&safe(&folder)), DEPTH, &mut total) {
            Err(Trouble::Share(Fault::Refused(status))) if MISSING.contains(&status) => {} // l'un des deux suffit
            walked => walked?,
        }
    }
    Ok(set)
}

/// Ensembles d'un télescope, les plus récents d'abord.
fn look(host: &str) -> std::result::Result<Vec<Set>, Trouble> {
    let mut share = connect(host)?;
    let folders = match share.entries(ROOT) {
        Err(Fault::Refused(status)) if MISSING.contains(&status) => return Ok(Vec::new()), // aucune photo encore
        found => found?,
    };
    let (mut sets, mut total) = (Vec::<Set>::new(), 0);
    for e in folders.iter().filter(|e| e.folder && !hidden(&e.name)) {
        let title = e.name.strip_suffix(SUBS).filter(|t| !t.is_empty()).unwrap_or(&e.name);
        let at = sets.iter().position(|s| s.name == title).unwrap_or_else(|| {
            sets.push(Set { host: host.into(), name: title.into(), files: Vec::new(), thumbnail: None });
            sets.len() - 1
        });
        walk(&mut share, &mut sets[at], &format!("{ROOT}\\{}", e.name), Path::new(&safe(&e.name)), DEPTH, &mut total)?;
    }
    sets.retain(|s| !s.files.is_empty());
    sets.sort_by(|a, b| b.newest().total_cmp(&a.newest()).then_with(|| a.name.cmp(&b.name)));
    Ok(sets)
}

#[derive(Default)]
pub struct Gallery {
    known: Mutex<HashMap<String, Arc<Set>>>,
}

impl Gallery {
    /// Photos du télescope à cette adresse ; sans adresse, du premier trouvé sur le réseau.
    pub fn find(&self, host: Option<&str>, discover: impl FnOnce() -> Vec<String>) -> Result<Value> {
        let places = match host.filter(|h| !h.is_empty()) {
            Some(h) => vec![h.to_string()],
            None => discover().into_iter().chain([LOCAL_NAME.to_string()]).collect(),
        };
        for place in places {
            let sets = match look(&place) {
                Ok(sets) => sets,
                Err(Trouble::User(e)) => return Err(e),
                Err(Trouble::Share(e)) => {
                    note!("pas de photos à {place} : {e}");
                    if host.is_some_and(|h| !h.is_empty()) {
                        return Err(Error::with("gallery_unreachable", json!({"host": address(&place)?.0})));
                    }
                    continue;
                }
            };
            let public: Vec<Value> = sets.iter().map(Set::public).collect();
            self.known.lock().unwrap().extend(sets.into_iter().map(|s| (s.id(), Arc::new(s))));
            return Ok(json!({"host": place, "sets": public}));
        }
        Err(Error::user("gallery_not_found"))
    }

    fn set(&self, id: &str) -> Result<Arc<Set>> {
        self.known.lock().unwrap().get(id).cloned().ok_or_else(|| Error::user("gallery_expired"))
    }

    pub fn name(&self, id: &str) -> Result<String> {
        Ok(self.set(id)?.name.clone())
    }

    /// Dossier des photos de cet ensemble dans un projet.
    pub fn folder(&self, id: &str, project: &Path) -> Result<PathBuf> {
        Ok(folder_of(&self.set(id)?.name, project))
    }

    pub fn preview(&self, id: &str) -> Result<Vec<u8>> {
        let set = self.set(id)?;
        let none = || Error::user("not_found");
        let path = &set.thumbnail.as_ref().ok_or_else(none)?.2;
        let mut data = Vec::new();
        let read = connect(&set.host).and_then(|mut share| share.read(path, |piece| {
            data.extend_from_slice(piece);
            if data.len() as u64 > MAX_PREVIEW { Err(Trouble::User(none())) } else { Ok(()) }
        }));
        if read.is_err() || !data.starts_with(b"\xff\xd8\xff") {
            return Err(none());
        }
        Ok(data)
    }

    /// Les photos à empiler de cet objet, relues dans le télescope, et leur nombre. Une photo qui vient d'apparaître, ou
    /// qui a changé depuis la dernière lecture, est peut-être en train de s'écrire : comptée, mais pas encore choisie.
    pub fn fresh(&self, id: &str) -> Result<(Choice, usize)> {
        let old = self.set(id)?;
        let now = Arc::new(look_again(&old).map_err(|e| match e {
            Trouble::User(e) => e,
            Trouble::Share(e) => {
                note!("suivi de {} : {e}", old.name);
                Error::user("gallery_lost")
            }
        })?);
        let before: HashMap<&str, (u64, f64)> = old.files.iter().map(|f| (f.path.as_str(), (f.size, f.modified))).collect();
        let photos: Vec<&Item> = now.files.iter().filter(|f| f.kind == "photos").collect();
        let files = photos.iter().filter(|f| before.get(f.path.as_str()) == Some(&(f.size, f.modified))).map(|f| (*f).clone()).collect();
        let total = photos.len();
        self.known.lock().unwrap().insert(id.into(), now.clone());
        Ok((Choice { set: now, files }, total))
    }

    /// `{set, kinds?}` : refuse tout de suite un choix vide.
    pub fn choose(&self, body: &Value) -> Result<Choice> {
        let invalid = |field: &str| Error::with("invalid", json!({"field": field}));
        let set = self.set(body["set"].as_str().ok_or_else(|| invalid("set"))?)?;
        let kinds: Vec<String> = match &body["kinds"] {
            Value::Null => set.kinds().iter().filter(|k| k.3).map(|k| k.0.to_string()).collect(),
            Value::Array(all) => all.iter().filter_map(|k| k.as_str().map(String::from)).collect(),
            _ => return Err(invalid("kinds")),
        };
        let files: Vec<Item> = set.files.iter().filter(|f| kinds.iter().any(|k| k == f.kind)).cloned().collect();
        if files.is_empty() {
            return Err(invalid("kinds"));
        }
        Ok(Choice { set, files })
    }
}

/// Copie les fichiers qui manquent dans `folder`. `report(part, paramètres)` peut l'arrêter.
///
/// Arrêtée en route, elle garde ce qui est complet : des heures de photos ne se recopient pas.
pub fn download(choice: &Choice, folder: &Path, report: &dyn Fn(f64, Value) -> Result<()>) -> Result<Value> {
    let missing = choice.missing(folder);
    let total: u64 = missing.iter().map(|f| f.size).sum();
    fs::create_dir_all(folder).map_err(|_| Error::user("save_failed"))?;
    let (need, free) = (total + 200_000_000, free_space(folder)?);
    if need > free {
        let giga = |n: u64| (n as f64 / 1e8).round() / 10.0;
        return Err(Error::with("disk_full", json!({"need": giga(need), "free": giga(free)})));
    }
    let tell = |now: u64, done: usize| {
        report((now as f64 / total.max(1) as f64).min(1.0),
               json!({"done": done, "total": missing.len(), "size": (now as f64 / 1e6).round() as u64}))
    };
    let (mut share, mut failed, mut received) = (None, 0, 0);
    for (done, f) in missing.iter().enumerate() {
        for attempt in 0.. {
            tell(received, done)?;
            let copied = match share.take() {
                Some(open) => Ok(open),
                None => connect(&choice.set.host),
            }.and_then(|mut open| {
                let outcome = copy(&mut open, f, &folder.join(&f.local), &|got| tell(received + got, done));
                if !matches!(outcome, Err(Trouble::Share(Fault::Lost(_)))) {
                    share = Some(open);
                }
                outcome
            });
            match copied {
                Ok(()) => break,
                Err(Trouble::User(e)) => return Err(e),
                Err(Trouble::Share(Fault::Refused(s))) if MISSING.contains(&s) || REFUSED.contains(&s) => {
                    failed += 1;
                    break;
                }
                Err(Trouble::Share(e)) => {
                    note!("copie de {} : {e}", f.path);
                    share = None;
                    if attempt == 2 {
                        return Err(Error::user("gallery_lost"));
                    }
                    std::thread::sleep(Duration::from_secs(attempt + 1));
                }
            }
        }
        received += f.size;
        tell(received, done + 1)?;
    }
    Ok(json!({"files": choice.files.len() - failed, "failed": failed, "folder": folder}))
}

fn copy(share: &mut Share, f: &Item, path: &Path, tell: &dyn Fn(u64) -> Result<()>) -> std::result::Result<(), Trouble> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let unsaved = |_: std::io::Error| Trouble::User(Error::user("save_failed"));
    let outcome = (|| {
        fs::create_dir_all(path.parent().unwrap_or(path)).map_err(unsaved)?;
        let mut out = File::create(&part).map_err(unsaved)?;
        let mut got = 0;
        share.read(&f.path, |piece| {
            out.write_all(piece).map_err(unsaved)?;
            got += piece.len() as u64;
            Ok::<(), Trouble>(tell(got)?)
        })?;
        // Certains téléphones refusent de dater un fichier : la photo reste bonne
        let _ = out.set_modified(UNIX_EPOCH + Duration::from_secs_f64(f.modified.max(0.0)));
        drop(out);
        fs::rename(&part, path).map_err(unsaved)
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(&part);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_permis_partout() {
        let names = ["..", "a/b\\c", "CON.fit", "nul", "fin. ", "M 31", "com1", "comete"].map(safe);
        assert_eq!(names, ["_", "a_b_c", "_CON.fit", "_nul", "fin", "M 31", "_com1", "comete"]);
    }

    #[test]
    fn adresses() {
        assert_eq!(address(" http://192.168.1.20/x ").unwrap(), ("192.168.1.20".into(), 445));
        assert_eq!(address("seestar.local:4450").unwrap(), ("seestar.local".into(), 4450));
        for bad in ["", "a b", "hôte", "x:0", "x:70000", "-;rm"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn sortes_de_fichiers() {
        let kinds = [("Light_1.fit", "M 31_sub"), ("Light_1.jpg", "M 31_sub"), ("Stacked_3.FIT", "M 31"), ("Stacked_3.jpg", "M 31"),
                     ("Stacked_3_thn.jpg", "M 31"), ("x.mp4", "Solar_video"), ("x.avi.txt", "Solar_video")].map(|(n, f)| kind_of(n, f));
        assert_eq!(kinds, [Some("photos"), None, Some("stacked"), Some("pictures"), None, Some("videos"), None]);
    }
}
