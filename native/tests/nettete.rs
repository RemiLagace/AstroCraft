//! La netteté doit donner la même image sur tous les processeurs. `rustfft` choisit sinon une transformée AVX, SSE ou
//! NEON, qui arrondissent chacune à leur façon : seulement si l'utilisateur préfère la vitesse.

use astrocraft_native::sharpen::{sharpen, Settings};

/// L'image d'essai, et la même plus nette.
fn sharpened(fast: bool) -> (Vec<f32>, Vec<f32>) {
    let (side, tile) = (320usize, 256usize);
    let mut a: Vec<f32> = (0..side * side).map(|i| 0.01 + ((i * 7919) % 101) as f32 / 65536.0).collect();
    let mut stars = Vec::new();
    for cy in (24..side - 16).step_by(40) {
        for cx in (24..side - 16).step_by(40) {
            for y in 0..31 {
                for x in 0..31 {
                    let d = ((x as i64 - 15).pow(2) + (y as i64 - 15).pow(2)) as f32;
                    let at = (cy + y).saturating_sub(15) * side + (cx + x).saturating_sub(15);
                    a[at] += 0.5 / ((1.0 + d / 8.0) * (1.0 + d / 8.0));
                }
            }
            stars.push([cx as f64, cy as f64]);
        }
    }
    let sky = vec![0.01f32; side * side];
    let ramp = vec![1.0f32; tile];
    let settings = Settings { tile, rounds: 11, noise: 0.0005, level: 0.006, mix: 0.675, saturated: 0.9, fast };
    let mut out = vec![0.0f32; side * side];
    sharpen(&a, &sky, side, &stars, &[(0, 0), (64, 64)], &ramp, &settings, &mut out);
    (a, out)
}

#[test]
fn nettete_pareille_partout() {
    let side = 320;
    let (a, out) = sharpened(false);
    assert!(out[24 * side + 24] > a[24 * side + 24], "les étoiles sont affinées");
    // FNV-1a des valeurs, bit par bit ; à remplacer seulement si le calcul change exprès
    let sum = out.iter().flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    assert_eq!(sum, 0x9bd42158b6a00168, "{sum:#x}");
}

/// « Vitesse d'abord » : presque la même image, mais rien ne garantit les derniers chiffres.
#[test]
fn la_vitesse_change_a_peine_l_image() {
    let ((_, exact), (_, fast)) = (sharpened(false), sharpened(true));
    let gap = exact.iter().zip(&fast).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(gap < 1e-3, "{gap}");
}
