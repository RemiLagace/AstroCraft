//! Archives publiques, sans réseau : réponses enregistrées et petits fichiers fabriqués.
//! Mêmes cas que `tests/test_archives.py`, et comparaison avec astropy (`data/fabriquer.py`).

use crate::net::{self, Answer, Ask, Net};
use crate::sets::{FileRef, Filter, Place, Set, Target};
use crate::wcs::Wcs;
use crate::{cards, catalogue, convert, download, lco, place, preview, space, Archives, Part, Watch, MAX_PER_FILTER};
use astrocraft_core::fits::{image_header, Card, FitsImage, Header};
use astrocraft_core::{json, Error, Job, Result, Value};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const LCO: &str = include_str!("../../../tests/data/lco-m51.json");
const HST: &str = include_str!("../../../tests/data/mast-hst-m16.json");
const JWST: &str = include_str!("../../../tests/data/mast-jwst-m16.json");
const LOOKUP: &str = include_str!("../../../tests/data/mast-nom-m51.json");
const MOSAIC: &[u8] = include_bytes!("data/mosaique.fits");
const EXPOSURE: &[u8] = include_bytes!("data/rice-1.fits.fz");

/// Remplace Internet ; `asked` note chaque demande.
#[derive(Clone, Default)]
struct Fake {
    asked: Arc<Mutex<Vec<String>>>,
    /// Réponse abîmée pour les poses dont le numéro finit par ce chiffre
    broken: Option<char>,
}

