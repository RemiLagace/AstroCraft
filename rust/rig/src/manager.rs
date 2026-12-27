//! Chef d'orchestre du télescope : sécurité, pointage, photos d'essai et séances.
//!
//! L'interface n'appelle que `RigManager`. Aucune méthode ne bloque longtemps : pointages, poses et
//! séances tournent dans un fil à part, une seule opération à la fois. Toutes les règles de
//! sécurité sont ici, valables pour tous les pilotes.

use crate::alpaca::{self, AlpacaDriver};
use crate::base::{code, lock, round, Driver, Event, Frame};
use crate::indi::IndiDriver;
use crate::names::{canonical_filter, opaque, safe};
use crate::simulator::Simulator;
use crate::{clock, note, save, sky, sys};
use astrocraft_core::fits::Card;
use astrocraft_core::{cv, pictures, Error, Plane, Result, UserError};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SUN_LIMIT: f64 = 20.0; // degrés : en deçà, le Soleil peut détruire la caméra et blesser un œil
const MERIDIAN_LIMIT: f64 = 0.25; // heures après le méridien : au-delà, le tube peut toucher le trépied
const EXPOSURE: (f64, f64) = (0.001, 3600.0);
const COUNT: (i64, i64) = (1, 5000); // 4 heures de poses de 10 s : 1440
const RETRIES: usize = 2; // poses ratées de suite tolérées : une nuit ne s'arrête pas pour un raté
const PREVIEW: usize = 1600; // largeur maximale de l'aperçu
const WATCH: f64 = 5.0; // secondes entre deux regards du chien de garde
/// Ordre d'arrêt, en secondes : entre deux vérifications, avant d'avertir, avant d'abandonner
const INSIST: [f64; 3] = [1.0, 5.0, 30.0];
const MOVES: [&str; 4] = ["slew", "park", "unpark", "session"]; // font bouger la monture

/// Ciel, horloge et matériel vus par le gestionnaire. Les essais les remplacent ; hors de ce
/// module, rien ne permet de contourner une protection.
pub(crate) struct World {
    pub clock: Box<dyn Fn() -> f64 + Send + Sync>,
    #[allow(clippy::type_complexity)]
    pub altaz: Box<dyn Fn(f64, f64, f64, f64, f64) -> (f64, f64) + Send + Sync>,
    pub sun_altitude: Box<dyn Fn(f64, f64, f64) -> f64 + Send + Sync>,
    pub sun_separation: Box<dyn Fn(f64, f64, f64) -> f64 + Send + Sync>,
    pub sun_on_path: Box<dyn Fn(f64, f64, f64, f64, f64) -> f64 + Send + Sync>,
    pub simulator: Box<dyn Fn() -> Arc<dyn Driver> + Send + Sync>,
    pub discovery_port: u16,
    pub watch: f64,
    pub insist: [f64; 3],
}

impl Default for World {
    fn default() -> World {
        World {
            clock: Box::new(sys::now),
            altaz: Box::new(sky::altaz),
            sun_altitude: Box::new(sky::sun_altitude),
            sun_separation: Box::new(sky::sun_separation),
            sun_on_path: Box::new(sky::sun_on_path),
            simulator: Box::new(|| Arc::new(Simulator::new(60.0))),
            discovery_port: alpaca::DISCOVERY_PORT,
            watch: WATCH,
            insist: INSIST,
        }
    }
}

struct Activity {
    kind: &'static str, // slew | park | unpark | focus | shot | session | watchdog
    cancel: Event,
    finish: Event, // séance : s'arrêter après la pose en cours
    over: Event,
}

/// Un ordre d'arrêt qu'on répète jusqu'à ce que la monture le confirme.
#[derive(Default)]
struct Stopping {
    cancel: Event,
    sure: Event, // la monture a dit qu'elle ne bouge plus
    over: Event,
}

struct Step {
    filter: Option<String>,
    exposure: f64,
    count: i64,
    done: i64,
}

struct Session {
    state: &'static str,
    target: Option<String>,
    plan: Vec<Step>,
    frames: i64,
    last: Value,
    error: Value,
}

impl Session {
    fn as_value(&self) -> Value {
        let left: f64 = self.plan.iter().map(|s| s.exposure * (s.count - s.done) as f64).sum();
        let plan: Vec<Value> = self.plan.iter()
            .map(|s| json!({"filter": s.filter, "exposure": s.exposure, "count": s.count, "done": s.done})).collect();
        json!({"state": self.state, "target": self.target, "plan": plan, "frames": self.frames,
               "remaining": round(left, 3), "last": self.last, "error": self.error})
    }
}

/// Position J2000 et instant où la monture y était.
type Pointed = (f64, f64, f64);

#[derive(Default)]
struct Desk {
    driver: Option<Arc<dyn Driver>>,
    connecting: bool,
    activity: Option<Arc<Activity>>,
    stopping: Option<Arc<Stopping>>,
    error: Value,
    session: Option<Session>,
    exposing: Option<(Instant, f64)>, // début, durée réelle
    pointed: Option<Pointed>, // dernier pointage réussi
    watched: Option<Pointed>, // idem, ou position constatée par le chien de garde
    filters: Vec<String>,
    measure: Value, // {hfd, stars} de la dernière image
    shot: u64,
    last: Option<Arc<Frame>>,
    jpeg: Option<(u64, Arc<Vec<u8>>)>,
}

type Work = Box<dyn FnOnce(&Arc<Inner>, &dyn Driver, &Activity) -> Result<()> + Send>;

