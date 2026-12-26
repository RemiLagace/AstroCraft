//! Fonctions mathématiques pareilles sur tous les systèmes.
//!
//! `f64::hypot`, `exp`, `sin`... appellent la bibliothèque du système, et chacun arrondit le dernier chiffre à sa façon.
//! C'est assez pour garder ou écarter d'autres pixels : avec les mêmes photos, Linux ne donnait pas la même pile que
//! Windows, macOS et Android. Dans un calcul qui touche à l'image, se servir de celles-ci (`tests/test_exact.py` y veille).

pub use libm::{asin, atan2, atan2f, cos, exp, log as ln, log10, log2, pow, sin};

/// Longueur du côté oblique. La racine carrée, elle, est arrondie de la même façon partout.
#[inline(always)]
pub fn hypot(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

#[inline]
pub fn sin_cos(x: f64) -> (f64, f64) {
    (sin(x), cos(x))
}

/// Les mêmes, pour le code C de `sep/` : voir `sepcore.h`.
mod sep {
    #[no_mangle]
    extern "C" fn astrocraft_atan2(y: f64, x: f64) -> f64 {
        libm::atan2(y, x)
    }

    #[no_mangle]
    extern "C" fn astrocraft_expf(x: f32) -> f32 {
        libm::expf(x)
    }

    #[no_mangle]
    extern "C" fn astrocraft_log(x: f64) -> f64 {
        libm::log(x)
    }

    #[no_mangle]
    extern "C" fn astrocraft_pow(x: f64, y: f64) -> f64 {
        libm::pow(x, y)
    }
}
