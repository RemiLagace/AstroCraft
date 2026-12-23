//! Réseau : https seulement, vers les seuls hôtes de `HOSTS`, vérifiés à chaque redirection.
//! Rien n'identifie l'utilisateur ni son projet.

use astrocraft_core::{json, Error, Result, Value};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

pub const HOSTS: [&str; 7] = [
    "mast.stsci.edu",
    "archive-api.lco.global",
    "thumbnails.lco.global",
    "archive-lco-global.s3.us-west-2.amazonaws.com",
    "thumbnails-lco-global.s3.us-west-2.amazonaws.com",
    "alasky.cds.unistra.fr",
    "downloads.sourceforge.net", // catalogue d'étoiles, voir `catalogue.rs`
];
const MIRRORS: &str = ".dl.sourceforge.net"; // SourceForge envoie vers l'un de ses nombreux miroirs
pub const MAST: &str = "https://mast.stsci.edu/api/v0/invoke";
const MAX_ANSWER: usize = 30_000_000; // une réponse de recherche
const MAX_REDIRECTS: usize = 10;

/// Une demande ; `span` = premier octet voulu, et premier octet non voulu.
#[derive(Clone, Copy)]
pub struct Ask<'a> {
    pub url: &'a str,
    pub data: Option<&'a [u8]>,
    pub span: Option<(u64, u64)>,
    /// Secondes sans rien recevoir avant d'abandonner
    pub timeout: u64,
}

pub fn ask(url: &str, timeout: u64) -> Ask<'_> {
    Ask { url, data: None, span: None, timeout }
}

pub struct Answer {
    pub status: u16,
    /// En-tête `Content-Range`, vide s'il manque
    pub range: String,
    pub length: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

impl Answer {
    /// Taille du fichier entier, d'après la réponse à une demande de morceau.
    pub fn total(&self) -> Option<u64> {
        let (_, size) = self.range.trim().rsplit_once('/')?;
        size.bytes().all(|c| c.is_ascii_digit()).then(|| size.parse().ok())?
    }

