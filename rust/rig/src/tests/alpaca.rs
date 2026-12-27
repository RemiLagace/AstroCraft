//! Pilote Alpaca contre le faux serveur de `scope`.

use super::scope::{pixel, Scope, Server, HEIGHT, WIDTH};
use super::*;
use crate::alpaca::{decode_bytes, decode_json, discover, AlpacaDriver, Fault, Picture};
use crate::epoch;
use astrocraft_core::fits::FitsImage;
use std::collections::{BTreeSet, HashSet};
use std::net::{Ipv4Addr, UdpSocket};

fn joined(scope: Scope, world: World) -> (Server, Rig) {
    let (server, rig) = (Server::start(scope), Rig::new(world));
    rig.connect("alpaca", Some("127.0.0.1"), Some(server.port as i64)).unwrap();
    (server, rig)
}

fn shot(rig: &Rig, exposure: f64, filter: Option<&str>) {
    rig.take_shot(&json!(exposure), filter).unwrap();
}

fn is_expected(p: &Picture) -> bool {
    (p.width, p.height, p.planes) == (WIDTH, HEIGHT, 1)
        && (0..HEIGHT).all(|y| (0..WIDTH).all(|x| p.data[y * WIDTH + x] as i32 == pixel(x, y)))
}

#[test]
fn image_axes_et_formats() {
    for element in [2, 3, 8, 9] {
        let scope = Scope { element, ..Scope::default() };
        assert!(is_expected(&decode_bytes(&scope.image_bytes(), 1.0).unwrap()), "{element}");
    }
    let text = json!({"Type": 2, "Rank": 2, "Value": Scope::image_json(), "ErrorNumber": 0, "ErrorMessage": "[]"});
    // Des crochets dans le message ne sont pas la fin de l'image
    assert!(is_expected(&decode_json(text.to_string().as_bytes(), 1.0).unwrap()));
    assert!(is_expected(&decode_json(serde_json::to_string_pretty(&text).unwrap().as_bytes(), 1.0).unwrap()));

    // Couleurs : [x][y][plan]
    let colour: Vec<Vec<Vec<i32>>> = (0..5).map(|x| (0..4).map(|y| (0..3).map(|c| 100 * x + 10 * y + c).collect()).collect()).collect();
    let p = decode_json(json!({"Value": colour}).to_string().as_bytes(), 1.0).unwrap();
    assert_eq!((p.width, p.height, p.planes), (5, 4, 3));
    assert_eq!(p.data[2 * 20 + 5 + 3], 312);
    // Caméra de plus de 16 bits, ramenée à l'échelle
    let deep = decode_json(b"{\"Value\": [[131070, -5], [65535.0, 1e9]]}", 0.5).unwrap();
    assert_eq!(deep.data, [65535, 32768, 0, 65535]);

    for bad in [&b""[..], &[1; 44], &Scope::default().image_bytes()[..500]] {
        assert!(matches!(decode_bytes(bad, 1.0), Err(Fault::Net(_) | Fault::Refusal { .. })));
    }
    for bad in ["{\"Value\": [[1, 2], [3]]}", "{\"Value\": [[1, 2]", "{\"Value\": [[1, x]]}", "{\"Value\": [1, 2]}"] {
        assert!(matches!(decode_json(bad.as_bytes(), 1.0), Err(Fault::Net(_))), "{bad}");
    }
    let refusal = decode_json(b"{\"Value\":null,\"ErrorNumber\":1035,\"ErrorMessage\":\"x\"}", 1.0);
    assert!(matches!(refusal, Err(Fault::Refusal { number: 0x40B, .. })));
}