impl Fake {
    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

/// Relevé du ciel : entiers de 16 bits, position par CDELT.
fn plate() -> Vec<u8> {
    let mut h = image_header(16, 64, 64, 1);
    for (key, value) in [("CTYPE1", "RA---TAN"), ("CTYPE2", "DEC--TAN")] {
        h.set(key, value);
    }
    for (key, value) in [("CRVAL1", 202.47), ("CRVAL2", 47.2), ("CRPIX1", 32.0), ("CRPIX2", 32.0), ("CDELT1", -1.0 / 3600.0),
                         ("CDELT2", 1.0 / 3600.0)] {
        h.set(key, value);
    }
    let mut out = h.bytes();
    out.extend((0..64 * 64).flat_map(|i| (1000 + (i * 7919 % 8000) as i16).to_be_bytes()));
    out.resize(out.len().next_multiple_of(cards::BLOCK), 0);
    out
}

impl Net for Fake {
    fn open(&self, ask: Ask) -> Result<Answer> {
        assert!(net::allowed(ask.url));
        let data = String::from_utf8(ask.data.unwrap_or_default().to_vec()).unwrap();
        self.asked.lock().unwrap().push(format!("{} {data} {:?}", ask.url, ask.span));
        let body: Vec<u8> = if ask.url == net::MAST {
            if data.contains("Name.Lookup") {
                if data.to_lowercase().contains("whirlpool") { LOOKUP.into() } else { br#"{"resolvedCoordinate":[],"status":""}"#.into() }
            } else if data.contains("JWST") {
                JWST.into()
            } else {
                HST.into()
            }
        } else if ask.url.starts_with(space::FILE) {
            MOSAIC.into()
        } else if let Some(rest) = ask.url.strip_prefix(lco::FRAMES) {
            if let Some(id) = rest.strip_suffix('/') {
                json!({"url": format!("https://archive-lco-global.s3.us-west-2.amazonaws.com/{id}.fits.fz")}).to_string().into()
            } else if rest.contains("offset=0") && !rest.contains("primary_optical_element") {
                LCO.into()
            } else {
                br#"{"results":[]}"#.into()
            }
        } else if ask.url.contains("archive-lco-global") {
            let bad = self.broken.is_some_and(|c| ask.url.ends_with(&format!("{c}.fits.fz")));
            if bad { b"SIMPLE  = pas un FITS".to_vec() } else { EXPOSURE.into() }
        } else {
            plate()
        };
        let (status, range, body) = match ask.span {
            Some((from, to)) => {
                let end = (to as usize).min(body.len());
                (206, format!("bytes {from}-{}/{}", end - 1, body.len()), body[from as usize..end].to_vec())
            }
            None => (200, String::new(), body),
        };
        Ok(Answer { status, range, length: Some(body.len() as u64), body: Box::new(Cursor::new(body)) })
    }
}

fn archives() -> (Archives, Fake) {
    let fake = Fake::default();
    (Archives::with(Box::new(fake.clone())), fake)
}

/// Dossier provisoire, effacé à la fin.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let path = std::env::temp_dir().join(format!("astrocraft-archives-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn code<T>(r: Result<T>) -> String {
    r.err().expect("une erreur").as_value()["code"].as_str().unwrap().into()
}

fn m16() -> Target {
    Target { name: "M16".into(), ra: 274.7, dec: -13.807, size: Some(0.58) }
}

fn names(set: &Value) -> Vec<&str> {
    set["filters"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect()
}

// --------------------------------------------------------------- position

#[test]
fn nom_ou_coordonnees() {
    let (a, net) = archives();
    assert_eq!(a.resolve("m 51").unwrap().name, "M51");
    assert_eq!(a.resolve("Nébuleuse de l’Aigle").unwrap().name, "M16");
    assert_eq!(a.resolve("202.47 -47.2").unwrap().dec, -47.2);
    for text in ["13:29:52.7 +47:11:43", "13:29:52.7 47:11:43", "13h29m52.7s +47°11′43″", " 13 29 52.7,47 11\t43 "] {
        let p = a.resolve(text).unwrap();
        assert!((p.ra - 202.4696).abs() < 1e-3 && (p.dec - 47.1953).abs() < 1e-3, "{text} : {p:?}");
    }
    assert!(a.resolve("13:29:52 −47:11:43").unwrap().dec < -47.0);
    assert_eq!(code(a.resolve("400 95")), "invalid_coordinates");
    assert_eq!(code(a.resolve(" \u{200b} ")), "archive_not_found");
    assert_eq!(net.count(), 0); // les cibles connues ne demandent rien à personne
    assert!((a.resolve("Whirlpool").unwrap().ra - 202.4696).abs() < 1e-3);
    a.resolve("Whirlpool").unwrap();
    assert_eq!(net.count(), 1); // gardé en mémoire
    assert_eq!(code(a.resolve("zzqqxx")), "archive_not_found");
}

// --------------------------------------------------------------- recherche

#[test]
fn ensembles_lco() {
    let (a, net) = archives();
    let answer = a.search("M51", "lco").unwrap();
    let sets = answer["sets"].as_array().unwrap();
    assert!(!sets.is_empty() && sets.iter().all(|s| s["kind"] == "exposures"));
    assert!(sets.iter().any(|s| names(s) == ["R", "G", "B"]));
    let sloan = sets.iter().find(|s| s["credit"].as_str().unwrap().contains("LCOEPO2024B-009")).unwrap();
    let pairs: Vec<_> = sloan["filters"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["original"].as_str().unwrap())).collect();
    assert_eq!(pairs, [("R", "ip"), ("G", "rp"), ("B", "gp")]);
    for s in sets {
        assert!(s["credit"].as_str().unwrap().ends_with("CC BY-NC 4.0"));
        let filters = s["filters"].as_array().unwrap();
        assert!(filters.iter().all(|f| f["count"].as_u64().unwrap() >= lco::MIN_COUNT as u64));
        let sum: u64 = filters.iter().map(|f| f["count"].as_u64().unwrap() * f["bytes"].as_u64().unwrap()).sum();
        assert_eq!(s["bytes"], sum);
    }
    let before = net.count();
    a.search("M51", "lco").unwrap();
    assert_eq!(net.count(), before); // gardé en mémoire
}

/// Deux objets d'un même programme ne doivent jamais partager un numéro.
#[test]
fn meme_programme_autre_objet() {
    let frames: Value = serde_json::from_str(LCO).unwrap();
    let here = Target { name: "A".into(), ra: 202.47, dec: 47.195, size: None };
    let keys = |t: &Target| lco::group(t, frames["results"].as_array().unwrap()).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    let (one, two) = (keys(&here), keys(&Target { ra: 204.25, ..here.clone() }));
    assert!(!one.is_empty() && one.iter().all(|k| !two.contains(k)));
}

#[test]
fn noms_des_filtres() {
    let ours = |list: &[&str]| {
        let names = lco::names(&list.iter().map(|s| s.to_string()).collect());
        list.iter().map(|o| names[*o].clone()).collect::<Vec<_>>()
    };
    assert_eq!(ours(&["rp", "V", "B", "H-Alpha", "ip"]), ["R", "G", "B", "Ha", "ip"]);
    assert_eq!(ours(&["gp", "rp"]), ["G", "R"]);
    assert_eq!(space::filter("F444W;F470N", true), Some(("F470N".into(), 4700)));
    assert_eq!(space::filter("detection", false), None);
}

#[test]
fn ensembles_spatiaux() {
    for (source, wanted) in [("jwst", ["F090W", "F187N", "F444W"]), ("hst", ["Ha", "OIII", "SII"])] {
        let sets: Vec<Value> = archives().0.find(&m16(), source).unwrap().iter().map(|s| s.value()).collect();
        assert!(sets.iter().all(|s| s["kind"] == "finished"));
        assert!(sets.iter().any(|s| wanted.iter().all(|w| names(s).contains(w))), "{source}");
        // Seule l'image compte dans la taille, pas l'erreur ni le poids
        let size = sets[0]["filters"][0]["bytes"].as_u64().unwrap() as usize;
        assert!(80 * 90 * 4 < size && size < MOSAIC.len() / 2);
    }
}

#[test]
fn aucune_adresse_vers_l_interface() {
    let (a, _) = archives();
    for source in ["lco", "jwst", "hst", "sky"] {
        let text = a.search("M16", source).unwrap().to_string();
        assert!(!text.contains("http") && !text.contains("mast:"));
    }
    assert_eq!(code(a.search("M16", "ailleurs")), "invalid");
}

// --------------------------------------------------------------- téléchargement

#[test]
fn poses_dans_un_projet() {
    let (a, net) = archives();
    let project = Temp::new("Secret");
    let found = a.search("M51", "lco").unwrap();
    let chosen = found["sets"].as_array().unwrap().iter().find(|s| names(s).len() >= 3).unwrap();
    let choice = a.choose(&json!({"set": chosen["id"], "per_filter": 2})).unwrap();
    let job = Job::new("t", "t");
    let done = a.download(&choice, &project.0, &Part { job: &job, start: 0.0, end: 0.8 }).unwrap();
    assert_eq!((&done["files"], &done["failed"]), (&json!(2 * names(chosen).len()), &json!(0)));
    assert!(job.as_value()["progress"].as_f64().unwrap() <= 0.8);
    let folder = Path::new(done["folder"].as_str().unwrap());
    assert_eq!(folder.parent().unwrap().parent().unwrap(), project.0);
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().strip_suffix(".fits").unwrap();
        assert!(name.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)));
        let image = FitsImage::open(&path).unwrap();
        assert_eq!((image.width, image.height, image.channels), (70, 64, 1));
        let h = &image.header;
        assert_eq!((h.text("CALSTAT"), h.number("GAIN"), h.text("TELESCOP")), ("BDF".into(), Some(1.0), "0m4-36".into()));
        assert_eq!((h.text("CREDIT"), h.number("EXPTIME")), (chosen["credit"].as_str().unwrap().into(), Some(60.0)));
        assert!(!h.text("ORIGFILT").is_empty());
    }
    // Rien de personnel n'est parti, pas même le nom du projet
    assert!(!net.asked.lock().unwrap().iter().any(|t| t.to_lowercase().contains("secret")));

    let changes = choice.changes(&project.0, &json!({"folders": ["/ailleurs"], "credits": []}));
    assert_eq!(changes, json!({"folders": ["/ailleurs", done["folder"]], "credits": [chosen["credit"]]}));
    let inside = json!({"folders": [project.0.to_str().unwrap()], "credits": [chosen["credit"]]});
    assert_eq!(choice.changes(&project.0, &inside), json!({}));

    // Refaire la même demande ne retélécharge rien
    let before = net.count();
    assert_eq!(a.download(&choice, &project.0, &job).unwrap()["files"], 0);
    assert_eq!(net.count(), before);
}

