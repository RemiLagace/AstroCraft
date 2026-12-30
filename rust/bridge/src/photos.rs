//! Photos et images à montrer : vignettes, défauts, traces, nuages, aperçus.

use crate::engine::Engine;
use crate::projects::built;
use crate::request::{invalid, number, recipe, text, Reply, Request};
use astrocraft_core::project::Project;
use astrocraft_core::{defects, json, library, pipeline, quality, Error, Result, Value};
use astrocraft_develop::{jpeg, Developer};
use base64::Engine as _;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

fn missing() -> Error {
    Error::user("not_found")
}

/// `[(nom, JPEG)]` -> `[{id, image}]`, images en texte.
fn album(all: Vec<(String, Vec<u8>)>) -> Value {
    let text = |jpg: &[u8]| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpg));
    all.iter().map(|(name, jpg)| json!({"id": name, "image": text(jpg)})).collect()
}

fn joined(all: &[impl ToString]) -> String {
    all.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

impl Engine {
    pub fn frames(&self, p: &Project) -> Value {
        pipeline::graded(p, &pipeline::load(p)).iter().map(|f| {
            let i = &f.photo;
            json!({"id": i.id, "name": i.name, "kind": i.kind, "filter": i.filter, "exposure": i.exposure, "date": i.date,
                   "object": i.object, "width": i.width, "height": i.height, "measure": json!(f.measure), "problems": f.problems,
                   "keep": f.keep, "manual": f.manual})
        }).collect()
    }

    pub fn keep(&self, p: &Project, body: &Value) -> Result<Value> {
        let ids = body["ids"].as_array().filter(|i| i.len() <= library::MAX_FILES).ok_or_else(|| invalid("ids"))?;
        if !(body["keep"].is_null() || body["keep"].is_boolean()) {
            return Err(invalid("keep"));
        }
        let stored = pipeline::load(p);
        let known: HashSet<&str> = stored.frames.iter().map(|f| f.id.as_str()).collect();
        p.change(|data| {
            let mut all = data["overrides"].as_object().cloned().unwrap_or_default();
            for id in ids.iter().filter_map(Value::as_str) {
                if body["keep"].is_null() {
                    all.remove(id);
                } else if known.contains(id) {
                    all.insert(id.into(), body["keep"].clone());
                }
            }
            json!({"overrides": all})
        })?;
        self.describe(p)
    }

    pub fn frame_image(&self, p: &Project, frame: &str, width: i64) -> Result<Reply> {
        let stored = pipeline::load(p);
        let info = stored.frames.iter().find(|f| f.id == frame).ok_or_else(missing)?;
        let width = width.clamp(64, 2400) as usize;
        // v2 : sens de lecture corrigé
        let small = p.dir("cache/vignettes")?.join(format!("{frame}-{width}-v2.jpg"));
        let data = match std::fs::read(&small) {
            Ok(data) => data,
            Err(_) => {
                let data = quality::thumbnail(Path::new(&info.path), width).map_err(|_| missing())?;
                if width <= 640 { // les grandes vues ne sont pas gardées
                    let partial = small.with_extension(format!("{:?}.tmp", std::thread::current().id()));
                    std::fs::write(&partial, &data)?;
                    std::fs::rename(partial, small)?;
                }
                data
            }
        };
        Ok(Reply::jpeg(data))
    }

    pub fn developer(&self, p: &Project) -> Result<Arc<Developer>> {
        self.open.get(&p.id, p.get("built").as_array().map(Vec::as_slice).unwrap_or(&[]), &p.dir("cache")?)
    }

    /// Routes d'un projet qui rendent une image ou ce qu'il faut pour la commenter.
    pub fn view(&self, r: &Request, p: &Project, rest: &[&str]) -> Result<Reply> {
        let read = |path: &Path| std::fs::read(path).map_err(|_| missing());
        match (r.method, rest) {
            ("GET", ["coverage", filter]) => {
                let map = built(p, filter)?["map"].as_str().ok_or_else(missing)?.to_string();
                Ok(Reply::png(read(&p.dir("cache")?.join(map))?))
            }
            ("GET", ["calibration", filter]) => {
                let stack = built(p, filter)?["stack"].as_str().ok_or_else(missing)?.to_string();
                Ok(Reply::jpeg(read(&p.dir("cache")?.join(stack).with_extension("jpg"))?))
            }
            ("GET", ["pixels"]) => Ok(Reply::json(&defects::describe(p)?)),
            ("GET", ["pixels", "photo"]) => Ok(Reply::jpeg(defects::photo(p)?)),
            ("GET", ["pixels", "zoom"]) => Ok(Reply::png(defects::zoom(p, r.whole("x")?, r.whole("y")?)?)),
            ("GET", ["trails"]) => Ok(Reply::json(&defects::describe_trails(p))),
            ("GET", ["trails", photo, "photo"]) => Ok(Reply::jpeg(defects::trail_photo(p, photo)?)),
            ("GET", ["trails", photo, "zoom"]) => {
                let line = [r.whole("x0")?, r.whole("y0")?, r.whole("x1")?, r.whole("y1")?];
                Ok(Reply::png(defects::trail_zoom(p, photo, line)?))
            }
            ("GET", ["clouds"]) => Ok(Reply::json(&defects::describe_clouds(p))),
            ("GET", ["clouds", photo, "zoom"]) => Ok(Reply::png(defects::cloud_zoom(p, photo)?)),
            ("POST", ["preview"]) => {
                let body = r.json()?;
                let made = self.developer(p)?.preview(&recipe(&body)?, text(&body, "view", 40)?)?;
                let mut headers = json!({"X-Computed": made.computed.join(","), "X-Ms": made.ms.to_string(), "X-Place": joined(&made.place),
                                     "X-Size": joined(&[made.size.0, made.size.1])});
                if let Some((doubt, [x, y, r])) = made.auto {
                    headers["X-Auto"] = json!(joined(&[doubt as u8 as f64, x, y, r]));
                }
                if !made.histogram.is_empty() {
                    headers["X-Histogram"] = json!(joined(&made.histogram));
                }
                Ok(Reply { headers, ..Reply::jpeg(jpeg(&made.image, 90)?) })
            }
            ("POST", ["loupe"]) => {
                let body = r.json()?;
                let size = |key: &str, usual: f64, high: f64| number(&body, key, Some(usual), 64.0, high).map(|v| v as usize);
                let place = |key: &str| number(&body, key, Some(0.5), 0.0, 1.0);
                let image = self.developer(p)?.loupe(&recipe(&body)?, place("x")?, place("y")?, size("width", 640.0, 1600.0)?,
                                                     size("height", 420.0, 1200.0)?, text(&body, "view", 40)?)?;
                Ok(Reply::jpeg(jpeg(&image, 94)?))
            }
            ("GET", ["palettes"]) => {
                let width = r.whole_or("width", 220)?.clamp(80, 480) as usize;
                Ok(Reply::json(&album(self.developer(p)?.palettes(&p.get("recipe"), width)?)))
            }
            ("POST", ["steps"]) => {
                let body = r.json()?;
                let width = number(&body, "width", Some(180.0), 80.0, 480.0)? as usize;
                let (dev, recipe) = (self.developer(p)?, recipe(&body)?);
                let mut all = album(dev.steps(&recipe, width)?);
                if let Some((step, setting)) = dev.burnt(&recipe)? {
                    all.as_array_mut().into_iter().flatten().filter(|s| s["id"] == step).for_each(|s| s["burnt"] = json!(setting));
                }
                Ok(Reply::json(&all))
            }
            _ => Err(missing()),
        }
    }
}