pub(crate) struct Inner {
    settings: Box<dyn Fn() -> Value + Send + Sync>,
    measure: Box<dyn Fn(&Plane) -> Value + Send + Sync>,
    world: World,
    desk: Mutex<Desk>, // jamais tenu pendant une opération longue
}

/// Où et quoi photographier : ce que la séance garde d'une pose à l'autre.
struct Plan {
    captures: PathBuf,
    name: String,
    position: Option<(f64, f64)>,
    indexes: Vec<Option<usize>>,
}

pub struct RigManager {
    inner: Arc<Inner>,
}

impl RigManager {
    /// Le dernier arrêt demandé a fini d'être confirmé.
    #[cfg(test)]
    pub fn stop_confirmed(&self) -> bool {
        lock(&self.inner.desk).stopping.as_ref().is_some_and(|s| s.over.is_set())
    }

    /// `settings` rend les réglages (`latitude`, `longitude`, `indi_host`, `indi_port`) ; `measure`
    /// mesure les étoiles d'une image entre 0 et 1 et rend au moins `{hfd, stars}`.
    pub fn new(settings: impl Fn() -> Value + Send + Sync + 'static,
               measure: impl Fn(&Plane) -> Value + Send + Sync + 'static) -> RigManager {
        RigManager::within(settings, measure, World::default())
    }

    pub(crate) fn within(settings: impl Fn() -> Value + Send + Sync + 'static,
                         measure: impl Fn(&Plane) -> Value + Send + Sync + 'static, world: World) -> RigManager {
        let inner = Inner { settings: Box::new(settings), measure: Box::new(measure), world, desk: Mutex::default() };
        RigManager { inner: Arc::new(inner) }
    }

    // --- état

    pub fn status(&self) -> Value {
        self.inner.status()
    }

    /// Catalogue, meilleures cibles d'abord ; hauteurs nulles si le lieu n'est pas réglé.
    pub fn targets(&self) -> Vec<Value> {
        let (latitude, longitude) = self.inner.location().unzip();
        sky::targets(latitude, longitude, (self.inner.world.clock)())
    }

    // --- branchement

