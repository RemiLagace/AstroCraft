//! Boucles de calcul d'AstroCraft, partagées par la version Python (`python.rs`, module
//! `astrocraft_native`) et par le moteur entièrement en Rust (dossier `rust/`). Chaque fonction a
//! son équivalent en Python, qui sert de référence aux tests.

pub mod background;
pub mod blur;
pub mod combine;
pub mod decode;
pub mod detect;
mod exact;
pub mod fill;
pub mod grain;
pub mod halo;
pub mod lines;
pub mod math;
pub mod odd;
pub mod sharpen;
pub mod simd;
pub mod warp;
#[cfg(feature = "python")]
mod python;
