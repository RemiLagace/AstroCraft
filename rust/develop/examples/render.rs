//! Rend des images à la demande, pour comparer avec la version Python (`tests/test_rust_develop.py`).
//!
//! Lit une demande JSON sur l'entrée : `{built, folder, out, tasks: [{kind, name, recipe, ...}]}`. Chaque
//! image est écrite en pixels bruts dans `out/name` ; les réponses sortent en JSON.

use astrocraft_core::{json, Error, Job, Result, Value};
use astrocraft_develop::{self as develop, recipefile, Developer, Screen};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const ALGORITHMS: recipefile::Algorithms = recipefile::Algorithms { stack: 12, optics: 6, starless: 7, sky: None, fast: false };

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
}

/// Mémoire du programme, en Mo, sans les fichiers FITS : le système les relit et les oublie à son gré.
fn memory() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let size = status.lines().find_map(|l| l.strip_prefix("RssAnon:")?.split_whitespace().next()?.parse::<usize>().ok());
    size.unwrap_or(0) / 1024
}

/// Mémoire la plus haute pendant `work`, relevée toutes les deux millisecondes.
fn watch<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let (done, highest) = (AtomicBool::new(false), AtomicUsize::new(memory()));
    std::thread::scope(|s| {
        s.spawn(|| while !done.load(Ordering::Relaxed) {
            highest.fetch_max(memory(), Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(2));
        });
        let out = work();
        done.store(true, Ordering::Relaxed);
        (out, highest.load(Ordering::Relaxed))
    })
}

fn run(dev: Option<&Developer>, task: &Value, out: &Path) -> Result<Value> {
    let recipe = &task["recipe"];
    let view = task["view"].as_str();
    let path = out.join(task["name"].as_str().unwrap_or("sans-nom"));
    let number = |key: &str, usual: f64| task[key].as_f64().unwrap_or(usual);
    let dev = || dev.ok_or_else(|| Error::user("not_stacked"));
    Ok(match task["kind"].as_str().unwrap_or("") {
        "sanitize" => develop::sanitize(recipe),
        "describe" => develop::describe(),
        "palettes" => {
            let filters = strings(&task["filters"]);
            let stacks = develop::stack_names(&filters);
            json!({"palettes": develop::available_palettes(&filters), "mixes": develop::mixes(&filters, &stacks),
                   "mix": develop::mix_value(&develop::start_mix(&stacks))})
        }
        "recipe" => dev()?.recipe(recipe).value(),
        "preview" => {
            let p = dev()?.preview(recipe, view)?;
            std::fs::write(path, &p.image.data)?;
            json!({"width": p.image.width, "height": p.image.height, "size": [p.size.0, p.size.1], "place": p.place,
                   "computed": p.computed, "auto": p.auto.map(|(doubt, [x, y, r])| [doubt as u8 as f64, x, y, r])})
        }
        "loupe" => {
            let image = dev()?.loupe(recipe, number("x", 0.5), number("y", 0.5), number("width", 640.0) as usize,
                                     number("height", 420.0) as usize, view)?;
            std::fs::write(path, &image.data)?;
            json!({"width": image.width, "height": image.height})
        }
        "samples" | "steps" => {
            let width = number("width", 180.0) as usize;
            let found = if task["kind"] == "steps" { dev()?.steps(recipe, width)? } else { dev()?.palettes(recipe, width)? };
            for (name, jpeg) in &found {
                std::fs::write(path.with_extension(format!("{name}.jpg")), jpeg)?;
            }
            json!(found.iter().map(|f| &f.0).collect::<Vec<_>>())
        }
        "full" => {
            let image = dev()?.full(recipe, |_| Ok(()))?;
            // SAFETY : des entiers 16 bits se relisent comme des octets
            let bytes = unsafe { std::slice::from_raw_parts(image.data.as_ptr().cast::<u8>(), image.data.len() * 2) };
            std::fs::write(path, bytes)?;
            json!({"width": image.width, "height": image.height})
        }
        "export" => {
            let s = &task["screen"];
            let side = |k: &str| s[k].as_u64().unwrap_or(0) as usize;
            let part = |k: &str, usual: f64| s[k].as_f64().unwrap_or(usual);
            let screen = s.is_object().then(|| Screen {
                width: side("width"), height: side("height"), x: part("x", 0.5), y: part("y", 0.5), zoom: part("zoom", 1.0),
            });
            let recipe = dev()?.recipe(recipe).value();
            let frames = task["frames"].as_array().cloned().unwrap_or_default();
            let note = recipefile::build(&task["project"], &frames, Some(&recipe), ALGORITHMS, "AstroCraft essai");
            dev()?.export(&recipe, &note, &strings(&task["formats"]), screen, &path, "image", &Job::new("export", "essai"))?
        }
        "load" => recipefile::load_file(Path::new(task["path"].as_str().unwrap_or("")), ALGORITHMS)?,
        "release" => {
            dev()?.release();
            Value::Null
        }
        other => return Err(Error::data(format!("demande inconnue : {other}"))),
    })
}

fn main() -> Result<()> {
    let request: Value = serde_json::from_reader(std::io::stdin())?;
    let folder = Path::new(request["folder"].as_str().unwrap_or(""));
    let out = Path::new(request["out"].as_str().unwrap_or("."));
    let built = request["built"].as_array().cloned().unwrap_or_default();
    let limits = (request["cache"].as_u64(), request["workers"].as_u64());
    let dev = match limits {
        _ if built.is_empty() => None,
        (Some(cache), Some(workers)) => Some(Developer::with_limits(&built, folder, cache as usize, workers as usize)?),
        _ => Some(Developer::new(&built, folder)?),
    };
    let mut answers = Vec::new();
    for task in request["tasks"].as_array().into_iter().flatten() {
        let start = Instant::now();
        let (result, peak) = watch(|| run(dev.as_ref(), task, out).unwrap_or_else(|e| json!({"error": e.as_value()})));
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        answers.push(json!({"result": result, "ms": (ms * 10.0).round() / 10.0, "peak": peak, "after": memory()}));
    }
    println!("{}", Value::Array(answers));
    Ok(())
}
