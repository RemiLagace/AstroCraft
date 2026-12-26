//! Catalogue d'étoiles : un seul fichier, téléchargé une fois à la demande de l'utilisateur.
//!
//! « G18 » de HNSKY (Han Kleijn), tiré de Gaia eDR3 (ESA/Gaia/DPAC). Environ 1 Go : il n'est pas fourni avec
//! AstroCraft. Une connexion coupée reprend là où elle s'est arrêtée, même après avoir fermé l'application, et le
//! fichier n'est utilisé qu'une fois sa somme de contrôle vérifiée.

use crate::net::{ask, connect, unreachable, Ask, Net};
use crate::text::round;
use crate::Watch;
use astrocraft_core::{json, skymap, Error, Result, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TRIES: u32 = 6; // échecs de suite sans rien recevoir avant d'abandonner
const CHUNK: usize = 1 << 18;

/// Fichier attendu ; les essais en prennent un petit.
pub struct Source {
    pub url: &'static str,
    pub size: u64,
    pub sha256: String,
    /// Attente après un échec, en secondes au plus
    pub patience: u64,
}

impl Default for Source {
    fn default() -> Source {
        Source {
            url: "https://downloads.sourceforge.net/project/hnsky/star_databases/g18_star_database_mag18.zip",
            size: 992_590_889,
            sha256: "8f3871037a091ec73dd98a290b0b025bd39904a5eacd57834b681b3bb6591d9f".into(),
            patience: 15,
        }
    }
}

fn partial(home: &Path) -> PathBuf {
    skymap::path(home).with_extension("part")
}

fn length(path: &Path) -> u64 {
    path.metadata().map_or(0, |m| m.len())
}

pub fn status(home: &Path) -> Value {
    let (ready, size) = (skymap::path(home).is_file(), Source::default().size);
    json!({"ready": ready, "bytes": size, "received": if ready { size } else { length(&partial(home)).min(size) }})
}

pub fn remove(home: &Path) -> Result<()> {
    for path in [skymap::path(home), partial(home)] {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

pub fn download(net: &dyn Net, source: &Source, home: &Path, job: &dyn Watch) -> Result<Value> {
    let (target, part) = (skymap::path(home), partial(home));
    if target.is_file() {
        return Ok(status(home));
    }
    let folder = target.parent().unwrap_or(home);
    std::fs::create_dir_all(folder)?;
    if length(&part) > source.size {
        std::fs::remove_file(&part)?;
    }
    let (need, free) = ((source.size - length(&part)) as f64 + 2e8, fs4::available_space(folder)? as f64);
    if need > free {
        return Err(Error::with("disk_full", json!({"need": round(need / 1e9, 1), "free": round(free / 1e9, 1)})));
    }
    let mut failed = 0;
    while length(&part) < source.size {
        let before = length(&part);
        let outcome = receive(net, source, &part, before, job);
        match &outcome {
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::StorageFull => return Err(Error::user("save_failed")),
            Err(Error::User(e)) if e.code != "archive_unreachable" => return outcome.map(|()| Value::Null),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            _ => {}
        }
        let have = length(&part);
        failed = if have > before { 0 } else { failed + 1 };
        if failed >= TRIES {
            return Err(unreachable(source.url));
        }
        if have < source.size {
            for _ in 0..2u64.pow(failed).min(source.patience) * 5 {
                job.check()?;
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    verify(source, &part, job)?;
    std::fs::rename(&part, &target)?;
    Ok(status(home))
}

fn receive(net: &dyn Net, source: &Source, part: &Path, have: u64, job: &dyn Watch) -> Result<()> {
    let mut answer = connect(net, Ask { span: Some((have, source.size)), ..ask(source.url, 30) })?;
    // Ce serveur ne sait pas reprendre : on recommence du début
    let mut have = if answer.status == 206 { have } else { 0 };
    let mut out = File::options().create(true).write(true).append(have > 0).truncate(have == 0).open(part)?;
    let (first, start) = (have, Instant::now());
    let mut piece = vec![0; CHUNK];
    while have < source.size {
        let n = match answer.body.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => n.min((source.size - have) as usize),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(unreachable(source.url)),
        };
        out.write_all(&piece[..n])?;
        have += n as u64;
        let mega = |v: u64| (v as f64 / 1e6).round_ties_even();
        let spent = start.elapsed().as_secs_f64(); // trop tôt, l'estimation n'a pas de sens
        let left = (spent > 5.0).then(|| ((source.size - have) as f64 * spent / (have - first) as f64).round());
        job.report(0.97 * have as f64 / source.size as f64, "catalogue.download",
                   json!({"size": mega(have), "total": mega(source.size), "left": left}))?;
    }
    Ok(())
}

fn verify(source: &Source, part: &Path, job: &dyn Watch) -> Result<()> {
    let (mut file, mut digest, mut done) = (File::open(part)?, Sha256::new(), 0);
    let mut piece = vec![0; 1 << 22];
    loop {
        let n = file.read(&mut piece)?;
        if n == 0 {
            break;
        }
        digest.update(&piece[..n]);
        done += n as u64;
        job.report(0.97 + 0.03 * done as f64 / source.size as f64, "catalogue.check", json!({}))?;
    }
    let found: String = digest.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != source.sha256 {
        std::fs::remove_file(part)?;
        return Err(Error::user("catalogue_damaged"));
    }
    Ok(())
}
