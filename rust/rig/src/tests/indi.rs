//! Client INDI : protocole contre un faux serveur, puis pilotage des simulateurs officiels.

use super::*;
use crate::indi::{parse_number, Client, Item};
use crate::{epoch, xml};
use astrocraft_core::fits::{image_header, FitsImage};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};

include!("astropy.rs");

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for (i, group) in data.chunks(3).enumerate() {
        let v = group.iter().chain(&[0, 0]).take(3).fold(0u32, |v, b| v << 8 | *b as u32);
        for k in 0..4 {
            out.push(if k > group.len() { '=' } else { LETTERS[(v >> (18 - 6 * k) & 63) as usize] as char });
        }
        if i % 19 == 18 {
            out.push('\n');
        }
    }
    out
}

#[test]
fn nombres_et_epoque() {
    assert_eq!(parse_number("-0:30:00"), -0.5);
    assert_eq!(parse_number(" 12.25 "), 12.25);
    assert_eq!(parse_number("5 30 0"), 5.5);
    assert!(parse_number("zut").is_nan() && parse_number("").is_nan());
    let t = 1_790_000_000.0;
    let (ra, dec) = epoch::to_date(RA, DEC, t);
    let far = sky::separation(ra, dec, RA, DEC);
    assert!(far > 0.1 && far < 0.5); // 26 ans de précession
    let (ra, dec) = epoch::from_date(ra, dec, t);
    assert!(sky::separation(ra, dec, RA, DEC) < 1e-9);
}

/// Positions données par astropy 8 (TETE, FK5 J2050, FK4 B1950).
#[test]
fn epoques_comme_astropy() {
    let near = |a: (f64, f64), b: (f64, f64), limit: f64| {
        let far = sky::separation(a.0, a.1, b.0, b.1) * 3600.0;
        assert!(far < limit, "{far} secondes d'arc");
    };
    for (ra, dec, t, date) in ASTROPY_DATE {
        near(epoch::to_date(ra, dec, t), date, 0.1);
        near(epoch::from_date(date.0, date.1, t), (ra, dec), 0.1);
    }
    let (j2050, b1950) = ASTROPY_FIXED;
    near(epoch::to_j2050(RA, DEC), j2050, 0.01);
    near(epoch::from_j2050(j2050.0, j2050.1), (RA, DEC), 0.01);
    near(epoch::to_b1950(RA, DEC), b1950, 0.01);
    near(epoch::from_b1950(b1950.0, b1950.1), (RA, DEC), 0.01);
}

/// Messages découpés n'importe où, accents Latin-1, image compressée, suppression.
#[test]
fn flux_du_protocole() {
    let mut noise = crate::random::Random::new(&[1]);
    let image: Vec<u8> = (0..200_000).map(|_| noise.below(256) as u8).collect();
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&image).unwrap();
    let first = [
        &b"<defNumberVector device=\"M\" name=\"N\" state=\"Ok\"><defNumber name=\"A\" min=\"0\" max=\"9\">\n1:30:00\n\
           </defNumber></defNumberVector>\n<defTextVector device=\"M\" name=\"T\"><defText name=\"X\">\xe9t\xe9</defText>\
           </defTextVector><defBLOBVector device=\"M\" name=\"CCD1\"><defBLOB name=\"CCD1\"/></defBLOBVector>\
           <!-- a > b --><message device=\"M\" message=\"a &amp; b > c\"/>\
           <setBLOBVector device=\"M\" name=\"CCD1\" state=\"Ok\"><oneBLOB name=\"CCD1\" size=\"200000\" format=\".fits.z\">"[..],
        base64(&packed.finish().unwrap()).as_bytes(), b"</oneBLOB></setBLOBVector>"].concat();
    let second = b"<delProperty device=\"M\" name=\"T\"/><setNumberVector device=\"M\" name=\"N\" state=\"Busy\">\
                   <oneNumber name=\"A\">2</oneNumber></setNumberVector>";
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let c = Client::open("127.0.0.1", server.local_addr().unwrap().port()).unwrap();
    let (mut peer, _) = server.accept().unwrap();
    for part in first[..700].chunks(7) {
        peer.write_all(part).unwrap();
    }
    peer.write_all(&first[700..]).unwrap();
    let blob = c.wait(|v| Ok(v.get("M", "CCD1").and_then(|v| match v.first() {
        Some(Item::Blob(b)) => b.clone(),
        _ => None,
    })), 3.0, None).unwrap().unwrap();
    assert!(*blob.data == image);
    assert!(format!("{:?}", c.get(Some("M"), "T")).contains("Text(\"été\")"));
    peer.write_all(second).unwrap();
    eventually(3.0, || c.get(Some("M"), "N").is_some_and(|v| v.revision() == 2));
    assert!(c.get(Some("M"), "T").is_none());
    assert!(matches!(c.get(Some("M"), "N").unwrap().first(), Some(Item::Number(v)) if *v == 2.0));
    drop(peer); // le serveur raccroche : tout appel doit échouer proprement, sans bloquer
    eventually(3.0, || !c.alive());
    assert_eq!(code(c.wait(|_| Ok(None::<()>), 5.0, None)), "rig_connection_lost");
}

