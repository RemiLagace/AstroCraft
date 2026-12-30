//! Filtres d'image rapides, avec les conventions d'OpenCV (bords, centres de pixels).

use astrocraft_core::Plane;
use astrocraft_native::blur::{extend, kernel, mirror};
use astrocraft_native::dispatch;
use rayon::prelude::*;

/// Pixels calculés d'un coup : le compilateur en fait des instructions vectorielles.
const LANES: usize = 32;
/// Lignes confiées à un fil : assez pour que le partage ne coûte rien.
const BAND: usize = 16;

/// Image en couleurs, un plan par couleur.
pub type Rgb = [Plane; 3];

// --------------------------------------------------------------- flous

/// Une ligne d'un filtre symétrique : colonnes, puis lignes. `rows` : lignes au-dessus et
/// au-dessous, du centre vers l'extérieur ; `gap` : écart entre deux points du noyau.
#[inline(always)]
pub fn separable_body(centre: &[f32], rows: &[(&[f32], &[f32])], k: &[f32], gap: usize, wide: &mut [f32], out: &mut [f32]) {
    let (w, half) = (out.len(), rows.len() * gap);
    {
        let middle = &mut wide[half..half + w];
        let mut at = 0;
        while at < w {
            let n = LANES.min(w - at);
            let mut sum = [0.0f32; LANES];
            if n == LANES {
                let c: &[f32; LANES] = centre[at..at + LANES].try_into().unwrap();
                (0..LANES).for_each(|i| sum[i] = k[0] * c[i]);
                for ((up, down), k) in rows.iter().zip(&k[1..]) {
                    let up: &[f32; LANES] = up[at..at + LANES].try_into().unwrap();
                    let down: &[f32; LANES] = down[at..at + LANES].try_into().unwrap();
                    (0..LANES).for_each(|i| sum[i] += k * (up[i] + down[i]));
                }
            } else {
                for i in 0..n {
                    sum[i] = k[0] * centre[at + i];
                    for ((up, down), k) in rows.iter().zip(&k[1..]) {
                        sum[i] += k * (up[at + i] + down[at + i]);
                    }
                }
            }
            middle[at..at + n].copy_from_slice(&sum[..n]);
            at += n;
        }
    }
    extend(wide, half, w);
    let mut at = 0;
    while at < w {
        let n = LANES.min(w - at);
        let mut sum = [0.0f32; LANES];
        let from = half + at;
        if n == LANES {
            let c: &[f32; LANES] = wide[from..from + LANES].try_into().unwrap();
            (0..LANES).for_each(|i| sum[i] = k[0] * c[i]);
            for (j, k) in k.iter().enumerate().skip(1) {
                let left: &[f32; LANES] = wide[from - j * gap..from - j * gap + LANES].try_into().unwrap();
                let right: &[f32; LANES] = wide[from + j * gap..from + j * gap + LANES].try_into().unwrap();
                (0..LANES).for_each(|i| sum[i] += k * (left[i] + right[i]));
            }
        } else {
            for i in 0..n {
                sum[i] = k[0] * wide[from + i];
                for (j, k) in k.iter().enumerate().skip(1) {
                    sum[i] += k * (wide[from + i - j * gap] + wide[from + i + j * gap]);
                }
            }
        }
        out[at..at + n].copy_from_slice(&sum[..n]);
        at += n;
    }
}

dispatch! {
    fn separable_row(centre: &[f32], rows: &[(&[f32], &[f32])], k: &[f32], gap: usize, wide: &mut [f32], out: &mut [f32])
        => separable_body
}

/// `k` : moitié du noyau, à partir du centre.
pub fn separable(a: &Plane, k: &[f32], gap: usize) -> Plane {
    let (w, h) = (a.width, a.height);
    let mut out = Plane::new(w, h);
    if w == 0 || h == 0 {
        return out;
    }
    let half = (k.len() - 1) * gap;
    out.data.par_chunks_mut(w * BAND).enumerate().for_each_init(
        || vec![0.0f32; w + 2 * half],
        |wide, (band, out)| {
            let mut rows = Vec::with_capacity(k.len());
            for (i, out) in out.chunks_exact_mut(w).enumerate() {
                let y = (band * BAND + i) as isize;
                rows.clear();
                rows.extend((1..k.len()).map(|j| {
                    let reach = (j * gap) as isize;
                    (a.row(mirror(y - reach, h)), a.row(mirror(y + reach, h)))
                }));
                separable_row(a.row(y as usize), &rows, k, gap, wide, out);
            }
        },
    );
    out
}

/// Comme `cv2.GaussianBlur(a, (0, 0), sigma)`.
pub fn gaussian(a: &Plane, sigma: f64) -> Plane {
    let k = kernel(sigma);
    separable(a, &k[k.len() / 2..], 1)
}

