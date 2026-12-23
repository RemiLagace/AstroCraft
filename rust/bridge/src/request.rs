//! Une demande de l'interface et sa réponse.

use astrocraft_core::{json, Error, Result, Value};

pub struct Request<'a> {
    pub method: &'a str,
    pub path: String,
    query: Vec<(String, String)>,
    pub body: &'a [u8],
}

/// « %C3%A9 » -> « é ». Dans les paramètres, « + » vaut une espace.
fn decode(text: &str, plus: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(if plus && bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn invalid(field: &str) -> Error {
    Error::with("invalid", json!({"field": field}))
}

impl<'a> Request<'a> {
    pub fn new(method: &'a str, path: &str, body: &'a [u8]) -> Request<'a> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let query = query.split('&').filter(|p| !p.is_empty()).map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k, true), decode(v, true))
        }).collect();
        Request { method, path: path.into(), query, body }
    }

    /// Morceaux de l'adresse après « /api/ ».
    pub fn parts(&self) -> Vec<String> {
        self.path.strip_prefix("/api/").unwrap_or("").split('/').map(|p| decode(p, false)).collect()
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|q| q.0 == key).map(|q| q.1.as_str())
    }

    pub fn whole(&self, key: &str) -> Result<i64> {
        self.query(key).and_then(|v| v.parse().ok()).ok_or_else(|| invalid(key))
    }

    pub fn whole_or(&self, key: &str, usual: i64) -> Result<i64> {
        if self.query(key).is_none() { Ok(usual) } else { self.whole(key) }
    }

    /// Corps JSON ; vide = objet vide.
    pub fn json(&self) -> Result<Value> {
        if self.body.is_empty() {
            return Ok(json!({}));
        }
        serde_json(self.body).filter(Value::is_object).ok_or_else(|| invalid("body"))
    }
}

fn serde_json(bytes: &[u8]) -> Option<Value> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// Nombre du corps, entre deux limites ; `usual` s'il manque.
pub fn number(body: &Value, key: &str, usual: Option<f64>, low: f64, high: f64) -> Result<f64> {
    match &body[key] {
        Value::Null => usual.ok_or_else(|| invalid(key)),
        v => v.as_f64().filter(|v| (low..=high).contains(v)).ok_or_else(|| invalid(key)),
    }
}

pub fn text<'v>(body: &'v Value, key: &str, longest: usize) -> Result<Option<&'v str>> {
    match &body[key] {
        Value::Null => Ok(None),
        Value::String(s) if s.chars().count() <= longest => Ok(Some(s)),
        _ => Err(invalid(key)),
    }
}

/// Le réglage `recipe` d'une demande, vide s'il manque.
pub fn recipe(body: &Value) -> Result<Value> {
    match &body["recipe"] {
        Value::Null => Ok(json!({})),
        v if v.is_object() => Ok(v.clone()),
        _ => Err(invalid("recipe")),
    }
}

pub struct Reply {
    pub status: i32,
    pub kind: &'static str,
    pub data: Vec<u8>,
    pub headers: Value,
}

impl Reply {
    pub fn json(value: &Value) -> Reply {
        Reply::file("application/json", value.to_string().into_bytes())
    }

    pub fn file(kind: &'static str, data: Vec<u8>) -> Reply {
        Reply { status: 200, kind, data, headers: json!({}) }
    }

    pub fn jpeg(data: Vec<u8>) -> Reply {
        Reply::file("image/jpeg", data)
    }

    pub fn png(data: Vec<u8>) -> Reply {
        Reply::file("image/png", data)
    }

    pub fn error(e: &Error) -> Reply {
        let value = e.as_value();
        let status = match (e, value["code"].as_str().unwrap_or("")) {
            (_, "project_not_found" | "not_found") => 404,
            (_, "busy") => 409,
            (Error::User(_), _) => 400,
            _ => 500,
        };
        Reply { status, ..Reply::json(&json!({"error": value})) }
    }

    /// Défaut du moteur lui-même.
    pub fn broken(detail: &str) -> Reply {
        Reply::error(&Error::data(detail))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_adresse_se_decoupe() {
        let r = Request::new("GET", "/api/projects/M%2042/coverage/H%C3%A9?q=13:29+%2B47&width=30&vide", b"");
        assert_eq!(r.parts(), ["projects", "M 42", "coverage", "Hé"]);
        assert_eq!((r.query("q"), r.query("vide"), r.query("x")), (Some("13:29 +47"), Some(""), None));
        assert!(r.whole("width").unwrap() == 30 && r.whole("q").is_err() && r.whole_or("x", 5).unwrap() == 5);
        assert_eq!(decode("100%", false), "100%");
    }
}