#[test]
fn xml_decoupe_partout() {
    let text = "<a x='1 > 0' y = \"&lt;&#233;&#x41;\"><b>un<![CDATA[<deux>]]></b><b/></a>\n<?z ?><!-- <a> --><c/>".as_bytes();
    for size in 1..=text.len() {
        let mut reader = xml::Reader::default();
        let list: Vec<_> = text.chunks(size).flat_map(|part| reader.feed(part).unwrap()).collect();
        assert_eq!((list.len(), list[0].children.len(), list[1].tag.as_str()), (2, 2, "c"));
        assert_eq!((list[0].get("x"), list[0].get("y")), (Some("1 > 0".into()), Some("<éA".into())));
        assert_eq!(list[0].children[0].text(), "un<deux>");
    }
    for bad in ["<a></b>", "</a>", "<a x=1></a>", "< >"] {
        assert!(xml::Reader::default().feed(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn injoignable() {
    assert_eq!(code(Rig::new(night()).connect("indi", Some("127.0.0.1"), Some(1))), "indi_unreachable");
}

// --- faux télescope : ce qu'il reçoit, et dans quel ordre

/// Monture, caméra et mise au point qui obéissent, sauf qu'un pointage vers le bas ne finit jamais.
struct Fake {
    port: u16,
    heard: Arc<Mutex<String>>,
}

const FAKE: &str = r#"
<defTextVector device="D" name="DRIVER_INFO"><defText name="DRIVER_INTERFACE">11</defText></defTextVector>
<defSwitchVector device="D" name="CONNECTION" state="Ok"><defSwitch name="CONNECT">On</defSwitch></defSwitchVector>
<defNumberVector device="D" name="EQUATORIAL_EOD_COORD" state="Idle"><defNumber name="RA" min="0" max="24">0</defNumber><defNumber name="DEC" min="-90" max="90">80</defNumber></defNumberVector>
<defNumberVector device="D" name="GEOGRAPHIC_COORD" state="Idle"><defNumber name="LAT">0</defNumber><defNumber name="LONG">0</defNumber><defNumber name="ELEV">12</defNumber></defNumberVector>
<defTextVector device="D" name="TIME_UTC" state="Idle"><defText name="UTC"></defText><defText name="OFFSET"></defText></defTextVector>
<defSwitchVector device="D" name="TELESCOPE_TRACK_STATE" state="Idle"><defSwitch name="TRACK_ON">Off</defSwitch><defSwitch name="TRACK_OFF">On</defSwitch></defSwitchVector>
<defSwitchVector device="D" name="TELESCOPE_ABORT_MOTION" state="Idle"><defSwitch name="ABORT">Off</defSwitch></defSwitchVector>
<defSwitchVector device="D" name="CCD_ABORT_EXPOSURE" state="Idle"><defSwitch name="ABORT">Off</defSwitch></defSwitchVector>
<defSwitchVector device="D" name="FOCUS_ABORT_MOTION" state="Idle"><defSwitch name="ABORT">Off</defSwitch></defSwitchVector>
<defNumberVector device="D" name="CCD_EXPOSURE" state="Idle"><defNumber name="CCD_EXPOSURE_VALUE" min="0.01" max="1000">0</defNumber></defNumberVector>
<defNumberVector device="D" name="ABS_FOCUS_POSITION" state="Idle"><defNumber name="FOCUS_ABSOLUTE_POSITION" min="0" max="9000">4000</defNumber></defNumberVector>
<defBLOBVector device="D" name="CCD1" state="Idle"><defBLOB name="CCD1"/></defBLOBVector>
"#;

fn picture() -> String {
    let mut h = image_header(16, 8, 6, 1);
    for (key, value) in [("BZERO", 32768.0), ("SITELAT", 45.5), ("SITELONG", -73.6), ("GAIN", 7.0)] {
        h.set(key, value);
    }
    h.set("OBSERVER", "Quelqu'un");
    let mut file = h.bytes();
    file.extend((0..48u16).flat_map(|v| ((v * 100) ^ 0x8000).to_be_bytes()));
    file.resize(5760, 0);
    base64(&file)
}

impl Fake {
    fn start() -> Fake {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(String::new()));
        let mine = heard.clone();
        std::thread::spawn(move || Fake::obey(server.accept().unwrap().0, &mine));
        Fake { port, heard }
    }

    fn obey(mut link: TcpStream, heard: &Mutex<String>) {
        let mut reader = xml::Reader::default();
        let mut chunk = [0; 4096];
        let mut exposures = 0;
        while let Ok(n @ 1..) = link.read(&mut chunk) {
            for e in reader.feed(&chunk[..n]).unwrap() {
                let name = e.get("name").unwrap_or_default();
                let values: Vec<_> = e.children.iter().map(|c| (c.get("name").unwrap(), c.text())).collect();
                let told = values.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
                lock(heard).push_str(&format!("{} {name} {told}\n", e.tag));
                let set = |state: &str, values: &[(String, String)]| {
                    let kind = e.tag.trim_start_matches("new").trim_end_matches("Vector");
                    let items: String = values.iter().map(|(k, v)| format!("<one{kind} name=\"{k}\">{v}</one{kind}>")).collect();
                    format!("<set{kind}Vector device=\"D\" name=\"{name}\" state=\"{state}\">{items}</set{kind}Vector>")
                };
                let answer = match name.as_str() {
                    "" if e.tag == "getProperties" => FAKE.to_string(),
                    "" => continue,
                    "EQUATORIAL_EOD_COORD" if values[1].1.parse::<f64>().unwrap() < 30.0 => set("Busy", &[]),
                    "TELESCOPE_TRACK_STATE" => set("Ok", &[("TRACK_ON".into(), if values[0].0 == "TRACK_ON" { "On" } else { "Off" }.into())]),
                    "CCD_EXPOSURE" => {
                        exposures += 1;
                        let blob = format!("<setBLOBVector device=\"D\" name=\"CCD1\" state=\"Ok\"><oneBLOB name=\"CCD1\" format=\".fits\">{}\
                                            </oneBLOB></setBLOBVector>", picture());
                        // La première image arrive bien trop tôt : c'est celle d'une pose précédente
                        if exposures > 1 {
                            pause(values[0].1.parse().unwrap());
                        }
                        set("Ok", &values) + &blob
                    }
                    _ => set("Ok", &values),
                };
                link.write_all(answer.as_bytes()).unwrap();
            }
        }
    }

    fn heard(&self) -> String {
        lock(&self.heard).clone()
    }
}

#[test]
fn faux_telescope() {
    let (fake, folder) = (Fake::start(), Folder::new());
    let rig = Rig::new(World { altaz: Box::new(|_, _, _, _, _| (60.0, 180.0)), ..night() });
    {
        let mut settings = lock(&rig.settings); // longitude de `place` : 2 h avant le méridien
        (settings["indi_host"], settings["indi_port"]) = (json!("127.0.0.1"), json!(fake.port));
    }
    let s = rig.connect("indi", None, None).unwrap(); // adresse des réglages
    assert_eq!(s["names"], json!({"mount": "D", "camera": "D", "wheel": null, "focuser": "D"}));
    assert_eq!(s["focuser"], json!({"position": 4000, "max": 9000, "moving": false}));
    let ready = || fake.heard().contains("enableBLOB");
    eventually(2.0, ready);
    let heard = fake.heard();
    assert!(heard.contains("GEOGRAPHIC_COORD LAT=50.703 LONG=") && heard.contains("ELEV=12") && heard.contains("TIME_UTC OFFSET="), "{heard}");

    rig.goto_target(TARGET).unwrap();
    rig.idle();
    let s = rig.wait(5.0, |s| s["mount"]["tracking"] == true); // une fois confirmé par le serveur
    assert!(s["error"].is_null() && (s["mount"]["ra"].as_f64().unwrap() - RA).abs() < 1e-4, "{s}");

    // Une image arrivée trop tôt est refusée ; l'arrêt coupe tout, le suivi en dernier
    rig.take_shot(&json!(20), None).unwrap();
    eventually(5.0, || fake.heard().contains("CCD_EXPOSURE CCD_EXPOSURE_VALUE=20"));
    pause(0.3);
    assert_eq!(rig.status()["activity"], "shot");
    rig.stop().unwrap();
    let s = rig.wait(2.0, |s| s["activity"].is_null());
    assert!(s["error"].is_null() && s["shot"] == 0, "{s}");
    rig.wait(2.0, |s| s["mount"]["tracking"] == false);
    let heard = fake.heard();
    let order = ["TELESCOPE_ABORT_MOTION", "CCD_ABORT_EXPOSURE", "FOCUS_ABORT_MOTION", "TRACK_OFF=On"].map(|w| heard.find(w).unwrap());
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{heard}");

    // Pointage sans fin, interrompu
    rig.goto(&json!(RA), &json!(10)).unwrap();
    eventually(5.0, || rig.mount().slewing);
    rig.stop().unwrap();
    rig.wait(2.0, |s| s["activity"].is_null());

    // Le lieu et le nom écrits par la caméra ne sont pas recopiés
    rig.start_session(&folder.0, "indi", Some(TARGET), &json!([{"exposure": 0.05, "count": 1}])).unwrap();
    let s = rig.idle();
    assert_eq!(s["session"]["state"], "done", "{s}");
    let image = FitsImage::open(&folder.files()[0]).unwrap();
    assert!(has_no_place(&image.header) && image.header.number("GAIN") == Some(7.0));
    assert_eq!((image.width, image.height, image.header.text("INSTRUME")), (8, 6, "D".into()));
}

// --- simulateurs officiels, s'ils sont installés

const DRIVERS: [&str; 4] = ["indi_simulator_telescope", "indi_simulator_ccd", "indi_simulator_wheel", "indi_simulator_focus"];

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg(self.0.id().to_string()).status(); // il arrête ses pilotes
        let _ = self.0.wait();
    }
}

#[test]
fn simulateurs_officiels() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let present = |name: &str| std::env::split_paths(&path).any(|p| p.join(name).exists());
    if !present("indiserver") || !DRIVERS.iter().all(|d| present(d)) {
        return eprintln!("indiserver absent");
    }
    // Dossier personnel à part : INDI y écrit ses réglages, pas dans ceux de l'utilisateur
    let (home, folder, port) = (Folder::new(), Folder::new(), free_port());
    let process = Command::new("indiserver").args(["-p", &port.to_string(), "-u"]).arg(home.0.join("socket")).args(DRIVERS)
        .env("HOME", &home.0).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let process = Killed(process);
    eventually(5.0, || TcpStream::connect(("127.0.0.1", port)).is_ok());

    // Près du pôle et 4 h après le méridien : c'est là que démarre la monture simulée, lente
    let (ra, dec) = (RA, 75.0);
    let rig = Rig::new(night());
    let lon = (ra + 62.0 - sky::sidereal(sys::now(), 0.0) + 180.0).rem_euclid(360.0) - 180.0;
    *lock(&rig.settings) = json!({"latitude": 45.0, "longitude": lon});
    let idle = |seconds: f64| rig.wait(seconds, |s| s["activity"].is_null());
    let s = rig.connect("indi", Some("127.0.0.1"), Some(port as i64)).unwrap();
    assert_eq!(s["names"], json!({"mount": "Telescope Simulator", "camera": "CCD Simulator", "wheel": "Filter Simulator",
                                  "focuser": "Focuser Simulator"}));
    let filters = s["filters"].as_array().unwrap();
    assert!(["R", "G", "B", "Ha", "OIII", "SII", "L"].iter().all(|f| filters.contains(&json!(f))), "{filters:?}");
    if s["mount"]["parked"] == true {
        rig.unpark().unwrap();
        idle(20.0);
    }
    // Pointage : la monture reçoit bien la position de la date, et nous relisons du J2000
    rig.goto(&json!(ra), &json!(dec)).unwrap();
    let s = idle(40.0);
    assert!(s["error"].is_null() && s["mount"]["tracking"] == true, "{s}");
    let far = |s: &Value, dec: f64| sky::separation(s["mount"]["ra"].as_f64().unwrap(), s["mount"]["dec"].as_f64().unwrap(), ra, dec);
    assert!(far(&s, dec) < 0.02);

    let before = s["focuser"]["position"].as_i64().unwrap();
    rig.focus(&json!(500)).unwrap();
    assert_eq!(idle(20.0)["focuser"]["position"], before + 500);

    rig.start_session(&folder.0, "indi", None, &json!([{"filter": "Ha", "exposure": 0.2, "count": 2}])).unwrap();
    let s = idle(30.0);
    assert!(s["session"]["state"] == "done" && s["session"]["frames"] == 2 && s["filter"] == "Ha", "{s}");
    assert!(rig.shot_jpeg().unwrap().starts_with(b"\xff\xd8"));
    let files = folder.files();
    assert!(files.len() == 2 && files[0].starts_with(folder.0.join("indi/Ha")));
    let image = FitsImage::open(&files[0]).unwrap();
    assert_eq!((&s["camera"]["width"], &s["camera"]["height"]), (&json!(image.width), &json!(image.height)));
    assert!(has_no_place(&image.header) && !image.header.text("INSTRUME").is_empty());

    // Arrêt d'urgence pendant un long pointage, puis pendant une longue pose
    rig.goto(&json!(ra), &json!(dec - 40.0)).unwrap();
    eventually(5.0, || rig.mount().slewing);
    rig.stop().unwrap();
    let s = idle(3.0);
    assert!(s["mount"]["tracking"] == false && far(&s, dec - 40.0) > 1.0, "{s}");
    rig.take_shot(&json!(30), None).unwrap();
    rig.wait(5.0, |s| s["camera"]["exposing"] == true);
    pause(0.3);
    rig.stop().unwrap();
    assert!(idle(3.0)["error"].is_null());
    rig.take_shot(&json!(0.1), None).unwrap(); // l'image interrompue ne doit pas être prise pour celle-ci
    assert!(idle(20.0)["error"].is_null());

    // Serveur coupé en pleine pose : erreur claire, aucun blocage
    rig.take_shot(&json!(30), None).unwrap();
    rig.wait(5.0, |s| s["camera"]["exposing"] == true);
    drop(process);
    rig.wait(5.0, |s| s["connected"] == false);
    let s = idle(3.0);
    assert!(s["error"]["code"] == "rig_connection_lost" && s["mount"].is_null(), "{s}");
    rig.stop().unwrap();
    rig.disconnect();
}