#[test]
fn une_pose_illisible_n_empeche_pas_les_autres() {
    let probe = archives().0.find(&Archives::default().resolve("M51").unwrap(), "lco").unwrap();
    let set = probe.iter().find(|s| s.files() >= 9).unwrap();
    let last = |f: &FileRef| f.id.to_string().chars().last().unwrap();
    let ids: Vec<char> = set.filters.iter().flat_map(|f| &f.files).map(last).collect();
    let bad = ids.iter().filter(|c| **c == ids[0]).count();
    let fake = Fake { broken: Some(ids[0]), ..Fake::default() };
    let folder = Temp::new("illisible");
    let done = download::download(&fake, set, None, 100, &folder.0, &Job::new("t", "t"), u64::MAX).unwrap();
    assert_eq!((done["failed"].as_u64().unwrap() as usize, done["files"].as_u64().unwrap() as usize), (bad, ids.len() - bad));
    assert!(std::fs::read_dir(&folder.0).unwrap().all(|f| f.unwrap().path().extension().unwrap() == "fits"));
}

#[test]
fn image_finie() {
    for source in ["jwst", "sky"] {
        let (a, net) = archives();
        let folder = Temp::new(source);
        let set = a.find(&m16(), source).unwrap()[0].clone();
        let before = net.count();
        download::download(&net, &set, None, 1, &folder.0, &Job::new("t", "t"), u64::MAX).unwrap();
        let paths: Vec<PathBuf> = std::fs::read_dir(&folder.0).unwrap().map(|f| f.unwrap().path()).collect();
        assert_eq!(paths.len(), set.filters.len());
        let image = FitsImage::open(&paths[0]).unwrap();
        assert_eq!(image.header.int("STACKCNT"), Some(1));
        let wcs = Wcs::read(&image.header).unwrap();
        if source == "jwst" {
            assert_eq!((image.width, image.height), (80, 60)); // bords vides retirés
            assert!(image.read(0).unwrap().data.iter().all(|v| v.is_finite()));
            let (x, y) = wcs.to_pixel(202.47, 47.2);
            assert!((x + 1.0 - 35.0).abs() < 1e-3 && (y + 1.0 - 30.0).abs() < 1e-3, "{x} {y}");
            assert!(net.asked.lock().unwrap()[before..].iter().all(|t| t.contains("Some(")));
        }
    }
}