#[test]
fn seance_complete() {
    let folder = Folder::new();
    let (server, rig) = joined(Scope::default(), night());
    let s = rig.status();
    assert_eq!((&s["driver"], &s["names"]["mount"]), (&json!("alpaca"), &json!("Faux Telescope")));
    assert_eq!((&s["filters"], &s["camera"]["width"], &s["last"]), (&json!(["L", "Ha"]), &json!(WIDTH), &Value::Null));
    assert_eq!(s["camera"]["temperature"], json!(12.3));
    // Lieu faux : corrigé. Heure déjà juste : laissée.
    assert!(server.scope().called("sitelatitude"));
    assert!(!server.scope().called("utcdate"));
    rig.focus(&json!(700)).unwrap(); // plus que MaxIncrement : en trois mouvements
    assert_eq!(rig.idle()["focuser"]["position"], 1700);
    assert_eq!(server.scope().count("move"), 3);

    let plan = json!([{"filter": "Ha", "exposure": 0.05, "count": 2}]);
    rig.start_session(&folder.0, "alpaca", Some(TARGET), &plan).unwrap();
    let s = rig.idle();
    assert_eq!((&s["session"]["state"], &s["filter"]), (&json!("done"), &json!("Ha")), "{s}");
    // EquatorialSystem = topocentrique : la monture a reçu la position de la date
    let (ra, dec) = {
        let scope = server.scope();
        (scope.ra * 15.0, scope.dec)
    };
    let date = epoch::to_date(RA, DEC, sys::now());
    assert!(sky::separation(ra, dec, date.0, date.1) < 1e-4 && sky::separation(ra, dec, RA, DEC) > 0.01);
    let (ra, dec) = (s["mount"]["ra"].as_f64().unwrap(), s["mount"]["dec"].as_f64().unwrap());
    assert!(sky::separation(ra, dec, RA, DEC) < 1e-4);

    let files = folder.files();
    assert_eq!(files.len(), 2);
    let image = FitsImage::open(&files[0]).unwrap();
    let pixels = image.read(0).unwrap();
    assert!((0..HEIGHT).all(|y| (0..WIDTH).all(|x| (pixels.at(x, y) * 65535.0).round() as i32 == pixel(x, y))));
    let h = &image.header;
    assert_eq!((h.text("BAYERPAT"), h.text("ROWORDER")), ("GRBG".into(), "TOP-DOWN".into()));
    assert_eq!((h.number("CCD-TEMP"), h.number("FOCALLEN")), (Some(12.34), Some(250.0)));
    assert!(has_no_place(h));

    rig.park().unwrap();
    assert_eq!(rig.idle()["mount"]["parked"], true);
    rig.unpark().unwrap();
    assert_eq!(rig.idle()["mount"]["parked"], false);
    rig.disconnect();
    let scope = server.scope();
    assert!(scope.connected.is_empty() && !scope.tracking);
}

#[test]
fn monture_j2000_sans_roue_ni_mise_au_point() {
    let mut scope = Scope { kinds: vec!["Telescope", "Camera"], system: 2, bytes: false, sensor: 0, chunked: true, ..Scope::default() };
    scope.absent.extend(["ccdtemperature", "lastexposurestarttime", "alignmentmode", "canpark"]);
    let (server, rig) = (Server::start(scope), Rig::new(night()));
    let s = rig.connect("alpaca", Some("http://127.0.0.1/"), Some(server.port as i64)).unwrap();
    assert_eq!((&s["filters"], &s["focuser"], &s["names"]["wheel"]), (&json!([]), &Value::Null, &Value::Null));
    assert!(s["camera"]["temperature"].is_null() && s["mount"]["altaz"] == false, "{s}");
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    let (ra, dec) = {
        let scope = server.scope();
        (scope.ra * 15.0, scope.dec)
    };
    assert!((ra - RA).abs() < 1e-9 && (dec - DEC).abs() < 1e-9);
    shot(&rig, 0.02, None);
    let s = rig.idle();
    assert!(s["error"].is_null() && s["shot"] == 1 && rig.shot_jpeg().unwrap().starts_with(b"\xff\xd8"));
    assert!(!rig.last().bayer() && rig.last().data[3 * WIDTH + 50] == 50003);
    assert_eq!(code(rig.focus(&json!(1))), "no_focuser");
}

