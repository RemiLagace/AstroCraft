//! Petit faux serveur Alpaca, fidèle à la référence officielle : le jumeau de celui de
//! `tests/test_alpaca.py`.

use crate::base::lock;
use crate::{clock, sys};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const WIDTH: usize = 60;
pub const HEIGHT: usize = 40;

/// Un télescope intelligent : monture, caméra couleur, roue et mise au point facultatives.
pub struct Scope {
    pub kinds: Vec<&'static str>,
    pub calls: Vec<String>,
    pub connected: HashSet<String>,
    pub bytes: bool,
    pub element: i32,
    pub absent: HashSet<&'static str>, // membres facultatifs non fournis
    pub system: i64,
    pub alignment: i64,
    pub ra: f64, // heures
    pub dec: f64,
    pub goal: Option<(f64, f64, Instant)>,
    pub slew_time: f64,
    pub tracking: bool,
    pub parked: bool,
    pub error: Option<(&'static str, i64)>,
    pub sensor: i64,
    pub wheel: i64,
    pub names: Vec<&'static str>,
    pub focus: i64,
    pub focusing: bool,
    pub exposure: Option<Instant>,
    pub gain: i64,
    pub label: &'static str,
    pub server_name: &'static str,
    pub chunked: bool,
    pub slow: bool,     // répond « suivi en marche » en retard
    pub reading: usize, // combien de fois
    pub lost: usize,    // ordres à la monture perdus en route
    pub mute: bool,     // monture muette
}

impl Default for Scope {
    fn default() -> Scope {
        Scope {
            kinds: vec!["Telescope", "Camera", "FilterWheel", "Focuser"],
            calls: Vec::new(),
            connected: HashSet::new(),
            bytes: true,
            element: 8,
            absent: HashSet::from(["gains", "gain"]),
            system: 1,
            alignment: 0,
            ra: 0.0,
            dec: 80.0,
            goal: None,
            slew_time: 0.1,
            tracking: false,
            parked: false,
            error: None,
            sensor: 2,
            wheel: 0,
            names: vec!["L", "Ha"],
            focus: 1000,
            focusing: false,
            exposure: None,
            gain: 0,
            label: "Faux",
            server_name: "Faux Seestar",
            chunked: false,
            slow: false,
            reading: 0,
            lost: 0,
            mute: false,
        }
    }
}

/// Valeur d'un pixel : toute erreur d'axe se voit.
pub fn pixel(x: usize, y: usize) -> i32 {
    (1000 * x + y) as i32
}

enum No {
    Refusal(i64),
    Unknown,
}

impl Scope {
    pub fn count(&self, member: &str) -> usize {
        self.calls.iter().filter(|c| *c == member).count()
    }

    pub fn called(&self, member: &str) -> bool {
        self.count(member) > 0
    }

    fn get(&mut self, kind: &str, member: &str) -> Result<Value, No> {
        if self.absent.contains(member) {
            return Err(No::Refusal(0x400));
        }
        match member {
            "connected" => return Ok(json!(self.connected.contains(kind))),
            "interfaceversion" => return Ok(json!(3)),
            _ if !self.connected.contains(kind) => return Err(No::Refusal(0x407)),
            _ => {}
        }
        if let Some((_, number)) = self.error.filter(|e| e.0 == member) {
            return Err(No::Refusal(number));
        }
        if let Some((ra, dec, _)) = self.goal.filter(|g| Instant::now() >= g.2) {
            (self.ra, self.dec, self.goal) = (ra, dec, None);
        }
        let ready = self.exposure.is_some_and(|e| Instant::now() >= e);
        Ok(match (kind, member) {
            ("telescope", "rightascension") => json!(self.ra),
            ("telescope", "declination") => json!(self.dec),
            ("telescope", "slewing") => json!(self.goal.is_some()),
            ("telescope", "tracking") => json!(self.tracking),
            ("telescope", "atpark") => json!(self.parked),
            ("telescope", "canpark" | "canslewasync") => json!(true),
            ("telescope", "equatorialsystem") => json!(self.system),
            ("telescope", "focallength") => json!(0.25),
            ("telescope", "alignmentmode") => json!(self.alignment),
            ("telescope", "sitelatitude" | "sitelongitude") => json!(0.0),
            ("telescope", "utcdate") => json!(clock::stamp(sys::now(), 0) + ".1234567Z"),
            ("camera", "cameraxsize" | "numx") => json!(WIDTH),
            ("camera", "cameraysize" | "numy") => json!(HEIGHT),
            ("camera", "binx" | "biny" | "bayeroffsetx") => json!(1),
            ("camera", "startx" | "starty" | "bayeroffsety") => json!(0),
            ("camera", "exposuremin") => json!(0.001),
            ("camera", "exposuremax") => json!(600),
            ("camera", "maxadu") => json!(65535),
            ("camera", "sensortype") => json!(self.sensor),
            ("camera", "ccdtemperature") => json!(12.34),
            ("camera", "gain") => json!(self.gain),
            ("camera", "gains") => json!([]),
            ("camera", "pixelsizex" | "pixelsizey") => json!(2.9),
            ("camera", "camerastate") => json!(if self.exposure.is_some() && !ready { 2 } else { 0 }),
            ("camera", "imageready") => json!(ready),
            ("camera", "lastexposurestarttime") => json!(clock::stamp(sys::now(), 0) + ".5"),
            ("filterwheel", "names") => json!(self.names),
            ("filterwheel", "position") => json!(self.wheel),
            ("focuser", "absolute") => json!(true),
            ("focuser", "maxstep") => json!(5000),
            ("focuser", "maxincrement") => json!(300),
            ("focuser", "position") => json!(self.focus),
            ("focuser", "ismoving") => json!(self.focusing),
            _ => return Err(No::Unknown),
        })
    }