pub const LAYERS: usize = 5; // détails de 1, 2, 4, 8 et 16 px

/// Sépare les détails par taille : `keep(rang, détails)` pour chaque couche ; rend le reste, lisse.
pub fn wavelet(a: Plane, mut keep: impl FnMut(usize, Plane)) -> Plane {
    let mut current = a;
    for j in 0..LAYERS {
        let smooth = separable(&current, &[6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0], 1 << j);
        current.data.par_chunks_mut(1 << 14).zip(smooth.data.par_chunks(1 << 14))
            .for_each(|(c, s)| c.iter_mut().zip(s).for_each(|(c, s)| *c -= s));
        keep(j, current);
        current = smooth;
    }
    current
}

// --------------------------------------------------------------- médiane 5 x 5

/// Pixels triés d'un coup : au-delà, un téléphone manque de registres et tout ralentit.
const SORTED: usize = 8;
type Lane = [f32; SORTED];

/// `min` et `max` sont une seule instruction ; une comparaison suivie d'un choix en demande bien plus.
#[inline(always)]
fn order(a: &mut [Lane], low: usize, high: usize) {
    let (p, q) = (a[low], a[high]);
    a[low] = std::array::from_fn(|i| p[i].min(q[i]));
    a[high] = std::array::from_fn(|i| p[i].max(q[i]));
}

/// Trie cinq valeurs voisines.
#[inline(always)]
fn sort5(a: &mut [Lane]) {
    for (p, q) in [(0, 1), (3, 4), (2, 4), (2, 3), (1, 4), (0, 3), (0, 2), (1, 3), (1, 2)] {
        order(a, p, q);
    }
}

/// Met le minimum des `N` premières au début et leur maximum à la fin.
#[inline(always)]
fn ends<const N: usize>(c: &mut [Lane]) {
    for i in 0..N / 2 {
        order(c, i, N - 1 - i);
    }
    for i in 1..N.div_ceil(2) {
        order(c, 0, i);
    }
    for i in N / 2..N - 1 {
        order(c, i, N - 1);
    }
}

/// `row[at..]`, complété par des zéros au bout de la ligne.
#[inline(always)]
fn lane(row: &[f32], at: usize) -> Lane {
    match row[at..].first_chunk() {
        Some(whole) => *whole,
        None => std::array::from_fn(|i| row.get(at + i).copied().unwrap_or(0.0)),
    }
}

/// `rows` : cinq lignes, prolongées de deux pixels de chaque côté ; `columns` : place de travail.
#[inline(always)]
fn median_body(rows: &[Vec<f32>; 5], columns: &mut [Vec<f32>; 5], out: &mut [f32]) {
    // Chaque colonne n'est triée qu'une fois : cinq voisinages s'en servent
    for at in (0..rows[0].len()).step_by(SORTED) {
        let mut a: [Lane; 5] = std::array::from_fn(|j| lane(&rows[j], at));
        sort5(&mut a);
        for (column, a) in columns.iter_mut().zip(&a) {
            let n = SORTED.min(column.len() - at);
            column[at..at + n].copy_from_slice(&a[..n]);
        }
    }
    for (at, out) in out.chunks_mut(SORTED).enumerate().map(|(n, out)| (n * SORTED, out)) {
        let mut a: [Lane; 25] = std::array::from_fn(|i| lane(&columns[i / 5], at + i % 5));
        a.chunks_exact_mut(5).for_each(sort5);
        // Colonnes et lignes triées : six valeurs sont sûrement plus petites que la médiane, six plus
        // grandes. Restent treize candidates, dont on retire le minimum et le maximum tour à tour.
        let mut c = [3, 4, 7, 8, 9, 11, 12, 13, 15, 16, 17, 20, 21].map(|i| a[i]);
        ends::<8>(&mut c);
        c[0] = c[8];
        ends::<7>(&mut c);
        c[0] = c[9];
        ends::<6>(&mut c);
        c[0] = c[10];
        ends::<5>(&mut c);
        c[0] = c[11];
        ends::<4>(&mut c);
        c[0] = c[12];
        ends::<3>(&mut c);
        out.copy_from_slice(&c[1][..out.len()]);
    }
}

dispatch! { fn median_row(rows: &[Vec<f32>; 5], columns: &mut [Vec<f32>; 5], out: &mut [f32]) => median_body }