/// B1950 et J2050 : la monture reçoit son propre repère, et nous relisons du J2000.
#[test]
fn autres_reperes() {
    for (system, expected) in [(3, epoch::to_j2050(RA, DEC)), (4, epoch::to_b1950(RA, DEC))] {
        let (server, rig) = joined(Scope { system, ..Scope::default() }, night());
        rig.goto_target(TARGET).unwrap();
        let m = rig.idle()["mount"].clone();
        let (ra, dec) = {
            let scope = server.scope();
            (scope.ra * 15.0, scope.dec)
        };
        assert!(sky::separation(ra, dec, expected.0, expected.1) < 1e-6 && sky::separation(ra, dec, RA, DEC) > 0.2);
        assert!(sky::separation(m["ra"].as_f64().unwrap(), m["dec"].as_f64().unwrap(), RA, DEC) < 1e-4);
    }
}

#[test]
fn erreurs_des_appareils() {
    let (server, rig) = joined(Scope::default(), night());
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    for (member, number) in [("imageready", 0x500), ("imagearray", 0x402)] {
        server.scope().error = Some((member, number));
        shot(&rig, 0.02, None);
        assert_eq!(rig.idle()["error"]["code"], "exposure_failed");
    }
    {
        // Une pose ratée n'arrête que la caméra : le suivi sert aux poses suivantes
        let mut scope = server.scope();
        assert!(scope.tracking && !scope.called("abortslew") && scope.called("abortexposure"));
        scope.error = None;
        scope.connected.remove("camera");
    }
    shot(&rig, 0.02, None);
    assert_eq!(rig.idle()["error"], json!({"code": "device_lost", "params": {"device": "Faux Camera"}}));
}

#[test]
fn arret_puis_serveur_perdu() {
    let (server, rig) = joined(Scope { slew_time: 60.0, ..Scope::default() }, night());
    rig.goto_target(TARGET).unwrap();
    eventually(5.0, || server.scope().goal.is_some());
    assert_eq!(rig.status()["mount"]["slewing"], true);
    let began = Instant::now();
    rig.stop().unwrap();
    let s = rig.wait(2.0, |s| s["activity"].is_null());
    assert!(began.elapsed().as_secs_f64() < 1.0);
    {
        let scope = server.scope();
        assert!(scope.goal.is_none() && !scope.tracking);
        // L'arrêt d'un mouvement peut rétablir le suivi : on le coupe toujours après. Le geste
        // interrompu envoie aussi ses arrêts, d'où l'ordre des derniers seulement.
        let last = |m: &str| scope.calls.iter().rposition(|c| c == m).unwrap();
        assert!(last("abortslew") < last("tracking"), "{:?}", scope.calls);
    }
    assert!(s["mount"]["tracking"] == false && s["error"].is_null(), "{s}");
    shot(&rig, 60.0, None);
    eventually(5.0, || server.scope().exposure.is_some());
    rig.stop().unwrap();
    rig.wait(2.0, |s| s["activity"].is_null());
    assert!(server.scope().exposure.is_none());
    shot(&rig, 60.0, None);
    eventually(5.0, || server.scope().exposure.is_some());
    drop(server);
    let s = rig.wait(8.0, |s| s["connected"] == false && s["activity"].is_null());
    assert_eq!(s["error"]["code"], "rig_connection_lost");
}

/// Un télescope en plein pointage, long ; vérifications rapprochées.
fn pointing() -> (Server, Rig) {
    let (server, rig) = joined(Scope { slew_time: 60.0, ..Scope::default() }, World { insist: [0.1, 0.4, 30.0], ..night() });
    rig.goto_target(TARGET).unwrap();
    eventually(5.0, || server.scope().goal.is_some());
    (server, rig)
}

fn stopped(server: &Server) -> bool {
    let scope = server.scope();
    scope.goal.is_none() && !scope.tracking
}

