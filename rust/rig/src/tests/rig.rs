//! Télescope simulé et règles de sécurité.

use super::*;
use crate::base::{Event, Frame, Names, State};
use crate::Driver;
use astrocraft_core::fits::FitsImage;
use std::sync::atomic::AtomicBool;

fn plan(filter: &str, exposure: f64, count: i64) -> Value {
    json!([{"filter": filter, "exposure": exposure, "count": count}])
}

fn with_speed(speed: f64) -> World {
    World { simulator: Box::new(move || Arc::new(Simulator::new(speed))), ..night() }
}

// --- ciel

#[test]
fn catalogue_du_soir() {
    let items = sky::targets(Some(45.5), Some(-73.6), sys::now());
    let find = |id: &str| items.iter().find(|c| c["id"] == id).unwrap();
    assert!(find("NGC104")["visible"] == false && find("NGC104")["best"].is_null());
    let order: Vec<bool> = items.iter().map(|c| c["visible"] == true).collect();
    assert!(order.windows(2).all(|w| w[0] >= w[1]) && order[0]);
    assert!(sky::targets(None, None, 0.0).iter().all(|c| c["altitude"].is_null() && c["visible"].is_null()));
    // Nuit blanche : au 21 juin à 65° nord, il ne fait jamais noir
    assert!(sky::targets(Some(65.0), Some(25.0), 1_782_000_000.0).iter().all(|c| c["best"].is_null()));
}

/// Tant que la version Python existe, les deux catalogues sont le même.
#[test]
fn catalogue_identique_a_celui_de_python() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../astrocraft/rig/targets.json");
    if let Ok(text) = std::fs::read_to_string(path) {
        assert_eq!(text, include_str!("../targets.json"));
    }
}

#[test]
fn trajet_pres_du_soleil() {
    let t = 1_790_000_000.0;
    let (ra, dec) = sky::sun(t);
    assert!(sky::sun_on_path(ra - 60.0, dec, ra + 60.0, dec, t) < 1.0); // en plein dessus
    assert!(sky::sun_on_path(ra - 60.0, 80.0, ra + 60.0, 80.0, t) > 50.0);
    assert!(sky::sun_on_path(ra + 10.0, dec, ra + 90.0, dec, t) > 80.0); // on s'en éloigne : permis
    assert!((sky::sun_on_path(ra + 90.0, dec, ra + 30.0, dec, t) - 30.0).abs() < 2.0);
}

// --- gestes

#[test]
fn pointage_mise_au_point_et_repos() {
    let rig = Rig::simulator(night());
    assert_eq!(rig.goto_target(TARGET).unwrap()["mount"]["slewing"], true);
    let s = rig.idle();
    assert!(s["mount"]["tracking"] == true && s["mount"]["ra"] == json!(RA));
    assert!((s["mount"]["altitude"].as_f64().unwrap() - 71.0).abs() < 5.0);
    let before = s["focuser"]["position"].as_i64().unwrap();
    rig.focus(&json!(-250)).unwrap();
    assert_eq!(rig.idle()["focuser"]["position"], before - 250);
    assert_eq!(code(rig.focus(&json!(1_000_000))), "focus_out_of_range");
    rig.park().unwrap();
    assert_eq!(rig.idle()["mount"]["parked"], true);
    assert_eq!(code(rig.goto_target(TARGET)), "mount_parked");
    let folder = Folder::new();
    assert_eq!(code(rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 1.0, 1))), "mount_parked");
    rig.unpark().unwrap();
    assert_eq!(rig.idle()["mount"]["parked"], false);
}

#[test]
fn photo_d_essai() {
    let rig = Rig::simulator(night());
    assert_eq!(code(rig.shot_jpeg()), "no_shot");
    rig.take_shot(&json!(5), Some("OIII")).unwrap();
    let s = rig.idle();
    assert_eq!((&s["shot"], &s["filter"], &s["error"]), (&json!(1), &json!("OIII"), &Value::Null));
    assert_eq!(s["last"], json!({"hfd": 2.5, "stars": 1600}));
    assert!(rig.shot_jpeg().unwrap().starts_with(b"\xff\xd8"));
}

