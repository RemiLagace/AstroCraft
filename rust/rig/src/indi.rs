//! Pilote INDI : parle à du vrai matériel par le protocole XML d'INDI.
//!
//! `Client` ne connaît que le protocole (propriétés, envoi, images) ; `IndiDriver` traduit les
//! gestes du télescope en propriétés INDI standard.

use crate::base::{lock, round, Camera, Driver, Event, Focuser, Frame, Mount, Names, State, EXPOSURE_LIMITS};
use crate::{clock, epoch, http, note, save, sky, sys, xml};
use astrocraft_core::fits::{Card, Header};
use astrocraft_core::{Error, Result};
use serde_json::json;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: f64 = 4.0;
const DEVICE_TIMEOUT: f64 = 15.0;
const SLEW_TIMEOUT: f64 = 300.0;
const WHEEL_TIMEOUT: f64 = 60.0;
const FOCUS_TIMEOUT: f64 = 180.0;
const DOWNLOAD_TIMEOUT: f64 = 90.0; // après la fin de la pose : lecture du capteur et transfert

// Bits de DRIVER_INTERFACE
const MOUNT: i64 = 1;
const CAMERA: i64 = 2;
const FOCUSER: i64 = 8;
const WHEEL: i64 = 16;

const COORD: &str = "EQUATORIAL_EOD_COORD";
const TRACK: &str = "TELESCOPE_TRACK_STATE";
const PARK: &str = "TELESCOPE_PARK";
const EXPOSURE: &str = "CCD_EXPOSURE";
const TEMPERATURE: &str = "CCD_TEMPERATURE";
const SLOT: &str = "FILTER_SLOT";
const SLOT_VALUE: &str = "FILTER_SLOT_VALUE";
const FOCUS: &str = "ABS_FOCUS_POSITION";
const FOCUS_VALUE: &str = "FOCUS_ABSOLUTE_POSITION";
const FOCUS_BY: &str = "REL_FOCUS_POSITION";

/// Mots-clés recopiés dans nos fichiers. SITELAT/SITELONG, OBSERVER… sont volontairement absents.
const KEEP: [&str; 15] = ["BAYERPAT", "ROWORDER", "XBAYROFF", "YBAYROFF", "INSTRUME", "TELESCOP", "CCD-TEMP",
                          "GAIN", "OFFSET", "XPIXSZ", "YPIXSZ", "XBINNING", "YBINNING", "FOCALLEN", "DATE-OBS"];

/// Nombre INDI : « 12.5 » ou sexagésimal « -5:23:28 » ; NaN si illisible.
pub fn parse_number(text: &str) -> f64 {
    let text = text.trim();
    let mut total = 0.0;
    let parts = text.split(|c: char| c == ':' || c == ';' || c.is_whitespace()).collect::<Vec<_>>();
    // Plusieurs séparateurs de suite n'en font qu'un
    let parts = parts.iter().enumerate().filter(|(i, p)| !p.is_empty() || *i == 0 || *i == parts.len() - 1);
    for (rank, (_, part)) in parts.enumerate() {
        match part.parse::<f64>() {
            Ok(v) => total += v.abs() / 60f64.powi(rank as i32),
            Err(_) => return f64::NAN,
        }
    }
    if text.starts_with('-') { -total } else { total }
}

#[derive(Clone, Debug)]
pub struct Blob {
    at: Instant,
    pub data: Arc<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Number(f64),
    Switch(bool),
    Text(String),
    /// `None` : image abîmée
    Blob(Option<Blob>),
}

/// Une propriété INDI.
#[derive(Clone, Debug, Default)]
pub struct Vector {
    kind: String, // Number | Switch | Text | Light | BLOB
    state: String,
    values: Vec<(String, Item)>, // dans l'ordre du serveur : c'est celui de la roue
    limits: HashMap<String, (f64, f64)>,
    revision: u64, // augmente à chaque message : distingue une réponse d'un vieil état
}

impl Vector {
    fn item(&self, key: &str) -> Option<&Item> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// NaN si absent.
    fn number(&self, key: &str) -> f64 {
        if let Some(Item::Number(v)) = self.item(key) { *v } else { f64::NAN }
    }

    fn on(&self, key: &str) -> bool {
        matches!(self.item(key), Some(Item::Switch(true)))
    }

    fn busy(&self) -> bool {
        self.state == "Busy"
    }