/// Deux arrêts (le nôtre et celui du pointage interrompu) se perdent : le suivant arrive.
#[test]
fn ordre_d_arret_perdu_puis_repete() {
    let (server, rig) = pointing();
    server.scope().lost = 6;
    rig.stop().unwrap();
    eventually(4.0, || stopped(&server));
    assert_eq!(server.scope().lost, 0);
    rig.wait(4.0, |s| s["activity"].is_null() && s["mount"]["slewing"] == false && s["error"].is_null());
    eventually(8.0, || rig.stop_confirmed());
    // Une fois l'arrêt confirmé, plus aucun ordre : la monture peut être relancée à la raquette
    server.scope().calls.clear();
    server.scope().tracking = true;
    pause(0.5);
    let scope = server.scope();
    assert!(scope.tracking && !scope.called("abortslew") && !scope.called("tracking"));
}

/// L'utilisateur le sait vite, et l'avertissement disparaît quand la monture répond enfin.
#[test]
fn arret_non_confirme() {
    let (server, rig) = pointing();
    server.scope().mute = true;
    rig.stop().unwrap();
    let s = rig.wait(8.0, |s| !s["error"].is_null() && s["activity"].is_null());
    assert_eq!(s["error"], json!({"code": "stop_unconfirmed", "params": {}}));
    assert!(server.scope().goal.is_some());
    server.scope().mute = false;
    rig.wait(8.0, |s| s["error"].is_null());
    assert!(stopped(&server));
}

#[test]
fn un_nouveau_pointage_n_est_pas_arrete() {
    let (server, rig) = pointing();
    server.scope().mute = true;
    rig.stop().unwrap();
    rig.idle();
    (server.scope().mute, server.scope().slew_time) = (false, 0.3);
    rig.goto_target(TARGET).unwrap();
    let s = rig.idle();
    pause(0.4);
    assert!(s["error"].is_null() && server.scope().tracking && server.scope().goal.is_none(), "{s}");
}

#[test]
fn debrancher_attend_l_arret() {
    let (server, rig) = pointing();
    server.scope().lost = 6;
    rig.disconnect();
    assert!(stopped(&server) && server.scope().connected.is_empty());
}

#[test]
fn l_arret_repete_ne_coupe_pas_une_photo() {
    let (server, rig) = pointing();
    server.scope().lost = 8;
    rig.stop().unwrap();
    rig.idle();
    shot(&rig, 60.0, None);
    eventually(5.0, || server.scope().exposure.is_some());
    eventually(5.0, || stopped(&server));
    assert!(server.scope().exposure.is_some() && rig.status()["activity"] == "shot");
}

/// Une lecture commencée avant l'arrêt répond après : elle ne doit pas rallumer le suivi à l'écran.
#[test]
fn une_reponse_en_retard_ne_cache_pas_l_arret() {
    let (server, rig) = joined(Scope::default(), night());
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    server.scope().slow = true;
    eventually(5.0, || server.scope().reading > 0);
    rig.stop().unwrap();
    assert!(!server.scope().tracking);
    let began = Instant::now();
    while began.elapsed().as_secs_f64() < 0.8 {
        assert_eq!(rig.status()["mount"]["tracking"], false, "après {:?}", began.elapsed());
        pause(0.005);
    }
}

/// Windows met deux secondes à refuser une connexion : la perte ne doit pas attendre autant de
/// refus qu'ailleurs.
#[test]
fn perte_vue_vite_si_les_refus_sont_lents() {
    let server = Server::start(Scope::default());
    let driver = AlpacaDriver::open("127.0.0.1", server.port, None).unwrap();
    driver.api().refuse.store(true, Ordering::Relaxed);
    eventually(8.0, || !crate::Driver::alive(&driver));
}

#[test]
fn injoignable() {
    let rig = Rig::new(night());
    let port = 1; // un port libéré serait vite repris par un autre essai
    match rig.connect("alpaca", Some("127.0.0.1"), Some(port as i64)) {
        Err(Error::User(e)) => assert_eq!((e.code.as_str(), e.params), ("alpaca_unreachable", json!({"host": "127.0.0.1", "port": port}))),
        other => panic!("{other:?}"),
    }
    let server = Server::start(Scope { kinds: vec!["Dome"], ..Scope::default() });
    assert_eq!(code(rig.connect("alpaca", Some("127.0.0.1"), Some(server.port as i64))), "alpaca_no_device");
    for (host, port) in [("a b", 80), ("a;b", 80), ("127.0.0.1", 0x10000), ("/", 80)] {
        assert_eq!(code(rig.connect("alpaca", Some(host), Some(port))), "invalid_address", "{host}");
    }
}