#[test]
fn mauvaises_demandes() {
    let (rig, folder) = (Rig::simulator(night()), Folder::new());
    for (ra, dec) in [(json!(null), json!(null)), (json!(400), json!(0)), (json!(10), json!(91)), (json!(true), json!(0)),
                      (json!("10"), json!(0))] {
        assert_eq!(code(rig.goto(&ra, &dec)), "invalid_coordinates");
    }
    assert_eq!(code(rig.goto_target("../etc")), "unknown_target");
    for bad in [json!(0), json!(-1), json!(3601), json!(null), json!("5")] {
        assert_eq!(code(rig.take_shot(&bad, None)), "invalid_exposure");
    }
    assert_eq!(code(rig.take_shot(&json!(1), Some("Zut"))), "unknown_filter");
    let start = |plan: Value| rig.start_session(&folder.0, "x", Some(TARGET), &plan);
    for count in [json!(0), json!(5001), json!(1.5), json!(null)] {
        assert_eq!(code(start(json!([{"filter": "Ha", "exposure": 60, "count": count}]))), "invalid_count");
    }
    assert_eq!(code(start(json!([]))), "invalid_plan");
    assert_eq!(code(rig.connect("autre", None, None)), "unknown_driver");
    assert!(folder.files().is_empty());
}

#[test]
fn sans_telescope() {
    let rig = Rig::new(night());
    let s = rig.status();
    assert!(s["connected"] == false && s["driver"].is_null() && s["mount"].is_null() && s["names"]["mount"].is_null());
    for outcome in [rig.goto_target(TARGET), rig.take_shot(&json!(1), None), rig.park(), rig.focus(&json!(1))] {
        assert_eq!(code(outcome), "rig_not_connected");
    }
    rig.stop().unwrap();
    rig.stop_session();
    rig.disconnect();
}

/// Les routes du serveur, avec leurs corps JSON.
#[test]
fn routes() {
    let (rig, folder) = (Rig::new(night()), Folder::new());
    let post = |path: &str, body: Value| rig.call("POST", path, &body);
    assert_eq!(post("/api/rig/connect", json!({"driver": "simulator"})).unwrap()["connected"], true);
    post("/api/rig/goto", json!({"ra": RA, "dec": DEC})).unwrap();
    rig.idle();
    post("/api/rig/shot", json!({"exposure": 1})).unwrap();
    rig.idle();
    for (path, body, field) in [("connect", json!({}), "driver"), ("connect", json!({"driver": "indi", "port": 0}), "port"),
                                ("focus", json!({"steps": 1.5}), "steps"), ("shot", json!({}), "exposure")] {
        match post(&format!("/api/rig/{path}"), body) {
            Err(Error::User(e)) => assert_eq!((e.code.as_str(), &e.params["field"]), ("invalid", &json!(field))),
            other => panic!("{other:?}"),
        }
    }
    let body = json!({"project": "x", "target": TARGET, "plan": plan("L", 1.0, 1)});
    assert_eq!(rig.session(&folder.0, "x", &body).unwrap()["session"]["state"], "running");
    rig.idle();
    assert_eq!(folder.files().len(), 1);
    assert!(rig.call("GET", "/api/targets", &Value::Null).unwrap().as_array().unwrap().len() > 35);
    assert_eq!(code(rig.call("GET", "/api/rig/autre", &Value::Null)), "not_found");
}

// --- sécurité

#[test]
fn refuse_une_cible_trop_basse() {
    let rig = Rig::simulator(night());
    let mut low = place(12.0);
    low["latitude"] = json!(0.0);
    *lock(&rig.settings) = low;
    assert_eq!(code(rig.goto_target(TARGET)), "target_too_low");
}

