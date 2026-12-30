//! Petites fonctions appliquées à chaque pixel. Sans branche : le compilateur les vectorise.

/// Logarithme népérien ; `x` négatif ou nul est pris pour presque zéro.
#[inline(always)]
pub fn ln(x: f32) -> f32 {
    let (e, ln) = split(x);
    e * std::f32::consts::LN_2 + ln
}

/// x = 2^e * m, avec m entre 2/3 et 4/3 : e et le logarithme népérien de m.
#[inline(always)]
fn split(x: f32) -> (f32, f32) {
    let bits = x.max(1e-30).to_bits() as i32;
    let e = (bits - 0x3f2a_aaab) >> 23;
    let m = f32::from_bits((bits - (e << 23)) as u32);
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    (e as f32, 2.0 * s * (1.0 + z * (1.0 / 3.0 + z * (1.0 / 5.0 + z * (1.0 / 7.0 + z * (1.0 / 9.0))))))
}

/// `x` puissance `y`, à un millionième près ; `x` négatif ou nul donne presque zéro.
#[inline(always)]
pub fn pow(x: f32, y: f32) -> f32 {
    let (e, ln) = split(x);
    let t = (y * (e + ln * std::f32::consts::LOG2_E)).max(-126.0).min(127.0);
    // Arrondi à l'entier par un grand nombre, plus rapide que `round`
    const BIG: f32 = 12_582_912.0;
    let k = t + BIG;
    let n = k.to_bits() as i32 - BIG.to_bits() as i32;
    let f = (t - (k - BIG)) * std::f32::consts::LN_2;
    let p = 1.0 + f * (1.0 + f * (1.0 / 2.0 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f * (1.0 / 720.0))))));
    f32::from_bits((p.to_bits() as i32 + (n << 23)) as u32)
}

#[inline(always)]
pub fn clip(x: f32) -> f32 {
    x.max(0.0).min(1.0)
}

/// Passage en douceur de 0 à 1, entre `low` et `1 / scale + low`.
#[inline(always)]
pub fn ramp(x: f32, low: f32, scale: f32) -> f32 {
    let t = clip((x - low) * scale);
    t * t * (3.0 - 2.0 * t)
}

/// Paramètres de `ramp`.
pub fn between(low: f64, high: f64) -> (f32, f32) {
    (low as f32, (1.0 / (high - low)) as f32)
}

/// Couches d'étoiles : 16 bits suffisent, et la mémoire est divisée par deux.
#[inline(always)]
pub fn pack(x: f32) -> u16 {
    // SAFETY : la valeur est ramenée entre 0 et 65535,5, un NaN compris
    unsafe { (clip(x) * 65535.0 + 0.5).to_int_unchecked() }
}

#[inline(always)]
pub fn unpack(x: u16) -> f32 {
    x as f32 * (1.0 / 65535.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puissance_precise() {
        for i in 1..2000 {
            for y in [0.02f32, 0.4, 1.0, 1.36, 2.3] {
                let x = i as f32 / 1500.0;
                let (a, b) = (pow(x, y), (x as f64).powf(y as f64) as f32);
                assert!((a - b).abs() < 1.5e-6 * b.max(1e-3), "{x}^{y} : {a} au lieu de {b}");
            }
        }
        for i in 1..2000 {
            let x = i as f32 / 1500.0;
            assert!((ln(x) - (x as f64).ln() as f32).abs() < 3e-6 * (1.0 + ln(x).abs()), "ln({x}) = {}", ln(x));
        }
        assert!(pow(0.0, 1.5) < 1e-20 && pow(-1.0, 1.5) < 1e-20);
        assert_eq!((pack(1.0), pack(-3.0), pack(f32::NAN)), (65535, 0, 0));
    }
}
