//! SEP garde ses étoiles dans une liste. L'agrandir d'une étoile à la fois la recopie en entier à chaque fois sur
//! Android 11 et plus : 50 secondes par photo, au lieu de 2. Linux ne le montre pas, d'où ce compte.
//! Dans son propre programme : il remplace `realloc` pour tout le monde.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use astrocraft_native::detect::extract;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

static LARGE: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn __libc_realloc(old: *mut c_void, size: usize) -> *mut c_void;
}

/// # Safety
/// Même contrat que celui de la bibliothèque C.
#[no_mangle]
pub unsafe extern "C" fn realloc(old: *mut c_void, size: usize) -> *mut c_void {
    if size > 100_000 {
        LARGE.fetch_add(1, Ordering::Relaxed);
    }
    __libc_realloc(old, size)
}

#[test]
fn beaucoup_d_etoiles_sans_recopier_la_liste() {
    let (side, step) = (1200, 16);
    let mut a = vec![0f32; side * side];
    for y in (step / 2..side).step_by(step) {
        for x in (step / 2..side).step_by(step) {
            for (dy, dx, v) in [(0, 0, 900.0), (0, 1, 500.0), (1, 0, 500.0), (1, 1, 300.0), (0, 2, 200.0), (2, 0, 200.0)] {
                a[(y + dy) * side + x + dx] = v;
            }
        }
    }
    let before = LARGE.load(Ordering::Relaxed);
    let stars = extract(&a, side, 8.0, 1.0, 5).unwrap();
    let large = LARGE.load(Ordering::Relaxed) - before;
    assert_eq!(stars.len(), (side / step).pow(2));
    assert!((1..40).contains(&large), "{large} grands agrandissements pour {} étoiles", stars.len());
}
