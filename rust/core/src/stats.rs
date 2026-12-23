//! Médianes et centiles, avec la même interpolation que NumPy.

/// Centile `q` (0 à 100) ; l'ordre de `v` est changé. NaN si la liste est vide.
pub fn percentile_mut(v: &mut [f32], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let place = q / 100.0 * (v.len() - 1) as f64;
    let low = place.floor() as usize;
    let part = place - low as f64;
    let (_, &mut a, above) = v.select_nth_unstable_by(low, f32::total_cmp);
    if part == 0.0 {
        return a as f64;
    }
    let b = above.iter().copied().fold(f32::INFINITY, f32::min);
    a as f64 + (b as f64 - a as f64) * part
}

pub fn percentile(v: &[f32], q: f64) -> f64 {
    percentile_mut(&mut v.to_vec(), q)
}

pub fn median_mut(v: &mut [f32]) -> f64 {
    percentile_mut(v, 50.0)
}

pub fn median(v: &[f32]) -> f64 {
    median_mut(&mut v.to_vec())
}

pub fn percentile64(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let place = q / 100.0 * (v.len() - 1) as f64;
    let low = place.floor() as usize;
    let high = (low + 1).min(v.len() - 1);
    v[low] + (v[high] - v[low]) * (place - low as f64)
}

pub fn median64(v: &[f64]) -> f64 {
    percentile64(v, 50.0)
}

/// Écart typique, insensible aux valeurs extrêmes ; peut être nul.
pub fn mad(v: &[f32]) -> f64 {
    let mut v = v.to_vec();
    let middle = median_mut(&mut v) as f32;
    v.iter_mut().for_each(|x| *x = (*x - middle).abs());
    1.4826 * median_mut(&mut v)
}

pub fn mad64(v: &[f64]) -> f64 {
    let middle = median64(v);
    1.4826 * median64(&v.iter().map(|x| (x - middle).abs()).collect::<Vec<_>>())
}

/// Rangs qui trient `v` du plus petit au plus grand (égalités : ordre d'origine).
pub fn argsort(v: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
    order
}

/// Rangs du plus grand au plus petit.
pub fn argsort_down(v: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|&a, &b| v[b].total_cmp(&v[a]));
    order
}

/// Interpolation linéaire de `np.interp` : `xs` croissants, bords prolongés.
pub fn interp(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    let n = xs.partition_point(|&v| v <= x);
    if n == 0 {
        return ys[0];
    }
    if n == xs.len() {
        return ys[n - 1];
    }
    let t = (x - xs[n - 1]) / (xs[n] - xs[n - 1]);
    ys[n - 1] + (ys[n] - ys[n - 1]) * t
}

pub fn linspace(low: f64, high: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| if n < 2 { low } else { low + (high - low) * i as f64 / (n - 1) as f64 }).collect()
}

/// Moindres carrés par les équations normales, assez précis pour nos petites surfaces lisses.
/// `rows` : une ligne par mesure. `keep` : rappel ajouté à la diagonale (0 = aucun).
pub fn least_squares(rows: &[Vec<f64>], y: &[f64], keep: f64) -> Option<Vec<f64>> {
    let n = rows.first()?.len();
    let mut a = vec![vec![0.0; n]; n];
    let mut b = vec![0.0; n];
    for (row, y) in rows.iter().zip(y) {
        for i in 0..n {
            b[i] += row[i] * y;
            for j in 0..n {
                a[i][j] += row[i] * row[j];
            }
        }
    }
    (0..n).for_each(|i| a[i][i] += keep);
    solve(a, b)
}

/// Résout `a x = b` par élimination ; None si la matrice est singulière.
pub fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        let p = (i..n).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        if a[p][i].abs() < 1e-300 || !a[p][i].is_finite() {
            return None;
        }
        a.swap(i, p);
        b.swap(i, p);
        let (top, rest) = a.split_at_mut(i + 1);
        let pivot = &top[i];
        for (k, row) in rest.iter_mut().enumerate() {
            let f = row[i] / pivot[i];
            if f != 0.0 {
                for j in i..n {
                    row[j] -= f * pivot[j];
                }
                b[i + 1 + k] -= f * b[i];
            }
        }
    }
    for i in (0..n).rev() {
        let sum: f64 = (i + 1..n).map(|j| a[i][j] * b[j]).sum();
        b[i] = (b[i] - sum) / a[i][i];
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centiles_comme_numpy() {
        let v = [4.0, 1.0, 3.0, 2.0];
        assert_eq!(median(&v), 2.5);
        assert!((percentile(&v, 30.0) - 1.9).abs() < 1e-6);
        assert_eq!(percentile(&v, 100.0), 4.0);
    }

    #[test]
    fn moindres_carres_retrouvent_une_droite() {
        let rows: Vec<Vec<f64>> = (0..9).map(|x| vec![1.0, x as f64]).collect();
        let y: Vec<f64> = (0..9).map(|x| 3.0 - 2.0 * x as f64).collect();
        let k = least_squares(&rows, &y, 0.0).unwrap();
        assert!((k[0] - 3.0).abs() < 1e-9 && (k[1] + 2.0).abs() < 1e-9);
    }
}
