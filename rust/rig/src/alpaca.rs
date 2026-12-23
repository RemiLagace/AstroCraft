//! Pilote ASCOM Alpaca : télescopes intelligents (Seestar, Dwarf par un pont) et matériel Alpaca.
//!
//! Alpaca est du HTTP simple : `Api` envoie les requêtes et trie les erreurs, `AlpacaDriver`
//! traduit les gestes du télescope. Un fil interroge les appareils régulièrement, pour que `status`
//! ne dépende jamais du Wi-Fi. Référence : « ASCOM Alpaca API Reference », version 12, et
//! « Alpaca ImageBytes », version 1.0 (ascom-standards.org).

use crate::base::{lock, round, Camera, Driver, Event, Focuser, Frame, Mount, Names, State, EXPOSURE_LIMITS};
use crate::{clock, epoch, http, note, sky, sys};
use astrocraft_core::fits::Card;
use astrocraft_core::{Error, Result};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 32323; // port Alpaca du Seestar et des simulateurs officiels
pub const DISCOVERY_PORT: u16 = 32227;
const DISCOVERY_MESSAGE: &[u8] = b"alpacadiscovery1";

const TIMEOUT: f64 = 5.0;
const INSIST: f64 = 2.0; // secondes : ordre d'arrêt répété, mieux vaut un nouvel essai qu'une longue attente
const CONNECT_TIMEOUT: f64 = 4.0;
const DEVICE_TIMEOUT: f64 = 15.0;
const SLEW_TIMEOUT: f64 = 300.0;
const WHEEL_TIMEOUT: f64 = 60.0;
const FOCUS_TIMEOUT: f64 = 180.0;
const READOUT_TIMEOUT: f64 = 120.0; // de la fin de la pose à l'image prête
const DOWNLOAD_TIMEOUT: f64 = 300.0;
const SILENCE: f64 = 20.0; // sans aucune réponse depuis ce temps, la connexion est perdue
const REFUSED: f64 = 3.0; // refusée tout ce temps, elle l'est aussi : Windows met 2 s par refus
const MAX_JSON: u64 = 4_000_000;
const MAX_IMAGE: u64 = 2_000_000_000;

const NOT_IMPLEMENTED: i64 = 0x400;
const NOT_CONNECTED: i64 = 0x407;

/// Gain donné à une caméra restée à zéro : là où son bruit de lecture chute. Le Seestar démarre à 0.
/// S50 Pro : mesuré (4 fois moins de bruit à 150 qu'à 0, rien de gagné avant 120). Autres : 80, la
/// valeur de leur application.
const GAINS: [(&str, i64); 2] = [("seestar s50 pro", 150), ("seestar", 80)];

fn role(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "telescope" => "mount",
        "camera" => "camera",
        "filterwheel" => "wheel",
        "focuser" => "focuser",
        _ => return None,
    })
}

/// Ce qui peut arrêter un échange.
#[derive(Debug)]
pub enum Fault {
    /// L'appareil a répondu, mais refuse. `number` vaut 0 si l'erreur est du HTTP (`status`).
    Refusal { number: i64, status: u16, message: String },
    Net(io::Error),
    User(Error),
    Stopped,
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Fault {
        Fault::Net(e)
    }
}

impl From<Error> for Fault {
    fn from(e: Error) -> Fault {
        if matches!(e, Error::Cancelled) { Fault::Stopped } else { Fault::User(e) }
    }
}

impl From<Fault> for Error {
    fn from(f: Fault) -> Error {
        match f {
            Fault::User(e) => e,
            Fault::Stopped => Error::Cancelled,
            Fault::Net(_) => Error::user("rig_connection_lost"),
            Fault::Refusal { number, message, .. } => Error::data(format!("0x{number:X} {message}")),
        }
    }
}

type Outcome<T> = std::result::Result<T, Fault>;

fn unreadable() -> Fault {
    Fault::Refusal { number: 0, status: 200, message: "?".into() }
}

fn bad_image(text: &str) -> Fault {
    Fault::Net(io::Error::new(ErrorKind::InvalidData, text))
}

/// Nombre toujours écrit avec un point et sans exposant.
fn decimal(v: f64) -> String {
    let text = format!("{v}");
    if text.contains('.') { text } else { text + ".0" }
}

fn seconds(v: f64) -> Duration {
    Duration::from_secs_f64(v)
}

/// Requêtes vers un serveur Alpaca.
pub struct Api {
    host: String,
    port: u16,
    last_answer: Mutex<Instant>,
    client: u32,
    next: AtomicU32,
    /// Essais : fait comme un Windows dont le serveur est arrêté, qui met 2 s à refuser
    #[cfg(test)]
    pub refuse: std::sync::atomic::AtomicBool,
}

impl Api {
    pub fn new(host: &str, port: u16) -> Api {
        let some = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.subsec_nanos()) ^ std::process::id();
        Api {
            host: host.into(),
            port,
            last_answer: Mutex::new(Instant::now()),
            client: some % 65535 + 1,
            next: AtomicU32::new(1),
            #[cfg(test)]
            refuse: Default::default(),
        }
    }

    fn heard(&self) {
        *lock(&self.last_answer) = Instant::now();
    }

    fn request(&self, method: &str, path: &str, params: &[(&str, String)], timeout: f64, image: Option<&Event>)
        -> io::Result<http::Answer> {
        #[cfg(test)]
        if self.refuse.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(2));
            return Err(ErrorKind::ConnectionRefused.into());
        }
        let mut fields = params.to_vec();
        fields.push(("ClientID", self.client.to_string()));
        fields.push(("ClientTransactionID", self.next.fetch_add(1, Ordering::Relaxed).to_string()));
        let fields = http::form(&fields);
        let started = Instant::now();
        let mut alive = |_| {
            self.heard();
            if image.is_some_and(Event::is_set) {
                return Err(ErrorKind::ConnectionAborted.into());
            }
            if started.elapsed().as_secs_f64() > DOWNLOAD_TIMEOUT {
                return Err(ErrorKind::TimedOut.into());
            }
            Ok(())
        };
        let (accept, limit) = match image {
            Some(_) => ("application/imagebytes, application/json;q=0.5", MAX_IMAGE),
            None => ("application/json", MAX_JSON),
        };
        let (path, body) = match method {
            "GET" => (format!("{path}?{fields}"), None),
            _ => (path.to_string(), Some(fields.as_str())),
        };
        http::request(&self.host, self.port, method, &path, accept, body, seconds(timeout), limit, &mut alive)
    }

    fn json(&self, method: &str, path: &str, params: &[(&str, String)], timeout: f64) -> Outcome<Value> {
        let answer = self.request(method, path, params, timeout, None)?;
        read_value(answer.status, &answer.body)
    }
}