    /// `driver` : simulator, indi ou alpaca.
    pub fn connect(&self, driver: &str, host: Option<&str>, port: Option<i64>) -> Result<Value> {
        if !["simulator", "indi", "alpaca"].contains(&driver) {
            return Err(Error::user("unknown_driver"));
        }
        {
            let mut desk = lock(&self.inner.desk);
            if desk.connecting {
                return Err(Error::user("rig_busy"));
            }
            desk.connecting = true;
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            self.disconnect();
            self.inner.plug(driver, host.filter(|h| !h.is_empty()), port.filter(|p| *p != 0))
        }));
        lock(&self.inner.desk).connecting = false;
        outcome.unwrap_or_else(|_| Err(Error::data("panic")))?;
        Ok(self.status())
    }

    /// Télescopes Alpaca du réseau local : `[{host, port, name, devices: [{type, name}]}]`.
    pub fn discover(&self) -> Result<Vec<Value>> {
        self.inner.discover()
    }

    pub fn disconnect(&self) -> Value {
        let (driver, activity) = {
            let desk = lock(&self.inner.desk);
            (desk.driver.clone(), desk.activity.clone())
        };
        if let Some(driver) = driver {
            let _ = self.stop(); // ne jamais abandonner une monture en mouvement
            if let Some(activity) = activity {
                activity.over.wait(3.0);
            }
            let stopping = lock(&self.inner.desk).stopping.clone();
            if let Some(stopping) = stopping {
                if driver.alive() {
                    stopping.sure.wait(6.0); // une fois débranché, plus rien ne peut l'arrêter
                }
                stopping.cancel.set();
            }
            driver.close();
            let mut desk = lock(&self.inner.desk);
            if desk.driver.as_ref().is_some_and(|d| Arc::ptr_eq(d, &driver)) {
                desk.driver = None;
                desk.filters.clear();
                desk.pointed = None;
            }
        }
        self.status()
    }

    /// Arrêt d'urgence : mouvement, suivi et pose, quoi qu'il se passe.
    pub fn stop(&self) -> Result<Value> {
        let driver = {
            let mut desk = lock(&self.inner.desk);
            if let Some(activity) = &desk.activity {
                activity.cancel.set(); // avant abort : l'opération ne pourra plus rien relancer
            }
            desk.pointed = None;
            desk.driver.clone()
        };
        if let Some(driver) = driver.filter(|d| d.alive()) {
            let outcome = driver.abort();
            self.inner.insist();
            outcome?;
        }
        Ok(self.status())
    }

    // --- gestes

    /// Pointe une cible du catalogue.
    pub fn goto_target(&self, target: &str) -> Result<Value> {
        let (ra, dec) = place(target)?;
        self.inner.goto(ra, dec)
    }

    /// Pointe une position J2000, en degrés.
    pub fn goto(&self, ra: &Value, dec: &Value) -> Result<Value> {
        let bad = || Error::user("invalid_coordinates");
        let ra = number(ra, 0.0, 360.0).ok_or_else(bad)?.rem_euclid(360.0);
        self.inner.goto(ra, number(dec, -90.0, 90.0).ok_or_else(bad)?)
    }

    pub fn park(&self) -> Result<Value> {
        self.inner.need("mount")?;
        self.inner.start("park", Box::new(|rig, driver, activity| {
            lock(&rig.desk).pointed = None;
            driver.park(&activity.cancel)
        }))
    }

    pub fn unpark(&self) -> Result<Value> {
        self.inner.need("mount")?;
        self.inner.start("unpark", Box::new(|_, driver, activity| driver.unpark(&activity.cancel)))
    }

    /// Déplace la mise au point de `steps` pas.
    pub fn focus(&self, steps: &Value) -> Result<Value> {
        let driver = self.inner.need("focuser")?;
        let steps = number(steps, -1e6, 1e6).ok_or_else(|| Error::user("invalid_steps"))?.round_ties_even() as i64;
        let focuser = driver.status().focuser;
        let (position, high) = focuser.map_or((None, None), |f| (f.position, f.max));
        let mut goal = steps;
        if let Some(position) = position {
            goal += position;
            if goal < 0 || high.is_some_and(|h| goal > h) {
                return Err(Error::with("focus_out_of_range", json!({"position": position, "maximum": high})));
            }
        }
        if steps == 0 {
            return Ok(self.status());
        }
        self.inner.start("focus", Box::new(move |_, driver, activity| driver.move_focus(goal, &activity.cancel)))
    }

    // --- photo

    /// Photo d'essai.
    pub fn take_shot(&self, exposure: &Value, filter: Option<&str>) -> Result<Value> {
        let driver = self.inner.need("camera")?;
        let seconds = exposure_of(&*driver, exposure)?;
        let index = self.inner.filter_index(filter)?;
        self.inner.start("shot", Box::new(move |rig, driver, activity| {
            rig.expose(driver, activity, seconds, index).map(|_| ())
        }))
    }

    /// Dernier cliché, étiré pour être visible.
    pub fn shot_jpeg(&self) -> Result<Arc<Vec<u8>>> {
        let (frame, number) = {
            let desk = lock(&self.inner.desk);
            let frame = desk.last.clone().ok_or_else(|| Error::user("no_shot"))?;
            if let Some((_, jpeg)) = desk.jpeg.as_ref().filter(|(n, _)| *n == desk.shot) {
                return Ok(jpeg.clone());
            }
            (frame, desk.shot)
        };
        let mut a = luminance(&frame);
        if a.width > PREVIEW {
            let height = (a.height as f64 * PREVIEW as f64 / a.width as f64).round_ties_even() as usize;
            a = cv::resize_area(&a, PREVIEW, height.max(1));
        }
        if frame.get("ROWORDER").map(Card::text).unwrap_or_default().to_uppercase() != "TOP-DOWN" {
            // Même convention que `FitsImage`
            a = Plane::from_fn(a.width, a.height, |x, y| a.at(x, a.height - 1 - y));
        }
        let data = Arc::new(pictures::jpeg(&pictures::autostretch(&a), a.width, a.height, 88)?);
        let mut desk = lock(&self.inner.desk);
        if desk.shot == number {
            desk.jpeg = Some((number, data.clone()));
        }
        Ok(data)
    }

    // --- séance

    /// Lance une séance. Les photos vont dans `captures` (`<projet>/captures`), sous le nom de la
    /// cible, ou `name` (nom du projet) sans cible : on photographie alors là où on pointe.
    pub fn start_session(&self, captures: &Path, name: &str, target: Option<&str>, plan: &Value) -> Result<Value> {
        self.inner.start_session(captures, name, target.filter(|t| !t.is_empty()), plan)
    }

    /// Finit la pose en cours, puis s'arrête.
    pub fn stop_session(&self) -> Value {
        if let Some(activity) = &lock(&self.inner.desk).activity {
            if activity.kind == "session" {
                activity.finish.set();
            }
        }
        self.status()
    }

    #[cfg(test)]
    pub(crate) fn driver(&self) -> Option<Arc<dyn Driver>> {
        lock(&self.inner.desk).driver.clone()
    }

    #[cfg(test)]
    pub(crate) fn last(&self) -> Arc<Frame> {
        lock(&self.inner.desk).last.clone().expect("une photo")
    }
}

impl Drop for RigManager {
    /// Quitter AstroCraft ne doit pas laisser une monture tourner sans surveillance.
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn number(value: &Value, low: f64, high: f64) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite() && (low..=high).contains(v))
}

fn place(target: &str) -> Result<(f64, f64)> {
    let found = sky::target(target).ok_or_else(|| {
        Error::with("unknown_target", json!({"target": target.chars().take(60).collect::<String>()}))
    })?;
    Ok((sky::number(found, "ra"), sky::number(found, "dec")))
}

fn exposure_of(driver: &dyn Driver, value: &Value) -> Result<f64> {
    let (low, high) = driver.exposure_limits();
    let (low, high) = (low.max(EXPOSURE.0), high.min(EXPOSURE.1));
    number(value, low, high).ok_or_else(|| Error::with("invalid_exposure", json!({"minimum": low, "maximum": high})))
}

/// « http://192.0.2.1/ » copié d'un navigateur -> « 192.0.2.1 »
fn address(host: &str, port: i64) -> Result<(String, u16)> {
    let host = host.trim();
    let host = host.strip_prefix("http://").or_else(|| host.strip_prefix("https://")).unwrap_or(host);
    let host = host.split('/').next().unwrap_or("");
    let good = !host.is_empty() && host.chars().count() <= 253
        && host.chars().all(|c| c.is_alphanumeric() || "_.:%-".contains(c));
    match u16::try_from(port) {
        Ok(port @ 1..) if good => Ok((host.into(), port)),
        _ => Err(Error::user("invalid_address")),
    }
}

