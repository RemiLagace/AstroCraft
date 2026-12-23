//! Petit outil pour comparer le moteur à la version Python : chaque commande écrit du JSON.

use astrocraft_core::fits::FitsImage;
use astrocraft_core::project::ProjectStore;
use astrocraft_core::{json, library, pipeline, quality, register, Job, Result, Value};
use std::collections::BTreeMap;
use std::time::Instant;

fn plane(path: &str) -> Result<astrocraft_core::Plane> {
    let im = FitsImage::open(path)?;
    im.read(if im.channels == 3 { 1 } else { 0 })
}

fn run(args: &[String]) -> Result<Value> {
    let start = Instant::now();
    Ok(match args[0].as_str() {
        "photos" => {
            let (photos, ignored) = library::scan(&args[1..], &|_, _| Ok(()))?;
            let mut measures = BTreeMap::new();
            quality::measure_all(&photos, &mut measures, &|_, _| Ok(()))?;
            json!({"frames": photos, "ignored": ignored, "measures": measures, "seconds": start.elapsed().as_secs_f64()})
        }
        "stars" => json!(register::find_stars(&plane(&args[1])?)),
        "match" => {
            let (a, b) = (register::find_stars(&plane(&args[1])?), register::find_stars(&plane(&args[2])?));
            let start = Instant::now();
            let found = register::find_match(&a, &b);
            json!({"matrix": found.as_ref().map(|m| m.matrix), "error": found.as_ref().map(|m| m.error),
                   "count": found.map(|m| m.pairs.len()), "ms": start.elapsed().as_secs_f64() * 1e3})
        }
        // Tout le calcul lourd : dossier de travail, puis dossiers de photos
        "build" => {
            let store = ProjectStore::new(args[1].as_ref());
            let project = store.create("essai", "essai")?;
            let (frames, ignored) = library::scan(&args[2..], &|_, _| Ok(()))?;
            let lights: Vec<_> = frames.iter().filter(|p| p.kind == "light").cloned().collect();
            let mut measures = BTreeMap::new();
            quality::measure_all(&lights, &mut measures, &|_, _| Ok(()))?;
            pipeline::save(&project, &pipeline::Stored { frames, ignored, measures })?;
            let sorted = start.elapsed().as_secs_f64();
            let last = std::sync::Mutex::new((String::new(), Vec::new()));
            let job = Job::new("build", &project.id);
            let done = std::sync::atomic::AtomicBool::new(false);
            let watch = std::thread::scope(|scope| {
                let (done, job, last) = (&done, &job, &last);
                scope.spawn(move || {
                    while !done.load(std::sync::atomic::Ordering::Relaxed) {
                        let code = job.as_value()["step"]["code"].as_str().unwrap_or("").to_string();
                        let mut last = last.lock().unwrap();
                        if last.0 != code {
                            last.0 = code.clone();
                            last.1.push(json!([code, start.elapsed().as_secs_f64()]));
                        }
                        drop(last);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                });
                let wish = pipeline::Wish { optics: 50.0, ..Default::default() };
                let result = pipeline::build(&project, &wish, job);
                done.store(true, std::sync::atomic::Ordering::Relaxed);
                result
            });
            let steps = last.lock().unwrap().1.clone();
            json!({"result": watch?, "cache": project.dir("cache")?, "sorted": sorted, "steps": steps,
                   "seconds": start.elapsed().as_secs_f64()})
        }
        _ => json!("commande inconnue"),
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
