//! Un projet = un dossier contenant project.json, les piles, les captures et les exports.
//!
//! Les photos originales de l'utilisateur ne sont jamais déplacées, modifiées ni supprimées.

use crate::{Error, Result};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn defaults() -> Map<String, Value> {
    let all = json!({
        "name": "",
        "created": 0,
        "folders": [], // dossiers de photos choisis par l'utilisateur
        "picky": "normal", // sévérité du tri : tolerant | normal | strict
        "overrides": {}, // empreinte -> true/false : choix manuels garder/écarter
        "rejection": "normal", // rejet des satellites et avions : soft | normal | strong
        "pixels": {"dead": true, "isolated": true, "keep": []}, // défauts du capteur à corriger
        "trails": {"mask": true, "keep": []}, // traces de satellites à retirer
        "clouds": {"mask": true, "keep": []}, // nuages partiels à retirer
        "reference": null, // empreinte de la pose sur laquelle tout est aligné
        "recipe": {}, // réglages de l'étape « Embellir »
        "built": [], // piles prêtes : {filter, count, exposure, margin, full, starless}
        "credits": [], // mentions à citer pour les images venues d'archives publiques
        "wanted": null, // recette importée : photos attendues
    });
    match all {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

/// Lettres sans accent, chiffres et tirets.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match plain(c) {
            Some(c) => out.push(c),
            None if !out.ends_with('-') && !accent(c) => out.push('-'),
            None => {}
        }
    }
    let out: String = out.trim_matches('-').chars().take(60).collect();
    if out.is_empty() { "projet".into() } else { out }
}

fn accent(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

fn plain(c: char) -> Option<char> {
    if c.is_ascii_alphanumeric() {
        return Some(c);
    }
    let groups = [("àáâãäå", 'a'), ("ç", 'c'), ("èéêë", 'e'), ("ìíîï", 'i'), ("ñ", 'n'), ("òóôõö", 'o'), ("ùúûü", 'u'), ("ýÿ", 'y')];
    let low = c.to_lowercase().next()?;
    let found = groups.iter().find(|(g, _)| g.contains(low))?.1;
    Some(if c.is_uppercase() { found.to_ascii_uppercase() } else { found })
}

/// Écriture atomique : une panne de courant ne laisse pas un fichier à moitié écrit.
pub fn write_json(path: &Path, data: &Value) -> Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
    std::fs::write(&partial, serde_json::to_string_pretty(data)?)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

pub fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

pub struct Project {
    pub id: String,
    pub path: PathBuf,
    data: Mutex<Map<String, Value>>,
}

impl Project {
    fn open(path: PathBuf) -> Result<Project> {
        let mut data = defaults();
        if let Value::Object(stored) = read_json(&path.join("project.json"))? {
            data.extend(stored);
        }
        for folder in data.get_mut("folders").and_then(Value::as_array_mut).into_iter().flatten() {
            *folder = json!(crate::drives::current(folder.as_str().unwrap_or_default()));
        }
        Ok(Project { id: path.file_name().unwrap_or_default().to_string_lossy().into(), path, data: Mutex::new(data) })
    }

    pub fn get(&self, key: &str) -> Value {
        self.data.lock().unwrap().get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn text(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or_default().into()
    }

    pub fn data(&self) -> Map<String, Value> {
        self.data.lock().unwrap().clone()
    }

    /// Change et enregistre quelques valeurs.
    pub fn update(&self, changes: Value) -> Result<()> {
        self.change(|_| changes)
    }

    /// Comme `update`, d'après les valeurs actuelles, que rien d'autre ne change entre-temps.
    pub fn change(&self, f: impl FnOnce(&Map<String, Value>) -> Value) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        match f(&data) {
            Value::Object(changes) if !changes.is_empty() => data.extend(changes),
            _ => return Ok(()),
        }
        write_json(&self.path.join("project.json"), &Value::Object(data.clone()))
    }

    /// Sous-dossier du projet, créé au besoin.
    pub fn dir(&self, name: &str) -> Result<PathBuf> {
        let path = self.path.join(name);
        std::fs::create_dir_all(&path)?;
        Ok(path)
    }
}

pub struct ProjectStore {
    root: PathBuf,
    open: Mutex<HashMap<String, Arc<Project>>>,
}

impl ProjectStore {
    pub fn new(home: &Path) -> ProjectStore {
        ProjectStore { root: home.join("projets"), open: Mutex::default() }
    }

    pub fn list(&self) -> Vec<Value> {
        let mut out: Vec<(f64, Value)> = std::fs::read_dir(&self.root).into_iter().flatten().flatten()
            .filter_map(|d| {
                let p = self.get(&d.file_name().to_string_lossy()).ok()?;
                let built = p.get("built").as_array().is_some_and(|b| !b.is_empty());
                let created = p.get("created");
                Some((created.as_f64().unwrap_or(0.0), json!({"id": p.id, "name": p.get("name"), "created": created, "stacked": built})))
            })
            .collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.into_iter().map(|p| p.1).collect()
    }

    /// `today` : nom donné à un projet sans nom.
    pub fn create(&self, name: &str, today: &str) -> Result<Arc<Project>> {
        let name: String = name.trim().chars().take(80).collect();
        let name = if name.is_empty() { today.to_string() } else { name };
        std::fs::create_dir_all(&self.root)?;
        let base = slugify(&name);
        for n in 1..1000 {
            let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
            let path = self.root.join(&id);
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    let now = std::time::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64());
                    write_json(&path.join("project.json"), &json!({"name": name, "created": now}))?;
                    return self.get(&id);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::data("trop de projets du même nom"))
    }

    pub fn get(&self, id: &str) -> Result<Arc<Project>> {
        // L'identifiant vient d'une adresse : il ne doit pas permettre de sortir du dossier
        let missing = || Error::user("project_not_found");
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(missing());
        }
        let mut open = self.open.lock().unwrap();
        let path = self.root.join(id);
        if !path.join("project.json").is_file() {
            open.remove(id); // supprimé : gardé en mémoire, il recréerait son dossier
            return Err(missing());
        }
        if let Some(p) = open.get(id) {
            return Ok(p.clone());
        }
        let project = Arc::new(Project::open(path)?);
        open.insert(id.into(), project.clone());
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_nom_devient_un_dossier() {
        assert_eq!(slugify("Nébuleuse d'Orion — M 42"), "Nebuleuse-d-Orion-M-42");
        assert_eq!(slugify("***"), "projet");
    }

    #[test]
    fn un_projet_se_garde_et_ne_sort_pas_de_son_dossier() {
        let home = std::env::temp_dir().join(format!("astrocraft-projet-{}", std::process::id()));
        let p = ProjectStore::new(&home).create("Été", "2026-01-01").unwrap();
        p.update(json!({"picky": "strict"})).unwrap();
        let store = ProjectStore::new(&home);
        assert_eq!(store.get("Ete").unwrap().text("picky"), "strict");
        assert_eq!(store.list().len(), 1);
        assert!(store.get("../Ete").is_err() && store.get("rien").is_err());
        std::fs::remove_dir_all(home.join("projets/Ete")).unwrap();
        assert!(store.get("Ete").is_err() && store.list().is_empty()); // supprimé, même s'il était ouvert
        std::fs::remove_dir_all(home).unwrap();
    }
}
