//! Archives publiques : trouver des images FITS de vrais observatoires et les télécharger.
//!
//! ```text
//! nom ──► position ──► recherche par source ──► ensembles ──► téléchargement ──► FITS simples
//! ```
//!
//! Un « ensemble » est ce qu'un débutant veut vraiment : des fichiers qui vont ensemble (même télescope, même
//! caméra, même cadrage), pas une liste de fichiers épars.
//!
//! Sources, toutes consultées sans compte (décembre 2026) :
//! - `lco` : Las Cumbres Observatory, poses individuelles calibrées, à empiler. CC BY-NC 4.0 ;
//! - `jwst`, `hst` : archive MAST du STScI (NASA/ESA), images déjà empilées. Domaine public ;
//! - `sky` : Digitized Sky Survey 2 par le service hips2fits du CDS, tout le ciel. CC BY-NC-SA 4.0.
//!
//! Écartées : SkyView (mêmes plaques que `sky`), l'archive de l'ESA (mêmes fichiers que MAST), NOIRLab (nuits
//! techniques, difficiles à trier pour un débutant), Pan-STARRS par hips2fits (l'échelle des intensités y change
//! d'un filtre à l'autre).
//!
//! Vie privée : rien ne part sans un geste de l'utilisateur, et rien d'autre que l'objet cherché.
//! Sécurité : https seulement, vers les seuls hôtes de `net::HOSTS` (vérifiés à chaque redirection) ;
//! les adresses restent ici, l'interface ne manipule que des numéros d'ensembles déjà trouvés.

mod cards;
pub mod catalogue;
mod convert;
mod download;
mod lco;
pub mod net;
mod place;
mod preview;
mod sets;
mod sky;
mod space;
#[cfg(test)]
mod tests;
mod text;
mod tiles;
mod wcshead;

pub use astrocraft_core::wcs;
pub use sets::{Set, Target, PER_FILTER};

use astrocraft_core::{json, Error, Job, Result, Value};
use net::{ask, fetch, fetch_json, Net};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub(crate) const MAX_FILE: u64 = 1_500_000_000; // octets, par fichier
const MAX_TOTAL: u64 = 8_000_000_000; // octets, par téléchargement
const MAX_PREVIEW: usize = 15_000_000;
pub const MAX_PER_FILTER: usize = 100;
const CACHE: Duration = Duration::from_secs(3600);

/// Position d'une cible connue d'AstroCraft, sans Internet.
pub fn position(name: &str) -> Option<(f64, f64)> {
    place::local(name).ok()?.map(|t| (t.ra, t.dec))
}

/// Suivi d'une tâche : la tâche entière, ou une partie.
pub trait Watch: Sync {
    fn report(&self, progress: f64, code: &str, params: Value) -> Result<()>;
    fn check(&self) -> Result<()>;
}

impl Watch for Job {
    fn report(&self, progress: f64, code: &str, params: Value) -> Result<()> {
        Job::report(self, progress, code, params)
    }

    fn check(&self) -> Result<()> {
        Job::check(self)
    }
}

/// Une partie d'une tâche : son avancement de 0 à 1 occupe seulement [start, end].
pub struct Part<'a> {
    pub job: &'a dyn Watch,
    pub start: f64,
    pub end: f64,
}

impl Watch for Part<'_> {
    fn report(&self, progress: f64, code: &str, params: Value) -> Result<()> {
        self.job.report(self.start + progress * (self.end - self.start), code, params)
    }

    fn check(&self) -> Result<()> {
        self.job.check()
    }
}

/// Un téléchargement demandé et déjà vérifié.
#[derive(Clone, Debug)]
pub struct Choice {
    pub set: Arc<Set>,
    pub filters: Option<Vec<String>>,
    pub per_filter: usize,
}

impl Choice {
    /// Dossier où vont les photos, dans celui du projet.
    pub fn folder(&self, project: &Path) -> PathBuf {
        project.join("telechargements").join(self.set.folder_name())
    }

