//! Réglages, langues, et choix d'un dossier.

use crate::engine::Engine;
use crate::request::{invalid, number, text};
use astrocraft_archives::catalogue;
use astrocraft_core::project::{read_json, write_json};
use astrocraft_core::{drives, json, library, skymap, Error, Result, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Commit git du programme ; None s'il a été fabriqué sans dépôt.
const COMMIT: Option<&str> = match option_env!("ASTROCRAFT_COMMIT") {
    Some(c) if !c.is_empty() => Some(c),
    _ => None,
};

/// « AstroCraft 0.1.0 (11451cb) », écrit dans les images exportées.
pub fn software() -> String {
    let commit = COMMIT.map(|c| format!(" ({c})")).unwrap_or_default();
    concat!("AstroCraft ", env!("CARGO_PKG_VERSION")).to_string() + &commit
}

/// Valeurs enregistrées, complétées par celles d'origine.
pub fn settings(home: &Path) -> Value {
    let mut out = json!({"language": null, "night": false, "latitude": null, "longitude": null,
                         "indi_host": "localhost", "indi_port": 7624, "auto_quit": true, "star_method": null,
                         "fast": false, "experimental": false, "backup_photos": false});
    let saved = read_json(&home.join("settings.json")).unwrap_or(Value::Null);
    for (key, value) in out.as_object_mut().into_iter().flatten() {
        if let Some(v) = saved.get(key) {
            *value = v.clone();
        }
    }
    out
}

pub fn change_settings(home: &Path, body: &Value) -> Result<Value> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = settings(home);
    for (key, value) in body.as_object().into_iter().flatten() {
        if all.get(key).is_none() {
            continue;
        }
        let good = match key.as_str() {
            "language" => text(body, key, 12).is_ok(),
            "latitude" => value.is_null() || number(body, key, None, -90.0, 90.0).is_ok(),
            "longitude" => value.is_null() || number(body, key, None, -180.0, 180.0).is_ok(),
            "indi_host" => text(body, key, 253)?.is_some_and(|h| !h.is_empty()),
            "star_method" => value.is_null() || value == "shape" || value == "catalogue",
            "indi_port" => value.as_i64().is_some_and(|p| (1..=65535).contains(&p)),
            _ => value.is_boolean(),
        };
        if !good {
            return Err(invalid(key));
        }
        all[key] = value.clone();
    }
    std::fs::create_dir_all(home)?;
    write_json(&home.join("settings.json"), &all)?;
    Ok(all)
}

/// La vitesse avant l'image identique sur tous les appareils ?
pub fn fast(home: &Path) -> bool {
    settings(home)["fast"] == true
}

/// Catalogue d'étoiles, s'il est là et si l'utilisateur veut bien s'en servir.
pub fn star_catalogue(home: &Path) -> Option<PathBuf> {
    let wanted = settings(home)["star_method"] != "shape";
    Some(skymap::path(home)).filter(|c| wanted && c.is_file())
}

pub fn catalogue_status(home: &Path) -> Value {
    let mut out = catalogue::status(home);
    out["method"] = json!(if star_catalogue(home).is_some() { "catalogue" } else { "shape" });
    out
}

/// « ~/Images » -> dossier complet.
pub fn expand(path: &str) -> PathBuf {
    let path = &drives::current(path);
    match path.strip_prefix('~') {
        Some(rest) => drives::home().join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(path),
    }
}

/// Dossiers utiles qui existent, puis les disques.
fn shortcuts(home: &Path, projects: &Path, disks: Vec<Value>) -> Vec<Value> {
    let own = |name: &str| home.join(name);
    let folders = [("home", home.to_path_buf()), ("pictures", own("Pictures")), ("pictures", own("Images")),
                   ("downloads", own("Downloads")), ("downloads", own("Download")), ("downloads", own("Téléchargements")),
                   ("captures", projects.to_path_buf())];
    folders.into_iter().filter(|s| s.1.is_dir()).map(|(code, path)| json!({"code": code, "path": path}))
        .chain(disks.into_iter().map(|d| json!({"code": "drive", "name": d["name"], "path": d["path"]}))).collect()
}

impl Engine {
    pub fn info(&self) -> Value {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.locales).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        let locales: Vec<Value> = files.iter().filter_map(|p| {
            let code = p.file_stem()?.to_string_lossy();
            let texts = read_json(p).ok()?;
            Some(json!({"code": code, "name": texts["language.name"].as_str().unwrap_or(&code)}))
        }).collect();
        // L'application se ferme par sa fenêtre : pas de bouton Quitter
        json!({"version": env!("CARGO_PKG_VERSION"), "commit": COMMIT, "locales": locales,
               "home": self.home, "quit": false, "auto_quit": false})
    }

    pub fn change_settings(&self, body: &Value) -> Result<Value> {
        change_settings(&self.home, body)
    }

    pub fn browse(&self, path: &str) -> Result<Value> {
        let here = if path.is_empty() { drives::home() } else { expand(path) };
        if !here.is_absolute() || !here.is_dir() {
            return Err(Error::with("folder_missing", json!({"path": path})));
        }
        let entries = std::fs::read_dir(&here).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => Error::with("folder_forbidden", json!({"path": here})),
            _ => e.into(),
        })?;
        let (mut folders, mut count) = (Vec::new(), 0);
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if e.path().is_dir() {
                folders.push((name.to_lowercase(), json!({"name": name, "path": e.path()})));
            } else if library::has_suffix(&name, &library::FITS_SUFFIXES) {
                count += 1;
            }
        }
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        let shortcuts = shortcuts(&drives::home(), &self.home.join("projets"), drives::drives());
        // Sous iOS, rien d'utile au-dessus : ce sont les dossiers privés de l'application
        let parent = here.parent().filter(|_| !cfg!(target_os = "ios") || here != drives::home());
        Ok(json!({"path": here, "parent": parent, "folders": folders.into_iter().map(|f| f.1).collect::<Vec<_>>(),
                  "fits": count, "shortcuts": shortcuts, "mount_first": cfg!(all(unix, not(any(target_vendor = "apple", target_os = "android"))))}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_disques_viennent_apres_les_dossiers_qui_existent() {
        let home = std::env::temp_dir().join(format!("astrocraft-raccourcis-{}", std::process::id()));
        std::fs::create_dir_all(home.join("Images")).unwrap();
        let disk = json!({"name": "Clé", "path": "/Volumes/Clé"});
        let found = shortcuts(&home, &home.join("projets"), vec![disk]);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(found, [json!({"code": "home", "path": home}), json!({"code": "pictures", "path": home.join("Images")}),
                           json!({"code": "drive", "name": "Clé", "path": "/Volumes/Clé"})]);
    }
}