    #[cfg(test)]
    pub fn first(&self) -> Option<&Item> {
        self.values.first().map(|(_, v)| v)
    }

    #[cfg(test)]
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Propriétés connues, dans l'ordre où le serveur les a annoncées.
#[derive(Default)]
pub struct Vectors(Vec<((String, String), Vector)>);

impl Vectors {
    pub fn get(&self, device: &str, name: &str) -> Option<&Vector> {
        self.0.iter().find(|((d, n), _)| d == device && n == name).map(|(_, v)| v)
    }

    fn get_mut(&mut self, device: &str, name: &str) -> Option<&mut Vector> {
        self.0.iter_mut().find(|((d, n), _)| d == device && n == name).map(|(_, v)| v)
    }

    /// Faux si l'appareil dit être débranché.
    fn plugged(&self, device: &str) -> bool {
        self.get(device, "CONNECTION").is_none_or(|v| v.item("CONNECT").is_none() || v.on("CONNECT"))
    }
}

/// Connexion à un serveur INDI ; un fil de lecture tient `vectors` à jour.
pub struct Client {
    vectors: Mutex<Vectors>,
    changed: Condvar,
    alive: AtomicBool,
    link: TcpStream,
    sending: Mutex<()>,
}

impl Client {
    pub fn open(host: &str, port: u16) -> Result<Arc<Client>> {
        let link = http::connect(host, port, Duration::from_secs_f64(CONNECT_TIMEOUT))?;
        link.set_read_timeout(Some(Duration::from_secs(5)))?;
        link.set_write_timeout(Some(Duration::from_secs(5)))?;
        link.set_nodelay(true)?;
        sys::keep_alive(&link);
        let client = Arc::new(Client {
            vectors: Mutex::default(),
            changed: Condvar::new(),
            alive: AtomicBool::new(true),
            link,
            sending: Mutex::new(()),
        });
        let mine = client.clone();
        std::thread::Builder::new().name("indi".into()).spawn(move || {
            mine.read();
            mine.close();
        })?;
        client.send("<getProperties version=\"1.7\"/>")?;
        Ok(client)
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    // --- réception

    fn read(&self) {
        let mut reader = xml::Reader::default();
        let mut chunk = vec![0; 1 << 18];
        while self.alive() {
            let n = match (&self.link).read(&mut chunk) {
                Ok(0) => return,
                Ok(n) => n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => continue,
                Err(e) => return note!("connexion INDI perdue : {e}"),
            };
            match reader.feed(&chunk[..n]) {
                Ok(list) => list.iter().for_each(|e| self.handle(e)),
                Err(()) => return note!("connexion INDI perdue : XML illisible"),
            }
        }
    }

    fn handle(&self, e: &xml::Element) {
        let name_of = |key: &str| e.get(key).unwrap_or_default();
        let (device, name) = (name_of("device"), name_of("name"));
        if e.tag == "message" {
            return note!("{device} : {}", name_of("message"));
        }
        if e.tag == "delProperty" {
            lock(&self.vectors).0.retain(|((d, n), _)| !(*d == device && (name.is_empty() || *n == name)));
            self.changed.notify_all();
            return;
        }
        let Some(kind) = e.tag.get(3..).and_then(|t| t.strip_suffix("Vector")) else { return };
        let define = e.tag.starts_with("def");
        if !(define || e.tag.starts_with("set")) || !["Number", "Switch", "Text", "Light", "BLOB"].contains(&kind) {
            return;
        }
        let (mut values, mut limits) = (Vec::new(), HashMap::new());
        for child in &e.children {
            let key = child.get("name").unwrap_or_default();
            let item = match kind {
                "BLOB" if define => continue,
                "BLOB" => Item::Blob(blob(child)),
                "Number" => {
                    if define {
                        let side = |k: &str| parse_number(&child.get(k).unwrap_or_default());
                        limits.insert(key.clone(), (side("min"), side("max")));
                    }
                    Item::Number(parse_number(&child.text()))
                }
                "Switch" => Item::Switch(child.text() == "On"),
                _ => Item::Text(child.text()),
            };
            values.push((key, item));
        }
        let mut vectors = lock(&self.vectors);
        if define {
            let fresh = Vector { kind: kind.into(), state: "Idle".into(), limits, ..Vector::default() };
            match vectors.get_mut(&device, &name) {
                Some(v) => *v = Vector { revision: v.revision, ..fresh },
                None => vectors.0.push(((device.clone(), name.clone()), fresh)),
            }
        }
        let Some(vector) = vectors.get_mut(&device, &name) else { return };
        if let Some(state) = e.get("state") {
            vector.state = state;
        }
        for (key, item) in values {
            match vector.values.iter_mut().find(|(k, _)| *k == key) {
                Some(old) => old.1 = item,
                None => vector.values.push((key, item)),
            }
        }
        vector.revision += 1;
        self.changed.notify_all();
    }

    // --- envoi

    fn send(&self, xml: &str) -> Result<()> {
        let outcome = {
            let _alone = lock(&self.sending);
            (&self.link).write_all(xml.as_bytes())
        };
        outcome.map_err(|_| {
            self.close();
            Error::user("rig_connection_lost")
        })
    }

    /// Envoie une nouvelle valeur ; rend la révision d'avant, pour attendre la réponse.
    fn set(&self, device: &str, name: &str, values: &[(&str, Item)]) -> Result<u64> {
        let (kind, revision) = match lock(&self.vectors).get(device, name) {
            Some(v) => (v.kind.clone(), v.revision),
            None if self.alive() => return Err(lost(device)),
            None => return Err(Error::user("rig_connection_lost")),
        };
        let items: String = values.iter().map(|(key, value)| {
            let text = match value {
                Item::Switch(v) => if *v { "On" } else { "Off" }.to_string(),
                Item::Number(v) => format!("{v}"), // jamais d'exposant
                Item::Text(t) => escape(t),
                Item::Blob(_) => String::new(),
            };
            format!("<one{kind} name=\"{}\">{text}</one{kind}>", escape(key))
        }).collect();
        self.send(&format!("<new{kind}Vector device=\"{}\" name=\"{}\">{items}</new{kind}Vector>",
                           escape(device), escape(name)))?;
        Ok(revision)
    }

    /// Copie d'une propriété, à lire sans verrou.
    pub fn get(&self, device: Option<&str>, name: &str) -> Option<Vector> {
        lock(&self.vectors).get(device?, name).cloned()
    }

    /// Attend que `ready` rende une valeur ; `None` après `timeout` secondes.
    pub fn wait<T>(&self, mut ready: impl FnMut(&Vectors) -> Result<Option<T>>, timeout: f64, cancel: Option<&Event>)
        -> Result<Option<T>> {
        let start = Instant::now();
        let mut vectors = lock(&self.vectors);
        loop {
            if let Some(cancel) = cancel {
                cancel.check()?;
            }
            if !self.alive() {
                return Err(Error::user("rig_connection_lost"));
            }
            if let Some(result) = ready(&vectors)? {
                return Ok(Some(result));
            }
            let left = timeout - start.elapsed().as_secs_f64();
            if left <= 0.0 {
                return Ok(None);
            }
            vectors = self.pause(vectors, left);
        }
    }

    /// Court : `cancel` ne réveille pas ce verrou.
    fn pause<'a>(&self, vectors: MutexGuard<'a, Vectors>, left: f64) -> MutexGuard<'a, Vectors> {
        let time = Duration::from_secs_f64(left.clamp(0.001, 0.1));
        self.changed.wait_timeout(vectors, time).unwrap_or_else(PoisonError::into_inner).0
    }

