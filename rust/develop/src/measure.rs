//! Centiles d'une image, arrondis comme ceux de NumPy.

/// Centile `q` (0 à 100) ; l'ordre de `v` est changé. NaN si la liste est vide.
///
/// NumPy calcule tout en 32 bits pour une image en 32 bits. Une mesure peut en tomber d'un côté ou de
/// l'autre d'un seuil de rejet : le fond du ciel ne serait alors plus tout à fait le même.
pub fn percentile(v: &mut [f32], q: f32) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let place = (v.len() - 1) as f32 * (q / 100.0);
    let low = (place.floor() as usize).min(v.len() - 1);
    let t = place - place.floor();
    let (_, &mut a, above) = v.select_nth_unstable_by(low, f32::total_cmp);
    if above.is_empty() {
        return a as f64;
    }
    let b = above.iter().copied().fold(f32::INFINITY, f32::min);
    (if t >= 0.5 { b - (b - a) * (1.0 - t) } else { a + (b - a) * t }) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entre_deux_valeurs() {
        assert_eq!(percentile(&mut [4.0, 1.0, 3.0, 2.0], 50.0), 2.5);
        assert_eq!(percentile(&mut [4.0, 1.0, 3.0, 2.0], 100.0), 4.0);
        assert_eq!(percentile(&mut [5.0], 30.0), 5.0);
    }
}
