//! Position dans le ciel de chaque pixel, d'après l'en-tête : projection TAN avec CD, PC + CDELT ou
//! CROTA, et les distorsions SIP ou TPV. Mêmes résultats qu'astropy (voir `rust/archives/src/tests.rs`).
//!
//! Ne dépend que de `Header`, pour servir aussi à l'empilement. Pixels comptés à partir de 0, dans
//! l'ordre du fichier.

use crate::fits::Header;
use astrocraft_native::math;

type Matrix = [[f64; 2]; 2];

/// Coefficients `[p][q]` de `u^p v^q`.
type Table = Vec<Vec<f64>>;

#[derive(Clone, Debug)]
pub struct Wcs {
    /// Pixel de référence, compté à partir de 1 comme dans l'en-tête
    pub crpix: [f64; 2],
    pub pc: Matrix,
    pub cdelt: [f64; 2],
    /// Position du pixel de référence, en degrés, dans l'ordre des axes
    pub crval: [f64; 2],
    pub ctype: [String; 2],
    pub lonpole: f64,
    /// Axe de la longitude (0 ou 1)
    pub lon: usize,
    /// En réduisant l'image, l'échelle change dans la matrice plutôt que dans `cdelt` (comme astropy)
    scaled: bool,
    sip: Option<[Table; 2]>,
    tpv: Option<[Vec<f64>; 2]>,
}

/// Degrés dans une unité, ou None si nous ne la connaissons pas.
fn degrees(unit: &str) -> Option<f64> {
    Some(match unit.trim().to_lowercase().as_str() {
        "" | "deg" | "degree" | "degrees" => 1.0,
        "arcmin" => 1.0 / 60.0,
        "arcsec" => 1.0 / 3600.0,
        "mas" => 1.0 / 3.6e6,
        "rad" => 180.0 / std::f64::consts::PI,
        _ => return None,
    })
}

/// Vrai si ces deux types d'axe sont une longitude et une latitude.
fn is_pair(lon: &str, lat: &str) -> bool {
    (lon == "RA" && lat == "DEC")
        || (lon.len() == 4 && lat.len() == 4 && lon[..1] == lat[..1] && lon.ends_with("LON") && lat.ends_with("LAT"))
}

fn solve(m: &Matrix, v: [f64; 2]) -> [f64; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    [(m[1][1] * v[0] - m[0][1] * v[1]) / det, (m[0][0] * v[1] - m[1][0] * v[0]) / det]
}

/// Cherche le point que `f` envoie sur `wanted`, par la méthode de Newton. NaN s'il n'y en a pas.
fn invert(f: impl Fn([f64; 2]) -> [f64; 2], wanted: [f64; 2], step: f64) -> [f64; 2] {
    let mut p = wanted;
    for _ in 0..50 {
        let at = |x: f64, y: f64| f([p[0] + x, p[1] + y]);
        let here = at(0.0, 0.0);
        let miss = [wanted[0] - here[0], wanted[1] - here[1]];
        let (a, b, c, d) = (at(step, 0.0), at(-step, 0.0), at(0.0, step), at(0.0, -step));
        let slope = [[a[0] - b[0], c[0] - d[0]], [a[1] - b[1], c[1] - d[1]]].map(|r| r.map(|v| v / (2.0 * step)));
        let by = solve(&slope, miss);
        p = [p[0] + by[0], p[1] + by[1]];
        if !(p[0].is_finite() && p[1].is_finite()) {
            break;
        }
        if by[0].abs().max(by[1].abs()) < 1e-7 * step {
            return p;
        }
    }
    [f64::NAN; 2]
}

fn sip_table(h: &Header, name: &str) -> Option<Table> {
    let order = h.int(&format!("{name}_ORDER"))?;
    if !(2..=9).contains(&order) {
        return None;
    }
    let one = |p, q| if p + q <= order { h.number(&format!("{name}_{p}_{q}")).unwrap_or(0.0) } else { 0.0 };
    Some((0..=order).map(|p| (0..=order).map(|q| one(p, q)).collect()).collect())
}

/// Polynôme TPV ; `x` est l'axe corrigé, `y` l'autre.
fn tpv(k: &[f64], x: f64, y: f64) -> f64 {
    let r = math::hypot(x, y);
    let mut out = k[0] + k[1] * x + k[2] * y + k[3] * r;
    let mut n = 4;
    for degree in 2..=7 {
        for q in 0..=degree {
            out += k[n] * math::powi(x, degree - q) * math::powi(y, q);
            n += 1;
        }
        if degree % 2 == 1 {
            out += k[n] * math::powi(r, degree);
            n += 1;
        }
    }
    out
}

