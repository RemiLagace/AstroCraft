//! Téléchargement d'un ensemble dans un dossier, sous forme de FITS simples.
//!
//! Annulé ou raté, il ne laisse aucun fichier incomplet, ni rien de ce qu'il a commencé.

use crate::convert::{write_exposure, write_finished, FINISHED_PIXELS};
use crate::net::{ask, connect, unreachable, Ask, Net};
use crate::sets::{FileRef, Filter, Set};
use crate::text::{round, short, slugify};
use crate::{lco, Watch, MAX_FILE, MAX_PER_FILTER};
use astrocraft_core::{json, Error, Result, Value};
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const CHUNK: usize = 1 << 18;
const TOGETHER: usize = 3; // fichiers à la fois

/// Un fichier à prendre.
pub struct Task<'a> {
    pub file: &'a FileRef,
    pub filter: &'a Filter,
    path: PathBuf,
}

/// Fichiers à prendre : les plus récents de chaque filtre choisi.
pub fn plan<'a>(set: &'a Set, filters: Option<&[String]>, limit: usize, folder: &Path) -> Result<Vec<Task<'a>>> {
    let limit = limit.clamp(1, MAX_PER_FILTER);
    let wanted = set.filters.iter().filter(|f| filters.is_none_or(|names| names.contains(&f.name)));
    let todo: Vec<Task> = wanted.flat_map(|f| f.files.iter().take(limit).map(move |file| {
        let name = if set.kind == "exposures" { &file.name } else { &set.title };
        Task { file, filter: f, path: folder.join(file_name(&f.name, name)) }
    })).collect();
    if todo.is_empty() { Err(Error::with("invalid", json!({"field": "filters"}))) } else { Ok(todo) }
}

/// Nom local : seulement des lettres, des chiffres et des tirets, quel que soit l'original.
pub fn file_name(filter: &str, name: &str) -> String {
    format!("{}_{}.fits", short(&slugify(filter), 12), slugify(name))
}

pub fn check_disk(total: u64, free: u64) -> Result<()> {
    let need = total as f64 * 2.6 + 1e8; // copie décompressée, et fichiers provisoires
    if need > free as f64 {
        return Err(Error::with("disk_full", json!({"need": round(need / 1e9, 1), "free": round(free as f64 / 1e9, 1)})));
    }
    Ok(())
}

/// Un fichier hostile ne doit pas emporter toute la tâche.
fn safely<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(Error::data("panic")))
}

/// Avancement partagé par les téléchargements simultanés.
struct Progress<'a> {
    job: &'a dyn Watch,
    files: usize,
    total: u64,
    /// (fichiers finis, octets reçus)
    count: Mutex<(usize, u64)>,
    /// Un autre fichier a échoué : inutile de continuer
    stop: AtomicBool,
}

impl Progress<'_> {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { self.job.check() }
    }

    fn tell(&self, count: &(usize, u64)) -> Result<()> {
        self.check()?;
        let part = if self.total > 0 { count.1 as f64 / self.total as f64 } else { count.0 as f64 / self.files.max(1) as f64 };
        let size = (count.1 as f64 / 1e6).round_ties_even() as u64;
        self.job.report(part.min(1.0) * 0.98, "archive.download", json!({"done": count.0, "total": self.files, "size": size}))
    }

    fn add(&self, bytes: u64) -> Result<()> {
        let mut count = self.count.lock().unwrap();
        count.1 += bytes;
        if count.1 > (self.total + self.total / 2).max(self.total + 200_000_000) {
            return Err(Error::user("file_too_big")); // bien plus que ce qui était annoncé
        }
        self.tell(&count)
    }

    fn finished(&self) -> Result<()> {
        let mut count = self.count.lock().unwrap();
        count.0 += 1;
        self.tell(&count)
    }
}

fn code(e: &Error) -> &str {
    match e {
        Error::User(e) => &e.code,
        _ => "",
    }
}

/// Un fichier ou un morceau de fichier ; deux nouveaux essais si la connexion tombe.
fn receive(net: &dyn Net, url: &str, path: &Path, progress: &Progress, span: Option<(u64, u64)>) -> Result<()> {
    let mut attempt = 0;
    loop {
        let mut got = 0;
        let e = match receive_once(net, url, path, progress, span, &mut got) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => e,
            Ok(()) => return Ok(()),
        };
        progress.count.lock().unwrap().1 -= got;
        progress.check()?;
        if attempt == 2 || !matches!(code(&e), "" | "archive_unreachable") {
            return Err(match e {
                Error::User(_) => e,
                Error::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => Error::user("save_failed"),
                _ => unreachable(url),
            });
        }
        std::thread::sleep(Duration::from_secs(1 + attempt));
        attempt += 1;
    }
}

fn receive_once(net: &dyn Net, url: &str, path: &Path, progress: &Progress, span: Option<(u64, u64)>, got: &mut u64) -> Result<()> {
    let mut answer = connect(net, Ask { span, ..ask(url, 120) })?;
    let mut out = std::fs::File::create(path)?;
    if span.is_some() && answer.status != 206 {
        return Err(Error::data("le serveur n'envoie pas de morceaux"));
    }
    if answer.length.unwrap_or(0) > MAX_FILE {
        return Err(Error::user("file_too_big"));
    }
    let mut piece = vec![0; CHUNK];
    loop {
        let n = match answer.body.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        let sum = *got + n as u64;
        if sum > MAX_FILE || span.is_some_and(|(from, to)| sum > to - from) {
            return Err(Error::user("file_too_big"));
        }
        out.write_all(&piece[..n])?;
        *got = sum;
        progress.add(n as u64)?;
    }
    if *got == 0 || answer.length.is_some_and(|l| l != *got) {
        return Err(Error::data("transfert incomplet"));
    }
    Ok(())
}

