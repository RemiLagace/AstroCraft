//! Projets : état complet, réglages, dossiers, calcul, recette et exports.

use crate::engine::Engine;
use crate::request::{invalid, number, text, Reply};
use crate::system::{fast, catalogue_status, change_settings, expand, star_catalogue};
use astrocraft_archives::{catalogue, Part, Watch};
use astrocraft_core::choices::{CloudChoice, Fixes, TrailChoice};
use astrocraft_core::project::{slugify, Project};
use astrocraft_core::quality::Graded;
use astrocraft_core::{json, library, pipeline, quality, skymap, stacking, Error, Job, Map, Result, Value};
use astrocraft_develop::{self as develop, recipefile, Open};
use astrocraft_rig::gallery;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn folders(p: &Project) -> Vec<String> {
    list(&p.get("folders")).iter().filter_map(|f| f.as_str().map(String::from)).collect()
}

pub fn built(p: &Project, filter: &str) -> Result<Value> {
    list(&p.get("built")).iter().find(|b| b["filter"] == filter).cloned().ok_or_else(|| Error::user("not_found"))
}

fn values(frames: &[Graded]) -> Result<Vec<Value>> {
    match json!(frames) {
        Value::Array(v) => Ok(v),
        _ => Err(Error::data("photos")),
    }
}

/// Ajoute un dossier de photos au projet, sauf s'il est dans un dossier déjà choisi.
fn link_folder(p: &Project, path: &Path) -> Result<()> {
    p.change(|data| {
        let mut all = list(&data["folders"]).to_vec();
        if all.iter().filter_map(Value::as_str).any(|f| path.starts_with(f)) {
            return json!({});
        }
        all.push(json!(path));
        json!({"folders": all})
    })
}

/// Lit les photos des dossiers du projet et mesure les nouvelles.
fn scan(p: &Project, job: &dyn Watch) -> Result<Value> {
    let count = |done: usize, total: usize| (done as f64 / total.max(1) as f64, json!({"done": done, "total": total}));
    let (frames, ignored) = library::scan(&folders(p), &|done, total| {
        let (part, params) = count(done, total);
        job.report(0.2 * part, "scan.read", params)
    })?;
    let mut measures = pipeline::load(p).measures;
    let lights: Vec<_> = frames.iter().filter(|f| f.kind == "light").cloned().collect();
    let measured = quality::measure_all(&lights, &mut measures, &|done, total| {
        let (part, params) = count(done, total);
        job.report(0.2 + 0.8 * part, "scan.measure", params)
    });
    let total = frames.len();
    // Annulé en route : les mesures déjà faites restent
    pipeline::save(p, &pipeline::Stored { frames, ignored, measures })?;
    measured?;
    Ok(json!({"frames": total}))
}

/// Calcule ce qui manque, puis prépare « Embellir ».
fn stack(project: &Project, open: &Open, wish: &pipeline::Wish, job: &Job) -> Result<Value> {
    open.close(); // les aperçus rendent leur mémoire au calcul
    let done = pipeline::build(project, wish, job)?;
    // Embellir s'ouvrira alors tout de suite. Les piles, elles, sont déjà prêtes : tant pis en cas d'arrêt
    let built = project.get("built");
    let _ = open.get(&project.id, list(&built), &project.dir("cache")?).and_then(|dev| {
        if dev.scale > 1 { // une petite image s'ouvre déjà vite
            job.report(0.99, "develop.prepare", json!({}))?;
            dev.prepare(|| job.check())?;
        }
        Ok(())
    });
    Ok(done)
}