fn need_unparked(driver: &dyn Driver) -> Result<()> {
    if driver.status().mount.is_some_and(|m| m.parked) { Err(Error::user("mount_parked")) } else { Ok(()) }
}

/// Image mono 0..1 ; la grille de Bayer est effacée par groupes de 2x2.
fn luminance(frame: &Frame) -> Plane {
    let (w, h) = (frame.width, frame.height);
    let start = if frame.planes > 1 { w * h } else { 0 };
    let a = Plane::from_vec(w, h, frame.data[start..start + w * h].iter().map(|v| *v as f32 / 65535.0).collect());
    if frame.bayer() && frame.planes == 1 {
        return Plane::from_fn(w / 2, h / 2, |x, y| {
            let (x, y) = (2 * x, 2 * y);
            (a.at(x, y) + a.at(x, y + 1) + a.at(x + 1, y) + a.at(x + 1, y + 1)) / 4.0
        });
    }
    a
}

impl Inner {
    fn now(&self) -> f64 {
        (self.world.clock)()
    }

    fn location(&self) -> Option<(f64, f64)> {
        let s = (self.settings)();
        Some((s["latitude"].as_f64()?, s["longitude"].as_f64()?))
    }

    fn status(&self) -> Value {
        let mut out = json!({
            "connected": false, "driver": null,
            "names": {"mount": null, "camera": null, "wheel": null, "focuser": null},
            "mount": null, "camera": null, "filters": [], "filter": null, "focuser": null,
        });
        let (driver, activity, exposing, filters) = {
            let desk = lock(&self.desk);
            out["session"] = desk.session.as_ref().map_or(Value::Null, Session::as_value);
            out["shot"] = json!(desk.shot);
            out["last"] = desk.measure.clone();
            out["activity"] = json!(desk.activity.as_ref().map(|a| a.kind));
            out["error"] = desk.error.clone();
            (desk.driver.clone(), desk.activity.clone(), desk.exposing, desk.filters.clone())
        };
        let Some(driver) = driver else { return out };
        if !driver.alive() {
            if out["error"].is_null() {
                out["error"] = Error::user("rig_connection_lost").as_value();
            }
            return out;
        }
        let (raw, names) = (driver.status(), driver.names());
        out["connected"] = json!(true);
        out["driver"] = json!(driver.name());
        out["names"] = json!({"mount": names.mount, "camera": names.camera, "wheel": names.wheel, "focuser": names.focuser});
        out["filters"] = json!(filters.iter().filter(|f| !opaque(f)).collect::<Vec<_>>());
        let current = raw.filter.and_then(|i| filters.get(usize::try_from(i).ok()?));
        out["filter"] = json!(current.filter(|f| !opaque(f)));
        if let Some(f) = raw.focuser {
            out["focuser"] = json!({"position": f.position, "max": f.max, "moving": f.moving});
        }
        if let Some(m) = raw.mount {
            let seen = self.location().map(|(lat, lon)| (self.world.altaz)(m.ra, m.dec, self.now(), lat, lon));
            // Entre l'ordre et la réponse de la monture, l'interface doit déjà voir le mouvement
            let moving = m.slewing || activity.is_some_and(|a| a.kind == "slew" || a.kind == "park");
            out["mount"] = json!({
                "ra": round(m.ra, 5), "dec": round(m.dec, 5), "tracking": m.tracking, "slewing": moving,
                "parked": m.parked, "altitude": seen.map(|s| round(s.0, 2)), "azimuth": seen.map(|s| round(s.1, 2)),
                "altaz": !driver.meridian()});
        }
        if let Some(c) = raw.camera {
            let left = exposing.map_or(0.0, |(start, time)| (time - start.elapsed().as_secs_f64()).max(0.0) * driver.speed());
            out["camera"] = json!({"width": c.width, "height": c.height, "temperature": c.temperature,
                                   "exposing": exposing.is_some(), "exposure_left": round(left, 1)});
        }
        out
    }

    // --- branchement

    fn discover(&self) -> Result<Vec<Value>> {
        Ok(alpaca::discover(self.world.discovery_port, &sys::broadcasts())?)
    }

    fn plug(self: &Arc<Self>, driver: &str, host: Option<&str>, port: Option<i64>) -> Result<()> {
        let new: Arc<dyn Driver> = match driver {
            "simulator" => (self.world.simulator)(),
            "indi" => {
                let s = (self.settings)();
                let host = host.or_else(|| s["indi_host"].as_str().filter(|h| !h.is_empty())).unwrap_or("localhost");
                let (host, port) = address(host, port.or_else(|| s["indi_port"].as_i64()).unwrap_or(7624))?;
                Arc::new(IndiDriver::open(&host, port, self.location())?)
            }
            _ => {
                let (host, port) = match host {
                    Some(host) => (host.to_string(), port),
                    None => {
                        // Rien de choisi : s'il n'y a qu'un télescope, c'est lui
                        let found = self.discover()?;
                        let [only] = &found[..] else { return Err(Error::user("invalid_address")) };
                        (only["host"].as_str().unwrap_or("").to_string(), only["port"].as_i64())
                    }
                };
                let (host, port) = address(&host, port.unwrap_or(alpaca::DEFAULT_PORT as i64))?;
                Arc::new(AlpacaDriver::open(&host, port, self.location())?)
            }
        };
        let raw = new.filters();
        let short: Vec<String> = raw.iter().enumerate()
            .map(|(i, n)| if n.is_empty() { format!("F{}", i + 1) } else { canonical_filter(n, false) }).collect();
        // Deux filtres qui se simplifient pareil (« Ha 3nm », « Ha 7nm ») gardent leur nom
        let filters = short.iter().zip(&raw)
            .map(|(n, raw)| if short.iter().filter(|o| *o == n).count() == 1 || raw.is_empty() { n } else { raw }.clone())
            .collect();
        {
            let mut desk = lock(&self.desk);
            desk.driver = Some(new.clone());
            desk.filters = filters;
            desk.error = Value::Null;
            (desk.pointed, desk.watched) = (None, None);
        }
        if new.real() && new.names().mount.is_some() {
            self.guard(new)?;
        }
        Ok(())
    }

