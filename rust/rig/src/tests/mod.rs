//! Essais sans matériel : faux serveurs sur 127.0.0.1 seulement, jamais le vrai réseau.

mod alpaca;
mod files;
mod indi;
mod rig;
mod scope;

use crate::base::{lock, Mount};
use crate::manager::{RigManager, World};
use crate::simulator::Simulator;
use crate::{sky, sys};
use astrocraft_core::{Error, Plane, Result};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TARGET: &str = "Sh2-124";
pub const RA: f64 = 324.867;
pub const DEC: f64 = 50.703;

/// Lieu d'où la cible est haute, à `hours` heures du méridien.
pub fn place(hours: f64) -> Value {
    let lon = (RA + hours * 15.0 - sky::sidereal(sys::now(), 0.0) + 180.0).rem_euclid(360.0) - 180.0;
    json!({"latitude": DEC, "longitude": lon, "indi_host": null, "indi_port": null})
}

pub struct Rig {
    pub rig: RigManager,
    pub settings: Arc<Mutex<Value>>,
    /// Avance de l'horloge, en secondes
    pub ahead: Arc<AtomicU64>,
}

impl std::ops::Deref for Rig {
    type Target = RigManager;
    fn deref(&self) -> &RigManager {
        &self.rig
    }
}

/// Le Soleil est mis de côté : les essais tournent à toute heure.
pub fn night() -> World {
    World { sun_altitude: Box::new(|_, _, _| -40.0), simulator: Box::new(|| Arc::new(Simulator::new(6000.0))), ..World::default() }
}

fn measure(a: &Plane) -> Value {
    json!({"hfd": 2.5, "stars": a.width, "round": 1.0})
}

impl Rig {
    pub fn new(world: World) -> Rig {
        let settings = Arc::new(Mutex::new(place(-2.0)));
        let ahead = Arc::new(AtomicU64::new(0));
        let (mine, late) = (settings.clone(), ahead.clone());
        let clock = Box::new(move || sys::now() + late.load(Ordering::SeqCst) as f64);
        let rig = RigManager::within(move || lock(&mine).clone(), measure, World { clock, ..world });
        Rig { rig, settings, ahead }
    }

    pub fn simulator(world: World) -> Rig {
        let rig = Rig::new(world);
        rig.connect("simulator", None, None).unwrap();
        rig
    }

    pub fn place(&self, hours: f64) {
        *lock(&self.settings) = place(hours);
    }

    pub fn wait(&self, seconds: f64, test: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let s = self.status();
            if test(&s) {
                return s;
            }
            assert!(start.elapsed().as_secs_f64() < seconds, "délai dépassé : {s}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn idle(&self) -> Value {
        self.wait(15.0, |s| s["activity"].is_null())
    }

    pub fn mount(&self) -> Mount {
        self.driver().unwrap().status().mount.unwrap()
    }
}

pub fn eventually(seconds: f64, test: impl Fn() -> bool) {
    let start = Instant::now();
    while !test() {
        assert!(start.elapsed().as_secs_f64() < seconds, "délai dépassé");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn pause(seconds: f64) {
    std::thread::sleep(Duration::from_secs_f64(seconds));
}

/// Code de l'erreur attendue.
pub fn code<T: std::fmt::Debug>(outcome: Result<T>) -> String {
    match outcome {
        Err(Error::User(e)) => e.code,
        other => panic!("erreur attendue : {other:?}"),
    }
}

/// Dossier à part, effacé à la fin.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("astrocraft-rig-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    /// Tous les fichiers, à toute profondeur.
    pub fn files(&self) -> Vec<PathBuf> {
        let (mut todo, mut out) = (vec![self.0.clone()], Vec::new());
        while let Some(folder) = todo.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() { todo.push(path) } else { out.push(path) }
            }
        }
        out.sort();
        out
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Aucune trace du lieu ni de l'observateur dans l'en-tête.
pub fn has_no_place(header: &astrocraft_core::fits::Header) -> bool {
    !header.cards.iter().any(|(k, _)| ["LAT", "LONG", "OBSERVER", "SITE"].iter().any(|w| k.contains(w)))
}

#[test]
fn date_du_jour() {
    let today = crate::today();
    assert!(crate::clock::is_iso(&today) && today.len() == 10, "{today}");
    // Le même jour, à la veille ou au lendemain près selon le fuseau
    let day = crate::clock::parse_utc(&format!("{today}T12:00:00")).unwrap();
    assert!((day - sys::now()).abs() < 36.0 * 3600.0);
}