    /// Lit au plus `limit` octets.
    pub fn read(self, limit: usize) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.body.take(limit as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}

/// Ce qui parle à Internet ; les essais le remplacent par des réponses enregistrées.
pub trait Net: Send + Sync {
    fn open(&self, ask: Ask) -> Result<Answer>;
}

/// Tout ce qui sort de l'ordinaire est refusé, sans chercher à comprendre.
pub fn allowed(url: &str) -> bool {
    let place = || {
        if !url.bytes().all(|c| c.is_ascii_graphic() && c != b'\\') || !url.get(..8)?.eq_ignore_ascii_case("https://") {
            return None;
        }
        let place = url[8..].split(['/', '?', '#']).next()?;
        Some(place.strip_suffix(":443").unwrap_or(place).to_ascii_lowercase())
    };
    place().is_some_and(|p| {
        let mirror = p.strip_suffix(MIRRORS).is_some_and(|m| m.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'));
        HOSTS.contains(&p.as_str()) || mirror
    })
}

/// Nom d'hôte, pour dire à l'utilisateur quel service ne répond pas.
pub fn host(url: &str) -> String {
    let rest = url.split_once("//").map_or("", |(_, r)| r);
    let place = rest.split(['/', '?', '#']).next().unwrap_or("");
    let place = place.rsplit('@').next().unwrap_or("");
    place.split(':').next().unwrap_or("").to_lowercase()
}

pub fn unreachable(url: &str) -> Error {
    Error::with("archive_unreachable", json!({"source": host(url)}))
}

/// Ouvre une adresse permise.
pub fn connect(net: &dyn Net, ask: Ask) -> Result<Answer> {
    if allowed(ask.url) { net.open(ask) } else { Err(unreachable(ask.url)) }
}

pub fn fetch(net: &dyn Net, ask: Ask, limit: usize) -> Result<Vec<u8>> {
    let body = connect(net, ask)?.read(limit + 1).map_err(|_| unreachable(ask.url))?;
    if body.len() > limit { Err(Error::user("file_too_big")) } else { Ok(body) }
}

pub fn fetch_json(net: &dyn Net, ask: Ask) -> Result<Value> {
    let body = fetch(net, ask, MAX_ANSWER)?;
    let read = serde_json::from_slice(&body);
    read.or_else(|_| serde_json::from_slice(&without_nan(&body))).map_err(|_| unreachable(ask.url))
}

/// Certains services écrivent `NaN`, que le JSON ne connaît pas : il devient `null`.
fn without_nan(body: &[u8]) -> Vec<u8> {
    let (mut out, mut at, mut text) = (Vec::with_capacity(body.len()), 0, false);
    while at < body.len() {
        let rest = &body[at..];
        if !text {
            if let Some(word) = ["NaN", "-Infinity", "Infinity"].iter().find(|w| rest.starts_with(w.as_bytes())) {
                out.extend_from_slice(b"null");
                at += word.len();
                continue;
            }
        } else if rest[0] == b'\\' && rest.len() > 1 {
            out.extend_from_slice(&rest[..2]);
            at += 2;
            continue;
        }
        text ^= rest[0] == b'"';
        out.push(rest[0]);
        at += 1;
    }
    out
}

/// Demande à l'archive MAST. `more` : autres champs de la demande (pagination).
pub fn mast(net: &dyn Net, service: &str, mut params: Value, more: Value) -> Result<Value> {
    let request = if service == "Mast.Name.Lookup" {
        params["format"] = json!("json"); // ce service lit son format ailleurs que les autres
        json!({"service": service, "params": params})
    } else {
        let mut request = json!({"service": service, "params": params, "format": "json"});
        for (key, value) in more.as_object().into_iter().flatten() {
            request[key] = value.clone();
        }
        request
    };
    let data = query(&[("request", &request.to_string())]);
    fetch_json(net, Ask { data: Some(data.as_bytes()), ..ask(MAST, 75) })
}

fn encode(text: &str, safe: &str, space: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.bytes() {
        match c {
            b' ' => out.push_str(space),
            _ if c.is_ascii_alphanumeric() || b"_.-~".contains(&c) || safe.as_bytes().contains(&c) => out.push(c as char),
            _ => out.push_str(&format!("%{c:02X}")),
        }
    }
    out
}

/// Comme `urllib.parse.urlencode`.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let pairs: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", encode(k, "", "+"), encode(v, "", "+"))).collect();
    pairs.join("&")
}

/// Comme `urllib.parse.quote(text, safe=":/")`.
pub fn quote(text: &str) -> String {
    encode(text, ":/", "%20")
}

/// « ring » n'a pas les échanges de clés post-quantiques, d'où l'avertissement de rustls ; l'autre
/// choix, aws-lc-rs, se compile bien plus difficilement pour Android et iOS.
#[allow(deprecated)]
fn ring() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Le vrai réseau.
pub struct Online(ureq::Agent);

impl Default for Online {
    fn default() -> Online {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(ring())
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .max_redirects(0) // suivies par nous, après vérification
            .http_status_as_error(false)
            .user_agent(concat!("AstroCraft/", env!("CARGO_PKG_VERSION")))
            .accept_encoding("identity")
            .build();
        Online(config.new_agent())
    }
}

impl Online {
    fn once(&self, url: &str, ask: &Ask, data: Option<&[u8]>) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let wait = Some(Duration::from_secs(ask.timeout));
        macro_rules! ready {
            ($request:expr) => {{
                let mut request = $request;
                if let Some((from, to)) = ask.span {
                    request = request.header("Range", format!("bytes={from}-{}", to - 1));
                }
                request.config().timeout_connect(wait).timeout_per_read(wait).timeout_per_write(wait).build()
            }};
        }
        match data {
            Some(data) => ready!(self.0.post(url)).content_type("application/x-www-form-urlencoded").send(data),
            None => ready!(self.0.get(url)).call(),
        }
    }
}

impl Net for Online {
    fn open(&self, ask: Ask) -> Result<Answer> {
        let (mut url, mut data) = (ask.url.to_string(), ask.data);
        for _ in 0..=MAX_REDIRECTS {
            let answer = self.once(&url, &ask, data).map_err(|_| unreachable(ask.url))?;
            let status = answer.status().as_u16();
            let text = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            match status {
                200..=299 => {
                    let (range, length) = (text("content-range"), text("content-length").parse().ok());
                    return Ok(Answer { status, range, length, body: Box::new(answer.into_body().into_reader()) });
                }
                301 | 302 | 303 | 307 | 308 if !(data.is_some() && status > 303) => {
                    let next = follow(&url, &text("location")).ok_or_else(|| unreachable(&url))?;
                    (url, data) = (next, None);
                }
                403 | 429 => return Err(Error::with("archive_refused", json!({"source": host(ask.url)}))),
                _ => break,
            }
        }
        Err(unreachable(ask.url))
    }
}

/// Adresse suivante d'une redirection, seulement si elle est permise.
pub fn follow(url: &str, location: &str) -> Option<String> {
    let location = location.trim().replace(' ', "%20");
    let root = url.find("//").and_then(|i| url[i + 2..].find('/').map(|j| i + 2 + j)).unwrap_or(url.len());
    let next = if location.is_empty() {
        return None;
    } else if location.starts_with("//") {
        format!("https:{location}")
    } else if location.starts_with('/') {
        format!("{}{location}", &url[..root])
    } else if location.split(['/', '?', '#']).next().is_some_and(|s| s.contains(':')) {
        location
    } else {
        let path = url.split(['?', '#']).next()?;
        let folder = path.rfind('/').filter(|i| *i >= root).map_or("/", |i| &path[root..=i]);
        format!("{}{folder}{location}", &url[..root])
    };
    allowed(&next).then_some(next)
}

/// Applique `f` à chaque élément, au plus `n` à la fois ; les réponses gardent l'ordre.
pub fn parallel<T: Sync, R: Send>(n: usize, items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|scope| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                match items.get(i) {
                    Some(item) => mine.push((i, f(item))),
                    None => return mine,
                }
            }
        };
        let threads: Vec<_> = (0..n.min(items.len())).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses_refusees() {
        for url in ["http://mast.stsci.edu/x", "https://mast.stsci.edu.pirate.example/x", "https://127.0.0.1/x",
                    "https://moi@mast.stsci.edu/x", "https://mast.stsci.edu:8080/x", "file:///etc/passwd", "",
                    "https://autre.s3.us-west-2.amazonaws.com/x", "https://mast.stsci.edu\\@pirate.example/",
                    "https://mast.stsci.edu\n.pirate.example/"] {
            assert!(!allowed(url), "{url}");
            let e = connect(&Online::default(), ask(url, 1)).err().unwrap();
            assert_eq!(e.as_value()["code"], "archive_unreachable");
        }
        for url in ["http://master.dl.sourceforge.net/x", "https://dl.sourceforge.net.pirate.example/x",
                    "https://moi@master.dl.sourceforge.net/x", "https://pirate-dl.sourceforge.net/x"] {
            assert!(!allowed(url), "{url}");
        }
        assert!(allowed("https://master.dl.sourceforge.net/project/x.zip?viasf=1"));
        assert!(allowed("https://mast.stsci.edu/x") && allowed("https://MAST.stsci.edu:443?x"));
    }

    #[test]
    fn redirection_verifiee() {
        let from = "https://mast.stsci.edu/a/b?c=/d";
        assert_eq!(follow(from, "http://127.0.0.1/admin"), None);
        assert_eq!(follow(from, "http://mast.stsci.edu/y"), None);
        assert_eq!(follow(from, "//pirate.example/y"), None);
        assert_eq!(follow(from, ""), None);
        assert_eq!(follow(from, "https://mast.stsci.edu/y").unwrap(), "https://mast.stsci.edu/y");
        assert_eq!(follow(from, "/y").unwrap(), "https://mast.stsci.edu/y");
        assert_eq!(follow(from, "y?z=1:2").unwrap(), "https://mast.stsci.edu/a/y?z=1:2");
    }

    #[test]
    fn nan_devient_null() {
        let text = br#"{"a": NaN, "b": "NaN \" NaN", "c": [-Infinity]}"#;
        let read: Value = serde_json::from_slice(&without_nan(text)).unwrap();
        assert_eq!(read, json!({"a": null, "b": "NaN \" NaN", "c": [null]}));
    }

    #[test]
    fn textes_dans_une_adresse() {
        assert_eq!(query(&[("a b", "é/+")]), "a+b=%C3%A9%2F%2B");
        assert_eq!(quote("mast:HST/a b+"), "mast:HST/a%20b%2B");
    }
}