/// Valeur d'une réponse, ou l'erreur qu'elle annonce.
fn read_value(status: u16, body: &[u8]) -> Outcome<Value> {
    if status != 200 {
        // 400 et 500 : le corps est une phrase, pas du JSON
        let message = String::from_utf8_lossy(&body[..body.len().min(200)]).into_owned();
        return Err(Fault::Refusal { number: 0, status, message });
    }
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    let Ok(Value::Object(mut answer)) = serde_json::from_slice(body) else { return Err(unreadable()) };
    let number = answer.get("ErrorNumber").and_then(|v| v.as_f64()).unwrap_or(0.0) as i64;
    if number != 0 {
        let message = answer.get("ErrorMessage").and_then(Value::as_str).unwrap_or("");
        return Err(Fault::Refusal { number, status, message: message.chars().take(200).collect() });
    }
    Ok(answer.remove("Value").unwrap_or(Value::Null))
}

struct Device {
    api: Arc<Api>,
    kind: String,
    name: String,
    path: String,
    /// Membres facultatifs absents : ne plus les demander
    missing: Mutex<HashSet<String>>,
}

impl Device {
    fn get(&self, member: &str) -> Outcome<Value> {
        self.get_within(member, TIMEOUT)
    }

    fn get_within(&self, member: &str, timeout: f64) -> Outcome<Value> {
        self.api.json("GET", &format!("{}/{member}", self.path), &[], timeout)
    }

    fn put(&self, member: &str, params: &[(&str, String)]) -> Outcome<()> {
        self.put_within(member, params, TIMEOUT)
    }

    fn put_within(&self, member: &str, params: &[(&str, String)], timeout: f64) -> Outcome<()> {
        self.api.json("PUT", &format!("{}/{member}", self.path), params, timeout).map(|_| ())
    }

    /// Valeur d'un membre que l'appareil peut ne pas avoir ; `Err` seulement si le réseau lâche.
    fn optional(&self, member: &str) -> io::Result<Option<Value>> {
        if lock(&self.missing).contains(member) {
            return Ok(None);
        }
        match self.get(member) {
            Ok(value) => Ok(Some(value).filter(|v| !v.is_null())),
            Err(Fault::Refusal { number, status, .. }) => {
                // Une erreur 500 peut être passagère : elle ne condamne pas ce membre
                if number == NOT_IMPLEMENTED || status == 400 || status == 404 {
                    lock(&self.missing).insert(member.into());
                }
                Ok(None)
            }
            Err(Fault::Net(e)) => Err(e),
            Err(_) => Ok(None),
        }
    }

    fn number(&self, member: &str) -> io::Result<Option<f64>> {
        Ok(self.optional(member)?.and_then(|v| v.as_f64()).filter(|v| v.is_finite()))
    }

    fn flag(&self, member: &str) -> io::Result<Option<bool>> {
        Ok(self.optional(member)?.and_then(|v| v.as_bool()))
    }

    /// Nombre indispensable.
    fn need(&self, member: &str) -> Outcome<f64> {
        self.get(member)?.as_f64().ok_or_else(unreadable)
    }

    fn is(&self, member: &str) -> Outcome<bool> {
        Ok(self.get(member)? == Value::Bool(true))
    }

    /// Dans le doute, vrai : un mouvement annoncé de travers (« 1 », « true ») reste un mouvement.
    fn maybe(&self, member: &str) -> Outcome<bool> {
        Ok(match self.get(member)? {
            Value::Bool(v) => v,
            Value::Null => false,
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(s) => !s.is_empty(),
            _ => true,
        })
    }
}

fn yes(v: bool) -> String {
    if v { "True" } else { "False" }.into()
}

struct Announced {
    kind: String,
    number: i64,
    name: String,
    id: String,
}

/// Appareils annoncés par le serveur.
fn configured(api: &Api, timeout: f64) -> Outcome<Vec<Announced>> {
    let list = api.json("GET", "/management/v1/configureddevices", &[], timeout)?;
    let short = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.chars().take(80).collect(),
        other => other.to_string(),
    };
    Ok(list.as_array().into_iter().flatten().filter_map(|d| {
        let kind = d["DeviceType"].as_str()?;
        let number = &d["DeviceNumber"];
        let name = Some(short(&d["DeviceName"])).filter(|n| !n.is_empty());
        Some(Announced {
            kind: kind.to_lowercase(),
            number: number.as_i64().or_else(|| number.as_str()?.trim().parse().ok())?,
            name: name.unwrap_or_else(|| kind.into()),
            id: short(&d["UniqueID"]),
        })
    }).collect())
}

// --------------------------------------------------------------- découverte

/// Serveurs Alpaca du réseau local : `[{host, port, name, devices: [{type, name}]}]`.
pub fn discover(port: u16, addresses: &BTreeSet<Ipv4Addr>) -> io::Result<Vec<Value>> {
    let timeout = 1.5;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    let start = Instant::now();
    let mut found: BTreeSet<(Ipv4Addr, u16)> = BTreeSet::new();
    let mut data = [0; 1024];
    // L'UDP se perd facilement en Wi-Fi : on demande deux fois
    for until in [start + seconds(timeout / 3.0), start + seconds(timeout)] {
        for address in addresses {
            let _ = socket.send_to(DISCOVERY_MESSAGE, (*address, port));
        }
        while found.len() < 32 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            let Ok((n, sender)) = socket.recv_from(&mut data) else { continue };
            let answer = serde_json::from_slice::<Value>(&data[..n]).ok()
                .and_then(|v| u16::try_from(v.get("AlpacaPort")?.as_u64()?).ok());
            if let (Some(answer @ 1..), std::net::IpAddr::V4(host)) = (answer, sender.ip()) {
                found.insert((host, answer));
            }
        }
    }
    // L'adresse locale d'abord : elle reste valable quand le réseau change
    let mut places: Vec<_> = found.into_iter().collect();
    places.sort_by_key(|(host, port)| (!host.is_loopback(), *host, *port));
    let answers: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = places.iter().map(|(host, port)| scope.spawn(move || {
            let api = Api::new(&host.to_string(), *port);
            let devices = configured(&api, 2.0).ok()?;
            let about = api.json("GET", "/management/v1/description", &[], 2.0).unwrap_or(Value::Null);
            let name: String = about["ServerName"].as_str().unwrap_or("").chars().take(80).collect();
            Some((host.to_string(), *port, name, devices))
        })).collect();
        threads.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    });
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for (host, port, mut name, devices) in answers {
        let mut ids: Vec<_> = devices.iter().map(|d| d.id.clone()).collect();
        ids.sort();
        let same = if ids.iter().any(|i| !i.is_empty()) { (port, ids) } else { (port, vec![host.clone()]) };
        if name.to_lowercase().contains("alpaca") {
            // Nom passe-partout (Seestar) : le début commun des appareils
            let start = common_start(&devices);
            let start = start.trim_matches([' ', '-', '_']);
            if !start.is_empty() {
                name = start.into();
            }
        }
        let useful: Vec<Value> = devices.iter()
            .filter_map(|d| Some(json!({"type": role(&d.kind)?, "name": d.name}))).collect();
        if useful.is_empty() || !seen.insert(same) {
            continue; // même serveur vu par deux cartes réseau
        }
        if name.is_empty() {
            name = useful[0]["name"].as_str().unwrap_or("").into();
        }
        out.push(json!({"host": host, "port": port, "name": name, "devices": useful}));
    }
    Ok(out)
}