    // --- opérations en arrière-plan

    fn need(&self, part: &str) -> Result<Arc<dyn Driver>> {
        let driver = lock(&self.desk).driver.clone().filter(|d| d.alive());
        let driver = driver.ok_or_else(|| Error::user("rig_not_connected"))?;
        let names = driver.names();
        let present = match part {
            "mount" => names.mount.is_some(),
            "camera" => names.camera.is_some(),
            "focuser" => names.focuser.is_some(),
            _ => true,
        };
        if present { Ok(driver) } else { Err(Error::user(&format!("no_{part}"))) }
    }

    fn start(self: &Arc<Self>, kind: &'static str, work: Work) -> Result<Value> {
        self.start_with(kind, None, work)
    }

    /// `session` ne remplace la précédente que si l'opération commence vraiment.
    fn start_with(self: &Arc<Self>, kind: &'static str, session: Option<Session>, work: Work) -> Result<Value> {
        {
            let mut desk = lock(&self.desk);
            let driver = desk.driver.clone().filter(|d| d.alive()).ok_or_else(|| Error::user("rig_not_connected"))?;
            if desk.activity.is_some() || desk.connecting {
                return Err(Error::user("rig_busy"));
            }
            let activity = Arc::new(Activity { kind, cancel: Event::new(), finish: Event::new(), over: Event::new() });
            let (rig, mine) = (self.clone(), activity.clone());
            let stopping = desk.stopping.clone().filter(|_| MOVES.contains(&kind));
            if let Some(stopping) = &stopping {
                stopping.cancel.set(); // un nouveau mouvement est voulu : ne pas l'arrêter
            }
            std::thread::Builder::new().name(format!("rig-{kind}")).spawn(move || {
                if let Some(stopping) = stopping {
                    stopping.over.wait(10.0); // son dernier ordre d'arrêt doit partir avant le nôtre
                }
                rig.run(&*driver, &mine, work);
                mine.over.set();
            })?;
            // Le fil attend ce verrou avant de toucher à quoi que ce soit : voir `run`
            desk.activity = Some(activity);
            desk.error = Value::Null;
            if session.is_some() {
                desk.session = session;
            }
        }
        Ok(self.status())
    }

    fn run(self: &Arc<Self>, driver: &dyn Driver, activity: &Activity, work: Work) {
        drop(lock(&self.desk)); // que l'activité soit bien inscrite
        let outcome = catch_unwind(AssertUnwindSafe(|| work(self, driver, activity)))
            .unwrap_or_else(|_| Err(Error::data("panic")));
        let mut desk = lock(&self.desk);
        desk.activity = None;
        desk.exposing = None;
        match outcome {
            Ok(()) | Err(Error::Cancelled) => {}
            Err(e) => desk.error = e.as_value(),
        }
    }

    /// Vérifie que la monture s'est arrêtée, et répète l'ordre sinon.
    ///
    /// Sur un Wi-Fi faible, l'ordre ou sa réponse peuvent se perdre.
    fn insist(self: &Arc<Self>) {
        let driver = lock(&self.desk).driver.clone();
        let Some(driver) = driver.filter(|d| d.names().mount.is_some()) else { return };
        let mine = Arc::new(Stopping::default());
        if let Some(old) = lock(&self.desk).stopping.replace(mine.clone()) {
            old.cancel.set();
        }
        let (rig, own) = (self.clone(), mine.clone());
        let started = std::thread::Builder::new().name("rig-stop".into()).spawn(move || {
            let _ = catch_unwind(AssertUnwindSafe(|| rig.until_still(&driver, &own)));
            own.over.set();
        });
        if started.is_err() {
            mine.over.set();
        }
    }

    fn until_still(&self, driver: &Arc<dyn Driver>, mine: &Stopping) {
        let [settle, warn, give_up] = self.world.insist;
        let unsure = |error: &Value| error["code"] == "stop_unconfirmed";
        let (began, mut calm, mut before, mut pause) = (Instant::now(), 0, Value::Null, 0.2);
        while !mine.cancel.wait(pause) && lock(&self.desk).driver.as_ref().is_some_and(|d| Arc::ptr_eq(d, driver)) {
            pause = settle;
            let waited = began.elapsed().as_secs_f64();
            match driver.still() {
                Some(true) => {
                    calm += 1; // deux fois : un mouvement arrêté peut rétablir le suivi
                    mine.sure.set();
                    if calm == 2 {
                        break;
                    }
                }
                None if calm > 0 => {}
                _ => {
                    calm = 0;
                    mine.sure.clear();
                    if waited < give_up && !mine.cancel.is_set() {
                        note!("arrêt non confirmé : on répète l'ordre");
                        let _ = driver.stop_mount();
                    }
                }
            }
            let mut desk = lock(&self.desk);
            if waited >= warn && calm == 0 && !mine.cancel.is_set() && !unsure(&desk.error) {
                before = std::mem::replace(&mut desk.error, Error::user("stop_unconfirmed").as_value());
            }
            if waited >= give_up {
                return;
            }
        }
        let mut desk = lock(&self.desk);
        if calm > 0 && unsure(&desk.error) {
            desk.error = before;
        }
    }

