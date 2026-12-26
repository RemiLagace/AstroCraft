//! Étape « Embellir » : aperçu, loupe, export et recette.
//!
//! Même image que `astrocraft/develop.py`, `glow.py` et `recipefile.py`, qui restent la référence ;
//! `tests/test_rust_develop.py` compare les deux.

mod border;
mod cache;
mod developer;
mod filters;
mod measure;
mod output;
mod pixel;
pub mod recipefile;
mod settings;
mod stages;
mod surface;
mod tiff;
mod view;

/// Version du rendu, écrite dans la recette. La même que `develop.VERSION` en Python.
pub const VERSION: i64 = 10;

pub use developer::{Developer, Open, Preview};
pub use output::{export_kind, jpeg, Image, Image16, Screen, FORMATS};
pub use settings::{available_palettes, describe, mix_value, mixes, palette_mix, sanitize, stack_names, start_mix, Mix, Recipe,
                   CAN_SKIP, HEAVY, STEPS};