/// Comme `cv2.medianBlur(a, 5)` : le bord se prolonge.
pub fn median5(a: &Plane) -> Plane {
    let (w, h) = (a.width, a.height);
    let mut out = Plane::new(w, h);
    if w == 0 || h == 0 {
        return out;
    }
    out.data.par_chunks_mut(w * BAND).enumerate().for_each(|(band, out)| {
        let mut rows: [Vec<f32>; 5] = std::array::from_fn(|_| vec![0.0; w + 4]);
        let mut columns = rows.clone();
        let fill = |row: &mut Vec<f32>, y: isize| {
            let line = a.row(y.clamp(0, h as isize - 1) as usize);
            row[2..w + 2].copy_from_slice(line);
            row[..2].fill(line[0]);
            row[w + 2..].fill(line[w - 1]);
        };
        let first = (band * BAND) as isize;
        (0..5).for_each(|j| fill(&mut rows[j], first + j as isize - 2));
        for (i, out) in out.chunks_exact_mut(w).enumerate() {
            if i > 0 {
                rows.rotate_left(1);
                fill(&mut rows[4], first + i as isize + 2);
            }
            median_row(&rows, &mut columns, out);
        }
    });
    out
}

// --------------------------------------------------------------- changement de taille

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Resize {
    /// `INTER_AREA`
    Area,
    /// `INTER_CUBIC`
    Cubic,
}

type Weights = Vec<(usize, Vec<f32>)>;

fn cubic(t: f32) -> [f32; 4] {
    const A: f32 = -0.75;
    let near = |t: f32| ((A + 2.0) * t - (A + 3.0)) * t * t + 1.0;
    let first = ((A * (t + 1.0) - 5.0 * A) * (t + 1.0) + 8.0 * A) * (t + 1.0) - 4.0 * A;
    let (second, third) = (near(t), near(1.0 - t));
    [first, second, third, 1.0 - first - second - third]
}

/// Pixels de départ et leur poids, pour chaque pixel d'arrivée. `scale` : pixels de départ par
/// pixel d'arrivée.
fn weights(from: usize, to: usize, scale: f64, how: Resize, shrinking: bool) -> Weights {
    let last = from as i64 - 1;
    // Hors de l'image, le bord se prolonge : on y additionne les poids
    let gather = |first: i64, w: &[f32]| {
        let (low, high) = (first.clamp(0, last), (first + w.len() as i64 - 1).clamp(0, last));
        let mut out = vec![0.0f32; (high - low + 1) as usize];
        w.iter().enumerate().for_each(|(i, v)| out[((first + i as i64).clamp(0, last) - low) as usize] += v);
        (low as usize, out)
    };
    (0..to).map(|i| match how {
        Resize::Cubic => {
            let p = (i as f64 + 0.5) * scale - 0.5;
            gather(p.floor() as i64 - 1, &cubic((p - p.floor()) as f32))
        }
        Resize::Area if shrinking => {
            let low = i as f64 * scale;
            let high = (low + scale).min(from as f64);
            let parts: Vec<(usize, f64)> = (low.floor() as usize..(high.ceil() as usize).min(from))
                .map(|p| (p, high.min(p as f64 + 1.0) - low.max(p as f64)))
                .filter(|(_, part)| *part > 1e-3).collect();
            match parts.first() {
                Some(&(first, _)) => {
                    let sum: f64 = parts.iter().map(|p| p.1).sum();
                    (first, parts.iter().map(|p| (p.1 / sum) as f32).collect())
                }
                None => (from - 1, vec![1.0]),
            }
        }
        // Pour agrandir, OpenCV garde chaque pixel presque plat
        Resize::Area => {
            let p = (i as f64 * scale).floor();
            let t = (i as f64 + 1.0 - (p + 1.0) / scale) as f32;
            let t = if t <= 0.0 { 0.0 } else { t - t.floor() };
            gather(p as i64, &[1.0 - t, t])
        }
    }).collect()
}

/// Change la taille d'une image de `size` pixels lue ligne par ligne : `read(y, ligne)` remplit une
/// ligne de `size.0 * channels` valeurs, `put` range chaque valeur du résultat dans `out`.
#[allow(clippy::too_many_arguments)]
pub fn resize_rows<T: Send>(size: (usize, usize), to: (usize, usize), scale: (f64, f64), channels: usize, how: Resize,
                            read: impl Fn(usize, &mut [f32]) + Sync, out: &mut [T], put: impl Fn(f32) -> T + Sync) {
    let shrinking = scale.0 >= 1.0 && scale.1 >= 1.0;
    let columns = weights(size.0, to.0, scale.0, how, shrinking);
    let rows = weights(size.1, to.1, scale.1, how, shrinking);
    out.par_chunks_mut(to.0 * channels).zip(&rows).with_min_len(4).for_each_init(
        || (vec![0.0f32; size.0 * channels], vec![0.0f32; size.0 * channels]),
        |(line, sum), (out, (first, w))| {
            sum.fill(0.0);
            for (j, k) in w.iter().enumerate() {
                read(first + j, line);
                sum.iter_mut().zip(line.iter()).for_each(|(s, v)| *s += k * v);
            }
            for (out, (first, w)) in out.chunks_exact_mut(channels).zip(&columns) {
                for (c, o) in out.iter_mut().enumerate() {
                    *o = put(w.iter().enumerate().map(|(i, k)| k * sum[(first + i) * channels + c]).sum());
                }
            }
        },
    );
}