/// Annule la tâche au troisième fichier.
struct Stopper(Job);

impl Watch for Stopper {
    fn report(&self, progress: f64, code: &str, params: Value) -> Result<()> {
        if params["done"].as_u64().unwrap_or(0) >= 3 {
            self.0.cancel();
        }
        self.0.report(progress, code, params)
    }

    fn check(&self) -> Result<()> {
        self.0.check()
    }
}

#[test]
fn annuler_ne_laisse_rien() {
    let (a, net) = archives();
    let folder = Temp::new("annuler");
    let sets = a.find(&a.resolve("M51").unwrap(), "lco").unwrap();
    let set = sets.iter().find(|s| s.files() >= 9).unwrap();
    let to = folder.0.join("x");
    let stop = || Stopper(Job::new("t", "t"));
    assert!(matches!(download::download(&net, set, None, 12, &to, &stop(), u64::MAX), Err(Error::Cancelled)));
    assert!(!to.exists());
    // Un dossier qui existait garde ce qu'il avait, et rien d'autre
    std::fs::create_dir(&to).unwrap();
    std::fs::write(to.join("ancien.fits"), "x").unwrap();
    assert!(download::download(&net, set, None, 12, &to, &stop(), u64::MAX).is_err());
    let left: Vec<_> = std::fs::read_dir(&to).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(left, ["ancien.fits"]);
}

#[test]
fn limites() {
    let (a, net) = archives();
    let folder = Temp::new("limites");
    let set = a.find(&a.resolve("M51").unwrap(), "lco").unwrap()[0].clone();
    let to = folder.0.join("x");
    assert_eq!(code(download::download(&net, &set, None, 12, &to, &Job::new("t", "t"), 10)), "archive_too_big");
    assert!(!to.exists());
    assert_eq!(code(download::plan(&set, Some(&["inconnu".into()]), 5, &to)), "invalid");
    let full = download::check_disk(10, 1000).err().unwrap().as_value();
    assert_eq!(full, json!({"code": "disk_full", "params": {"need": 0.1, "free": 0.0}}));
    for (body, field) in [(json!({}), "set"), (json!({"set": set.id, "per_filter": 0}), "per_filter"),
                          (json!({"set": set.id, "per_filter": MAX_PER_FILTER + 1}), "per_filter"),
                          (json!({"set": set.id, "filters": [1]}), "filters.0"), (json!({"set": set.id, "filters": []}), "filters")] {
        assert_eq!(a.choose(&body).err().unwrap().as_value()["params"]["field"], field, "{body}");
    }
    assert_eq!(code(a.choose(&json!({"set": "inconnu"}))), "archive_expired");
}