    pub fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.link.shutdown(Shutdown::Both);
        self.changed.notify_all();
    }
}

fn lost(device: &str) -> Error {
    Error::with("device_lost", json!({"device": device}))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn blob(e: &xml::Element) -> Option<Blob> {
    let mut data = base64(&e.content)?;
    if e.get("format").is_some_and(|f| f.ends_with(".z")) {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(&data[..]).read_to_end(&mut out).ok()?;
        data = out;
    }
    Some(Blob { at: Instant::now(), data: Arc::new(data) })
}

/// Les caractères étrangers (fins de ligne) sont sautés ; `None` si la fin manque.
fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut group, mut count) = (0u32, 0);
    for c in text {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        group = group << 6 | v as u32;
        count += 1;
        if count == 4 {
            out.extend_from_slice(&group.to_be_bytes()[1..]);
            (group, count) = (0, 0);
        }
    }
    match count {
        0 => {}
        2 => out.push((group >> 4) as u8),
        3 => out.extend_from_slice(&((group >> 2) as u16).to_be_bytes()),
        _ => return None,
    }
    // Un groupe entamé doit être complété par des « = »
    (count == 0 || text.contains(&b'=')).then_some(out)
}

pub struct IndiDriver {
    pub client: Arc<Client>,
    mount: Option<String>,
    camera: Option<String>,
    wheel: Option<String>,
    focuser: Option<String>,
}