    /// Ce que le projet doit retenir après le téléchargement : `{folders?, credits?}`, listes entières.
    /// `data` : les données du projet, avec ses `folders` et ses `credits`.
    pub fn changes(&self, project: &Path, data: &Value) -> Value {
        let folder = self.folder(project);
        let list = |key: &str| data.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let (mut folders, mut credits, mut out) = (list("folders"), list("credits"), json!({}));
        if !folders.iter().filter_map(Value::as_str).any(|f| !f.is_empty() && folder.starts_with(f)) {
            folders.push(json!(folder.to_string_lossy()));
            out["folders"] = Value::Array(folders);
        }
        if !credits.contains(&json!(self.set.credit)) {
            credits.push(json!(self.set.credit));
            out["credits"] = Value::Array(credits);
        }
        out
    }
}

/// Liste bornée : les plus anciens éléments sortent les premiers.
struct Recent<T> {
    most: usize,
    items: Vec<(String, T)>,
}

impl<T: Clone> Recent<T> {
    fn new(most: usize) -> Recent<T> {
        Recent { most, items: Vec::new() }
    }

    fn get(&self, key: &str) -> Option<T> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    fn put(&mut self, key: &str, value: T) {
        self.items.retain(|(k, _)| k != key);
        self.items.push((key.into(), value));
        let extra = self.items.len().saturating_sub(self.most);
        self.items.drain(..extra);
    }
}

struct Memory {
    sets: Recent<Arc<Set>>,
    /// (source, position) -> heure et numéros des ensembles
    answers: Recent<(SystemTime, Vec<String>)>,
    previews: Recent<Arc<Vec<u8>>>,
    places: Recent<Target>,
}

fn invalid(field: &str) -> Error {
    Error::with("invalid", json!({"field": field}))
}

/// Les archives et la mémoire des recherches. Un seul exemplaire suffit ; il se partage entre fils.
pub struct Archives {
    net: Box<dyn Net>,
    memory: Mutex<Memory>,
}

impl Default for Archives {
    fn default() -> Archives {
        Archives::with(Box::<net::Online>::default())
    }
}

impl Archives {
    /// Avec un autre réseau que le vrai, pour les essais.
    pub fn with(net: Box<dyn Net>) -> Archives {
        let memory = Memory { sets: Recent::new(400), answers: Recent::new(200), previews: Recent::new(200), places: Recent::new(200) };
        Archives { net, memory: Mutex::new(memory) }
    }

    /// Télécharge le catalogue d'étoiles, ou reprend le téléchargement.
    pub fn catalogue(&self, home: &Path, job: &dyn Watch) -> Result<Value> {
        catalogue::download(&*self.net, &catalogue::Source::default(), home, job)
    }

    /// `GET /api/archives/sources`
    pub fn sources(&self) -> Value {
        let space = "https://archive.stsci.edu/publishing/mission-acknowledgements";
        json!({
            "sources": [
                {"id": "lco", "kind": "exposures", "license": "CC BY-NC 4.0", "url": "https://lco.global/observatory/acknowledgments/"},
                {"id": "jwst", "kind": "finished", "license": null, "url": space},
                {"id": "hst", "kind": "finished", "license": null, "url": space},
                {"id": "sky", "kind": "finished", "license": "CC BY-NC-SA 4.0", "url": "https://archive.stsci.edu/dss/copyright.html"},
            ],
            "suggestions": place::suggestions(), "per_filter": PER_FILTER, "max_per_filter": MAX_PER_FILTER,
        })
    }

    /// `GET /api/archives/search?q=&source=` : `{target, sets}`. Peut durer une minute.
    pub fn search(&self, q: &str, source: &str) -> Result<Value> {
        if q.chars().count() > 200 {
            return Err(invalid("q"));
        }
        let target = self.resolve(q)?;
        let sets: Vec<Value> = self.find(&target, source)?.iter().map(|s| s.value()).collect();
        Ok(json!({"target": target.value(), "sets": sets}))
    }

    /// Position d'un nom ou de coordonnées ; les cibles connues se passent du réseau.
    pub fn resolve(&self, q: &str) -> Result<Target> {
        let text = place::clean(q);
        if let Some(found) = place::local(&text)? {
            return Ok(found);
        }
        if let Some(found) = self.memory.lock().unwrap().places.get(&text) {
            return Ok(found);
        }
        let found = place::online(&*self.net, &text)?;
        self.memory.lock().unwrap().places.put(&text, found.clone());
        Ok(found)
    }