#[test]
fn fichier_hostile() {
    let mut h = Header::default();
    h.set("NAXIS1", 1_000_000);
    h.set("NAXIS2", 1_000_000);
    assert!(convert::check_image(&h).is_err());
    assert_eq!(download::file_name("../../x", "/etc/passwd\0"), "x_etc-passwd.fits");
    assert!(preview::shrink(b"GIF89a", 640).is_err());
    assert!(preview::shrink(b"\xff\xd8\xff\xe0 abime", 640).is_err());
    // Un fichier coupé ou abîmé est une erreur, jamais un arrêt brutal
    let folder = Temp::new("hostile");
    let (from, to) = (folder.0.join("a"), folder.0.join("b.fits"));
    let (set, filter) = sample();
    for n in (0..EXPOSURE.len()).step_by(997) {
        std::fs::write(&from, &EXPOSURE[..n]).unwrap();
        assert!(n > 14000 || convert::write_exposure(&from, &to, &filter, &set).is_err(), "coupé à {n}");
        let mut bytes = EXPOSURE.to_vec();
        bytes[n] ^= 0x55;
        std::fs::write(&from, bytes).unwrap();
        let _ = convert::write_exposure(&from, &to, &filter, &set);
    }
}

#[test]
fn apercu_seulement_par_numero() {
    let (a, net) = archives();
    for id in ["inconnu", "https://mast.stsci.edu/x"] {
        assert_eq!(code(a.preview(id)), "archive_expired");
    }
    assert_eq!(net.count(), 0);
}

#[test]
fn apercu_reduit() {
    let pixels: Vec<u8> = (0..900 * 600).flat_map(|i| [(i % 900 / 4) as u8, 40, 200]).collect();
    let big = astrocraft_core::pictures::jpeg(&pixels, 900, 600, 95).unwrap();
    let small = preview::shrink(&big, 640).unwrap();
    assert!(small.starts_with(b"\xff\xd8\xff"));
    let mut read = zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(&small));
    read.decode_headers().unwrap();
    assert_eq!(read.dimensions(), Some((640, 427)));
}

#[test]
fn suggestions_connues() {
    assert_eq!(place::suggestions().len(), 6);
    assert_eq!(archives().0.sources()["sources"].as_array().unwrap().len(), 4);
}

// --------------------------------------------------------------- comparaison avec astropy

fn sample() -> (Set, Filter) {
    let credit = "Images taken with the 0.4 m telescopes operated by Las Cumbres Observatory, program L'essai. CC BY-NC 4.0";
    let set = Set { source: "jwst", title: "M51".into(), telescope: "Webb".into(), instrument: "NIRCAM".into(),
                    date: Some("2023-06-08".into()), credit: credit.into(), ..Set::default() };
    let filter = Filter { name: "R".into(), original: "rp".into(), wavelength: None, exposure: 773.0, bytes: None, chosen: true, files: vec![] };
    (set, filter)
}