fn on(key: &str) -> [(&str, Item); 1] {
    [(key, Item::Switch(true))]
}

fn finite(v: f64) -> Option<f64> {
    Some(v).filter(|v| v.is_finite())
}

impl IndiDriver {
    pub fn open(host: &str, port: u16, location: Option<(f64, f64)>) -> Result<IndiDriver> {
        let client = Client::open(host, port)
            .map_err(|_| Error::with("indi_unreachable", json!({"host": host, "port": port})))?;
        let mut driver = IndiDriver { client, mount: None, camera: None, wheel: None, focuser: None };
        driver.discover()?;
        driver.prepare(location)?;
        Ok(driver)
    }

    // --- branchement

    fn discover(&mut self) -> Result<()> {
        let c = self.client.clone();
        let (start, mut since, mut seen) = (Instant::now(), Instant::now(), None);
        // Le serveur n'annonce jamais « c'est tout » : on attend que la liste se stabilise.
        let mut vectors = lock(&c.vectors);
        while start.elapsed().as_secs_f64() < 5.0 {
            let count = vectors.0.len();
            if seen != Some(count) {
                (seen, since) = (Some(count), Instant::now());
            }
            if !c.alive() || (count > 0 && since.elapsed().as_secs_f64() > 0.6) {
                break;
            }
            vectors = c.pause(vectors, 0.1);
        }
        let mut found: Vec<(String, i64)> = Vec::new(); // appareil, métiers (0 : inconnus)
        for ((device, name), v) in &vectors.0 {
            let bits = match name.as_str() {
                "CONNECTION" => 0,
                "DRIVER_INFO" => match v.item("DRIVER_INTERFACE") {
                    Some(Item::Text(t)) => t.trim().parse().unwrap_or(0),
                    _ => 0,
                },
                _ => continue,
            };
            match found.iter_mut().find(|(d, _)| d == device) {
                Some(old) if name == "DRIVER_INFO" => old.1 = bits,
                Some(_) => {}
                None => found.push((device.clone(), bits)),
            }
        }
        drop(vectors);
        found.retain(|(_, bits)| *bits == 0 || bits & (MOUNT | CAMERA | FOCUSER | WHEEL) != 0);
        if found.is_empty() {
            return Err(Error::user(if c.alive() { "indi_no_device" } else { "rig_connection_lost" }));
        }
        for (device, _) in &found {
            if c.get(Some(device), "CONNECTION").is_some_and(|v| !v.on("CONNECT")) {
                c.set(device, "CONNECTION", &on("CONNECT"))?;
            }
        }
        // Propriété qui prouve qu'un appareil est prêt, même si son métier est inconnu
        let ready_for = |vectors: &Vectors, device: &str, bit: i64| {
            let has = |name| vectors.get(device, name).is_some();
            match bit {
                MOUNT => has(COORD),
                CAMERA => has(EXPOSURE),
                WHEEL => has(SLOT),
                _ => has(FOCUS) || has(FOCUS_BY),
            }
        };
        let settled = |vectors: &Vectors| {
            let done = found.iter().all(|(device, bits)| {
                let Some(v) = vectors.get(device, "CONNECTION").filter(|v| v.state != "Alert") else {
                    return true; // appareil débranché : on fait sans lui
                };
                let expected = [MOUNT, CAMERA, FOCUSER, if bits & CAMERA != 0 { 0 } else { WHEEL }];
                v.on("CONNECT") && expected.iter().all(|b| bits & b == 0 || ready_for(vectors, device, *b))
            });
            Ok(done.then_some(()))
        };
        c.wait(settled, DEVICE_TIMEOUT, None)?;
        if found.iter().any(|(_, bits)| *bits == 0) {
            // Pilote qui ne dit pas son métier : lui laisser le temps de se décrire
            std::thread::sleep(Duration::from_millis(500));
        }
        let vectors = lock(&c.vectors);
        let pick = |bit: i64| {
            // Une caméra annonce parfois une roue qu'elle ne fait que refléter : on préfère
            // l'appareil dont c'est le seul métier.
            found.iter()
                .filter(|(d, _)| ready_for(&vectors, d, bit) && vectors.get(d, "CONNECTION").is_some_and(|v| v.on("CONNECT")))
                .min_by_key(|(_, bits)| (bits & bit == 0, bits.count_ones()))
                .map(|(d, _)| d.clone())
        };
        (self.mount, self.camera, self.wheel, self.focuser) = (pick(MOUNT), pick(CAMERA), pick(WHEEL), pick(FOCUSER));
        if self.mount.is_none() && self.camera.is_none() {
            return Err(Error::user("indi_no_device"));
        }
        drop(vectors);
        self.wait_names()
    }