    /// Ensembles d'une source autour de la cible, les plus utiles d'abord. Gardés une heure.
    pub fn find(&self, target: &Target, source: &str) -> Result<Vec<Arc<Set>>> {
        let key = format!("{source} {:.3} {:.3}", target.ra, target.dec);
        {
            let memory = self.memory.lock().unwrap();
            let recent = memory.answers.get(&key).filter(|(when, _)| when.elapsed().is_ok_and(|t| t < CACHE));
            if let Some(found) = recent.and_then(|(_, ids)| ids.iter().map(|i| memory.sets.get(i)).collect()) {
                return Ok(found);
            }
        }
        let found = match source {
            "lco" => lco::search(&*self.net, target)?,
            "jwst" => space::search(&*self.net, target, "jwst")?,
            "hst" => space::search(&*self.net, target, "hst")?,
            "sky" => sky::search(target),
            _ => return Err(invalid("source")),
        };
        let found: Vec<Arc<Set>> = found.into_iter().map(Arc::new).collect();
        let mut memory = self.memory.lock().unwrap();
        found.iter().for_each(|s| memory.sets.put(&s.id, s.clone()));
        memory.answers.put(&key, (SystemTime::now(), found.iter().map(|s| s.id.clone()).collect()));
        Ok(found)
    }

    fn known(&self, id: &str) -> Result<Arc<Set>> {
        self.memory.lock().unwrap().sets.get(id).ok_or_else(|| Error::user("archive_expired"))
    }

    /// `GET /api/archives/preview/{id}` : JPEG d'un ensemble déjà trouvé ; jamais une adresse venue d'ailleurs.
    pub fn preview(&self, id: &str) -> Result<Vec<u8>> {
        let set = self.known(id)?;
        if let Some(data) = self.memory.lock().unwrap().previews.get(id) {
            return Ok(data.to_vec());
        }
        let net = &*self.net;
        let one = |url: &str| -> Result<Vec<u8>> {
            let mut url = url.to_string();
            if url.starts_with(lco::THUMB) {
                url = text::text(fetch_json(net, ask(&url, 30))?.get("url"));
            }
            let data = fetch(net, ask(&url, 40), MAX_PREVIEW)?;
            let small = std::panic::catch_unwind(|| preview::shrink(&data, 640));
            small.unwrap_or_else(|_| Err(Error::data("JPEG illisible")))
        };
        let data = set.previews.iter().find_map(|url| one(url).ok()).ok_or_else(|| Error::user("not_found"))?;
        self.memory.lock().unwrap().previews.put(id, Arc::new(data.clone()));
        Ok(data)
    }

    /// Vérifie le corps de `POST /api/projects/{id}/archives` : `{set, filters?, per_filter?}`.
    /// Refuse tout de suite un ensemble oublié ou un choix vide.
    pub fn choose(&self, body: &Value) -> Result<Choice> {
        let id = body.get("set").and_then(Value::as_str).filter(|s| s.chars().count() <= 40).ok_or_else(|| invalid("set"))?;
        let filters = match body.get("filters") {
            None | Some(Value::Null) => None,
            Some(list) => {
                let names = list.as_array().filter(|l| l.len() <= 40).ok_or_else(|| invalid("filters"))?;
                let bad = |i: usize| invalid(&format!("filters.{i}"));
                Some(names.iter().enumerate().map(|(i, n)| n.as_str().map(String::from).ok_or_else(|| bad(i))).collect::<Result<Vec<_>>>()?)
            }
        };
        let per_filter = match body.get("per_filter") {
            None => PER_FILTER,
            Some(n) => n.as_f64().filter(|n| n.fract() == 0.0 && (1.0..=MAX_PER_FILTER as f64).contains(n))
                .ok_or_else(|| invalid("per_filter"))? as usize,
        };
        let set = self.known(id)?;
        download::plan(&set, filters.as_deref(), per_filter, Path::new(""))?;
        Ok(Choice { set, filters, per_filter })
    }

    /// Travail de la tâche `archives` : télécharge dans le dossier du projet. Rend `{files, failed, folder}`.
    /// Ensuite, retenir `choice.changes(...)` dans le projet, puis lire ses photos.
    pub fn download(&self, choice: &Choice, project: &Path, job: &dyn Watch) -> Result<Value> {
        let folder = choice.folder(project);
        download::download(&*self.net, &choice.set, choice.filters.as_deref(), choice.per_filter, &folder, job, MAX_TOTAL)
    }
}