#[test]
fn decouverte() {
    for (server_name, shown) in [("Faux Seestar", "Faux Seestar"), ("ASCOM Alpaca", "Faux")] {
        let server = Server::start(Scope { server_name, ..Scope::default() });
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        // Port à part et boucle locale seulement : l'essai n'interroge pas le vrai réseau
        let ask = socket.local_addr().unwrap().port();
        let answers = [b"n'importe quoi".to_vec(), json!({"AlpacaPort": server.port}).to_string().into_bytes()];
        let reply = std::thread::spawn(move || {
            for answer in answers {
                let mut data = [0; 100];
                let (n, sender) = socket.recv_from(&mut data).unwrap();
                assert_eq!(&data[..n], b"alpacadiscovery1");
                socket.send_to(&answer, sender).unwrap();
            }
        });
        let found = discover(ask, &BTreeSet::from([Ipv4Addr::LOCALHOST])).unwrap();
        reply.join().unwrap();
        assert_eq!(json!(found), json!([{"host": "127.0.0.1", "port": server.port, "name": shown, "devices": [
            {"type": "mount", "name": "Faux Telescope"}, {"type": "camera", "name": "Faux Camera"},
            {"type": "wheel", "name": "Faux FilterWheel"}, {"type": "focuser", "name": "Faux Focuser"}]}]));
    }
}

/// Les essais ne parlent jamais au vrai réseau.
#[test]
fn aucune_diffusion_pendant_les_essais() {
    assert_eq!(sys::broadcasts(), BTreeSet::from([Ipv4Addr::LOCALHOST]));
}

// --- chien de garde

#[test]
fn chien_de_garde() {
    let low = Arc::new(AtomicU64::new(0));
    let sinking = low.clone();
    let altaz = Box::new(move |a, b, c, d, e| match sinking.load(Ordering::SeqCst) {
        0 => sky::altaz(a, b, c, d, e),
        _ => (10.0, 270.0),
    });
    // Équatoriale allemande
    let (server, rig) = (Server::start(Scope { alignment: 2, ..Scope::default() }), Rig::new(World { altaz, watch: 0.05, insist: [0.05, 5.0, 30.0], ..night() }));
    rig.place(-0.2);
    rig.connect("alpaca", Some("127.0.0.1"), Some(server.port as i64)).unwrap();
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    pause(0.3);
    assert!(rig.status()["error"].is_null() && server.scope().tracking); // rien à signaler
    rig.ahead.store(1800, Ordering::SeqCst);
    let s = rig.wait(8.0, |s| !s["error"].is_null() && s["activity"].is_null());
    assert!(s["error"]["code"] == "meridian_reached" && !server.scope().tracking);
    rig.ahead.store(0, Ordering::SeqCst);
    eventually(8.0, || rig.stop_confirmed()); // avant, il prendrait la suite pour un arrêt raté, et le répéterait
    server.scope().tracking = true; // relancé à la raquette, puis la cible descend
    pause(0.7); // après une alerte, il laisse la monture tranquille un moment
    low.store(1, Ordering::SeqCst);
    rig.wait(8.0, |s| s["error"]["code"] == "target_too_low" && s["activity"].is_null());
    assert!(!server.scope().tracking);
}