    /// Une roue annonce d'abord des noms tout faits (« F1 »), puis ceux de ses réglages : les noms
    /// ne sont lus qu'une fois, alors attendre qu'ils ne changent plus.
    fn wait_names(&self) -> Result<()> {
        let Some(wheel) = &self.wheel else { return Ok(()) };
        let (mut seen, mut since) = (None, Instant::now());
        self.client.wait(|vectors| {
            let revision = vectors.get(wheel, "FILTER_NAME").map(|v| v.revision);
            if revision != seen {
                (seen, since) = (revision, Instant::now());
            }
            Ok((since.elapsed().as_secs_f64() > 0.5).then_some(()))
        }, 3.0, None)?;
        Ok(())
    }

    fn prepare(&self, location: Option<(f64, f64)>) -> Result<()> {
        let c = &self.client;
        if let (Some(mount), Some((latitude, longitude))) = (&self.mount, location) {
            // Beaucoup de montures n'ont ni GPS ni horloge : sans cela, elles visent à côté.
            if c.get(Some(mount), "TIME_UTC").is_some() {
                let now = sys::now();
                c.set(mount, "TIME_UTC", &[("OFFSET", Item::Text(format!("{:.2}", sys::utc_offset(now)))),
                                           ("UTC", Item::Text(clock::stamp(now, 0)))])?;
            }
            if let Some(v) = c.get(Some(mount), "GEOGRAPHIC_COORD") {
                let height = finite(v.number("ELEV")).unwrap_or(0.0);
                c.set(mount, "GEOGRAPHIC_COORD", &[("LAT", Item::Number(latitude)),
                                                   ("LONG", Item::Number(longitude.rem_euclid(360.0))),
                                                   ("ELEV", Item::Number(height))])?;
            }
        }
        if let Some(camera) = &self.camera {
            c.send(&format!("<enableBLOB device=\"{}\">Also</enableBLOB>", escape(camera)))?;
            for (name, value) in [("UPLOAD_MODE", "UPLOAD_CLIENT"), ("CCD_TRANSFER_FORMAT", "FORMAT_FITS"),
                                  ("CCD_FRAME_TYPE", "FRAME_LIGHT"), ("CCD_COMPRESSION", "INDI_DISABLED")] {
                let v = c.get(Some(camera), name);
                if v.is_some_and(|v| v.item(value).is_some() && !v.on(value)) {
                    c.set(camera, name, &on(value))?;
                }
            }
        }
        Ok(())
    }

    fn first_slot(&self) -> i64 {
        let slot = self.client.get(self.wheel.as_deref(), SLOT);
        let low = slot.and_then(|v| v.limits.get(SLOT_VALUE).copied()).map_or(1.0, |l| l.0);
        finite(low).map_or(1, |v| v as i64)
    }

    // --- état

    fn position(&self) -> Option<(f64, f64)> {
        let v = self.client.get(self.mount.as_deref(), COORD)?;
        let (ra, dec) = (finite(v.number("RA"))?, finite(v.number("DEC"))?);
        Some(epoch::from_date(ra * 15.0, dec, sys::now()))
    }

    // --- gestes

    fn device(name: &Option<String>) -> Result<&str> {
        name.as_deref().ok_or_else(|| Error::user("rig_not_connected"))
    }

    /// Envoie si l'appareil connaît cette propriété.
    fn try_set(&self, device: &Option<String>, name: &str, values: &[(&str, Item)]) -> Result<()> {
        if let Some(device) = device {
            if self.client.get(Some(device), name).is_some() {
                self.client.set(device, name, values)?;
            }
        }
        Ok(())
    }

