//! Suivi d'une capture : copie dans un projet les photos d'un objet, à mesure que le télescope les enregistre.
//!
//! La copie a son propre fil, à côté des tâches : par le Wi-Fi d'un télescope, une photo met presque autant de temps à
//! arriver qu'à être prise. S'arrêter pendant chaque empilement, ce serait ne jamais rattraper le télescope.

use crate::gallery::{download, Gallery};
use crate::note;
use astrocraft_core::{json, Error, Result, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_secs(10); // entre deux regards dans le télescope

struct State {
    state: &'static str, // copying | waiting | lost | error
    received: usize,
    total: usize,
    error: Value,
}

struct Run {
    project: String,
    set: String,
    name: String,
    stop: AtomicBool,
    inside: Mutex<State>,
}

impl Run {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.inside.lock().unwrap());
    }

    fn wait(&self, time: Duration) -> Result<()> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.check()?;
            std::thread::sleep(Duration::from_millis(50));
        }
        self.check()
    }

    /// Copie ce qui est prêt. Le nombre de photos reçues avance à chaque fichier : l'empilement n'attend pas les autres.
    fn round(&self, gallery: &Gallery, folder: &Path) -> Result<()> {
        let (choice, total) = gallery.fresh(&self.set)?;
        let before = choice.received(folder);
        self.change(|s| {
            (s.received, s.total) = (before, total);
            s.state = if before < choice.len() { "copying" } else { "waiting" };
            s.error = Value::Null;
        });
        if before < choice.len() {
            download(&choice, folder, &|_, params| {
                let done = params["done"].as_u64().unwrap_or(0) as usize;
                self.change(|s| s.received = before + done);
                self.check()
            })?;
            let received = choice.received(folder); // sans les fichiers refusés
            self.change(|s| (s.received, s.state) = (received, "waiting"));
        }
        Ok(())
    }

    fn work(&self, gallery: &Gallery, folder: &Path, pause: Duration) {
        loop {
            match self.round(gallery, folder) {
                Ok(()) => {}
                Err(Error::Cancelled) => return,
                // Hors de portée, éteint, occupé : il reviendra peut-être
                Err(Error::User(e)) if e.code == "gallery_lost" => self.change(|s| s.state = "lost"),
                Err(e) => {
                    note!("suivi arrêté : {e}");
                    self.change(|s| (s.state, s.error) = ("error", e.as_value()));
                    return;
                }
            }
            if self.wait(pause).is_err() {
                return;
            }
        }
    }
}

/// Un seul suivi à la fois.
#[derive(Default)]
pub struct Follower {
    current: Mutex<Option<(Arc<Run>, JoinHandle<()>)>>,
}

impl Follower {
    /// `set` : un ensemble déjà trouvé par `gallery`. `folder` : où vont ses photos.
    pub fn start(&self, gallery: &Arc<Gallery>, set: &str, project: &str, folder: PathBuf) -> Result<Value> {
        let name = gallery.name(set)?;
        self.stop();
        let run = Arc::new(Run {
            project: project.into(),
            set: set.into(),
            name,
            stop: AtomicBool::new(false),
            inside: Mutex::new(State { state: "waiting", received: 0, total: 0, error: Value::Null }),
        });
        let (mine, gallery) = (run.clone(), gallery.clone());
        // Les essais n'attendent pas dix secondes
        let pause = std::env::var("ASTROCRAFT_FOLLOW_MS").ok().and_then(|v| v.parse().ok()).map_or(PAUSE, Duration::from_millis);
        *self.current.lock().unwrap() = Some((run, std::thread::spawn(move || mine.work(&gallery, &folder, pause))));
        Ok(self.status())
    }

    /// Arrête le suivi et attend la fin de sa copie : après, plus rien ne s'écrit dans le projet.
    pub fn stop(&self) {
        let current = self.current.lock().unwrap().take();
        if let Some((run, thread)) = current {
            run.stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
    }

    pub fn project(&self) -> Option<String> {
        self.current.lock().unwrap().as_ref().map(|c| c.0.project.clone())
    }

    pub fn status(&self) -> Value {
        self.current.lock().unwrap().as_ref().map_or(Value::Null, |(run, _)| {
            let s = run.inside.lock().unwrap();
            json!({"project": run.project, "set": run.set, "name": run.name, "state": s.state, "received": s.received,
                   "total": s.total, "error": s.error})
        })
    }
}