impl Wcs {
    /// None si l'en-tête n'a pas de position, ou une projection que nous ne connaissons pas.
    pub fn read(h: &Header) -> Option<Wcs> {
        let ctype = ["CTYPE1", "CTYPE2"].map(|k| h.text(k).trim().to_uppercase());
        let short = |t: &str| t.get(..4).unwrap_or(t).trim_end_matches('-').to_string();
        let (a, b) = (short(&ctype[0]), short(&ctype[1]));
        let lon = if is_pair(&a, &b) { 0 } else if is_pair(&b, &a) { 1 } else { return None };

        let unit = [degrees(&h.text("CUNIT1"))?, degrees(&h.text("CUNIT2"))?];
        let two = |name: &str, default: f64| [1, 2].map(|i| h.number(&format!("{name}{i}")).unwrap_or(default));
        let (crpix, crval) = (two("CRPIX", 0.0), two("CRVAL", 0.0));
        let mut cdelt = two("CDELT", 1.0);
        let grid = |name: &str| [1, 2].map(|i| [1, 2].map(|j| h.number(&format!("{name}{i}_{j}"))));
        let (pc, cd) = (grid("PC"), grid("CD"));
        let given = |m: &[[Option<f64>; 2]; 2]| m.iter().flatten().any(Option::is_some);
        let (mut whole, mut scaled) = (false, false);
        let mut matrix = [[1.0, 0.0], [0.0, 1.0]];
        if given(&pc) {
            matrix = [0, 1].map(|i| [0, 1].map(|j| pc[i][j].unwrap_or((i == j) as u8 as f64)));
            scaled = matrix[0][1] != 0.0 || matrix[1][0] != 0.0;
        } else if given(&cd) {
            (whole, scaled) = (true, true); // CDi_j contient déjà l'échelle
            cdelt = [1.0, 1.0];
            matrix = [0, 1].map(|i| [0, 1].map(|j| cd[i][j].unwrap_or(0.0) * unit[i]));
        } else if let Some(turn) = h.number(&format!("CROTA{}", 2 - lon)).filter(|v| *v != 0.0) {
            let (s, c) = math::sin_cos(turn.to_radians());
            let sign = if lon == 0 { 1.0 } else { -1.0 };
            matrix = [[c, -sign * s * cdelt[1] / cdelt[0]], [sign * s * cdelt[0] / cdelt[1], c]];
        }
        if !whole {
            cdelt = [cdelt[0] * unit[0], cdelt[1] * unit[1]];
        }
        let crval = [crval[0] * unit[0], crval[1] * unit[1]];
        let det = (matrix[0][0] * matrix[1][1] - matrix[0][1] * matrix[1][0]) * cdelt[0] * cdelt[1];
        if !(det.is_finite() && det != 0.0 && crpix.iter().chain(&crval).all(|v| v.is_finite()) && crval[1 - lon].abs() <= 90.0) {
            return None;
        }
        let lonpole = h.number("LONPOLE").unwrap_or(if crval[1 - lon] >= 90.0 { 0.0 } else { 180.0 });

        let mut sip = match (sip_table(h, "A"), sip_table(h, "B")) {
            (Some(a), Some(b)) => Some([a, b]),
            (None, None) => None,
            _ => return None, // une moitié seulement : en-tête incohérent
        };
        let pv = |i: usize, m: usize| h.number(&format!("PV{}_{m}", i + 1));
        let has_pv = |from: usize| (0..2).any(|i| (from..40).any(|m| pv(i, m).is_some()));
        let mut distorted = None;
        let kind = |end: &str| ctype.iter().all(|t| t.get(5..).is_some_and(|p| p == end));
        // Avant 2012, SCAMP écrivait TAN pour TPV ; ses coefficients passent alors avant SIP
        if kind("TPV") || (kind("TAN") && has_pv(5)) {
            sip = None;
            let read = |i: usize| (0..40).map(|m| pv(i, m).unwrap_or((m == 1) as u8 as f64)).collect();
            distorted = Some([read(0), read(1)]);
        } else if !(kind("TAN") || kind("TAN-SIP")) || (has_pv(0) && sip.is_none()) {
            return None;
        }
        Some(Wcs { crpix, pc: matrix, cdelt, crval, ctype, lonpole, lon, scaled, sip, tpv: distorted })
    }