/// Pendant une photo d'essai aussi : la sécurité passe avant.
#[test]
fn chien_de_garde_pendant_une_photo() {
    let server = Server::start(Scope { alignment: 2, ..Scope::default() });
    let rig = Rig::new(World { watch: 0.05, ..night() });
    rig.place(-0.2);
    rig.connect("alpaca", Some("127.0.0.1"), Some(server.port as i64)).unwrap();
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    shot(&rig, 60.0, None);
    rig.ahead.store(1800, Ordering::SeqCst);
    eventually(8.0, || !server.scope().tracking);
    let s = rig.wait(2.0, |s| !s["error"].is_null());
    assert!(s["error"]["code"] == "meridian_reached" && s["activity"] == "shot");
}

#[test]
fn une_altazimutale_passe_le_meridien() {
    let server = Server::start(Scope::default()); // comme un télescope intelligent
    let rig = Rig::new(World { watch: 0.05, ..night() });
    rig.place(-0.2);
    rig.connect("alpaca", Some("127.0.0.1"), Some(server.port as i64)).unwrap();
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    rig.ahead.store(1800, Ordering::SeqCst);
    pause(1.5);
    assert!(rig.status()["error"].is_null() && server.scope().tracking);
}

// --- Seestar

/// Il démarre à 0, très bruité ; un gain déjà choisi est respecté.
#[test]
fn gain_du_seestar() {
    for (label, before, after) in [("Seestar S50 Pro_ab12 Telephoto", 0, 150), ("Seestar S50_ab12", 0, 80),
                                   ("Seestar S50 Pro_ab12 Telephoto", 200, 200), ("Autre", 0, 0)] {
        let (server, _rig) = joined(Scope { absent: HashSet::new(), label, gain: before, ..Scope::default() }, night());
        assert_eq!(server.scope().gain, after, "{label}");
    }
}

/// « Dark » bouche la caméra : jamais proposée, et quittée avant toute photo.
#[test]
fn position_opaque_de_la_roue() {
    let folder = Folder::new();
    let (server, rig) = joined(Scope { names: vec!["Dark", "IR", "LP"], ..Scope::default() }, night());
    let s = rig.status();
    assert!(s["filters"] == json!(["IR", "LP"]) && s["filter"].is_null() && s["mount"]["altaz"] == true);
    assert_eq!(code(rig.take_shot(&json!(0.05), Some("Dark"))), "unknown_filter");
    // Sans choix, un filtre utilisable reste en place
    for (filter, shown, wheel) in [(None, "IR", 1), (Some("LP"), "LP", 2), (None, "LP", 2)] {
        shot(&rig, 0.05, filter);
        assert_eq!(rig.idle()["filter"], shown);
        assert_eq!(server.scope().wheel, wheel);
    }
    server.scope().wheel = 0;
    rig.wait(5.0, |s| s["filter"].is_null());
    rig.start_session(&folder.0, "dark", Some(TARGET), &json!([{"exposure": 0.05, "count": 1}])).unwrap();
    assert!(rig.idle()["session"]["state"] == "done" && server.scope().wheel == 1);
}

/// « halt » sur un moteur immobile l'envoie en butée : seulement s'il bouge.
#[test]
fn arret_sans_perdre_la_mise_au_point() {
    let (server, rig) = joined(Scope::default(), night());
    rig.stop().unwrap();
    {
        let mut scope = server.scope();
        assert!(!scope.called("halt") && scope.focus == 1000);
        scope.focusing = true;
    }
    rig.stop().unwrap();
    {
        let mut scope = server.scope();
        assert!(scope.called("halt"));
        scope.calls.clear();
    }
    rig.disconnect();
    let scope = server.scope();
    assert!(!scope.called("halt") && scope.focus == 1000);
}

/// Oublier le gestionnaire (l'application se ferme) arrête la monture et débranche tout.
#[test]
fn quitter_arrete_la_monture() {
    let (server, rig) = joined(Scope::default(), night());
    rig.goto_target(TARGET).unwrap();
    rig.idle();
    assert!(server.scope().tracking);
    drop(rig);
    let scope = server.scope();
    assert!(!scope.tracking && scope.connected.is_empty());
    let last = |m: &str| scope.calls.iter().rposition(|c| c == m).unwrap();
    assert!(last("tracking") < last("connected")); // le suivi est coupé avant de débrancher
}