    // --- sécurité

    /// Faux seulement si on sait que le Soleil est couché. -1° : réfraction et diamètre, il se voit
    /// encore quand il est tout juste couché. Lieu inconnu : on suppose qu'il fait jour.
    fn daylight(&self, t: f64) -> bool {
        self.location().is_none_or(|(lat, lon)| (self.world.sun_altitude)(t, lat, lon) > -1.0)
    }

    /// Refuse une direction trop basse ou trop près du Soleil.
    fn check_sky(&self, ra: f64, dec: f64, t: f64) -> Result<()> {
        if let Some((lat, lon)) = self.location() {
            let (altitude, _) = (self.world.altaz)(ra, dec, t, lat, lon);
            if altitude < sky::MIN_ALTITUDE {
                return Err(too_close("target_too_low", "altitude", altitude, sky::MIN_ALTITUDE));
            }
        }
        if self.daylight(t) {
            let distance = (self.world.sun_separation)(ra, dec, t);
            if distance < SUN_LIMIT {
                return Err(too_close("too_close_to_sun", "distance", distance, SUN_LIMIT));
            }
        }
        Ok(())
    }

    /// Refuse un trajet qui balaierait le Soleil en plein jour.
    fn check_path(&self, driver: &dyn Driver, ra: f64, dec: f64, t: f64) -> Result<()> {
        if let Some(m) = driver.status().mount {
            if self.daylight(t) {
                let distance = (self.world.sun_on_path)(m.ra, m.dec, ra, dec, t);
                if distance < SUN_LIMIT {
                    return Err(too_close("sun_on_path", "distance", distance, SUN_LIMIT));
                }
            }
        }
        Ok(())
    }

    /// La monture a pointé avant le méridien : elle ne doit pas le dépasser de trop.
    fn check_meridian(&self, driver: &dyn Driver, pointed: Option<Pointed>, t: f64) -> Result<()> {
        let (Some((_, longitude)), Some((ra, dec, since))) = (self.location(), pointed) else { return Ok(()) };
        if !driver.meridian() {
            return Ok(());
        }
        let start = sky::hour_angle(ra, dec, since, longitude);
        let now = start + (t - since) / 3600.0 * sky::SIDEREAL; // sans repli à ±12 h
        if start < 0.0 && now > MERIDIAN_LIMIT { Err(Error::user("meridian_reached")) } else { Ok(()) }
    }

    /// Chien de garde : hors séance, une monture qui suit toute seule doit savoir s'arrêter.
    fn guard(self: &Arc<Self>, driver: Arc<dyn Driver>) -> Result<()> {
        let (rig, watch) = (Arc::downgrade(self), self.world.watch);
        let work = move || {
            let mut quiet_until = Instant::now();
            loop {
                std::thread::sleep(Duration::from_secs_f64(watch));
                let Some(rig) = rig.upgrade() else { return };
                let current = lock(&rig.desk).driver.as_ref().is_some_and(|d| Arc::ptr_eq(d, &driver));
                if !current || !driver.alive() {
                    return;
                }
                if Instant::now() < quiet_until {
                    continue;
                }
                match catch_unwind(AssertUnwindSafe(|| rig.look(&*driver))) {
                    Ok(Err(Error::User(danger))) => {
                        note!("chien de garde : {}", danger.code);
                        rig.halt_tracking(&*driver, danger);
                        // La monture ne sait pas s'arrêter ?
                        quiet_until = Instant::now() + Duration::from_secs_f64(12.0 * watch);
                    }
                    Ok(_) => {}
                    Err(_) => note!("chien de garde : panne"),
                }
            }
        };
        std::thread::Builder::new().name("rig-watchdog".into()).spawn(work)?;
        Ok(())
    }

    /// Rend une erreur si la monture suit là où elle ne devrait pas.
    fn look(&self, driver: &dyn Driver) -> Result<()> {
        let (kind, watched) = {
            let desk = lock(&self.desk);
            (desk.activity.as_ref().map(|a| a.kind), desk.watched)
        };
        // La séance se surveille elle-même ; un pointage est vérifié d'avance
        if !matches!(kind, None | Some("shot" | "focus")) {
            return Ok(());
        }
        let Some(m) = driver.status().mount.filter(|m| m.tracking && !m.slewing) else { return Ok(()) };
        let now = self.now();
        let watched = match watched {
            Some(w) if sky::separation(w.0, w.1, m.ra, m.dec) <= 1.0 => w,
            // Déplacée sans nous (raquette, autre logiciel) : son côté du méridien se compte d'ici
            _ => *lock(&self.desk).watched.insert((m.ra, m.dec, now)),
        };
        self.check_sky(m.ra, m.dec, now)?;
        self.check_meridian(driver, Some(watched), now)
    }

    fn halt_tracking(self: &Arc<Self>, driver: &dyn Driver, danger: UserError) {
        let told = danger.clone();
        // Occupe la place : aucun pointage ne peut commencer
        let started = self.start("watchdog", Box::new(move |rig, driver, _| {
            let outcome = driver.stop_tracking();
            rig.insist();
            lock(&rig.desk).pointed = None;
            outcome?;
            Err(Error::User(told)) // affiché par `status`
        }));
        if started.is_ok() {
            return;
        }
        // Photo d'essai ou mise au point en cours : la sécurité passe avant
        let kind = lock(&self.desk).activity.as_ref().map(|a| a.kind);
        if matches!(kind, None | Some("shot" | "focus")) {
            let _ = driver.stop_tracking();
            self.insist();
            let mut desk = lock(&self.desk);
            desk.pointed = None;
            desk.error = Error::User(danger).as_value();
        }
    }