impl Engine {
    pub fn describe(&self, p: &Project) -> Result<Value> {
        let stored = pipeline::load(p);
        let frames = pipeline::graded(p, &stored);
        let mut counts: Map<String, Value> = ["light", "dark", "flat", "bias", "stacked"].iter()
            .map(|k| (k.to_string(), json!(frames.iter().filter(|f| f.photo.kind == *k).count()))).collect();
        let lights: Vec<&Graded> = frames.iter().filter(|f| f.photo.kind == "light").collect();
        counts.insert("kept".into(), json!(lights.iter().filter(|f| f.keep).count()));
        let mut filters: Vec<(&str, usize, usize, f64)> = Vec::new();
        for f in &lights {
            let at = filters.iter().position(|g| g.0 == f.photo.filter).unwrap_or_else(|| {
                filters.push((&f.photo.filter, 0, 0, 0.0));
                filters.len() - 1
            });
            filters[at].1 += 1;
            if f.keep {
                filters[at].2 += 1;
                filters[at].3 += f.photo.exposure;
            }
        }
        let mut wanted = Value::Null;
        let used: Vec<Value> = list(&p.get("wanted")).iter().filter(|w| w["used"] == true).cloned().collect();
        if p.get("wanted").is_array() {
            let have: HashSet<&str> = frames.iter().map(|f| f.photo.id.as_str()).collect();
            let missing: Vec<&Value> = used.iter().filter(|w| !have.contains(w["id"].as_str().unwrap_or(""))).map(|w| &w["name"]).collect();
            wanted = json!({"total": used.len(), "found": used.len() - missing.len(), "missing": missing});
        }
        let built: Vec<Value> = list(&p.get("built")).iter().map(|b| {
            Value::Object(["filter", "count", "exposure", "margin", "coverage", "trails", "stars"].iter().map(|k| (k.to_string(), b[*k].clone())).collect())
        }).collect();
        let mut names: Vec<String> = built.iter().filter_map(|b| b["filter"].as_str().map(String::from)).collect();
        if names.is_empty() {
            names = lights.iter().filter(|f| f.keep).map(|f| f.photo.filter.clone()).collect::<HashSet<_>>().into_iter().collect();
            names.sort();
        }
        // Piles à mélanger : dans l'ordre du calcul, les trois couleurs d'abord
        let (colour, mono): (Vec<_>, Vec<_>) = built.iter().filter_map(|b| b["filter"].as_str()).partition(|f| *f == "RGB");
        let mut stacks: Vec<String> = colour.iter().flat_map(|_| ["RGB.r", "RGB.g", "RGB.b"]).chain(mono).map(String::from).collect();
        if stacks.is_empty() {
            stacks = develop::stack_names(&names);
            stacks.sort();
        }
        let look = develop::describe();
        Ok(json!({
            "id": p.id, "name": p.get("name"), "path": p.path,
            "folders": p.get("folders"), "credits": p.get("credits"),
            "picky": p.get("picky"), "rejection": p.get("rejection"), "pixels": p.get("pixels"),
            "trails": p.get("trails"), "clouds": p.get("clouds"),
            "recipe": develop::sanitize(&p.get("recipe")), "built": built,
            "ignored": json!(stored.ignored), "wanted": wanted, "counts": counts,
            "filters": filters.iter().map(|f| json!({"filter": f.0, "count": f.1, "kept": f.2, "exposure": f.3})).collect::<Vec<_>>(),
            "heavy": pipeline::status(p, &frames, &self.wish(p)),
            "palettes": develop::available_palettes(&names),
            "mix": develop::mix_value(&develop::start_mix(&stacks)),
            "mixes": if names.is_empty() { json!({}) } else { develop::mixes(&names, &stacks) },
            "steps": look["steps"], "styles": look["styles"],
        }))
    }