    /// Attend la fin d'une commande : réponse reçue, plus « Busy », et résultat atteint.
    fn finish(&self, device: &str, name: &str, revision: u64, timeout: f64, cancel: &Event,
              done: impl Fn(&Vector) -> bool, code: &str) -> Result<()> {
        let ready = |vectors: &Vectors| {
            let v = vectors.get(device, name).filter(|_| vectors.plugged(device)).ok_or_else(|| lost(device))?;
            if v.revision == revision {
                return Ok(None);
            }
            if v.state == "Alert" {
                return Err(Error::user(code));
            }
            Ok((!v.busy() && done(v)).then_some(()))
        };
        match self.client.wait(ready, timeout, Some(cancel)) {
            Err(Error::Cancelled) => {
                // `stop()` a pu passer juste avant notre envoi : on répète l'arrêt.
                self.abort()?;
                Err(Error::Cancelled)
            }
            Ok(None) => {
                self.abort()?;
                Err(Error::user(code))
            }
            other => other.map(|_| ()),
        }
    }

    fn approach(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        let (c, mount) = (&self.client, Self::device(&self.mount)?);
        cancel.check()?;
        self.try_set(&self.mount, "ON_COORD_SET", &on("TRACK"))?;
        let (now_ra, now_dec) = epoch::to_date(ra, dec, sys::now());
        let revision = c.set(mount, COORD, &[("RA", Item::Number(now_ra / 15.0)), ("DEC", Item::Number(now_dec))])?;
        // La position est diffusée sans cesse : seule l'arrivée fait foi
        let arrived = |v: &Vector| sky::separation(v.number("RA") * 15.0, v.number("DEC"), now_ra, now_dec) < 0.5;
        self.finish(mount, COORD, revision, SLEW_TIMEOUT, cancel, arrived, "slew_failed")?;
        let track = c.get(Some(mount), TRACK);
        if track.is_some_and(|t| !t.on("TRACK_ON")) && !cancel.is_set() {
            c.set(mount, TRACK, &on("TRACK_ON"))?;
        }
        if cancel.is_set() {
            self.abort()?;
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    fn set_park(&self, switch: &str, cancel: &Event) -> Result<()> {
        let mount = Self::device(&self.mount)?;
        match self.client.get(Some(mount), PARK) {
            None => return Err(Error::user("park_unsupported")),
            Some(v) if v.on(switch) => return Ok(()),
            Some(_) => {}
        }
        let revision = self.client.set(mount, PARK, &on(switch))?;
        self.finish(mount, PARK, revision, SLEW_TIMEOUT, cancel, |v| v.on(switch), "park_failed")
    }

    fn decode(&self, blob: &[u8]) -> Result<Frame> {
        let (header, mut frame) = save::read(blob).map_err(|e| {
            note!("image de la caméra illisible : {e}");
            Error::user("exposure_failed")
        })?;
        frame.header = kept(&header);
        let mut fill = |key: &str, value: Option<Card>| {
            if let Some(value) = value.filter(|_| frame.get(key).is_none()) {
                frame.set(key, value);
            }
        };
        fill("INSTRUME", self.camera.clone().map(Card::Text));
        fill("TELESCOP", self.mount.clone().map(Card::Text));
        let number = |name: &str, key: &str| finite(self.client.get(self.camera.as_deref(), name)?.number(key));
        fill("CCD-TEMP", number(TEMPERATURE, "CCD_TEMPERATURE_VALUE").map(|t| round(t, 2).into()));
        fill("GAIN", number("CCD_GAIN", "GAIN").map(Card::Real));
        Ok(frame)
    }
}

fn kept(header: &Header) -> Vec<(String, Card)> {
    KEEP.iter().filter_map(|k| Some((k.to_string(), header.get(k)?.clone()))).collect()
}

impl Drop for IndiDriver {
    fn drop(&mut self) {
        self.client.close();
    }
}

impl Driver for IndiDriver {
    fn name(&self) -> &'static str {
        "indi"
    }

    fn alive(&self) -> bool {
        self.client.alive()
    }

    fn names(&self) -> Names {
        Names { mount: self.mount.clone(), camera: self.camera.clone(), wheel: self.wheel.clone(),
                focuser: self.focuser.clone() }
    }

    fn filters(&self) -> Vec<String> {
        let wheel = self.wheel.as_deref();
        let Some(slot) = self.client.get(wheel, SLOT) else { return Vec::new() };
        let labels: Vec<String> = self.client.get(wheel, "FILTER_NAME").into_iter().flat_map(|v| v.values)
            .map(|(_, item)| if let Item::Text(t) = item { t } else { String::new() }).collect();
        if !labels.is_empty() {
            return labels;
        }
        let (low, high) = slot.limits.get(SLOT_VALUE).copied().unwrap_or((1.0, 0.0));
        let count = finite(high - low).map_or(0, |n| (n as i64 + 1).clamp(0, 100));
        vec![String::new(); count as usize]
    }

    fn status(&self) -> State {
        let c = &self.client;
        let mut out = State::default();
        let mount = self.mount.as_deref();
        if let Some((ra, dec)) = self.position() {
            let (coord, park, track) = (c.get(mount, COORD), c.get(mount, PARK), c.get(mount, TRACK));
            let slewing = coord.is_some_and(|v| v.busy()) || park.as_ref().is_some_and(|v| v.busy());
            out.mount = Some(Mount {
                ra,
                dec,
                slewing,
                // Sans cette propriété, on ne sait pas : la plupart suivent après un pointage
                tracking: track.map_or(!slewing, |t| t.on("TRACK_ON")),
                parked: park.is_some_and(|v| v.on("PARK")) && !slewing,
            });
        }
        if let Some(camera) = &self.camera {
            let (info, temp) = (c.get(Some(camera), "CCD_INFO"), c.get(Some(camera), TEMPERATURE));
            let size = |key: &str| finite(info.as_ref()?.number(key)).map(|v| v as i64);
            out.camera = Some(Camera {
                width: size("CCD_MAX_X"),
                height: size("CCD_MAX_Y"),
                temperature: temp.and_then(|t| finite(t.number("CCD_TEMPERATURE_VALUE"))).map(|t| round(t, 1)),
            });
        }
        if let Some(v) = c.get(self.wheel.as_deref(), SLOT).filter(|v| !v.busy()) {
            out.filter = finite(v.number(SLOT_VALUE)).map(|s| s as i64 - self.first_slot());
        }
        if let Some(focuser) = &self.focuser {
            let v = c.get(Some(focuser), FOCUS);
            let top = c.get(Some(focuser), "FOCUS_MAX").and_then(|t| finite(t.number("FOCUS_MAX_VALUE")));
            let high = v.as_ref().and_then(|v| top.or_else(|| Some(v.limits.get(FOCUS_VALUE)?.1)));
            out.focuser = Some(Focuser {
                position: v.as_ref().and_then(|v| finite(v.number(FOCUS_VALUE))).map(|p| p.round_ties_even() as i64),
                max: high.and_then(finite).filter(|h| *h > 0.0).map(|h| h.round_ties_even() as i64),
                moving: v.or_else(|| c.get(Some(focuser), FOCUS_BY)).is_some_and(|v| v.busy()),
            });
        }
        out
    }

    fn exposure_limits(&self) -> (f64, f64) {
        let v = self.client.get(self.camera.as_deref(), EXPOSURE);
        match v.and_then(|v| v.limits.get("CCD_EXPOSURE_VALUE").copied()) {
            Some((low, high)) if low.is_finite() && high.is_finite() && high > low => (low.max(0.001), high.min(3600.0)),
            _ => EXPOSURE_LIMITS,
        }
    }

    fn abort(&self) -> Result<()> {
        if !self.alive() {
            return Ok(());
        }
        self.try_set(&self.mount, "TELESCOPE_ABORT_MOTION", &on("ABORT"))?;
        self.try_set(&self.camera, "CCD_ABORT_EXPOSURE", &on("ABORT"))?;
        self.try_set(&self.focuser, "FOCUS_ABORT_MOTION", &on("ABORT"))?;
        self.stop_tracking()
    }

    fn stop_mount(&self) -> Result<()> {
        if self.alive() {
            self.try_set(&self.mount, "TELESCOPE_ABORT_MOTION", &on("ABORT"))?;
        }
        self.stop_tracking()
    }

    fn still(&self) -> Option<bool> {
        // Le serveur annonce lui-même chaque changement : ces valeurs viennent toujours de lui
        let get = |name| self.client.get(self.mount.as_deref(), name);
        let busy = [COORD, PARK].into_iter().any(|n| get(n).is_some_and(|v| v.busy()));
        self.alive().then(|| !busy && !get(TRACK).is_some_and(|v| v.on("TRACK_ON")))
    }

    fn stop_tracking(&self) -> Result<()> {
        if self.alive() { self.try_set(&self.mount, TRACK, &on("TRACK_OFF")) } else { Ok(()) }
    }

    fn slew(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        self.approach(ra, dec, cancel)?;
        // Le suivi était peut-être coupé pendant le trajet : le ciel a tourné entre-temps.
        // Une seconde approche, très courte, rattrape l'écart.
        match self.position() {
            Some(p) if sky::separation(p.0, p.1, ra, dec) > 0.01 => self.approach(ra, dec, cancel),
            _ => Ok(()),
        }
    }

    fn park(&self, cancel: &Event) -> Result<()> {
        self.set_park("PARK", cancel)
    }

    fn unpark(&self, cancel: &Event) -> Result<()> {
        self.set_park("UNPARK", cancel)
    }

    fn move_focus(&self, position: i64, cancel: &Event) -> Result<()> {
        let (c, focuser) = (&self.client, Self::device(&self.focuser)?);
        let goal = position as f64;
        if c.get(Some(focuser), FOCUS).is_some() {
            let revision = c.set(focuser, FOCUS, &[(FOCUS_VALUE, Item::Number(goal))])?;
            let there = |v: &Vector| (v.number(FOCUS_VALUE) - goal).abs() <= 2.0;
            return self.finish(focuser, FOCUS, revision, FOCUS_TIMEOUT, cancel, there, "focus_failed");
        }
        // Moteur sans position connue : `position` est alors un déplacement
        let way = if position > 0 { "FOCUS_OUTWARD" } else { "FOCUS_INWARD" };
        self.try_set(&self.focuser, "FOCUS_MOTION", &on(way))?;
        let revision = c.set(focuser, FOCUS_BY, &[("FOCUS_RELATIVE_POSITION", Item::Number(goal.abs()))])?;
        self.finish(focuser, FOCUS_BY, revision, FOCUS_TIMEOUT, cancel, |_| true, "focus_failed")
    }

    fn select_filter(&self, index: usize, cancel: &Event) -> Result<()> {
        let (c, wheel) = (&self.client, Self::device(&self.wheel)?);
        let slot = (index as i64 + self.first_slot()) as f64;
        if c.get(Some(wheel), SLOT).is_some_and(|v| !v.busy() && v.number(SLOT_VALUE) == slot) {
            return Ok(());
        }
        let revision = c.set(wheel, SLOT, &[(SLOT_VALUE, Item::Number(slot))])?;
        self.finish(wheel, SLOT, revision, WHEEL_TIMEOUT, cancel, |v| v.number(SLOT_VALUE) == slot, "filter_failed")
    }

    fn expose(&self, seconds: f64, cancel: &Event) -> Result<Frame> {
        let (c, camera) = (&self.client, Self::device(&self.camera)?);
        // Une pose interrompue peut encore être en train de se terminer
        let free = |vectors: &Vectors| Ok((!vectors.get(camera, EXPOSURE).is_some_and(Vector::busy)).then_some(()));
        c.wait(free, 5.0, Some(cancel))?;
        let began = Instant::now();
        let revision = c.set(camera, EXPOSURE, &[("CCD_EXPOSURE_VALUE", Item::Number(seconds))])?;
        let ready = |vectors: &Vectors| {
            let v = vectors.get(camera, EXPOSURE).filter(|_| vectors.plugged(camera)).ok_or_else(|| lost(camera))?;
            if v.state == "Alert" && v.revision != revision {
                return Err(Error::user("exposure_failed"));
            }
            // Une image arrivée trop tôt est celle d'une pose précédente interrompue
            let image = ["CCD1", "CCD"].iter().find_map(|name| vectors.get(camera, name)).and_then(|v| {
                v.values.iter().find_map(|(_, item)| if let Item::Blob(b) = item { b.clone() } else { None })
            });
            Ok(image.filter(|b| b.at.saturating_duration_since(began).as_secs_f64() >= 0.9 * seconds && b.at >= began))
        };
        let image = match c.wait(ready, seconds + DOWNLOAD_TIMEOUT, Some(cancel)) {
            Err(Error::Cancelled) => {
                self.abort()?;
                return Err(Error::Cancelled);
            }
            other => other?,
        };
        let Some(image) = image else {
            self.try_set(&self.camera, "CCD_ABORT_EXPOSURE", &on("ABORT"))?;
            return Err(Error::user("exposure_failed"));
        };
        // Libère l'image : un gros capteur donne plus de 100 Mo
        for name in ["CCD1", "CCD"] {
            if let Some(v) = lock(&c.vectors).get_mut(camera, name) {
                v.values.clear();
            }
        }
        self.decode(&image.data)
    }

    fn close(&self) {
        self.client.close();
    }
}