    fn put(&mut self, kind: &str, member: &str, p: &HashMap<String, String>) -> Result<(), No> {
        let number = |k: &str| p[k].parse::<f64>().unwrap();
        match member {
            "connected" if p["Connected"] == "True" => {
                self.connected.insert(kind.into());
            }
            "connected" => {
                self.connected.remove(kind);
            }
            "tracking" => self.tracking = p["Tracking"] == "True",
            "slewtocoordinatesasync" => {
                if self.parked {
                    return Err(No::Refusal(0x408));
                }
                if !self.tracking {
                    return Err(No::Refusal(0x40B));
                }
                let arrival = Instant::now() + Duration::from_secs_f64(self.slew_time);
                self.goal = Some((number("RightAscension"), number("Declination"), arrival));
            }
            // L'arrêt rétablit le suivi : cas permis par la norme
            "abortslew" => (self.goal, self.tracking) = (None, true),
            "park" | "unpark" => (self.parked, self.tracking) = (member == "park", false),
            "sitelatitude" | "sitelongitude" | "utcdate" => return Err(No::Refusal(0x400)),
            "startexposure" => {
                assert_eq!(p["Light"], "True");
                self.exposure = Some(Instant::now() + Duration::from_secs_f64(number("Duration")));
            }
            "abortexposure" => self.exposure = None,
            "gain" => self.gain = number("Gain") as i64,
            "position" => self.wheel = number("Position") as i64,
            "move" => {
                assert!((number("Position") as i64 - self.focus).abs() <= 300);
                self.focus = number("Position") as i64;
            }
            "halt" => {
                if !self.focusing {
                    self.focus = 5000; // vu sur un vrai Seestar S50 Pro
                }
                self.focusing = false;
            }
            _ => return Err(No::Unknown),
        }
        Ok(())
    }

    pub fn image_bytes(&self) -> Vec<u8> {
        let words = |list: &[i32]| list.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        if let Some((_, number)) = self.error.filter(|e| e.0 == "imagearray") {
            return [words(&[1, number as i32, 7, 1, 44, 0, 0, 0, 0, 0, 0]), b"refus".to_vec()].concat();
        }
        let mut out = words(&[1, 0, 7, 1, 48, 2, self.element, 2, WIDTH as i32, HEIGHT as i32, 0, 0]);
        for x in 0..WIDTH {
            for y in 0..HEIGHT {
                match self.element {
                    8 => out.extend((pixel(x, y) as u16).to_le_bytes()),
                    3 => out.extend((pixel(x, y) as f64).to_le_bytes()),
                    _ => out.extend(pixel(x, y).to_le_bytes()),
                }
            }
        }
        out
    }

