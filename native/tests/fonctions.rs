//! Les fonctions mathématiques des calculs donnent les mêmes valeurs, au dernier chiffre près, sur tous les systèmes.

use astrocraft_native::math;

#[test]
fn memes_valeurs_partout() {
    let mut values = Vec::new();
    for i in 1..4000 {
        let (x, y) = (i as f64 / 7.0, (i * 37 % 1009) as f64 / 11.0);
        let unit = i as f64 / 4000.0;
        let (sin, cos) = math::sin_cos(x);
        values.extend([math::hypot(x, y), math::exp(-unit * 9.0), math::ln(x), math::log2(x), math::log10(x),
                       math::pow(10.0, -0.4 * unit), math::pow(unit, 1.3), sin, cos, math::asin(unit), math::atan2(x - 200.0, y - 40.0),
                       math::atan2f(unit as f32 - 0.5, y as f32 - 40.0) as f64]);
    }
    assert!(values.iter().all(|v| v.is_finite()));
    // FNV-1a des valeurs, bit par bit ; à remplacer seulement si le calcul change exprès
    let sum = values.iter().flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    assert_eq!(sum, 0xf7ea133c9deb78c1, "{sum:#x}");
}

/// Des multiplications, et rien d'autre : jamais le `pow` du système.
#[test]
fn puissances_entieres() {
    for i in -300..300 {
        let (x, y) = (i as f64 / 211.0, i as f32 / 211.0);
        let (x2, y2) = (x * x, y * y);
        let wanted = [1.0, x, x2, x * x2, x2 * x2, x * (x2 * x2), x2 * (x2 * x2), x * x2 * (x2 * x2)];
        let short = [1.0, y, y2, y * y2, y2 * y2, y * (y2 * y2), y2 * (y2 * y2), y * y2 * (y2 * y2)];
        for n in 0..8 {
            assert_eq!(math::powi(x, n as i32).to_bits(), wanted[n].to_bits(), "{x} puissance {n}");
            assert_eq!(math::powif(y, n as i32).to_bits(), short[n].to_bits(), "{y} puissance {n}");
        }
        if i != 0 {
            assert_eq!(math::powi(x, -3).to_bits(), (1.0 / wanted[3]).to_bits());
        }
    }
}
