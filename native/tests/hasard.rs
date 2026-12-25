//! La même photo doit donner les mêmes étoiles sur tous les systèmes. SEP partage au hasard les pixels des étoiles
//! collées : le tirage du système (`rand_r`) n'est pas le même sous Linux, Android et macOS.

use astrocraft_native::detect::extract;

/// Des paires d'étoiles collées, en nombres entiers : l'image elle-même ne dépend d'aucun arrondi.
fn pairs() -> (Vec<f32>, usize) {
    let (side, step) = (480usize, 48usize);
    let mut a = vec![0f32; side * side];
    let mut put = |cx: i64, cy: i64, peak: i64| {
        for y in -9..=9i64 {
            for x in -9..=9i64 {
                let v = peak * 64 / (16 + (x * x + y * y) * (x * x + y * y) / 4 + 3 * (x * x + y * y));
                a[(cy + y) as usize * side + (cx + x) as usize] += v as f32;
            }
        }
    };
    for (n, y) in (step / 2..side).step_by(step).enumerate() {
        for (m, x) in (step / 2..side).step_by(step).enumerate() {
            put(x as i64, y as i64, 900 + 37 * n as i64);
            put(x as i64 + 5 + (m % 3) as i64, y as i64 + (n % 4) as i64, 700 + 23 * m as i64);
        }
    }
    (a, side)
}

#[test]
fn etoiles_collees_pareilles_partout() {
    let (a, side) = pairs();
    let stars = extract(&a, side, 8.0, 1.0, 5).unwrap();
    assert!(stars.len() > 150, "{} étoiles : les paires ne sont pas séparées", stars.len());
    // FNV-1a des valeurs, bit par bit ; à remplacer seulement si le calcul change exprès
    let sum = stars.iter().flatten().flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    assert_eq!(sum, 0xf7dbe2ed72ce67b2, "{sum:#x}");
}

/// Remplace le tirage du système : SEP ne doit jamais l'appeler.
#[cfg(unix)]
mod system {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    /// # Safety
    /// Même contrat que celui de la bibliothèque C.
    #[no_mangle]
    pub unsafe extern "C" fn rand_r(_: *mut u32) -> i32 {
        CALLS.fetch_add(1, Ordering::Relaxed);
        0
    }

    #[test]
    fn jamais_le_tirage_du_systeme() {
        let (a, side) = super::pairs();
        super::extract(&a, side, 8.0, 1.0, 5).unwrap();
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);
    }
}
