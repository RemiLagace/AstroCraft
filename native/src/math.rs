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

macro_rules! whole_power {
    ($name:ident, $t:ty) => {
        /// Puissance entière par multiplications répétées. Celle de Rust appelle le `pow` du système sous Windows, si
        /// l'exposant n'est pas écrit en dur : son dernier chiffre diffère.
        #[inline]
        pub fn $name(mut x: $t, n: i32) -> $t {
            let (mut left, mut out) = (n.unsigned_abs(), 1.0);
            loop {
                if left & 1 == 1 {
                    out *= x;
                }
                left >>= 1;
                if left == 0 {
                    return if n < 0 { 1.0 / out } else { out };
                }
                x *= x;
            }
        }
    };
}
whole_power!(powi, f64);
whole_power!(powif, f32);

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