    pub fn image_json() -> Value {
        json!((0..WIDTH).map(|x| (0..HEIGHT).map(|y| pixel(x, y)).collect::<Vec<_>>()).collect::<Vec<_>>())
    }
}

pub struct Server {
    scope: Arc<Mutex<Scope>>,
    pub port: u16,
    over: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(scope: Scope) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (scope, over) = (Arc::new(Mutex::new(scope)), Arc::new(AtomicBool::new(false)));
        let (mine, stop) = (scope.clone(), over.clone());
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((link, _)) => {
                        link.set_nonblocking(false).unwrap();
                        let scope = mine.clone();
                        std::thread::spawn(move || answer(link, &scope));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(1)),
                }
            }
        });
        Server { scope, port, over, thread: Some(thread) }
    }

    pub fn scope(&self) -> MutexGuard<'_, Scope> {
        lock(&self.scope)
    }
}

impl Drop for Server {
    /// Le serveur s'arrête : toute connexion est ensuite refusée.
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        let _ = self.thread.take().unwrap().join();
    }
}

fn fields(text: &str) -> HashMap<String, String> {
    let plain = |t: &str| {
        let t = t.replace('+', " ").replace("%3A", ":");
        assert!(!t.contains('%'), "{t}");
        t
    };
    text.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (plain(k), plain(v))).collect()
}

fn answer(link: TcpStream, scope: &Mutex<Scope>) {
    let mut from = BufReader::new(link.try_clone().unwrap());
    let mut first = String::new();
    if from.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut head = HashMap::new();
    loop {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        let Some((k, v)) = line.trim().split_once(": ") else { break };
        head.insert(k.to_lowercase(), v.to_string());
    }
    let mut words = first.split_whitespace();
    let (method, url) = (words.next().unwrap(), words.next().unwrap());
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let mut body = vec![0; head.get("content-length").map_or(0, |n| n.parse().unwrap())];
    from.read_exact(&mut body).unwrap();
    let p = fields(if method == "PUT" { std::str::from_utf8(&body).unwrap() } else { query });
    let transaction: u32 = p["ClientTransactionID"].parse().unwrap();
    assert!(p["ClientID"].parse::<u32>().unwrap() > 0 && transaction > 0);

    let mut out = json!({"ClientTransactionID": transaction, "ServerTransactionID": 1, "ErrorNumber": 0, "ErrorMessage": ""});
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut scope = lock(scope);
    let order = method == "PUT" && scope.lost > 0;
    if path.contains("/telescope/") && (scope.mute || order) {
        scope.lost -= !scope.mute as usize;
        return; // Wi-Fi coupé : ni effet, ni réponse
    }
    let late = scope.slow && scope.tracking && method == "GET" && path.ends_with("/tracking");
    scope.reading += late as usize;
    let result = match parts[..] {
        ["management", "v1", "configureddevices"] => Ok(json!(scope.kinds.iter().map(|k| json!({
            "DeviceName": format!("{} {k}", scope.label), "DeviceType": k, "DeviceNumber": 0,
            "UniqueID": format!("id-{k}")})).collect::<Vec<_>>())),
        ["management", "v1", "description"] => Ok(json!({"ServerName": scope.server_name})),
        ["api", "v1", kind, "0", member] if method == "PUT" => {
            scope.calls.push(member.into());
            scope.put(kind, member, &p).map(|()| Value::Null)
        }
        ["api", "v1", _, "0", "imagearray"] => {
            if scope.bytes && head["accept"].contains("imagebytes") {
                return send(link, "200 OK", "application/imagebytes", &scope.image_bytes(), scope.chunked);
            }
            Ok(Scope::image_json())
        }
        ["api", "v1", kind, "0", member] => scope.get(kind, member),
        _ => Err(No::Unknown),
    };
    match result {
        Ok(value) => out["Value"] = value,
        Err(No::Refusal(number)) => {
            out["ErrorNumber"] = json!(number);
            out["ErrorMessage"] = json!("refus");
        }
        Err(No::Unknown) => return send(link, "400 Bad Request", "text/plain", b"inconnu", false),
    }
    let chunked = scope.chunked;
    drop(scope);
    if late {
        std::thread::sleep(Duration::from_millis(400));
    }
    send(link, "200 OK", "application/json", out.to_string().as_bytes(), chunked);
}

fn send(mut link: TcpStream, status: &str, kind: &str, body: &[u8], chunked: bool) {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n").into_bytes();
    if chunked {
        out.extend(b"Transfer-Encoding: chunked\r\n\r\n");
        for part in body.chunks(100) {
            out.extend(format!("{:x}\r\n", part.len()).as_bytes());
            out.extend(part);
            out.extend(b"\r\n");
        }
        out.extend(b"0\r\n\r\n");
    } else {
        out.extend(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
        out.extend(body);
    }
    let _ = link.write_all(&out);
}
