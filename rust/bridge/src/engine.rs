//! État du moteur, et choix de la fonction qui répond à chaque route.

use crate::request::{Reply, Request};
use astrocraft_archives::Archives;
use astrocraft_core::jobs::JobRunner;
use astrocraft_core::project::ProjectStore;
use astrocraft_core::{json, quality, Error, Result, Value};
use astrocraft_develop::Open;
use astrocraft_rig::{Follower, Gallery, RigManager};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Engine {
    pub home: PathBuf,
    pub locales: PathBuf,
    pub store: ProjectStore,
    pub jobs: JobRunner,
    pub archives: Arc<Archives>,
    pub rig: RigManager,
    pub gallery: Arc<Gallery>,
    pub follower: Follower,
    pub open: Arc<Open>,
}

impl Engine {
    pub fn new(home: &Path, locales: &Path) -> Engine {
        let folder = home.to_path_buf();
        let measure = |a: &_| {
            let m = quality::measure_plane(a);
            json!({"hfd": m.hfd, "stars": m.stars})
        };
        Engine {
            home: home.into(),
            locales: locales.into(),
            store: ProjectStore::new(home),
            jobs: JobRunner::default(),
            archives: Arc::default(),
            rig: RigManager::new(move || crate::system::settings(&folder), measure),
            gallery: Arc::default(),
            follower: Follower::default(),
            open: Arc::default(),
        }
    }

    /// Annule la tâche et débranche le télescope : quitter ne doit pas laisser une monture tourner.
    pub fn stop(&self) {
        if let Some(job) = self.jobs.current() {
            job.cancel();
        }
        self.follower.stop();
        self.rig.disconnect();
    }

    pub fn answer(&self, r: &Request) -> Reply {
        self.route(r).unwrap_or_else(|e| Reply::error(&e))
    }

    fn route(&self, r: &Request) -> Result<Reply> {
        let parts = r.parts();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let done = |v: Value| Ok(Reply::json(&v));
        match (r.method, &parts[..]) {
            ("GET", ["info"]) => done(self.info()),
            ("GET", ["settings"]) => done(crate::system::settings(&self.home)),
            ("PUT", ["settings"]) => done(self.change_settings(&r.json()?)?),
            ("GET", ["browse"]) => done(self.browse(r.query("path").unwrap_or(""))?),
            ("GET", ["job"]) => done(self.job()),
            ("POST", ["job", "cancel"]) => {
                if let Some(job) = self.jobs.current() {
                    job.cancel();
                }
                done(self.job())
            }
            ("GET", ["archives", "sources"]) => done(self.archives.sources()),
            ("GET", ["archives", "search"]) => done(self.archives.search(r.query("q").unwrap_or(""), r.query("source").unwrap_or(""))?),
            ("GET", ["archives", "preview", id]) => Ok(Reply::jpeg(self.archives.preview(id)?)),
            ("GET", ["catalogue"]) => done(crate::system::catalogue_status(&self.home)),
            ("POST", ["catalogue"]) => done(self.get_catalogue()?),
            ("DELETE", ["catalogue"]) => done(self.remove_catalogue()?),
            ("POST", ["gallery"]) => done(self.find_gallery(&r.json()?)?),
            ("GET", ["gallery", "preview", id]) => Ok(Reply::jpeg(self.gallery.preview(id)?)),
            ("GET", ["follow"]) => done(self.follower.status()),
            ("POST", ["follow", "stop"]) => done(self.stop_following()),
            ("POST", ["recipes", "open"]) => done(self.open_recipe(r.body)?),
            ("GET", ["projects"]) => done(Value::Array(self.store.list())),
            ("POST", ["projects"]) => done(self.create(&r.json()?)?),
            (_, ["projects", id, rest @ ..]) => self.project(r, id, rest),
            ("GET", ["rig", "shot.jpg"]) => Ok(Reply::jpeg(self.rig.shot_jpeg()?.to_vec())),
            ("POST", ["rig", "session"]) => {
                let body = r.json()?;
                let project = self.store.get(body["project"].as_str().unwrap_or(""))?;
                let name = Some(project.text("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| project.id.clone());
                done(self.rig.session(&project.dir("captures")?, &name, &body)?)
            }
            (_, ["rig", ..] | ["targets"]) => done(self.rig.call(r.method, &r.path, &r.json()?)?),
            _ => Err(Error::user("not_found")),
        }
    }

    fn project(&self, r: &Request, id: &str, rest: &[&str]) -> Result<Reply> {
        let p = self.store.get(id)?;
        let done = |v: Value| Ok(Reply::json(&v));
        match (r.method, rest) {
            ("GET", []) => done(self.describe(&p)?),
            ("PATCH", []) => done(self.patch(&p, &r.json()?)?),
            ("DELETE", []) => done(self.erase(&p)?),
            ("GET", ["contents"]) => done(self.contents(&p)),
            ("POST", ["close"]) => done(self.close(&p)?),
            ("POST", ["folders"]) => done(self.add_folder(&p, &r.json()?)?),
            ("DELETE", ["folders"]) => done(self.remove_folder(&p, &r.json()?)?),
            ("POST", ["archives"]) => done(self.download(&p, &r.json()?)?),
            ("POST", ["gallery"]) => done(self.copy_gallery(&p, &r.json()?)?),
            ("POST", ["follow"]) => done(self.follow(&p, &r.json()?)?),
            ("POST", ["follow", "stack"]) => done(self.stack_followed(&p)?),
            ("GET", ["frames"]) => done(self.frames(&p)),
            ("POST", ["frames"]) => done(self.keep(&p, &r.json()?)?),
            ("GET", ["frames", frame, "image"]) => self.frame_image(&p, frame, r.whole_or("width", 400)?),
            ("POST", ["build"]) => done(self.build(&p)?),
            ("GET", ["recipe"]) => self.recipe_file(&p),
            ("POST", ["export"]) => done(self.export(&p, &r.json()?)?),
            ("GET", ["exports"]) => done(self.exports(&p)?),
            ("GET", ["exports", name]) => self.export_file(&p, name),
            ("DELETE", ["exports", name]) => done(self.remove_export(&p, name)?),
            _ => self.view(r, &p, rest),
        }
    }

    pub fn job(&self) -> Value {
        self.jobs.current().map_or(Value::Null, |j| j.as_value())
    }
}
