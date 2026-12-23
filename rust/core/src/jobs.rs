//! Tâches longues : une seule à la fois, annulable.

use crate::{Error, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

struct State {
    state: &'static str, // running | done | error | cancelled
    progress: f64,
    step: Value,
    error: Value,
    result: Value,
}

pub struct Job {
    pub id: String,
    pub kind: String,
    pub project: String,
    cancel: AtomicBool,
    inside: Mutex<State>,
}

impl Job {
    pub fn new(kind: &str, project: &str) -> Job {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let start = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
        Job {
            id: format!("{start:x}-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            kind: kind.into(),
            project: project.into(),
            cancel: AtomicBool::new(false),
            inside: Mutex::new(State {
                state: "running",
                progress: 0.0,
                step: json!({"code": "starting", "params": {}}),
                error: Value::Null,
                result: Value::Null,
            }),
        }
    }

    /// Annonce l'avancement ; rend `Cancelled` si l'utilisateur a annulé.
    pub fn report(&self, progress: f64, code: &str, params: Value) -> Result<()> {
        self.check()?;
        let mut inside = self.inside.lock().unwrap();
        inside.progress = progress.clamp(0.0, 1.0);
        inside.step = json!({"code": code, "params": params});
        Ok(())
    }

    pub fn check(&self) -> Result<()> {
        if self.cancel_requested() { Err(Error::Cancelled) } else { Ok(()) }
    }

    pub fn cancel_requested(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn running(&self) -> bool {
        self.inside.lock().unwrap().state == "running"
    }

    fn finish(&self, outcome: Result<Value>) {
        let mut inside = self.inside.lock().unwrap();
        match outcome {
            Ok(result) => {
                inside.result = result;
                inside.progress = 1.0;
                inside.state = "done";
            }
            Err(Error::Cancelled) => inside.state = "cancelled",
            Err(e) => {
                inside.error = e.as_value();
                inside.state = "error";
            }
        }
    }

    pub fn as_value(&self) -> Value {
        let s = self.inside.lock().unwrap();
        json!({"id": self.id, "kind": self.kind, "project": self.project, "state": s.state,
               "progress": (s.progress * 1e4).round() / 1e4, "step": s.step, "error": s.error,
               "result": s.result})
    }
}

#[derive(Default)]
pub struct JobRunner {
    current: Mutex<Option<Arc<Job>>>,
}

impl JobRunner {
    pub fn current(&self) -> Option<Arc<Job>> {
        self.current.lock().unwrap().clone()
    }

    pub fn start(&self, kind: &str, project: &str,
                 work: impl FnOnce(&Job) -> Result<Value> + Send + 'static) -> Result<Arc<Job>> {
        let mut current = self.current.lock().unwrap();
        if current.as_ref().is_some_and(|j| j.running()) {
            return Err(Error::user("busy"));
        }
        let job = Arc::new(Job::new(kind, project));
        *current = Some(job.clone());
        let mine = job.clone();
        std::thread::spawn(move || {
            // Une tâche ne doit jamais rester « en cours » pour toujours, même après un défaut
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&mine)));
            mine.finish(outcome.unwrap_or_else(|_| Err(Error::data("panic"))));
        });
        Ok(job)
    }
}
