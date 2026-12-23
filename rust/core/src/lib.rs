//! Moteur d'AstroCraft, sans Python ni OpenCV : il tourne tel quel sur un ordinateur ou un téléphone.
//!
//! Chaque module porte le nom de celui qu'il remplace dans `astrocraft/`, qui reste la référence.

pub mod aperture;
pub mod calibration;
pub mod choices;
pub mod clouds;
pub mod cv;
pub mod defects;
pub mod drives;
pub mod error;
pub mod fits;
pub mod geometry;
pub mod jobs;
pub mod library;
pub mod memory;
pub mod pictures;
pub mod pipeline;
pub mod plane;
pub mod project;
pub mod quality;
pub mod register;
pub mod skymap;
pub mod stacking;
pub mod stars;
pub mod stats;
pub mod trails;
pub mod tree;
pub mod wcs;

pub use error::{Error, Result, UserError};
pub use jobs::Job;
pub use plane::Plane;
pub use serde_json::{json, Map, Value};
