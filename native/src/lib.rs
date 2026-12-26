//! Boucles de calcul d'AstroCraft, dont se sert le moteur (`rust/`). Elles se vérifient par l'empreinte exacte de
//! leurs résultats (`tests/`), la même sur chaque système.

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