#[test]
fn refuse_le_soleil() {
    let (ra, dec) = sky::sun(sys::now());
    let near = if dec < 0.0 { dec + 19.0 } else { dec - 19.0 };
    // Lieu inconnu : toujours refusé, on ne sait pas si le Soleil est couché
    let rig = Rig::simulator(night());
    *lock(&rig.settings) = json!({});
    for dec in [dec, near] {
        assert_eq!(code(rig.goto(&json!(ra), &json!(dec))), "too_close_to_sun");
    }
    // Vrai Soleil, lieu où il est presque au zénith
    let rig = Rig::simulator(World { simulator: night().simulator, ..World::default() });
    let lon = (ra - sky::sidereal(sys::now(), 0.0) + 180.0).rem_euclid(360.0) - 180.0;
    *lock(&rig.settings) = json!({"latitude": dec, "longitude": lon});
    assert_eq!(code(rig.goto(&json!(ra), &json!(dec))), "too_close_to_sun");
}

#[test]
fn refuse_un_trajet_qui_balaie_le_soleil() {
    // La nuit, aucun trajet n'est interdit
    let rig = Rig::simulator(World { sun_on_path: Box::new(|_, _, _, _, _| 5.0), ..night() });
    rig.goto_target(TARGET).unwrap();
    drop(rig);
    let day = World { sun_on_path: Box::new(|_, _, _, _, _| 5.0), sun_separation: Box::new(|_, _, _| 90.0),
                      sun_altitude: Box::new(|_, _, _| 40.0), ..night() };
    let rig = Rig::simulator(day);
    assert_eq!(code(rig.goto_target(TARGET)), "sun_on_path");
    assert!(!rig.mount().slewing);
}

#[test]
fn arret_pendant_un_pointage_puis_une_pose() {
    let rig = Rig::simulator(with_speed(1.0));
    rig.goto_target(TARGET).unwrap();
    assert_eq!(code(rig.take_shot(&json!(1), None)), "rig_busy");
    rig.stop().unwrap();
    let s = rig.wait(1.0, |s| s["activity"].is_null());
    assert!(s["mount"]["slewing"] == false && s["mount"]["tracking"] == false);
    assert!((s["mount"]["dec"].as_f64().unwrap() - DEC).abs() > 1.0); // arrêté en route
    rig.take_shot(&json!(600), None).unwrap();
    let left = rig.wait(5.0, |s| s["camera"]["exposing"] == true)["camera"]["exposure_left"].as_f64().unwrap();
    assert!(left > 590.0 && left <= 600.0);
    pause(0.3);
    rig.stop().unwrap();
    // Le simulateur finit de dessiner son image avant d'écouter : lent sur une machine occupée
    assert_eq!(rig.wait(10.0, |s| s["activity"].is_null())["shot"], 0);
}

// --- séance

#[test]
fn seance_enregistree() {
    let (rig, folder) = (Rig::simulator(night()), Folder::new());
    let two = json!([{"filter": "Ha", "exposure": 60, "count": 2}, {"filter": "OIII", "exposure": 30, "count": 1}]);
    let s = rig.start_session(&folder.0, "Essai été", Some(TARGET), &two).unwrap()["session"].clone();
    assert!(s["state"] == "running" && s["remaining"] == json!(150.0));
    assert_eq!(code(rig.goto_target(TARGET)), "rig_busy");
    let s = rig.idle()["session"].clone();
    assert_eq!((&s["state"], &s["frames"], &s["remaining"]), (&json!("done"), &json!(3), &json!(0.0)), "{s}");
    assert_eq!((&s["plan"][0]["done"], &s["plan"][1]["done"]), (&json!(2), &json!(1)));
    let files = folder.files();
    assert_eq!(files.len(), 3);
    assert_eq!(files.iter().filter(|p| p.parent().unwrap().ends_with("Sh2-124/Ha")).count(), 2);
    assert!(files[2].ends_with(s["last"]["name"].as_str().unwrap()));
    let image = FitsImage::open(&files[0]).unwrap();
    let h = &image.header;
    assert_eq!((h.text("OBJECT"), h.text("FILTER"), h.number("EXPTIME")), (TARGET.into(), "Ha".into(), Some(60.0)));
    assert_eq!((h.text("IMAGETYP"), h.number("RA"), h.int("BITPIX")), ("Light Frame".into(), Some(RA), Some(16)));
    assert!(has_no_place(h));
}

