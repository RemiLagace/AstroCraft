//! Télescopes : simulateur, INDI, Alpaca. Remplace `astrocraft/rig/`, qui reste la référence.
//!
//! L'interface n'appelle que [`RigManager`]. Toutes les règles de sécurité (Soleil, horizon,
//! méridien) y sont, valables pour tous les pilotes.

mod alpaca;
mod base;
mod clock;
pub mod epoch;
pub mod gallery;
mod http;
mod indi;
mod manager;
mod names;
mod random;
mod routes;
mod save;
pub mod simulator;
pub mod sky;
mod smb;
mod sys;
mod xml;

pub use gallery::Gallery;
pub use base::{Camera, Driver, Event, Focuser, Frame, Mount, Names, State};
pub use manager::RigManager;
pub use names::canonical_filter;

/// Date du jour à l'heure de l'ordinateur, « 2026-01-31 ».
pub fn today() -> String {
    let [year, month, day, ..] = sys::local(sys::now());
    format!("{year:04}-{month:02}-{day:02}")
}

/// Trace pour comprendre une panne sur le terrain : muette, sauf si `ASTROCRAFT_LOG` existe.
macro_rules! note {
    ($($part:tt)*) => {
        if std::env::var_os("ASTROCRAFT_LOG").is_some() {
            eprintln!($($part)*);
        }
    };
}
pub(crate) use note;

#[cfg(test)]
mod tests;