fn common_start(devices: &[Announced]) -> String {
    let mut names = devices.iter().map(|d| d.name.as_str());
    let first = names.next().unwrap_or("").to_string();
    names.fold(first, |start, name| {
        start.chars().zip(name.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect()
    })
}

// --------------------------------------------------------------- images

/// Image de la caméra, déjà en lignes et colonnes.
#[derive(Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub planes: usize,
    pub data: Vec<u16>,
}

fn level(v: f64, scale: f64) -> u16 {
    // Une valeur illisible vaut 0
    let v = (v * scale) as f32;
    if v.is_nan() { 0 } else { v.round_ties_even().clamp(0.0, 65535.0) as u16 }
}

/// `[x][y]` d'ASCOM -> `[ligne][colonne]` ; `[x][y][plan]` -> `[plan][ligne][colonne]`.
fn to_rows(shape: [usize; 3], get: impl Fn(usize) -> u16) -> Picture {
    let [width, height, planes] = shape;
    let mut data = vec![0; width * height * planes];
    for plane in 0..planes {
        // Par bandes : sauter d'une ligne à l'autre à chaque pixel vide la mémoire cache
        for first in (0..height).step_by(32) {
            for x in 0..width {
                for y in first..(first + 32).min(height) {
                    data[(plane * height + y) * width + x] = get((x * height + y) * planes + plane);
                }
            }
        }
    }
    Picture { width, height, planes, data }
}

/// Image au format ImageBytes ; `scale` ramène l'échelle de la caméra à 16 bits.
pub fn decode_bytes(blob: &[u8], scale: f64) -> Outcome<Picture> {
    let word = |i: usize| i32::from_le_bytes(blob[4 * i..4 * i + 4].try_into().expect("4 octets"));
    if blob.len() < 44 {
        return Err(bad_image("ImageBytes tronqué"));
    }
    let (version, error, start, sent, rank) = (word(0), word(1), word(4), word(6), word(7));
    if error != 0 {
        let text = blob.get(start.max(0) as usize..).unwrap_or(&[]);
        let message = String::from_utf8_lossy(&text[..text.len().min(200)]).into_owned();
        return Err(Fault::Refusal { number: error as i64, status: 200, message });
    }
    let size: usize = match sent {
        6 => 1,
        1 | 8 => 2,
        2 | 4 | 9 => 4,
        3 | 5 | 7 => 8,
        _ => 0,
    };
    if version != 1 || size == 0 || !(rank == 2 || rank == 3) || start < 44 {
        return Err(bad_image("ImageBytes inconnu"));
    }
    let shape = [word(8), word(9), if rank == 3 { word(10) } else { 1 }];
    if shape.iter().any(|n| *n <= 0) {
        return Err(bad_image("image vide"));
    }
    let shape = shape.map(|n| n as usize);
    let count = shape.iter().try_fold(size, |a, b| a.checked_mul(*b));
    let Some(raw) = count.and_then(|n| blob.get(start as usize..(start as usize).checked_add(n)?)) else {
        return Err(bad_image("ImageBytes tronqué"));
    };
    macro_rules! rows {
        ($t:ty) => {
            to_rows(shape, |i| {
                level(<$t>::from_le_bytes(raw[i * size..(i + 1) * size].try_into().expect("taille")) as f64, scale)
            })
        };
    }
    Ok(match sent {
        1 => rows!(i16),
        2 => rows!(i32),
        3 => rows!(f64),
        4 => rows!(f32),
        5 => rows!(u64),
        6 => rows!(u8),
        7 => rows!(i64),
        8 => rows!(u16),
        _ => rows!(u32),
    })
}

/// Place du crochet qui ouvre `"Value": [`.
fn value_start(blob: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = blob[from..].windows(7).position(|w| w == b"\"Value\"") {
        let mut i = from + at + 7;
        from = i;
        let skip = |mut i: usize| {
            while blob.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            i
        };
        i = skip(i);
        if blob.get(i) == Some(&b':') {
            i = skip(i + 1);
            if blob.get(i) == Some(&b'[') {
                return Some(i);
            }
        }
    }
    None
}