/// Compare carte par carte, pour un message lisible, puis octet par octet.
fn same_file(path: &Path, wanted: &[u8]) {
    let got = std::fs::read(path).unwrap();
    for (a, b) in got.chunks(80).zip(wanted.chunks(80)).take_while(|(_, b)| !b.starts_with(b"END ")) {
        assert_eq!(String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    }
    assert!(got == wanted, "pixels différents");
}

#[test]
fn fichiers_identiques_a_ceux_de_python() {
    let folder = Temp::new("identiques");
    let (from, to) = (folder.0.join("a.part"), folder.0.join("b.fits"));
    let (set, mut filter) = sample();
    std::fs::write(&from, EXPOSURE).unwrap();
    convert::write_exposure(&from, &to, &filter, &set).unwrap();
    same_file(&to, include_bytes!("data/rice-1-attendu.fits"));

    let primary = Header::parse(MOSAIC).unwrap().0;
    let start = 2880;
    let (header, size) = Header::parse(&MOSAIC[start..]).unwrap();
    let data = cards::data_size(&header).unwrap() as usize;
    std::fs::write(&from, &MOSAIC[start..start + size + data]).unwrap();
    (filter.name, filter.original) = ("F187N".into(), "F187N".into());
    let file = FileRef { place: Some(Arc::new(Place { start: 0, header: 0, data: 0, primary })), ..FileRef::default() };
    convert::write_finished(&from, &to, &file, &filter, &set, convert::FINISHED_PIXELS).unwrap();
    same_file(&to, include_bytes!("data/mosaique-attendu.fits"));

    // Réduite trois fois : numpy additionne en 32 bits, nous en 64, d'où un écart d'arrondi
    convert::write_finished(&from, &to, &file, &filter, &set, 1000).unwrap();
    let wanted = folder.0.join("c.fits");
    std::fs::write(&wanted, include_bytes!("data/mosaique-reduite.fits")).unwrap();
    let (got, wanted) = (FitsImage::open(&to).unwrap(), FitsImage::open(&wanted).unwrap());
    assert_eq!(got.header.cards, wanted.header.cards);
    for (a, b) in got.read(0).unwrap().data.iter().zip(wanted.read(0).unwrap().data) {
        assert!((a - b).abs() <= 1e-6 * b.abs(), "{a} {b}");
    }
}

#[test]
fn decompression_comme_astropy() {
    let folder = Temp::new("compression");
    let (from, to) = (folder.0.join("a.part"), folder.0.join("b.fits"));
    let (set, filter) = sample();
    macro_rules! case {
        ($name:literal) => {
            ($name, &include_bytes!(concat!("data/", $name, ".fits.fz"))[..], &include_bytes!(concat!("data/", $name, ".f32"))[..])
        };
    }
    for (name, packed, wanted) in [case!("rice-0"), case!("rice-1"), case!("rice-2"), case!("rice-i2"), case!("rice-u1"),
                                   case!("gzip-1"), case!("gzip-2"), case!("gzip-2i")] {
        std::fs::write(&from, packed).unwrap();
        convert::write_exposure(&from, &to, &filter, &set).unwrap();
        let got = std::fs::read(&to).unwrap();
        let start = Header::parse(&got).unwrap().1;
        let numbers = |b: &[u8]| b.chunks_exact(4).map(|c| f32::from_be_bytes(c.try_into().unwrap())).collect::<Vec<_>>();
        for (i, (a, b)) in numbers(&got[start..start + wanted.len()]).into_iter().zip(numbers(wanted)).enumerate() {
            assert!(a == b || (a.is_nan() && b.is_nan()), "{name}, pixel {i} : {a} au lieu de {b}");
        }
    }
}

#[test]
fn positions_comme_astropy() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("data/wcs.json")).unwrap();
    assert!(cases.len() >= 18);
    let (mut worst_sky, mut worst_pixel) = (0f64, 0f64);
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let mut h = Header::default();
        for (key, v) in case["header"].as_object().unwrap() {
            h.set(key, match v {
                Value::String(t) => Card::Text(t.clone()),
                Value::Bool(b) => Card::Bool(*b),
                v if v.is_i64() => Card::Int(v.as_i64().unwrap()),
                v => Card::Real(v.as_f64().unwrap()),
            });
        }
        let wcs = Wcs::read(&h).unwrap_or_else(|| panic!("{name} : position non lue"));
        for p in case["points"].as_array().unwrap() {
            let p: Vec<f64> = p.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let (lon, lat) = wcs.to_sky(p[0], p[1]);
            let apart = crate::sets::separation(lon, lat, p[2], p[3]) * 3600.0;
            let (x, y) = wcs.to_pixel(p[2], p[3]);
            let miss = (x - p[4]).hypot(y - p[5]);
            assert!(apart < 1e-6 && miss < 1e-6, "{name} : {apart} seconde d'arc, {miss} pixel");
            worst_sky = worst_sky.max(apart);
            worst_pixel = worst_pixel.max(miss);
        }
        for (n, wanted) in case["written"].as_object().unwrap() {
            let mut wcs = wcs.clone();
            wcs.bin(n.parse().unwrap());
            wcs.cut(7, 5);
            let mut out = cards::Cards::default();
            crate::wcshead::write(&wcs, &h, &mut out);
            let bytes = out.image(1, 1);
            let got: Vec<String> = bytes.chunks(80).skip(5).map(|c| String::from_utf8_lossy(c).trim_end().to_string())
                .take_while(|c| c != "END").collect();
            let wanted: Vec<&str> = wanted.as_array().unwrap().iter().map(|c| c.as_str().unwrap().trim_end()).collect();
            // Le dernier des 14 chiffres peut différer : les nombres se comparent comme des nombres
            assert_eq!(got.len(), wanted.len(), "{name} / {n} : {got:#?} {wanted:#?}");
            for (a, b) in got.iter().zip(wanted) {
                let number = |t: &str| t[10..].split('/').next().unwrap().trim().parse::<f64>();
                let close = matches!((number(a), number(b)), (Ok(a), Ok(b)) if (a - b).abs() <= 2e-13 * b.abs().max(1e-3));
                assert!(a == b || (close && a[..9] == b[..9]), "{name} / {n}\n{a}\n{b}");
            }
        }
    }
    println!("écart le plus grand : {worst_pixel:.1e} pixel, {worst_sky:.1e} seconde d'arc ({} en-têtes)", cases.len());
}

