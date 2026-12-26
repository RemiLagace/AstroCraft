//! Calculs du télescope, pour `tests/test_rust_rig.py` et `tests/test_rust_references.py`.
//!
//! - `sky` : lit `[[ra, dec, t, latitude, longitude], ...]`, rend les positions calculées ;
//! - `targets LATITUDE LONGITUDE T` : le catalogue du soir ;
//! - `render RA DEC FILTRE SECONDES NUMÉRO FLOU` : une pose simulée, en octets ;
//! - `session DOSSIER` : tout le parcours avec le simulateur, un état par ligne.

use astrocraft_core::Result;
use astrocraft_rig::{epoch, simulator, sky, RigManager};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| args[i].parse::<f64>().expect("un nombre");
    match args.first().map(String::as_str) {
        Some("sky") => positions(),
        Some("targets") => {
            println!("{}", json!(sky::targets(Some(n(1)), Some(n(2)), n(3))));
            Ok(())
        }
        Some("render") => {
            let data = simulator::render(n(1), n(2), n(3) as usize, n(4), n(5) as u32, n(6));
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            Ok(std::io::stdout().write_all(&bytes)?)
        }
        Some("session") => session(Path::new(&args[1])),
        _ => panic!("sky | targets | render | session"),
    }
}

fn positions() -> Result<()> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let rows: Vec<[f64; 5]> = serde_json::from_str::<Vec<Value>>(&text)?.iter()
        .map(|r| std::array::from_fn(|i| r[i].as_f64().expect("un nombre"))).collect();
    let out: Vec<Value> = rows.iter().map(|&[ra, dec, t, lat, lon]| {
        json!({
            "to_date": epoch::to_date(ra, dec, t), "from_date": epoch::from_date(ra, dec, t),
            "to_j2050": epoch::to_j2050(ra, dec), "from_j2050": epoch::from_j2050(ra, dec),
            "to_b1950": epoch::to_b1950(ra, dec), "from_b1950": epoch::from_b1950(ra, dec),
            "altaz": sky::altaz(ra, dec, t, lat, lon), "hour_angle": sky::hour_angle(ra, dec, t, lon),
            "sidereal": sky::sidereal(t, lon), "sun": sky::sun(t),
            "sun_separation": sky::sun_separation(ra, dec, t), "sun_altitude": sky::sun_altitude(t, lat, lon),
            "sun_on_path": sky::sun_on_path(ra, dec, (ra + 37.0 * lat).rem_euclid(360.0), dec / 2.0 + lat / 2.0, t),
        })
    }).collect();
    println!("{}", json!(out));
    Ok(())
}

/// Un lieu où il fait nuit et où une cible est haute, quelle que soit l'heure de l'essai.
fn good_place() -> (String, f64, f64) {
    let t = std::time::UNIX_EPOCH.elapsed().expect("une horloge").as_secs_f64();
    for c in sky::catalogue() {
        let (ra, dec) = (c["ra"].as_f64().unwrap(), c["dec"].as_f64().unwrap());
        for lon in (-180..180).step_by(10).map(f64::from) {
            if dec.abs() < 60.0 && sky::sun_altitude(t, dec, lon) < -10.0 && sky::altaz(ra, dec, t, dec, lon).0 > 50.0 {
                return (c["id"].as_str().unwrap().into(), dec, lon);
            }
        }
    }
    panic!("aucune cible");
}

fn session(folder: &Path) -> Result<()> {
    let (target, lat, lon) = good_place();
    let settings = json!({"latitude": lat, "longitude": lon});
    // La vraie mesure des étoiles est dans astrocraft-core ; ici, une réponse toute faite
    let rig = RigManager::new(move || settings.clone(), |a| json!({"hfd": 2.5, "stars": a.width}));
    let wait = |what: &str| {
        let start = Instant::now();
        loop {
            let s = rig.status();
            if s["activity"].is_null() {
                assert!(s["error"].is_null(), "{what} : {s}");
                println!("{}", json!({"step": what, "state": s}));
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "{what} : {s}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let post = |path: &str, body: Value| rig.call("POST", &format!("/api/rig/{path}"), &body);
    post("connect", json!({"driver": "simulator"}))?;
    wait("connect");
    post("goto", json!({"target": target}))?;
    wait("goto");
    post("focus", json!({"steps": -250}))?;
    wait("focus");
    post("shot", json!({"exposure": 5, "filter": "OIII"}))?;
    wait("shot");
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join("shot.jpg"), &*rig.shot_jpeg()?)?;
    let plan = json!([{"filter": "Ha", "exposure": 60, "count": 2}, {"filter": "L", "exposure": 10, "count": 1}]);
    rig.session(&folder.join("captures"), "Essai été", &json!({"target": target, "plan": plan}))?;
    wait("session");
    post("park", json!({}))?;
    wait("park");
    post("disconnect", json!({}))?;
    println!("{}", json!({"step": "disconnect", "state": rig.status()}));
    Ok(())
}