/// Image en JSON. Les nombres sont lus un par un : `serde_json` ferait un objet par pixel.
pub fn decode_json(blob: &[u8], scale: f64) -> Outcome<Picture> {
    let Some(begin) = value_start(blob) else {
        read_value(200, blob)?; // erreur Alpaca éventuelle
        return Err(bad_image("aucune image"));
    };
    let mut values = Vec::new();
    let (mut depth, mut rank) = (0usize, 0usize);
    let (mut lines, mut line, mut sheet) = (0usize, 0usize, 0usize); // tailles des premiers groupes
    let mut i = begin;
    loop {
        match blob.get(i) {
            Some(b'[') => {
                depth += 1;
                rank = rank.max(depth);
            }
            Some(b']') => {
                if depth == rank {
                    lines += 1;
                    if line == 0 {
                        line = values.len();
                    }
                } else if depth + 1 == rank && sheet == 0 {
                    sheet = lines;
                }
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Some(b',' | b' ' | b'\n' | b'\r' | b'\t') => {}
            Some(_) => {
                let end = blob[i..].iter().position(|c| b",[] \n\r\t".contains(c)).map_or(blob.len(), |n| i + n);
                let text = std::str::from_utf8(&blob[i..end]).ok().and_then(|t| t.parse::<f64>().ok());
                values.push(level(text.ok_or_else(|| bad_image("nombre illisible"))?, scale));
                i = end;
                continue;
            }
            None => return Err(bad_image("image coupée")),
        }
        i += 1;
    }
    let outside = [&blob[..begin], b"null", &blob[i + 1..]].concat();
    read_value(200, &outside)?;
    let shape = match rank {
        2 => [lines, line, 1],
        3 => [if sheet > 0 { lines / sheet } else { 0 }, sheet, line],
        _ => return Err(bad_image("dimensions de l'image")),
    };
    if values.is_empty() || shape.iter().product::<usize>() != values.len() {
        return Err(bad_image("lignes inégales"));
    }
    Ok(to_rows(shape, |i| values[i]))
}

// --------------------------------------------------------------- pilote

struct Inner {
    api: Arc<Api>,
    closed: Event,
    status: Mutex<State>,
    stops: AtomicU64, // fois où le suivi a été coupé
    polling: Mutex<()>, // une seule interrogation à la fois
    silence: Mutex<f64>,
    opened: Vec<Arc<Device>>, // branchés par nous : à débrancher en partant
    mount: Option<Arc<Device>>,
    camera: Option<Arc<Device>>,
    wheel: Option<Arc<Device>>,
    focuser: Option<Arc<Device>>,
    filters: Vec<String>,
    absolute: bool,
    max_step: Option<f64>,
    max_move: Option<f64>,
    system: i64,
    meridian: bool,
    size: (i64, i64),
    limits: (f64, f64),
    full_scale: Option<f64>,
    header: Vec<(String, Card)>,
}

pub struct AlpacaDriver {
    inner: Arc<Inner>,
}

impl AlpacaDriver {
    pub fn open(host: &str, port: u16, location: Option<(f64, f64)>) -> Result<AlpacaDriver> {
        let unreachable = || Error::with("alpaca_unreachable", json!({"host": host, "port": port}));
        let api = Arc::new(Api::new(host, port));
        let mut list = configured(&api, CONNECT_TIMEOUT).map_err(|_| unreachable())?;
        list.sort_by_key(|d| d.number);
        let mut inner = Inner {
            api,
            closed: Event::new(),
            status: Mutex::default(),
            stops: AtomicU64::new(0),
            polling: Mutex::default(),
            silence: Mutex::new(SILENCE),
            opened: Vec::new(),
            mount: None,
            camera: None,
            wheel: None,
            focuser: None,
            filters: Vec::new(),
            absolute: true,
            max_step: None,
            max_move: None,
            system: 1,
            meridian: true,
            size: (0, 0),
            limits: EXPOSURE_LIMITS,
            full_scale: None,
            header: Vec::new(),
        };
        for d in list {
            let Some(role) = role(&d.kind) else { continue };
            if inner.slot(role).is_some() {
                continue;
            }
            let device = Arc::new(Device {
                api: inner.api.clone(),
                path: format!("/api/v1/{}/{}", d.kind, d.number),
                kind: d.kind,
                name: d.name,
                missing: Mutex::default(),
            });
            match plug(&device) {
                Ok(Some(ours)) => {
                    if ours {
                        inner.opened.push(device.clone());
                    }
                    *inner.slot(role) = Some(device);
                }
                // Un appareil en panne est laissé de côté
                Ok(None) => note!("{} ne se branche pas", device.name),
                Err(e) => note!("{} ne se branche pas : {e:?}", device.name),
            }
        }
        if inner.mount.is_none() && inner.camera.is_none() {
            return Err(Error::user("alpaca_no_device"));
        }
        inner.describe(location).map_err(|_| unreachable())?;
        let status = inner.read(true).map_err(|_| unreachable())?;
        *lock(&inner.status) = status;
        let inner = Arc::new(inner);
        let mine = inner.clone();
        std::thread::Builder::new().name("alpaca".into()).spawn(move || mine.poll())?;
        Ok(AlpacaDriver { inner })
    }

    #[cfg(test)]
    pub fn api(&self) -> Arc<Api> {
        self.inner.api.clone()
    }
}

/// Branche un appareil : `Some(true)` si c'est nous qui l'avons fait, `None` s'il ne répond pas.
fn plug(device: &Device) -> Outcome<Option<bool>> {
    if device.flag("connected")? == Some(true) {
        return Ok(Some(false));
    }
    // Version d'interface à partir de laquelle existe Connect(), qui ne bloque pas (Platform 7)
    let version = device.number("interfaceversion")?.unwrap_or(1.0);
    let modern = version >= if device.kind == "filterwheel" { 3.0 } else { 4.0 };
    let asked = if modern { device.put("connect", &[]) } else { Err(unreadable()) };
    match asked {
        Ok(()) => {}
        Err(Fault::Refusal { .. }) => device.put_within("connected", &[("Connected", yes(true))], DEVICE_TIMEOUT)?,
        Err(e) => return Err(e),
    }
    let start = Instant::now();
    while !device.is("connected")? {
        if start.elapsed().as_secs_f64() > DEVICE_TIMEOUT {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(Some(true))
}

/// Réglage facultatif : un refus ne change rien, un réseau coupé arrête tout.
fn try_put(device: &Device, member: &str, name: &str, value: String) -> io::Result<()> {
    match device.put(member, &[(name, value)]) {
        Err(Fault::Net(e)) => Err(e),
        Err(_) => {
            note!("{name} refusé");
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

impl Inner {
    fn slot(&mut self, role: &str) -> &mut Option<Arc<Device>> {
        match role {
            "mount" => &mut self.mount,
            "camera" => &mut self.camera,
            "wheel" => &mut self.wheel,
            _ => &mut self.focuser,
        }
    }

    /// Lit une fois ce qui ne change pas.
    fn describe(&mut self, location: Option<(f64, f64)>) -> io::Result<()> {
        if let Some(w) = &self.wheel {
            let names = w.optional("names")?;
            self.filters = names.as_ref().and_then(Value::as_array).into_iter().flatten()
                .map(|n| n.as_str().unwrap_or("").chars().take(40).collect()).collect();
        }
        if let Some(f) = &self.focuser {
            self.absolute = f.flag("absolute")? != Some(false);
            self.max_step = f.number("maxstep")?;
            self.max_move = f.number("maxincrement")?;
        }
        if let Some(m) = self.mount.clone() {
            // 0, « autre » : traité comme la position de la date
            self.system = m.number("equatorialsystem")?.unwrap_or(1.0) as i64;
            // Une monture altazimutale passe le méridien sans rien heurter
            self.meridian = m.number("alignmentmode")? != Some(0.0);
            if let Some(place) = location {
                locate(&m, place)?;
            }
        }
        if let Some(c) = self.camera.clone() {
            self.describe_camera(&c)?;
        }
        Ok(())
    }

    fn describe_camera(&mut self, c: &Device) -> io::Result<()> {
        let side = |m: &str| Ok::<_, io::Error>(c.number(m)?.unwrap_or(0.0) as i64);
        self.size = (side("cameraxsize")?, side("cameraysize")?);
        let (low, high) = (c.number("exposuremin")?, c.number("exposuremax")?);
        self.limits = (low.unwrap_or(0.0).max(0.001), high.filter(|h| *h != 0.0).unwrap_or(3600.0).min(3600.0));
        if self.limits.0 >= self.limits.1 {
            self.limits = EXPOSURE_LIMITS;
        }
        self.full_scale = c.number("maxadu")?;
        // Pleine image, sans regroupement ; les télescopes intelligents refusent parfois
        for (member, name, value) in [("binx", "BinX", 1), ("biny", "BinY", 1), ("startx", "StartX", 0),
                                      ("starty", "StartY", 0), ("numx", "NumX", self.size.0),
                                      ("numy", "NumY", self.size.1)] {
            if (name.starts_with("Num") && value == 0) || c.number(member)? == Some(value as f64) {
                continue;
            }
            try_put(c, member, name, value.to_string())?;
        }
        set_gain(c)?;
        let mut header: Vec<(String, Card)> = Vec::new();
        let mut set = |key: &str, value: Card| header.push((key.into(), value));
        set("INSTRUME", c.name.as_str().into());
        set("ROWORDER", "TOP-DOWN".into());
        if let Some(m) = &self.mount {
            set("TELESCOP", m.name.as_str().into());
        }
        match c.number("sensortype")? {
            Some(2.0) => {
                // Coin haut gauche de la matrice RGGB décalé de (BayerOffsetX, BayerOffsetY)
                let odd = |m: &str| Ok::<_, io::Error>((c.number(m)?.unwrap_or(0.0) as i64).rem_euclid(2));
                set("BAYERPAT", match (odd("bayeroffsetx")?, odd("bayeroffsety")?) {
                    (0, 0) => "RGGB",
                    (1, 0) => "GRBG",
                    (0, _) => "GBRG",
                    _ => "BGGR",
                }.into());
            }
            Some(n) if n > 2.0 => note!("matrice de couleurs non gérée (SensorType {n})"),
            _ => {}
        }
        for (member, key) in [("pixelsizex", "XPIXSZ"), ("pixelsizey", "YPIXSZ")] {
            if let Some(v) = c.number(member)?.filter(|v| *v != 0.0) {
                set(key, v.into());
            }
        }
        // Mètres dans ASCOM, millimètres dans les en-têtes FITS
        if let Some(m) = &self.mount {
            if let Some(focal) = m.number("focallength")?.filter(|v| *v != 0.0) {
                set("FOCALLEN", round(focal * 1000.0, 1).into());
            }
        }
        self.header = header;
        Ok(())
    }

    // --- état

    fn alive(&self) -> bool {
        !self.closed.is_set()
    }

    fn poll(&self) {
        let (mut turn, mut refusals, mut refused_at) = (0, 0, Instant::now());
        while !self.closed.wait(if self.moving() { 0.3 } else { 1.0 }) {
            turn += 1;
            let asked = Instant::now();
            let stops = self.stops.load(Ordering::SeqCst);
            match self.read(turn % 10 == 0) {
                Ok(status) => {
                    refusals = 0;
                    self.show(status, stops);
                }
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                    if refusals == 0 {
                        refused_at = asked; // début du premier refus de la série
                    }
                    refusals += 1;
                }
                Err(e) => note!("Alpaca ne répond pas : {e}"),
            }
            // Refus répétés : le serveur est arrêté. Silence : Wi-Fi coupé, ou gros transfert,
            // pendant lequel chaque morceau reçu compte comme une réponse.
            let refused = refusals >= 4 || (refusals >= 2 && refused_at.elapsed().as_secs_f64() >= REFUSED);
            if refused || lock(&self.api.last_answer).elapsed().as_secs_f64() > *lock(&self.silence) {
                note!("connexion Alpaca perdue");
                self.closed.set();
            }
        }
    }

    fn moving(&self) -> bool {
        let status = lock(&self.status);
        status.mount.as_ref().is_some_and(|m| m.slewing) || status.focuser.as_ref().is_some_and(|f| f.moving)
    }

    /// Après une commande : l'état affiché doit déjà en tenir compte.
    fn refresh(&self) {
        // Perdu ou fermé : chaque essai coûterait un délai de plus
        if self.alive() {
            let stops = self.stops.load(Ordering::SeqCst);
            if let Ok(status) = self.read(false) {
                self.show(status, stops);
            }
        }
    }

    /// Suivi coupé depuis le début de la lecture (`stops` a changé) : la réponse est périmée.
    fn show(&self, mut status: State, stops: u64) {
        let mut shown = lock(&self.status);
        if let Some(mount) = status.mount.as_mut().filter(|_| self.stops.load(Ordering::SeqCst) != stops) {
            mount.tracking = false;
        }
        *shown = status;
    }

    fn read(&self, full: bool) -> io::Result<State> {
        let _alone = lock(&self.polling);
        let mut out = State::default();
        if let Some(m) = &self.mount {
            if let (Some(ra), Some(dec)) = (m.number("rightascension")?, m.number("declination")?) {
                let (ra, dec) = self.from_mount(ra * 15.0, dec);
                out.mount = Some(Mount {
                    ra,
                    dec,
                    tracking: m.flag("tracking")? == Some(true),
                    slewing: m.flag("slewing")? == Some(true),
                    parked: m.flag("atpark")? == Some(true),
                });
            }
        }
        if let Some(c) = &self.camera {
            let before = lock(&self.status).camera.as_ref().and_then(|c| c.temperature);
            let t = if full { c.number("ccdtemperature")? } else { before };
            let side = |n: i64| Some(n).filter(|n| *n != 0);
            out.camera = Some(Camera { width: side(self.size.0), height: side(self.size.1),
                                       temperature: t.map(|t| round(t, 1)) });
        }
        if let Some(w) = &self.wheel {
            // -1 : la roue tourne
            out.filter = w.number("position")?.filter(|p| *p >= 0.0).map(|p| p as i64);
        }
        if let Some(f) = &self.focuser {
            let position = if self.absolute { f.number("position")? } else { None };
            out.focuser = Some(Focuser {
                position: position.map(|p| p.round_ties_even() as i64),
                max: self.max_step.map(|m| m as i64),
                moving: f.flag("ismoving")? == Some(true),
            });
        }
        Ok(out)
    }

    // --- coordonnées : EquatorialSystem dit dans quel repère la monture parle

    fn to_mount(&self, ra: f64, dec: f64) -> (f64, f64) {
        match self.system {
            2 => (ra, dec),
            3 => epoch::to_j2050(ra, dec),
            4 => epoch::to_b1950(ra, dec),
            _ => epoch::to_date(ra, dec, sys::now()),
        }
    }

    fn from_mount(&self, ra: f64, dec: f64) -> (f64, f64) {
        let dec = dec.clamp(-90.0, 90.0);
        match self.system {
            2 => (ra.rem_euclid(360.0), dec),
            3 => epoch::from_j2050(ra, dec),
            4 => epoch::from_b1950(ra, dec),
            _ => epoch::from_date(ra, dec, sys::now()),
        }
    }

    // --- gestes

    /// Commande en route ; un appareil lent à répondre peut très bien l'avoir reçue.
    fn order(&self, device: &Device, member: &str, code: &str, params: &[(&str, String)]) -> Outcome<()> {
        match device.put(member, params) {
            Err(Fault::Net(e)) if http::timed_out(&e) => {
                note!("{member} : pas de réponse, on surveille le résultat");
                Ok(())
            }
            Err(Fault::Net(_)) => Err(Error::user("rig_connection_lost").into()),
            other => other.map_err(|e| refused(device, e, code)),
        }
    }

    /// Interroge jusqu'à `done()` ; un raté du réseau n'est pas une panne.
    fn until(&self, device: &Device, done: &mut dyn FnMut() -> Outcome<bool>, timeout: f64, cancel: &Event,
             code: &str, pause: f64) -> Outcome<()> {
        let start = Instant::now();
        loop {
            cancel.check()?;
            if !self.alive() {
                return Err(Error::user("rig_connection_lost").into());
            }
            match done() {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(Fault::Net(e)) => note!("nouvel essai : {e}"),
                Err(e) => return Err(refused(device, e, code)),
            }
            if start.elapsed().as_secs_f64() > timeout {
                return Err(Error::user(code).into());
            }
            cancel.wait(pause);
        }
    }

    /// Fait `work`, et répète l'arrêt si `stop()` est passé juste avant notre commande.
    ///
    /// `clean` remet en ordre après un échec ; le plus souvent, tout arrêter.
    fn guarded<T>(self: &Arc<Self>, cancel: &Event, clean: &dyn Fn(), work: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
        cancel.check()?;
        let outcome = work();
        match &outcome {
            Err(Fault::Stopped) => self.abort(),
            Err(Fault::User(_)) if self.alive() => clean(),
            _ => {}
        }
        self.refresh();
        outcome
    }

    /// Seulement la caméra : couper le suivi gâcherait les poses suivantes.
    fn abort_exposure(&self) {
        let Some(c) = &self.camera else { return };
        for member in ["abortexposure", "stopexposure"] {
            // Un refus : rien à arrêter, ou pas prévu
            if !matches!(c.put(member, &[]), Err(Fault::Refusal { .. })) {
                return;
            }
        }
    }

    /// « halt » lance le moteur immobile d'un Seestar jusqu'en butée : la mise au point serait
    /// perdue à chaque arrêt. Dans le doute (pas de réponse), on arrête.
    fn freeze(&self) {
        let Some(f) = &self.focuser else { return };
        if !matches!(f.flag("ismoving"), Ok(Some(false))) {
            let _ = f.put("halt", &[]);
        }
    }

    fn stop_tracking(&self, timeout: f64) {
        let Some(m) = &self.mount else { return };
        if let Err(e) = m.put_within("tracking", &[("Tracking", yes(false))], timeout) {
            note!("suivi non coupé : {e:?}");
        }
        self.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(mount) = &mut lock(&self.status).mount {
            mount.tracking = false; // la prochaine lecture dira la vérité
        }
    }

    fn stop_mount(&self, timeout: f64) {
        let Some(m) = &self.mount else { return };
        let _ = m.put_within("abortslew", &[], timeout);
        self.stop_tracking(timeout); // après : l'arrêt d'un mouvement peut rétablir le suivi
    }

    fn still(&self) -> Option<bool> {
        let Some(m) = &self.mount else { return Some(true) };
        for member in ["slewing", "tracking"] {
            match m.get_within(member, INSIST) {
                Ok(Value::Bool(true)) => return Some(false),
                Ok(_) | Err(Fault::Refusal { number: NOT_IMPLEMENTED, .. }) => {}
                Err(_) => return None,
            }
        }
        Some(true)
    }

    /// Arrête tout. En parallèle : un appareil muet ne doit pas retarder l'arrêt des autres.
    fn abort(self: &Arc<Self>) {
        let mut orders: Vec<fn(&Inner)> = Vec::new();
        if self.mount.is_some() {
            orders.push(|i| i.stop_mount(TIMEOUT));
        }
        if self.camera.is_some() {
            orders.push(Inner::abort_exposure);
        }
        if self.focuser.is_some() {
            orders.push(Inner::freeze);
        }
        let (tell, done) = mpsc::channel();
        let mut started = 0;
        for order in orders {
            let (mine, tell) = (self.clone(), tell.clone());
            let work = move || {
                order(&mine);
                let _ = tell.send(());
            };
            match std::thread::Builder::new().spawn(work) {
                Ok(_) => started += 1,
                Err(_) => order(self), // plus de fil disponible : l'arrêt passe quand même
            }
        }
        let end = Instant::now() + Duration::from_secs(3);
        for _ in 0..started {
            if done.recv_timeout(end.saturating_duration_since(Instant::now())).is_err() {
                break;
            }
        }
    }

    fn slew(self: &Arc<Self>, ra: f64, dec: f64, cancel: &Event) -> Outcome<()> {
        let m = need(&self.mount)?;
        self.guarded(cancel, &|| self.abort(), || {
            if m.flag("canslewasync")? == Some(false) {
                return Err(Error::user("slew_failed").into());
            }
            // Un pointage équatorial exige que le suivi soit déjà en marche
            if m.flag("tracking")? != Some(true) {
                match m.put("tracking", &[("Tracking", yes(true))]) {
                    Err(Fault::Net(_)) => return Err(Error::user("rig_connection_lost").into()),
                    Err(e) => note!("suivi refusé : {e:?}"),
                    Ok(()) => {}
                }
            }
            cancel.check()?;
            let (goal_ra, goal_dec) = self.to_mount(ra, dec);
            self.order(m, "slewtocoordinatesasync", "slew_failed",
                       &[("RightAscension", decimal(goal_ra / 15.0)), ("Declination", decimal(goal_dec))])?;
            let (mut last, mut still) = (None, 0);
            let mut arrived = || {
                if m.maybe("slewing")? {
                    (last, still) = (None, 0);
                    return Ok(false);
                }
                let here = (m.need("rightascension")? * 15.0, m.need("declination")?);
                let before: Option<(f64, f64)> = last.replace(here);
                // Certains serveurs annoncent la fin trop tôt : la position doit aussi se figer
                if before.is_none_or(|b| sky::separation(b.0, b.1, here.0, here.1) > 0.02) {
                    still = 0;
                    return Ok(false);
                }
                if sky::separation(here.0, here.1, goal_ra, goal_dec) < 1.0 {
                    return Ok(true);
                }
                still += 1; // immobile mais ailleurs : laisser quelques secondes de retard
                if still > 40 { Err(Error::user("slew_failed").into()) } else { Ok(false) }
            };
            self.until(m, &mut arrived, SLEW_TIMEOUT, cancel, "slew_failed", 0.25)?;
            if m.flag("tracking")? == Some(false) && !cancel.is_set() {
                self.order(m, "tracking", "slew_failed", &[("Tracking", yes(true))])?;
            }
            cancel.check()?;
            Ok(())
        })
    }

    fn set_park(self: &Arc<Self>, park: bool, cancel: &Event) -> Outcome<()> {
        let m = need(&self.mount)?;
        if park && m.flag("canpark")? == Some(false) {
            return Err(Error::user("park_unsupported").into());
        }
        self.guarded(cancel, &|| self.abort(), || {
            if (m.flag("atpark")? == Some(true)) == park {
                return Ok(());
            }
            self.order(m, if park { "park" } else { "unpark" }, "park_failed", &[])?;
            let mut done = || Ok(m.maybe("atpark")? == park && !m.maybe("slewing")?);
            self.until(m, &mut done, SLEW_TIMEOUT, cancel, "park_failed", 0.25)
        })
    }

    fn move_focus(self: &Arc<Self>, position: i64, cancel: &Event) -> Outcome<()> {
        let f = need(&self.focuser)?;
        let limit = match self.max_move.unwrap_or(0.0) as i64 {
            0 => position.abs() + 1_000_000_000,
            n => n.abs(),
        };
        let go = |value: i64| {
            self.order(f, "move", "focus_failed", &[("Position", value.to_string())])?;
            self.until(f, &mut || Ok(!f.maybe("ismoving")?), FOCUS_TIMEOUT, cancel, "focus_failed", 0.1)
        };
        let outcome = self.guarded(cancel, &|| self.abort(), || {
            if !self.absolute {
                // `position` est alors un déplacement
                let mut left = position;
                while left != 0 {
                    let step = left.clamp(-limit, limit);
                    go(step)?;
                    left -= step;
                }
                return Ok(());
            }
            for _ in 0..1000 {
                // MaxIncrement borne chaque mouvement, même absolu
                let here = f.need("position")?.round_ties_even() as i64;
                let step = (position - here).clamp(-limit, limit);
                go(here + step)?;
                if here + step == position {
                    break;
                }
            }
            if (f.need("position")? - position as f64).abs() > 2.0 {
                return Err(Error::user("focus_failed").into());
            }
            Ok(())
        });
        outcome.map_err(|e| refused(f, e, "focus_failed"))
    }

    fn select_filter(self: &Arc<Self>, index: usize, cancel: &Event) -> Outcome<()> {
        let (w, goal) = (need(&self.wheel)?, index as f64);
        self.guarded(cancel, &|| {}, || {
            if w.number("position")? == Some(goal) {
                return Ok(());
            }
            self.order(w, "position", "filter_failed", &[("Position", index.to_string())])?;
            self.until(w, &mut || Ok(w.need("position")? == goal), WHEEL_TIMEOUT, cancel, "filter_failed", 0.25)
        })
    }

    // --- photo

    fn expose(self: &Arc<Self>, time: f64, cancel: &Event) -> Outcome<Frame> {
        let c = need(&self.camera)?;
        self.guarded(cancel, &|| self.abort_exposure(), || {
            // Une pose interrompue peut encore se terminer (0 = au repos, 5 = en erreur)
            let start = Instant::now();
            let mut free = || {
                let state = c.number("camerastate")?.unwrap_or(0.0);
                Ok(state == 0.0 || state == 5.0 || start.elapsed().as_secs_f64() > 10.0)
            };
            self.until(c, &mut free, 20.0, cancel, "exposure_failed", 0.25)?;
            let began = Instant::now();
            self.order(c, "startexposure", "exposure_failed", &[("Duration", format!("{time:.6}")), ("Light", yes(true))])?;
            let mut ready = || {
                // Avant l'heure, « prête » ne peut désigner que l'image précédente
                if began.elapsed().as_secs_f64() < 0.9 * time {
                    return Ok(false);
                }
                if c.number("camerastate")? == Some(5.0) {
                    return Err(Error::user("exposure_failed").into());
                }
                c.is("imageready")
            };
            let pause = (time / 20.0).clamp(0.05, 0.5);
            self.until(c, &mut ready, time + READOUT_TIMEOUT, cancel, "exposure_failed", pause)?;
            // Un petit serveur peut rester muet pendant qu'il prépare une grosse image
            *lock(&self.silence) = READOUT_TIMEOUT;
            let frame = self.download(c, time, cancel);
            self.api.heard();
            *lock(&self.silence) = SILENCE;
            frame
        })
    }

    fn picture(&self, c: &Device, cancel: &Event) -> Outcome<Picture> {
        // Plus de 16 bits : ramener à l'échelle
        let scale = self.full_scale.filter(|f| *f > 65535.0).map_or(1.0, |f| 65535.0 / f);
        let answer = self.api.request("GET", &format!("{}/imagearray", c.path), &[], 60.0, Some(cancel))?;
        if answer.status != 200 {
            read_value(answer.status, &answer.body)?;
        }
        if answer.kind.to_lowercase().contains("imagebytes") {
            decode_bytes(&answer.body, scale)
        } else {
            decode_json(&answer.body, scale)
        }
    }

    fn download(&self, c: &Device, time: f64, cancel: &Event) -> Outcome<Frame> {
        let mut attempt = 0; // l'image reste sur la caméra : on peut la redemander
        let picture = loop {
            attempt += 1;
            match self.picture(c, cancel) {
                Ok(picture) => break picture,
                Err(Fault::Net(e)) => {
                    note!("image non reçue : {e}");
                    cancel.check()?;
                    if !self.alive() {
                        return Err(Error::user("rig_connection_lost").into());
                    }
                    if attempt == 3 {
                        return Err(Error::user("exposure_failed").into());
                    }
                }
                Err(e) => return Err(refused(c, e, "exposure_failed")),
            }
        };
        let Picture { width, height, planes, data } = picture;
        let mut frame = Frame { width, height, planes, data, header: self.header.clone() };
        let _ = complete(c, &mut frame, time); // l'image est là, c'est l'essentiel
        Ok(frame)
    }
}

fn need(device: &Option<Arc<Device>>) -> Outcome<&Device> {
    device.as_deref().ok_or_else(|| Error::user("rig_not_connected").into())
}

/// Ce que l'utilisateur doit savoir d'un refus.
fn refused(device: &Device, e: Fault, code: &str) -> Fault {
    let Fault::Refusal { number, message, .. } = e else { return e };
    note!("{} : 0x{number:X} {message}", device.name);
    if number == NOT_CONNECTED {
        return Error::with("device_lost", json!({"device": device.name})).into();
    }
    Error::user(code).into()
}

/// Mots-clés propres à cette pose.
fn complete(c: &Device, frame: &mut Frame, time: f64) -> io::Result<()> {
    if let Some(t) = c.number("ccdtemperature")? {
        frame.set("CCD-TEMP", round(t, 2));
    }
    // Si « gains » existe, « gain » n'est qu'un rang dans cette liste
    if let Some(gain) = c.number("gain")? {
        let gains = c.optional("gains")?;
        let named = gains.as_ref().and_then(Value::as_array).filter(|_| gain >= 0.0).and_then(|g| g.get(gain as usize));
        frame.set("GAIN", match named {
            Some(Value::String(name)) => Card::Text(name.clone()),
            Some(other) => Card::Text(other.to_string()),
            None => Card::Real(gain),
        });
    }
    let text = c.optional("lastexposurestarttime")?;
    // L'horloge d'un télescope intelligent est parfois fausse : la croire si plausible
    if let Some(started) = text.as_ref().and_then(Value::as_str).and_then(clock::parse_utc) {
        if (sys::now() - time - started).abs() < 300.0 {
            frame.set("DATE-OBS", clock::stamp(started, 3));
        }
    }
    Ok(())
}

/// Règle le gain d'une caméra connue, sauf si quelqu'un l'a déjà choisi.
fn set_gain(c: &Device) -> io::Result<()> {
    let name = c.name.to_lowercase();
    let Some((_, gain)) = GAINS.iter().find(|(model, _)| name.contains(model)) else { return Ok(()) };
    if c.number("gain")? != Some(0.0) {
        return Ok(());
    }
    if c.optional("gains")?.is_some_and(|g| g.as_array().is_none_or(|g| !g.is_empty())) {
        return Ok(());
    }
    try_put(c, "gain", "Gain", gain.to_string())
}

/// Donne lieu et heure à la monture, seulement si elle se trompe.
///
/// On ne réécrit jamais une bonne valeur : certains micrologiciels lisent mal l'heure reçue.
fn locate(m: &Device, (latitude, longitude): (f64, f64)) -> io::Result<()> {
    for (member, name, value) in [("sitelatitude", "SiteLatitude", latitude), ("sitelongitude", "SiteLongitude", longitude)] {
        if let Some(known) = m.number(member)? {
            if ((known - value + 180.0).rem_euclid(360.0) - 180.0).abs() >= 0.1 {
                try_put(m, member, name, decimal(value))?;
            }
        }
    }
    let clock = m.optional("utcdate")?;
    if let Some(clock) = clock.as_ref().and_then(Value::as_str).and_then(clock::parse_utc) {
        if (clock - sys::now()).abs() > 60.0 {
            try_put(m, "utcdate", "UTCDate", clock::stamp(sys::now(), 3) + "Z")?;
        }
    }
    Ok(())
}

impl Driver for AlpacaDriver {
    fn name(&self) -> &'static str {
        "alpaca"
    }

    fn meridian(&self) -> bool {
        self.inner.meridian
    }

    fn alive(&self) -> bool {
        self.inner.alive()
    }

    fn names(&self) -> Names {
        let name = |d: &Option<Arc<Device>>| d.as_ref().map(|d| d.name.clone());
        let i = &self.inner;
        Names { mount: name(&i.mount), camera: name(&i.camera), wheel: name(&i.wheel), focuser: name(&i.focuser) }
    }

    fn filters(&self) -> Vec<String> {
        self.inner.filters.clone()
    }

    fn status(&self) -> State {
        lock(&self.inner.status).clone()
    }

    fn exposure_limits(&self) -> (f64, f64) {
        self.inner.limits
    }

    fn abort(&self) -> Result<()> {
        self.inner.abort();
        Ok(())
    }

    fn stop_tracking(&self) -> Result<()> {
        self.inner.stop_tracking(TIMEOUT);
        Ok(())
    }

    fn stop_mount(&self) -> Result<()> {
        self.inner.stop_mount(INSIST);
        Ok(())
    }

    fn still(&self) -> Option<bool> {
        self.inner.still()
    }

    fn slew(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        Ok(self.inner.slew(ra, dec, cancel)?)
    }

    fn park(&self, cancel: &Event) -> Result<()> {
        Ok(self.inner.set_park(true, cancel)?)
    }

    fn unpark(&self, cancel: &Event) -> Result<()> {
        Ok(self.inner.set_park(false, cancel)?)
    }

    fn move_focus(&self, position: i64, cancel: &Event) -> Result<()> {
        Ok(self.inner.move_focus(position, cancel)?)
    }

    fn select_filter(&self, index: usize, cancel: &Event) -> Result<()> {
        Ok(self.inner.select_filter(index, cancel)?)
    }

    fn expose(&self, seconds: f64, cancel: &Event) -> Result<Frame> {
        Ok(self.inner.expose(seconds, cancel)?)
    }

    fn close(&self) {
        if self.inner.closed.is_set() {
            return;
        }
        self.inner.closed.set();
        for device in &self.inner.opened {
            let _ = device.put_within("connected", &[("Connected", yes(false))], 2.0);
        }
    }
}

impl Drop for AlpacaDriver {
    fn drop(&mut self) {
        self.inner.closed.set(); // le fil de surveillance s'arrête
    }
}