/// Miroir qui coupe la connexion après quelques octets, comme SourceForge.
struct Mirror {
    data: Vec<u8>,
    cut: usize,
    resume: bool,
    asked: Mutex<Vec<u64>>,
}

impl Net for Mirror {
    fn open(&self, ask: Ask) -> Result<Answer> {
        let (from, _) = ask.span.unwrap();
        self.asked.lock().unwrap().push(from);
        let from = if self.resume { from as usize } else { 0 };
        let part = self.data[from..(from + self.cut).min(self.data.len())].to_vec();
        Ok(Answer { status: if self.resume { 206 } else { 200 }, range: String::new(), length: None, body: Box::new(Cursor::new(part)) })
    }
}

#[test]
fn le_catalogue_reprend_apres_une_coupure() {
    let home = std::env::temp_dir().join(format!("astrocraft-catalogue-{}", std::process::id()));
    let data: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(7919) >> 5) as u8).collect();
    let sha256: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    let source = |sha256: &str| catalogue::Source { size: data.len() as u64, sha256: sha256.into(), patience: 0, ..Default::default() };
    let mirror = |cut, resume| Mirror { data: data.clone(), cut, resume, asked: Mutex::default() };
    let job = Job::new("catalogue", "");
    let target = astrocraft_core::skymap::path(&home);

    let net = mirror(400_000, true);
    catalogue::download(&net, &source(&sha256), &home, &job).unwrap();
    assert_eq!(*net.asked.lock().unwrap(), [0, 400_000, 800_000]);
    assert_eq!(std::fs::read(&target).unwrap(), data);
    catalogue::remove(&home).unwrap();
    assert_eq!(catalogue::status(&home)["ready"], false);

    // Annulé à mi-chemin : ce qui est reçu reste, et la fois suivante continue de là
    struct Impatient;
    impl Watch for Impatient {
        fn report(&self, progress: f64, _: &str, _: Value) -> Result<()> {
            if progress > 0.5 { Err(Error::Cancelled) } else { Ok(()) }
        }
        fn check(&self) -> Result<()> {
            Ok(())
        }
    }
    let net = mirror(200_000, true);
    assert!(matches!(catalogue::download(&net, &source(&sha256), &home, &Impatient), Err(Error::Cancelled)));
    let received = std::fs::metadata(target.with_extension("part")).unwrap().len();
    assert!(received > 0 && received < 1_000_000 && !target.exists());
    let net = mirror(2_000_000, true);
    catalogue::download(&net, &source(&sha256), &home, &job).unwrap();
    assert_eq!(*net.asked.lock().unwrap(), [received]);
    assert_eq!(std::fs::read(&target).unwrap(), data);
    catalogue::remove(&home).unwrap();

    // Un serveur qui recommence du début, un fichier abîmé, puis un serveur muet
    std::fs::write(target.with_extension("part"), vec![1; 300_000]).unwrap();
    catalogue::download(&mirror(2_000_000, false), &source(&sha256), &home, &job).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), data);
    catalogue::remove(&home).unwrap();
    let code = |net: Mirror, sha: &str| catalogue::download(&net, &source(sha), &home, &job).unwrap_err().as_value()["code"].clone();
    assert_eq!(code(mirror(2_000_000, true), "0"), "catalogue_damaged");
    assert_eq!(catalogue::status(&home)["received"], 0);
    assert_eq!(code(mirror(0, true), &sha256), "archive_unreachable");
    std::fs::remove_dir_all(home).unwrap();
}