    /// Ce qui partirait avec le projet. `photos` : celles prises, copiées ou téléchargées par AstroCraft, qui sont
    /// peut-être les seules ; `users` : les autres projets qui s'en servent.
    pub fn contents(&self, p: &Project) -> Value {
        let (mut bytes, mut photos, mut exports) = (0, 0, 0);
        let mut todo = vec![p.path.clone()];
        while let Some(folder) = todo.pop() {
            for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let (Ok(kind), name) = (e.file_type(), e.file_name().to_string_lossy().into_owned()) else { continue };
                if kind.is_dir() {
                    todo.push(e.path());
                } else if kind.is_file() {
                    bytes += e.metadata().map_or(0, |m| m.len());
                    let inside = |name: &str| folder.starts_with(p.path.join(name));
                    let own = name.starts_with('.') || name.ends_with(".json") || inside("cache");
                    photos += usize::from(!own && !inside("exports"));
                    exports += usize::from(!own && inside("exports"));
                }
            }
        }
        let others = self.store.list();
        let users: Vec<Value> = others.iter().filter(|o| o["id"] != p.id.as_str())
            .filter_map(|o| self.store.get(o["id"].as_str()?).ok())
            .filter(|o| photos > 0 && folders(o).iter().map(Path::new).any(|f| f.starts_with(&p.path) || p.path.starts_with(f))).map(|o| o.get("name")).collect();
        json!({"path": p.path, "bytes": bytes, "photos": photos, "exports": exports, "users": users})
    }

    /// Ferme les fichiers du projet, pour que l'interface puisse mettre son dossier à la corbeille.
    pub fn close(&self, p: &Project) -> Result<Value> {
        if self.jobs.current().is_some_and(|j| j.running() && j.project == p.id) {
            return Err(Error::user("busy"));
        }
        if self.rig.status()["session"]["state"] == "running" {
            return Err(Error::user("rig_busy"));
        }
        if self.follower.project().is_some_and(|id| id == p.id) {
            self.follower.stop(); // une copie recréerait le dossier
        }
        self.open.close();
        Ok(json!({"path": p.path}))
    }

    /// Efface le projet pour de bon : seulement là où il n'y a pas de corbeille.
    pub fn erase(&self, p: &Project) -> Result<Value> {
        self.close(p)?;
        std::fs::remove_dir_all(&p.path)?;
        Ok(Value::Array(self.store.list()))
    }

    /// Ce que la recette du projet demande aux étapes lourdes.
    fn wish(&self, p: &Project) -> pipeline::Wish {
        let recipe = develop::sanitize(&p.get("recipe"));
        pipeline::Wish {
            optics: recipe["optics"].as_f64().unwrap_or(0.0),
            fast: fast(&self.home),
            catalogue: star_catalogue(&self.home),
            named: astrocraft_archives::position,
        }
    }

    fn algorithms(&self) -> recipefile::Algorithms {
        recipefile::Algorithms {
            stack: stacking::VERSION,
            optics: pipeline::OPTICS_VERSION,
            starless: pipeline::STARLESS_VERSION,
            sky: star_catalogue(&self.home).map(|_| skymap::VERSION),
            fast: fast(&self.home),
        }
    }

    pub fn get_catalogue(&self) -> Result<Value> {
        let (home, archives) = (self.home.clone(), self.archives.clone());
        Ok(self.jobs.start("catalogue", "", move |job| {
            archives.catalogue(&home, job)?;
            change_settings(&home, &json!({"star_method": "catalogue"}))?; // demandé pour s'en servir
            Ok(catalogue_status(&home))
        })?.as_value())
    }

    pub fn remove_catalogue(&self) -> Result<Value> {
        if self.jobs.current().is_some_and(|j| j.as_value()["state"] == "running") {
            return Err(Error::user("busy"));
        }
        catalogue::remove(&self.home)?;
        Ok(catalogue_status(&self.home))
    }

    pub fn create(&self, body: &Value) -> Result<Value> {
        let name = text(body, "name", 200)?.unwrap_or("");
        self.describe(&*self.store.create(name, &astrocraft_rig::today())?)
    }

    pub fn patch(&self, p: &Project, body: &Value) -> Result<Value> {
        let mut changes = Map::new();
        for (key, value) in body.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
            let known = |ok: bool| if ok { Ok(value.clone()) } else { Err(invalid(key)) };
            let new = match key.as_str() {
                "name" => match text(body, key, 200)?.unwrap_or("").trim() {
                    "" => continue,
                    name => json!(name.chars().take(80).collect::<String>()),
                },
                "picky" => known(value.as_str().and_then(quality::limits).is_some())?,
                "rejection" => known(value.as_str().and_then(stacking::rejection).is_some())?,
                "pixels" => Fixes::clean(&known(value.is_object())?).as_value(),
                "trails" => TrailChoice::clean(&known(value.is_object())?).as_value(),
                "clouds" => CloudChoice::clean(&known(value.is_object())?).as_value(),
                "recipe" => develop::sanitize(&known(value.is_object())?),
                _ => continue,
            };
            changes.insert(key.clone(), new);
        }
        p.update(Value::Object(changes))?;
        self.describe(p)
    }

    pub fn add_folder(&self, p: &Arc<Project>, body: &Value) -> Result<Value> {
        if let Some(given) = text(body, "path", 4096)? {
            let path = expand(given);
            if !path.is_absolute() || !path.is_dir() {
                return Err(Error::with("folder_missing", json!({"path": given})));
            }
            link_folder(p, &path)?;
        }
        let project = p.clone();
        Ok(self.jobs.start("scan", &p.id, move |job| scan(&project, job))?.as_value())
    }

    pub fn remove_folder(&self, p: &Project, body: &Value) -> Result<Value> {
        let gone = &body["path"];
        p.change(|data| json!({"folders": list(&data["folders"]).iter().filter(|f| *f != gone).collect::<Vec<_>>()}))?;
        let mut stored = pipeline::load(p);
        let roots: Vec<PathBuf> = folders(p).into_iter().map(PathBuf::from).collect();
        stored.frames.retain(|f| roots.iter().any(|r| Path::new(&f.path).starts_with(r)));
        pipeline::save(p, &stored)?;
        self.describe(p)
    }

    pub fn download(&self, p: &Arc<Project>, body: &Value) -> Result<Value> {
        let choice = self.archives.choose(body)?; // refuse tout de suite un choix vide
        let (project, archives) = (p.clone(), self.archives.clone());
        Ok(self.jobs.start("archives", &p.id, move |job| {
            let mut done = archives.download(&choice, &project.path, &Part { job, start: 0.0, end: 0.8 })?;
            project.change(|data| choice.changes(&project.path, &Value::Object(data.clone())))?;
            done["frames"] = scan(&project, &Part { job, start: 0.8, end: 1.0 })?["frames"].clone();
            Ok(done)
        })?.as_value())
    }

    pub fn find_gallery(&self, body: &Value) -> Result<Value> {
        self.gallery.find(text(body, "host", 260)?, || {
            let found = self.rig.discover().unwrap_or_default();
            let mut hosts: Vec<String> = found.iter().filter_map(|d| d["host"].as_str().map(String::from)).collect();
            hosts.dedup();
            hosts
        })
    }

    /// Copie des photos du télescope dans le projet, puis les lit.
    pub fn copy_gallery(&self, p: &Arc<Project>, body: &Value) -> Result<Value> {
        let choice = self.gallery.choose(body)?;
        if self.follower.project().is_some_and(|id| id == p.id) {
            return Err(Error::user("busy")); // deux copies écriraient les mêmes fichiers
        }
        let project = p.clone();
        Ok(self.jobs.start("gallery", &p.id, move |job| {
            let folder = choice.folder(&project.path);
            std::fs::create_dir_all(&folder).map_err(|_| Error::user("save_failed"))?;
            // Dès le départ : arrêté en route, le projet connaît déjà les photos reçues
            link_folder(&project, &folder)?;
            let mut done = gallery::download(&choice, &folder, &|part, params| job.report(0.8 * part, "archive.download", params))?;
            done["frames"] = scan(&project, &Part { job, start: 0.8, end: 1.0 })?["frames"].clone();
            Ok(done)
        })?.as_value())
    }

    pub fn build(&self, p: &Arc<Project>) -> Result<Value> {
        let (project, open, wish) = (p.clone(), self.open.clone(), self.wish(p));
        Ok(self.jobs.start("build", &p.id, move |job| stack(&project, &open, &wish, job))?.as_value())
    }

    // ----------------------------------------------------------- suivi d'une capture

    /// Copie les photos d'un objet à mesure que le télescope les prend, jusqu'à `stop_following`.
    pub fn follow(&self, p: &Arc<Project>, body: &Value) -> Result<Value> {
        let set = text(body, "set", 64)?.ok_or_else(|| invalid("set"))?;
        let folder = self.gallery.folder(set, &p.path)?;
        if self.jobs.current().is_some_and(|j| j.running() && j.kind == "gallery" && j.project == p.id) {
            return Err(Error::user("busy"));
        }
        std::fs::create_dir_all(&folder).map_err(|_| Error::user("save_failed"))?;
        link_folder(p, &folder)?;
        self.follower.start(&self.gallery, set, &p.id, folder)
    }

    pub fn stop_following(&self) -> Value {
        self.follower.stop();
        self.follower.status()
    }

    /// Lit les photos reçues, puis refait l'image s'il le faut. Une seule photo ne s'empile pas encore : rien à signaler.
    pub fn stack_followed(&self, p: &Arc<Project>) -> Result<Value> {
        let (project, open, wish) = (p.clone(), self.open.clone(), self.wish(p));
        Ok(self.jobs.start("follow", &p.id, move |job| {
            scan(&project, &Part { job, start: 0.0, end: 0.05 })?;
            let state = pipeline::status(&project, &pipeline::graded(&project, &pipeline::load(&project)), &wish);
            if state["ready"] == true || state["error"]["code"] == "not_enough_frames" {
                return Ok(json!({"built": null}));
            }
            let before = project.get("built");
            let done = stack(&project, &open, &wish, job)?;
            pipeline::forget_rounds(&project, &before)?;
            Ok(done)
        })?.as_value())
    }

    // ----------------------------------------------------------- recette et exports

    /// Recette complète ; `recipe` : réglages d'« Embellir » vraiment rendus, sinon ceux du projet.
    fn note(&self, p: &Project, recipe: Option<&Value>) -> Result<Value> {
        let frames = values(&pipeline::graded(p, &pipeline::load(p)))?;
        Ok(recipefile::build(&Value::Object(p.data()), &frames, recipe, self.algorithms(), &crate::system::software()))
    }

    pub fn recipe_file(&self, p: &Project) -> Result<Reply> {
        let text = format!("{:#}", self.note(p, None)?);
        let name = format!("{}.json", slugify(&p.text("name")));
        Ok(Reply { headers: json!({"Content-Disposition": format!("attachment; filename=\"{name}\"")}),
                   ..Reply::file("application/json", text.into_bytes()) })
    }

    pub fn open_recipe(&self, data: &[u8]) -> Result<Value> {
        let loaded = recipefile::load(data, self.algorithms())?;
        let p = self.store.create(loaded["name"].as_str().unwrap_or(""), &astrocraft_rig::today())?;
        p.update(recipefile::changes(&loaded))?;
        Ok(json!({"project": self.describe(&p)?, "same_algorithms": loaded["same_algorithms"], "fast": loaded["fast"]}))
    }

    pub fn export(&self, p: &Arc<Project>, body: &Value) -> Result<Value> {
        let screen = match &body["screen"] {
            Value::Null => None,
            s => Some(develop::Screen {
                width: number(s, "width", None, 64.0, 8192.0)? as usize,
                height: number(s, "height", None, 64.0, 8192.0)? as usize,
                x: number(s, "x", Some(0.5), 0.0, 1.0)?,
                y: number(s, "y", Some(0.5), 0.0, 1.0)?,
                zoom: number(s, "zoom", Some(1.0), 1.0, 10.0)?,
            }),
        };
        let formats: Vec<String> = list(&body["formats"]).iter().filter_map(Value::as_str)
            .filter(|f| develop::FORMATS.iter().any(|(k, _)| k == f) && (*f != "screen" || screen.is_some())).map(String::from).collect();
        if formats.is_empty() {
            return Err(Error::user("no_format"));
        }
        // Une image et sa recette doivent correspondre : pas d'export avec des piles périmées
        if pipeline::status(p, &pipeline::graded(p, &pipeline::load(p)), &self.wish(p))["ready"] != true {
            return Err(Error::user("outdated"));
        }
        let (dev, project) = (self.developer(p)?, p.clone());
        // La palette choisie d'office fait partie de l'image : la recette doit la nommer
        let recipe = dev.recipe(&p.get("recipe")).value();
        let note = self.note(p, Some(&recipe))?;
        Ok(self.jobs.start("export", &p.id, move |job| {
            dev.export(&recipe, &note, &formats, screen, &project.dir("exports")?, &slugify(&project.text("name")), job)
        })?.as_value())
    }

    pub fn exports(&self, p: &Project) -> Result<Value> {
        let mut out: Vec<(f64, String, Value)> = std::fs::read_dir(p.dir("exports")?)?.flatten().filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let info = e.metadata().ok().filter(|_| [".jpg", ".png", ".tif", ".json"].iter().any(|x| name.ends_with(x)))?;
            let date = info.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64();
            let value = json!({"kind": develop::export_kind(&name), "name": name, "path": e.path(), "size": info.len(), "date": date});
            Some((date, name, value))
        }).collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        Ok(Value::Array(out.into_iter().map(|f| f.2).collect()))
    }

    /// Seulement un nom présent dans ce dossier : jamais un chemin.
    fn exported(p: &Project, name: &str) -> Result<PathBuf> {
        std::fs::read_dir(p.dir("exports")?)?.flatten().find(|e| e.file_name() == name && e.path().is_file())
            .map(|e| e.path()).ok_or_else(|| Error::user("not_found"))
    }

    /// Efface une image enregistrée pour de bon : seulement là où il n'y a pas de corbeille.
    pub fn remove_export(&self, p: &Project, name: &str) -> Result<Value> {
        std::fs::remove_file(Engine::exported(p, name)?)?;
        self.exports(p)
    }

    pub fn export_file(&self, p: &Project, name: &str) -> Result<Reply> {
        let path = Engine::exported(p, name)?;
        let kind = match path.extension().and_then(|e| e.to_str()) {
            Some("jpg") => "image/jpeg",
            Some("png") => "image/png",
            Some("tif") => "image/tiff",
            _ => "application/json",
        };
        Ok(Reply::file(kind, std::fs::read(path)?))
    }
}