#[test]
fn sans_cible_le_dossier_porte_le_nom_du_projet() {
    let (rig, folder) = (Rig::simulator(night()), Folder::new());
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    rig.start_session(&folder.0, "Essai été", None, &plan("L", 1.0, 1)).unwrap();
    assert_eq!(rig.idle()["session"]["state"], "done");
    assert!(folder.files()[0].starts_with(folder.0.join("Essai-ete/L")));
}

#[test]
fn seance_arretee_apres_la_pose_en_cours() {
    let (rig, folder) = (Rig::simulator(with_speed(600.0)), Folder::new());
    let exposing = |s: &Value| s["camera"]["exposing"] == true;
    rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 240.0, 50)).unwrap();
    rig.wait(5.0, exposing);
    rig.stop_session();
    let s = rig.idle()["session"].clone();
    assert!(s["state"] == "stopped" && s["frames"] == 1 && s["error"].is_null(), "{s}");
    rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 3600.0, 50)).unwrap();
    rig.wait(5.0, exposing);
    rig.stop().unwrap(); // arrêt immédiat : la pose est perdue
    let s = rig.wait(10.0, |s| s["activity"].is_null())["session"].clone();
    assert!(s["state"] == "stopped" && s["frames"] == 0);
}

#[test]
fn la_seance_s_arrete_quand_la_cible_se_couche() {
    let folder = Folder::new();
    let path = folder.0.clone();
    let altaz = Box::new(move |a, b, c, d, e| if path.join(TARGET).exists() { (14.0, 270.0) } else { sky::altaz(a, b, c, d, e) });
    let rig = Rig::simulator(World { altaz, ..night() });
    rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 1.0, 5)).unwrap();
    let s = rig.idle()["session"].clone();
    assert!(s["state"] == "stopped" && s["error"]["code"] == "target_too_low" && s["frames"] == 1, "{s}");
}

fn like_real() -> World {
    World { simulator: Box::new(|| Arc::new(Simulator::like_real(6000.0))), sun_separation: Box::new(|_, _, _| 90.0), ..night() }
}

#[test]
fn une_vraie_monture_s_arrete_au_meridien() {
    let (rig, folder) = (Rig::simulator(like_real()), Folder::new());
    let start = || rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 1.0, 2));
    rig.place(0.5); // pointée après le méridien : rien à craindre
    start().unwrap();
    let s = rig.idle();
    // Séance finie : la monture n'est pas laissée en suivi
    assert!(s["session"]["state"] == "done" && s["mount"]["tracking"] == false, "{s}");
    rig.place(-0.1);
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    rig.ahead.store(24 * 60, Ordering::SeqCst); // 24 minutes plus tard, sans nouveau pointage
    start().unwrap();
    let s = rig.idle();
    assert!(s["session"]["error"]["code"] == "meridian_reached" && s["session"]["frames"] == 0, "{s}");
    assert!(s["session"]["state"] == "stopped" && s["mount"]["tracking"] == false);
    // Sans le lieu, impossible de surveiller l'horizon et le méridien
    *lock(&rig.settings) = json!({});
    assert_eq!(code(start()), "location_required");
}

