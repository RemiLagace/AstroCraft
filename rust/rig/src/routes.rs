//! Mêmes routes que le serveur Python : corps et réponses en JSON, voir `docs/API.md`.

use crate::RigManager;
use astrocraft_core::{Error, Result};
use serde_json::{json, Value};
use std::path::Path;

/// Champ absent ou de travers, comme le serveur Python.
fn invalid(field: &str) -> Error {
    Error::with("invalid", json!({"field": field}))
}

fn text<'a>(body: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match &body[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(invalid(key)),
    }
}

impl RigManager {
    /// Toutes les routes, sauf `POST session` ([`RigManager::session`]) et `GET shot.jpg`
    /// ([`RigManager::shot_jpeg`]). `path` : « /api/rig/goto », « /api/targets ».
    pub fn call(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        match (method, path) {
            ("GET", "/api/rig") => Ok(self.status()),
            ("GET", "/api/rig/discover") => Ok(Value::Array(self.discover()?)),
            ("GET", "/api/targets") => Ok(Value::Array(self.targets())),
            ("POST", "/api/rig/connect") => {
                let driver = text(body, "driver")?.ok_or_else(|| invalid("driver"))?;
                let host = text(body, "host")?;
                if host.is_some_and(|h| h.chars().count() > 253) {
                    return Err(invalid("host"));
                }
                let port = match &body["port"] {
                    Value::Null => None,
                    v => Some(v.as_i64().filter(|p| (1..=65535).contains(p)).ok_or_else(|| invalid("port"))?),
                };
                self.connect(driver, host, port)
            }
            ("POST", "/api/rig/disconnect") => Ok(self.disconnect()),
            ("POST", "/api/rig/goto") => match text(body, "target")? {
                Some(target) => self.goto_target(target),
                None => self.goto(&body["ra"], &body["dec"]),
            },
            ("POST", "/api/rig/stop") => self.stop(),
            ("POST", "/api/rig/park") => self.park(),
            ("POST", "/api/rig/unpark") => self.unpark(),
            ("POST", "/api/rig/focus") => {
                let steps = body["steps"].as_f64().filter(|s| s.fract() == 0.0 && s.abs() <= 100_000.0);
                self.focus(&json!(steps.ok_or_else(|| invalid("steps"))?))
            }
            ("POST", "/api/rig/shot") => {
                let filter = text(body, "filter")?;
                if body["exposure"].is_null() {
                    return Err(invalid("exposure"));
                }
                self.take_shot(&body["exposure"], filter)
            }
            ("POST", "/api/rig/session/stop") => Ok(self.stop_session()),
            _ => Err(Error::user("not_found")),
        }
    }

    /// `POST /api/rig/session {project, target, plan}`. L'appelant trouve le projet : `captures` est
    /// son dossier `captures/`, `name` son nom (ou son identifiant s'il n'en a pas).
    pub fn session(&self, captures: &Path, name: &str, body: &Value) -> Result<Value> {
        let target = text(body, "target")?.ok_or_else(|| invalid("target"))?;
        let plan = &body["plan"];
        if !plan.as_array().is_some_and(|p| (1..=50).contains(&p.len()) && p.iter().all(Value::is_object)) {
            return Err(invalid("plan"));
        }
        self.start_session(captures, name, Some(target), plan)
    }
}