    /// Vrai si l'image a une distorsion, que la matrice seule ne décrit pas.
    pub fn distorted(&self) -> bool {
        self.sip.is_some() || self.tpv.is_some()
    }

    fn sip(&self, p: [f64; 2]) -> [f64; 2] {
        let Some(tables) = &self.sip else { return p };
        let (u, v) = (p[0], p[1]);
        let sum = |t: &Table| t.iter().rev().fold(0.0, |s, row| s * u + row.iter().rev().fold(0.0, |s, k| s * v + k));
        [u + sum(&tables[0]), v + sum(&tables[1])]
    }

    fn tpv(&self, p: [f64; 2]) -> [f64; 2] {
        match &self.tpv {
            Some([a, b]) => [tpv(a, p[0], p[1]), tpv(b, p[1], p[0])],
            None => p,
        }
    }

    /// (longitude, latitude) en degrés du pixel (x, y).
    pub fn to_sky(&self, x: f64, y: f64) -> (f64, f64) {
        let p = self.sip([x + 1.0 - self.crpix[0], y + 1.0 - self.crpix[1]]);
        let line = |i: usize| self.cdelt[i] * (self.pc[i][0] * p[0] + self.pc[i][1] * p[1]);
        let flat = self.tpv([line(0), line(1)]);
        let (x, y) = (flat[self.lon].to_radians(), flat[1 - self.lon].to_radians());
        let (s, c) = math::sin_cos((self.lonpole - 180.0).to_radians());
        let (x, y) = (x * c + y * s, y * c - x * s);
        let (sin0, cos0) = math::sin_cos(self.crval[1 - self.lon].to_radians());
        let far = cos0 - y * sin0;
        let ra = self.crval[self.lon] + math::atan2(x, far).to_degrees();
        (ra.rem_euclid(360.0), math::atan2(sin0 + y * cos0, math::hypot(x, far)).to_degrees())
    }

    /// Pixel qui montre ce point du ciel ; NaN s'il est derrière nous.
    pub fn to_pixel(&self, lon: f64, lat: f64) -> (f64, f64) {
        let (sin0, cos0) = math::sin_cos(self.crval[1 - self.lon].to_radians());
        let (sin, cos) = math::sin_cos(lat.to_radians());
        let (s, c) = math::sin_cos((lon - self.crval[self.lon]).to_radians());
        let depth = sin0 * sin + cos0 * cos * c;
        if !(depth > 0.0) {
            return (f64::NAN, f64::NAN);
        }
        let (x, y) = (cos * s / depth, (cos0 * sin - sin0 * cos * c) / depth);
        let (s, c) = math::sin_cos((self.lonpole - 180.0).to_radians());
        let (x, y) = ((x * c - y * s).to_degrees(), (x * s + y * c).to_degrees());
        let mut flat = [0.0; 2];
        (flat[self.lon], flat[1 - self.lon]) = (x, y);
        if self.tpv.is_some() {
            flat = invert(|p| self.tpv(p), flat, 1e-4);
        }
        let p = solve(&self.pc, [flat[0] / self.cdelt[0], flat[1] / self.cdelt[1]]);
        let p = if self.sip.is_some() { invert(|p| self.sip(p), p, 0.01) } else { p };
        (p[0] + self.crpix[0] - 1.0, p[1] + self.crpix[1] - 1.0)
    }

    /// Position après avoir coupé l'image : (x0, y0) devient son premier pixel.
    pub fn cut(&mut self, x0: usize, y0: usize) {
        self.crpix = [self.crpix[0] - x0 as f64, self.crpix[1] - y0 as f64];
    }

    /// Position après une moyenne par blocs de `n` x `n`.
    pub fn bin(&mut self, n: usize) {
        let n = n as f64;
        self.crpix = self.crpix.map(|v| (v - 1.0) / n + 0.5 + 1.0 / n / 2.0);
        if self.scaled {
            self.pc = self.pc.map(|row| row.map(|v| v * n));
        } else {
            self.cdelt = self.cdelt.map(|v| v * n);
        }
        for (p, row) in self.sip.iter_mut().flatten().flat_map(|t| t.iter_mut().enumerate()) {
            row.iter_mut().enumerate().for_each(|(q, k)| *k *= math::powi(n, (p + q) as i32 - 1));
        }
    }
}