/// Traite les fichiers, quelques-uns à la fois. Une erreur rendue par `work` arrête aussi les autres.
fn all(todo: &[&Task], progress: &Progress, work: impl Fn(&Task) -> Result<()> + Sync) -> Result<()> {
    let fatal = Mutex::new(None);
    crate::net::parallel(TOGETHER, todo, |t| {
        if let Err(e) = progress.check().and_then(|()| safely(|| work(t))) {
            fatal.lock().unwrap().get_or_insert(e);
            progress.stop.store(true, Ordering::Relaxed);
        }
    });
    fatal.into_inner().unwrap().map_or(Ok(()), Err)
}

fn exposures(net: &dyn Net, set: &Set, todo: &[&Task], progress: &Progress, written: &Mutex<Vec<PathBuf>>) -> Result<usize> {
    let failed = Mutex::new((0, None));
    all(todo, progress, |t| {
        let part = t.path.with_extension("fz.part");
        let outcome = safely(|| {
            receive(net, &lco::fresh_url(net, t.file)?, &part, progress, None)?;
            write_exposure(&part, &t.path, t.filter, set)?;
            written.lock().unwrap().push(t.path.clone());
            Ok(())
        });
        let _ = std::fs::remove_file(&part);
        match outcome {
            Ok(()) => progress.finished(),
            Err(e) if matches!(e, Error::Cancelled) || matches!(code(&e), "file_too_big" | "save_failed") => Err(e),
            Err(e) => {
                // Une photo perdue n'empêche pas d'empiler les autres
                let mut failed = failed.lock().unwrap();
                *failed = (failed.0 + 1, Some(e));
                Ok(())
            }
        }
    })?;
    match failed.into_inner().unwrap() {
        (n, Some(e)) if n == todo.len() => Err(if matches!(e, Error::User(_)) { e } else { Error::user("archive_unreadable") }),
        (n, _) => Ok(n),
    }
}

fn finished(net: &dyn Net, set: &Set, todo: &[&Task], progress: &Progress, written: &Mutex<Vec<PathBuf>>) -> Result<()> {
    let raw = |t: &Task| t.path.with_extension("sci.part");
    all(todo, progress, |t| {
        let span = t.file.place.as_ref().map(|p| (p.start, p.start + p.header + p.data));
        receive(net, &t.file.url, &raw(t), progress, span)?;
        progress.finished()
    })?;
    for (i, t) in todo.iter().enumerate() {
        let part = 0.98 + 0.02 * i as f64 / todo.len() as f64;
        progress.job.report(part, "archive.prepare", json!({"filter": t.filter.name}))?;
        safely(|| write_finished(&raw(t), &t.path, t.file, t.filter, set, FINISHED_PIXELS))
            .map_err(|e| if matches!(e, Error::User(_)) { e } else { Error::user("archive_unreadable") })?;
        written.lock().unwrap().push(t.path.clone());
        let _ = std::fs::remove_file(raw(t));
    }
    Ok(())
}

/// Résultat : `{files, failed, folder}`. `most` : octets permis en tout.
pub fn download(net: &dyn Net, set: &Set, filters: Option<&[String]>, limit: usize, folder: &Path, job: &dyn Watch,
                most: u64) -> Result<Value> {
    let todo = plan(set, filters, limit, folder)?;
    let missing: Vec<&Task> = todo.iter().filter(|t| !t.path.is_file()).collect();
    let total: u64 = missing.iter().map(|t| t.filter.bytes.unwrap_or(0)).sum();
    if total > most {
        return Err(Error::with("archive_too_big", json!({"size": round(total as f64 / 1e9, 1),
                                                         "limit": (most as f64 / 1e9).round_ties_even() as u64})));
    }
    let fresh = !folder.exists();
    std::fs::create_dir_all(folder)?;
    let progress = Progress { job, files: missing.len(), total, count: Mutex::new((0, 0)), stop: AtomicBool::new(false) };
    let written = Mutex::new(Vec::new());
    let outcome = fs4::available_space(folder).map_err(Error::from).and_then(|free| check_disk(total, free)).and_then(|()| {
        if missing.is_empty() {
            Ok(0)
        } else if set.kind == "exposures" {
            exposures(net, set, &missing, &progress, &written)
        } else {
            finished(net, set, &missing, &progress, &written).map(|()| 0)
        }
    });
    let written = written.into_inner().unwrap();
    let failed = match outcome {
        Ok(failed) => failed,
        Err(e) => {
            for path in &written {
                let _ = std::fs::remove_file(path);
            }
            for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                if file.path().extension().is_some_and(|x| x == "part") {
                    let _ = std::fs::remove_file(file.path());
                }
            }
            if fresh {
                let _ = std::fs::remove_dir_all(folder);
            }
            return Err(e);
        }
    };
    Ok(json!({"files": written.len(), "failed": failed, "folder": folder.to_string_lossy()}))
}
