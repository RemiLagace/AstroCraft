//! Homographie entre deux nuages de points appariés, comme `cv2.findHomography`.

use crate::cv::{invert, multiply, project, Matrix};
use crate::stats::solve;
use crate::tree::Point;
use astrocraft_native::math;

/// Recentre et met à l'échelle : sans cela, le calcul perd de la précision.
fn normaliser(p: &[Point]) -> Matrix {
    let n = p.len() as f64;
    let (cx, cy) = (p.iter().map(|q| q[0]).sum::<f64>() / n, p.iter().map(|q| q[1]).sum::<f64>() / n);
    let spread = p.iter().map(|q| math::hypot(q[0] - cx, q[1] - cy)).sum::<f64>() / n;
    let s = std::f64::consts::SQRT_2 / spread.max(1e-12);
    [s, 0.0, -s * cx, 0.0, s, -s * cy, 0.0, 0.0, 1.0]
}

fn scaled(m: Matrix) -> Option<Matrix> {
    let m = m.map(|v| v / m[8]);
    m.iter().all(|v| v.is_finite()).then_some(m)
}

/// Moindres carrés : solution directe, puis affinée sur l'écart réel en pixels.
pub fn fit(src: &[Point], dst: &[Point]) -> Option<Matrix> {
    if src.len() < 4 {
        return None;
    }
    let (a, b) = (normaliser(src), normaliser(dst));
    let s: Vec<Point> = src.iter().map(|p| project(&a, p[0], p[1]).into()).collect();
    let d: Vec<Point> = dst.iter().map(|p| project(&b, p[0], p[1]).into()).collect();
    let mut m = [0.0; 8];
    // Premier tour : équations linéaires. Ensuite : Gauss-Newton sur l'écart de projection.
    for turn in 0..8 {
        let mut left = vec![vec![0.0; 8]; 8];
        let mut right = vec![0.0; 8];
        let mut add = |row: [f64; 8], y: f64| {
            for i in 0..8 {
                right[i] += row[i] * y;
                for j in 0..8 {
                    left[i][j] += row[i] * row[j];
                }
            }
        };
        for (p, q) in s.iter().zip(&d) {
            let ([x, y], [u, v]) = (*p, *q);
            if turn == 0 {
                add([x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y], u);
                add([0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y], v);
            } else {
                let k = 1.0 / (m[6] * x + m[7] * y + 1.0);
                let (pu, pv) = ((m[0] * x + m[1] * y + m[2]) * k, (m[3] * x + m[4] * y + m[5]) * k);
                add([x * k, y * k, k, 0.0, 0.0, 0.0, -pu * x * k, -pu * y * k], u - pu);
                add([0.0, 0.0, 0.0, x * k, y * k, k, -pv * x * k, -pv * y * k], v - pv);
            }
        }
        let step = solve(left, right)?;
        let mut size = 0.0;
        for i in 0..8 {
            m[i] = if turn == 0 { step[i] } else { m[i] + step[i] };
            size += step[i] * step[i];
        }
        if turn > 0 && size < 1e-24 {
            break;
        }
    }
    let m = [m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], 1.0];
    scaled(multiply(&multiply(&invert(&b), &m), &a))
}

fn error2(m: &Matrix, p: &Point, q: &Point) -> f64 {
    let (x, y) = project(m, p[0], p[1]);
    (x - q[0]).powi(2) + (y - q[1]).powi(2)
}

/// Comme `fit`, sans les paires fausses : écart de plus de `limit` pixels. Toujours le même résultat.
pub fn fit_robust(src: &[Point], dst: &[Point], limit: f64) -> Option<Matrix> {
    let n = src.len();
    if n < 4 {
        return None;
    }
    let limit = limit * limit;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut draw = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut best: Option<(usize, f64, Matrix)> = None;
    let mut turns = 500usize;
    let mut turn = 0;
    while turn < turns {
        turn += 1;
        let pick = [draw(), draw(), draw(), draw()];
        if (0..4).any(|i| pick[..i].contains(&pick[i])) {
            continue;
        }
        let Some(m) = fit(&pick.map(|i| src[i]), &pick.map(|i| dst[i])) else { continue };
        let errors = src.iter().zip(dst).map(|(p, q)| error2(&m, p, q)).filter(|e| *e <= limit);
        let (count, sum) = errors.fold((0, 0.0), |(c, s), e| (c + 1, s + e));
        if best.as_ref().is_none_or(|b| count > b.0 || (count == b.0 && sum < b.1)) {
            best = Some((count, sum, m));
            // Assez de tirages pour en trouver un sans paire fausse, à 99,5 %
            let good = (count as f64 / n as f64).powi(4).clamp(1e-9, 1.0 - 1e-9);
            turns = turns.min((math::ln(0.005f64) / math::ln(1.0 - good)).ceil() as usize + 20);
        }
    }
    let mut m = best?.2;
    for _ in 0..2 {
        let good: Vec<usize> = (0..n).filter(|&i| error2(&m, &src[i], &dst[i]) <= limit).collect();
        let pick = |p: &[Point]| good.iter().map(|&i| p[i]).collect::<Vec<_>>();
        m = fit(&pick(src), &pick(dst))?;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Matrix = [0.998, 0.05, 12.0, -0.05, 1.001, -7.0, 1e-6, -2e-6, 1.0];

    fn pairs() -> (Vec<Point>, Vec<Point>) {
        let src: Vec<Point> = (0..60).map(|i| [(i * 137 % 1000) as f64, (i * 211 % 800) as f64]).collect();
        let dst = src.iter().map(|p| project(&M, p[0], p[1]).into()).collect();
        (src, dst)
    }

    #[test]
    fn retrouve_une_homographie_malgre_des_paires_fausses() {
        let (src, mut dst) = pairs();
        let gap = |m: &Matrix| src.iter().map(|p| error2(m, p, &project(&M, p[0], p[1]).into())).fold(0.0, f64::max);
        assert!(gap(&fit(&src, &dst).unwrap()) < 1e-12);
        (0..60).step_by(6).for_each(|i| dst[i][0] += 9.0);
        assert!(gap(&fit_robust(&src, &dst, 1.0).unwrap()) < 1e-12);
    }

    /// Le dernier chiffre d'une matrice suffit à garder ou écarter d'autres pixels dans la pile. Avec `f64::hypot`, Linux
    /// ne donnait pas la même que Windows et macOS.
    #[test]
    fn meme_alignement_sur_tous_les_systemes() {
        let matrices = (0..20).map(|k| {
            // Des étoiles entre deux pixels, et mesurées à peu près
            let src: Vec<Point> = (0..60).map(|i| [(i * 137 % 1000) as f64 * 9.37 + k as f64 / 3.0, (i * 211 % 800) as f64 * 7.91]).collect();
            let dst: Vec<Point> = src.iter().enumerate().map(|(i, p)| {
                let (x, y) = project(&M, p[0], p[1]);
                [x + (i * 53 % 17) as f64 / 64.0 - 0.125, y - (i * 29 % 13) as f64 / 64.0]
            }).collect();
            fit_robust(&src, &dst, 1.0).unwrap()
        });
        // FNV-1a des valeurs, bit par bit ; à remplacer seulement si le calcul change exprès
        let sum = matrices.flatten().flat_map(|v| v.to_bits().to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!(sum, 0x95c87d5ff6a5752b, "{sum:#x}");
    }
}