#[test]
fn un_arret_demande_garde_le_suivi() {
    let world = World { simulator: Box::new(|| Arc::new(Simulator::like_real(600.0))), ..night() };
    let (rig, folder) = (Rig::simulator(world), Folder::new());
    rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 240.0, 5)).unwrap();
    rig.wait(5.0, |s| s["camera"]["exposing"] == true);
    rig.stop_session();
    let s = rig.idle();
    assert!(s["session"]["state"] == "stopped" && s["mount"]["tracking"] == true, "{s}");
}

// --- pannes

/// Simulateur qui rate ses premières poses, ou dont le pilote a un défaut.
struct Faulty {
    inner: Simulator,
    failures: AtomicU64,
    broken: AtomicBool,
}

impl Driver for Faulty {
    fn name(&self) -> &'static str {
        "simulator"
    }
    fn speed(&self) -> f64 {
        self.inner.speed()
    }
    fn real(&self) -> bool {
        true
    }
    fn names(&self) -> Names {
        self.inner.names()
    }
    fn filters(&self) -> Vec<String> {
        self.inner.filters()
    }
    fn status(&self) -> State {
        self.inner.status()
    }
    fn abort(&self) -> Result<()> {
        self.inner.abort()
    }
    fn stop_tracking(&self) -> Result<()> {
        self.inner.stop_tracking()
    }
    fn slew(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()> {
        self.inner.slew(ra, dec, cancel)
    }
    fn park(&self, cancel: &Event) -> Result<()> {
        self.inner.park(cancel)
    }
    fn unpark(&self, cancel: &Event) -> Result<()> {
        self.inner.unpark(cancel)
    }
    fn move_focus(&self, position: i64, cancel: &Event) -> Result<()> {
        self.inner.move_focus(position, cancel)
    }
    fn select_filter(&self, index: usize, cancel: &Event) -> Result<()> {
        self.inner.select_filter(index, cancel)
    }
    fn expose(&self, seconds: f64, cancel: &Event) -> Result<Frame> {
        assert!(!self.broken.load(Ordering::SeqCst), "défaut du pilote (voulu par cet essai)");
        if self.failures.load(Ordering::SeqCst) > 0 {
            self.failures.fetch_sub(1, Ordering::SeqCst);
            return Err(Error::user("exposure_failed"));
        }
        self.inner.expose(seconds, cancel)
    }
}

#[test]
fn poses_ratees_et_defaut_du_pilote() {
    let faulty = Arc::new(Faulty { inner: Simulator::new(6000.0), failures: AtomicU64::new(2), broken: AtomicBool::new(false) });
    let (mine, folder) = (faulty.clone(), Folder::new());
    let rig = Rig::simulator(World { simulator: Box::new(move || mine.clone()), ..night() });
    let run = || {
        rig.start_session(&folder.0, "x", Some(TARGET), &plan("L", 1.0, 1)).unwrap();
        rig.idle()
    };
    // Deux ratés de suite sont tolérés, pas trois
    assert_eq!(run()["session"]["state"], "done");
    faulty.failures.store(3, Ordering::SeqCst);
    let s = run();
    assert!(s["session"]["state"] == "error" && s["session"]["error"]["code"] == "exposure_failed", "{s}");
    assert_eq!(s["mount"]["tracking"], false);
    // Même un défaut du programme ne laisse pas la monture en suivi, ni le télescope occupé
    faulty.broken.store(true, Ordering::SeqCst);
    let s = run();
    assert!(s["session"]["error"]["code"] == "unexpected" && s["mount"]["tracking"] == false, "{s}");
}

#[test]
fn une_mesure_ratee_ne_coute_pas_la_nuit() {
    let rig = RigManager::within(|| place(-2.0), |_| panic!("mesure impossible (voulu par cet essai)"), night());
    rig.connect("simulator", None, None).unwrap();
    rig.take_shot(&json!(1), None).unwrap();
    eventually(10.0, || rig.status()["activity"].is_null());
    let s = rig.status();
    assert!(s["shot"] == 1 && s["error"].is_null() && s["last"] == json!({"hfd": null, "stars": 0}), "{s}");
}