pub fn resize(a: &Plane, width: usize, height: usize, how: Resize) -> Plane {
    let mut out = Plane::new(width, height);
    let scale = (a.width as f64 / width as f64, a.height as f64 / height as f64);
    let read = |y: usize, line: &mut [f32]| line.copy_from_slice(a.row(y));
    resize_rows((a.width, a.height), (width, height), scale, 1, how, read, &mut out.data, |v| v);
    out
}

// --------------------------------------------------------------- rotation

/// Point de départ (x, y) de chaque pixel d'arrivée : matrice 2 x 3.
pub type Affine = [[f64; 3]; 2];

/// Comme `cv2.warpAffine(..., WARP_INVERSE_MAP, BORDER_REPLICATE)`, linéaire ou cubique.
pub fn warp(a: &Rgb, m: &Affine, width: usize, height: usize, smooth: bool) -> Rgb {
    let mut out: Rgb = std::array::from_fn(|_| Plane::new(width, height));
    let (w, h) = (a[0].width as i64, a[0].height as i64);
    let (first, taps) = if smooth { (-1i64, 4usize) } else { (0, 2) };
    let [r, g, b] = &mut out;
    r.data.par_chunks_mut(width).zip(g.data.par_chunks_mut(width)).zip(b.data.par_chunks_mut(width)).enumerate()
        .for_each(|(y, ((r, g), b))| {
            for x in 0..width {
                let at = |m: &[f64; 3]| m[0] * x as f64 + m[1] * y as f64 + m[2];
                let (px, py) = (at(&m[0]), at(&m[1]));
                let (fx, fy) = (px.floor(), py.floor());
                let (tx, ty) = ((px - fx) as f32, (py - fy) as f32);
                let near = |t: f32| if smooth { cubic(t) } else { [1.0 - t, t, 0.0, 0.0] };
                let (kx, ky) = (near(tx), near(ty));
                let (ix, iy) = (fx as i64 + first, fy as i64 + first);
                let columns: [usize; 4] = std::array::from_fn(|i| (ix + i as i64).clamp(0, w - 1) as usize);
                let mut sum = [0.0f32; 3];
                for (j, ky) in ky.iter().enumerate().take(taps) {
                    let row = (iy + j as i64).clamp(0, h - 1) as usize * w as usize;
                    for (s, plane) in sum.iter_mut().zip(a) {
                        let line: f32 = (0..taps).map(|i| kx[i] * plane.data[row + columns[i]]).sum();
                        *s += ky * line;
                    }
                }
                (r[x], g[x], b[x]) = (sum[0], sum[1], sum[2]);
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrocraft_core::cv;

    /// Image quelconque, toujours la même.
    fn noise(w: usize, h: usize) -> Plane {
        let mut seed = 7u32;
        Plane::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.0 - 0.3
        })
    }

    fn close(a: &Plane, b: &Plane, limit: f32) {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let worst = a.data.iter().zip(&b.data).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst <= limit, "écart {worst}");
    }

    #[test]
    fn la_mediane_est_exacte() {
        for (w, h) in [(97, 41), (32, 5), (3, 2)] {
            let a = noise(w, h);
            close(&median5(&a), &cv::median_blur(&a, 5), 0.0);
        }
    }

    #[test]
    fn les_flous_sont_ceux_du_moteur() {
        let a = noise(101, 57);
        for sigma in [0.5, 0.9, 3.0, 4.0] {
            close(&gaussian(&a, sigma), &cv::gaussian(&a, sigma), 1e-6);
        }
        let holes = [1.0, 0.0, 4.0, 0.0, 6.0, 0.0, 4.0, 0.0, 1.0].map(|v: f32| v / 16.0);
        close(&separable(&a, &[6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0], 2), &cv::separable(&a, &holes), 1e-6);
    }

    #[test]
    fn les_couches_redonnent_l_image() {
        let a = noise(80, 70);
        let mut sum: Plane = Plane::new(80, 70);
        let base = wavelet(a.clone(), |_, layer| sum = sum.zip(&layer, |a, b| a + b));
        close(&sum.zip(&base, |a, b| a + b), &a, 1e-5);
    }

    #[test]
    fn reduire_garde_la_moyenne() {
        let a = noise(90, 60);
        close(&resize(&a, 30, 20, Resize::Area), &cv::resize_area(&a, 30, 20), 1e-6);
        close(&resize(&a, 200, 130, Resize::Cubic), &cv::resize_cubic(&a, 200, 130), 1e-5);
    }
}