    // --- gestes

    fn goto(self: &Arc<Self>, ra: f64, dec: f64) -> Result<Value> {
        let driver = self.need("mount")?;
        self.check_sky(ra, dec, self.now())?;
        need_unparked(&*driver)?;
        self.check_path(&*driver, ra, dec, self.now())?;
        self.start("slew", Box::new(move |rig, driver, activity| rig.slew(driver, activity, ra, dec)))
    }

    fn slew(&self, driver: &dyn Driver, activity: &Activity, ra: f64, dec: f64) -> Result<()> {
        {
            let mut desk = lock(&self.desk);
            (desk.pointed, desk.watched) = (None, None);
        }
        self.check_sky(ra, dec, self.now())?;
        self.check_path(driver, ra, dec, self.now())?;
        let since = self.now();
        driver.slew(ra, dec, &activity.cancel)?;
        let mut desk = lock(&self.desk);
        if !activity.cancel.is_set() {
            desk.pointed = Some((ra, dec, since));
            desk.watched = desk.pointed;
        }
        Ok(())
    }

    // --- photo

    /// Position dans la roue ; `None` = laisser le filtre en place.
    fn filter_index(&self, name: Option<&str>) -> Result<Option<usize>> {
        let filters = lock(&self.desk).filters.clone();
        if filters.is_empty() {
            return Ok(None); // pas de roue : le filtre a été vissé à la main
        }
        let usable: Vec<usize> = (0..filters.len()).filter(|i| !opaque(&filters[*i])).collect();
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            let current = self.need("")?.status().filter;
            let blocked = current.is_some_and(|c| !usable.iter().any(|i| *i as i64 == c));
            return Ok(usable.first().copied().filter(|_| blocked));
        };
        let wanted = canonical_filter(name, false);
        let exact = usable.iter().find(|i| filters[**i] == name);
        exact.or_else(|| usable.iter().find(|i| canonical_filter(&filters[**i], false) == wanted))
            .map(|i| Some(*i))
            .ok_or_else(|| Error::with("unknown_filter", json!({"filter": name.chars().take(40).collect::<String>()})))
    }

    fn expose(&self, driver: &dyn Driver, activity: &Activity, seconds: f64, index: Option<usize>)
        -> Result<(Arc<Frame>, Value)> {
        if let Some(index) = index {
            driver.select_filter(index, &activity.cancel)?;
        }
        let began = sys::now();
        lock(&self.desk).exposing = Some((Instant::now(), seconds / driver.speed()));
        let outcome = driver.expose(seconds, &activity.cancel);
        lock(&self.desk).exposing = None;
        let mut frame = outcome?;
        activity.cancel.check()?;
        // L'heure de la caméra est plus juste que la nôtre, si elle la donne
        if !frame.get("DATE-OBS").is_some_and(|d| clock::is_iso(&d.text())) {
            frame.set("DATE-OBS", clock::stamp(began, 3));
        }
        // Une mesure ratée ne doit pas coûter la nuit
        let m = catch_unwind(AssertUnwindSafe(|| (self.measure)(&luminance(&frame)))).unwrap_or(Value::Null);
        let measure = json!({"hfd": m["hfd"].as_f64(), "stars": m["stars"].as_i64().unwrap_or(0)});
        let frame = Arc::new(frame);
        let mut desk = lock(&self.desk);
        desk.last = Some(frame.clone());
        desk.measure = measure.clone();
        desk.shot += 1;
        Ok((frame, measure))
    }

    // --- séance

    fn start_session(self: &Arc<Self>, captures: &Path, name: &str, target: Option<&str>, plan: &Value) -> Result<Value> {
        let driver = self.need("camera")?;
        let bad = || Error::user("invalid_plan");
        let items = plan.as_array().filter(|p| (1..=50).contains(&p.len())).ok_or_else(bad)?;
        let (mut steps, mut indexes) = (Vec::new(), Vec::new());
        for item in items {
            let item = item.as_object().ok_or_else(bad)?;
            let field = |k: &str| item.get(k).unwrap_or(&Value::Null);
            let count = number(field("count"), COUNT.0 as f64, COUNT.1 as f64).filter(|c| c.fract() == 0.0)
                .ok_or_else(|| Error::with("invalid_count", json!({"minimum": COUNT.0, "maximum": COUNT.1})))?;
            let filter = match field("filter") {
                Value::Null => None,
                Value::String(s) => Some(s.clone()).filter(|s| !s.is_empty()),
                other => Some(other.to_string()),
            };
            indexes.push(self.filter_index(filter.as_deref())?);
            steps.push(Step { filter, exposure: exposure_of(&*driver, field("exposure"))?, count: count as i64, done: 0 });
        }
        if lock(&self.desk).filters.is_empty() && steps.iter().any(|s| s.filter != steps[0].filter) {
            return Err(Error::user("no_wheel"));
        }
        let mount = driver.status().mount;
        let position = match target {
            Some(target) => Some(place(target)?),
            None => mount.as_ref().map(|m| (m.ra, m.dec)),
        };
        if let Some((ra, dec)) = position {
            self.check_sky(ra, dec, self.now())?;
        }
        if mount.is_some() {
            need_unparked(&*driver)?;
            if driver.real() && self.location().is_none() {
                // Sans le lieu, impossible de surveiller l'horizon et le méridien
                return Err(Error::user("location_required"));
            }
        }
        let session = Session { state: "running", target: target.map(str::to_string), plan: steps, frames: 0,
                                last: Value::Null, error: Value::Null };
        // Pas d'accents dans un en-tête FITS ni de surprise dans un nom de dossier
        let plan = Plan { captures: captures.into(), name: safe(target.unwrap_or(name)), position, indexes };
        self.start_with("session", Some(session), Box::new(move |rig, driver, activity| {
            rig.run_session(driver, activity, &plan);
            Ok(())
        }))
    }

    fn run_session(self: &Arc<Self>, driver: &dyn Driver, activity: &Activity, plan: &Plan) {
        let outcome = catch_unwind(AssertUnwindSafe(|| self.capture(driver, activity, plan)))
            .unwrap_or_else(|_| Err(Error::data("panic")));
        let (state, error) = match outcome {
            Ok(state) => (state, Value::Null),
            Err(Error::Cancelled) => ("stopped", Value::Null),
            Err(Error::Io(e)) => {
                note!("séance : écriture impossible : {e}");
                ("error", if e.kind() == ErrorKind::StorageFull {
                    Error::with("disk_full", save::disk_params(&plan.captures)).as_value()
                } else {
                    Error::user("save_failed").as_value()
                })
            }
            Err(e) => {
                // Fin normale d'une nuit, pas une panne
                let normal = ["target_too_low", "too_close_to_sun", "sun_on_path", "meridian_reached"].contains(&code(&e));
                (if normal { "stopped" } else { "error" }, e.as_value())
            }
        };
        // Personne ne surveille forcément : une vraie monture laissée en suivi finirait par
        // heurter son trépied. Seul un arrêt demandé par l'utilisateur garde le suivi.
        let abandoned = driver.real() && driver.names().mount.is_some() && !activity.finish.is_set();
        if abandoned {
            let _ = driver.stop_tracking();
            self.insist();
        }
        let mut desk = lock(&self.desk);
        if abandoned {
            desk.pointed = None;
        }
        if let Some(session) = &mut desk.session {
            (session.state, session.error) = (state, error);
        }
    }

    fn on_target(&self, driver: &dyn Driver, ra: f64, dec: f64) -> bool {
        let pointed = lock(&self.desk).pointed;
        matches!((driver.status().mount, pointed), (Some(m), Some(p)) if m.tracking
            && sky::separation(p.0, p.1, ra, dec) < 0.05 && sky::separation(m.ra, m.dec, ra, dec) < 0.3)
    }

    fn capture(&self, driver: &dyn Driver, activity: &Activity, plan: &Plan) -> Result<&'static str> {
        let has_mount = driver.names().mount.is_some();
        if let Some((ra, dec)) = plan.position.filter(|_| has_mount) {
            if !self.on_target(driver, ra, dec) {
                self.slew(driver, activity, ra, dec)?;
            }
        }
        for (n, index) in plan.indexes.iter().enumerate() {
            loop {
                let (exposure, chosen, filters) = {
                    let desk = lock(&self.desk);
                    let Some(step) = desk.session.as_ref().map(|s| &s.plan[n]).filter(|s| s.done < s.count) else { break };
                    (step.exposure, step.filter.clone(), desk.filters.clone())
                };
                if activity.finish.is_set() {
                    return Ok("stopped");
                }
                let (frame, mut last) = self.safe_exposure(driver, activity, exposure, *index, plan.position, has_mount)?;
                let filter = if filters.is_empty() {
                    chosen
                } else {
                    // Nom dans la roue ; sans choix, celui qui est en place
                    let current = index.or_else(|| usize::try_from(driver.status().filter?).ok());
                    current.and_then(|c| filters.get(c).cloned())
                };
                let path = save::save_frame(&plan.captures, &frame, &plan.name, filter.as_deref(), exposure, plan.position)?;
                last["name"] = json!(path.file_name().map(|n| n.to_string_lossy()));
                if let Some(session) = &mut lock(&self.desk).session {
                    session.plan[n].done += 1;
                    session.frames += 1;
                    session.last = last;
                }
            }
        }
        Ok("done")
    }

    fn safe_exposure(&self, driver: &dyn Driver, activity: &Activity, seconds: f64, index: Option<usize>,
                     position: Option<(f64, f64)>, has_mount: bool) -> Result<(Arc<Frame>, Value)> {
        let mut attempt = 0;
        loop {
            // On regarde aussi la fin de la pose : elle peut durer une heure.
            for t in [self.now(), self.now() + seconds / driver.speed()] {
                if let Some((ra, dec)) = position {
                    self.check_sky(ra, dec, t)?;
                }
                if has_mount && driver.real() {
                    let pointed = lock(&self.desk).pointed;
                    self.check_meridian(driver, pointed, t)?;
                }
            }
            match self.expose(driver, activity, seconds, index) {
                Err(e) if code(&e) == "exposure_failed" && attempt < RETRIES => {
                    note!("pose ratée, nouvel essai");
                    attempt += 1;
                }
                outcome => return outcome,
            }
        }
    }
}

fn too_close(code: &str, what: &str, value: f64, minimum: f64) -> Error {
    let mut params = json!({});
    params[what] = json!(value.round_ties_even() as i64);
    params["minimum"] = json!(minimum as i64);
    Error::with(code, params)
}
