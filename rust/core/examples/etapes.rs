//! Durée de chaque partie de l'analyse d'une pose : `etapes fichier.fit`.
use astrocraft_core::{fits::FitsImage, register, trails, stats, Result};
use std::time::Instant;

fn main() -> Result<()> {
    let path = std::env::args().nth(1).expect("un fichier FITS");
    let t = Instant::now();
    let step = |name: &str, from: Instant| println!("{name:12} {:.3} s", from.elapsed().as_secs_f64());
    let im = FitsImage::open(&path)?;
    let a = im.read(0)?;
    step("lecture", t);
    let t = Instant::now();
    println!("{} x {}, {} pixels isolés", a.width, a.height, register::odd_pixels(&a, false).0.len());
    step("pixels", t);
    let t = Instant::now();
    println!("{} étoiles", register::find_stars(&a).len());
    step("étoiles", t);
    let t = Instant::now();
    println!("{} traces", trails::find_trails(&a).len());
    step("traces", t);
    let t = Instant::now();
    stats::median(&a.every(0, 5, 0, 5).data);
    step("médiane", t);
    Ok(())
}
