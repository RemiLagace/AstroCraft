//! Repères célestes compris par les montures, depuis et vers J2000 (ICRS), à mieux que la seconde
//! d'arc : précession IAU 2006, principaux termes de la nutation, aberration annuelle, déviation de
//! la lumière par le Soleil. Remplace `astropy.coordinates` (TETE, FK5 J2050, FK4 B1950).

use crate::sky::{angles, apply, cross, days, dot, multiply, norm, transpose, turn, unit, Matrix, Vector};
use std::sync::OnceLock;

const ARCSEC: f64 = std::f64::consts::PI / 648_000.0;

fn normal(v: Vector) -> Vector {
    let n = norm(v);
    v.map(|x| x / n)
}

/// Termes de la nutation au-dessus de 2 millièmes de seconde : multiples de (D, M, M', F, Ω), puis
/// longitude (sinus) et obliquité (cosinus) en dix-millièmes de seconde d'arc.
#[rustfmt::skip]
const NUTATION: [([i8; 5], f64, f64); 30] = [
    ([0, 0, 0, 0, 1], -172064.2, 92052.3), ([-2, 0, 0, 2, 2], -13170.9, 5730.3),
    ([0, 0, 0, 2, 2], -2276.4, 978.5), ([0, 0, 0, 0, 2], 2074.6, -897.5),
    ([0, 1, 0, 0, 0], 1475.9, 73.9), ([-2, 1, 0, 2, 2], -516.8, 224.4),
    ([0, 0, 1, 0, 0], 711.2, -6.8), ([0, 0, 0, 2, 1], -387.3, 200.7),
    ([0, 0, 1, 2, 2], -301.5, 129.0), ([-2, -1, 0, 2, 2], 215.8, -95.9),
    ([-2, 0, 0, 2, 1], 128.2, -69.0), ([0, 0, -1, 2, 2], 123.5, -53.3),
    ([-2, 0, 1, 0, 0], -157.0, -1.3), ([0, 0, 1, 0, 1], 63.1, -33.2),
    ([0, 0, -1, 0, 1], -58.0, 31.4), ([2, 0, -1, 2, 2], -59.6, 25.5),
    ([0, 0, 1, 2, 1], -51.6, 26.4), ([0, 0, -2, 2, 1], 45.9, -24.2),
    ([2, 0, 0, 0, 0], 63.4, -1.2), ([2, 0, 0, 2, 2], -38.6, 16.4),
    ([0, 0, 2, 2, 2], -31.0, 13.2), ([-2, 0, 2, 0, 0], 47.7, -1.2),
    ([0, 0, 2, 0, 0], 29.2, -0.6), ([-2, 0, 1, 2, 2], 28.6, -12.3),
    ([0, 0, 0, 2, 0], 25.9, -0.6), ([-2, 0, 0, 2, 0], -21.8, 0.2),
    ([0, 0, -1, 2, 1], 20.5, -10.7), ([0, 2, 0, 0, 0], 16.7, -0.9),
    ([-2, 2, 0, 2, 2], -15.8, 6.9), ([0, 1, 0, 0, 1], -14.0, 8.6),
];

/// Nutation (longitude, obliquité) en secondes d'arc ; `c` : siècles depuis J2000.
fn nutation(c: f64) -> (f64, f64) {
    let angle = [297.85036 + 445_267.111480 * c, 357.52772 + 35_999.050340 * c,
                 134.96298 + 477_198.867398 * c, 93.27191 + 483_202.017538 * c,
                 125.04452 - 1934.136261 * c].map(|v: f64| v.rem_euclid(360.0).to_radians());
    NUTATION.iter().fold((0.0, 0.0), |(psi, eps), (k, a, b)| {
        let x: f64 = k.iter().zip(angle).map(|(k, v)| *k as f64 * v).sum();
        (psi + a * 1e-4 * x.sin(), eps + b * 1e-4 * x.cos())
    })
}

/// ICRS -> vrai équateur et équinoxe de la date (angles de Fukushima-Williams, IAU 2006), et
/// obliquité moyenne en radians.
fn date_matrix(c: f64) -> (Matrix, f64) {
    let gamma = -0.052928 + (10.556378 + 0.4932044 * c) * c;
    let phi = 84381.412819 + (-46.811016 + (0.0511268 + 0.00053289 * c) * c) * c;
    let psi = -0.041775 + (5038.481484 + (1.5584175 - 0.00018522 * c) * c) * c;
    let mean = 84381.406 + (-46.836769 + (-0.0001831 + 0.0020034 * c) * c) * c;
    let (dpsi, deps) = nutation(c);
    let first = multiply(&turn(0, phi * ARCSEC), &turn(2, gamma * ARCSEC));
    let last = multiply(&turn(0, -(mean + deps) * ARCSEC), &turn(2, -(psi + dpsi) * ARCSEC));
    (multiply(&last, &first), mean * ARCSEC)
}

/// Ce qui déplace les étoiles un jour donné.
struct Day {
    /// ICRS -> équateur de la date
    date: Matrix,
    /// Vitesse de la Terre, en parts de celle de la lumière (ICRS)
    speed: Vector,
    /// Direction Soleil -> Terre (ICRS), et leur distance en unités astronomiques
    earth: Vector,
    distance: f64,
}

impl Day {
    fn new(t: f64) -> Day {
        let c = days(t) / 36525.0;
        let (date, tilt) = date_matrix(c);
        // Orbite de la Terre : anomalie, excentricité, longitude vraie du Soleil et de son périgée
        let anomaly = (357.52911 + 35_999.05029 * c).to_radians();
        let e = 0.016708634 - 0.000042037 * c;
        let centre = (1.914602 - 0.004817 * c) * anomaly.sin() + 0.019993 * (2.0 * anomaly).sin()
            + 0.000289 * (3.0 * anomaly).sin();
        let mean = 280.46646 + 36_000.76983 * c;
        let sun = (mean + centre).to_radians();
        let perigee = (102.93735 + 180.0 + 1.71946 * c).to_radians();
        let k = 20.49552 * ARCSEC; // constante de l'aberration
        let back = multiply(&transpose(&date), &turn(0, -tilt));
        let speed = [k * (sun.sin() + e * perigee.sin()), -k * (sun.cos() + e * perigee.cos()), 0.0];
        Day {
            date,
            speed: apply(&back, speed),
            earth: apply(&back, [-sun.cos(), -sun.sin(), 0.0]),
            distance: 1.000001018 * (1.0 - e * e) / (1.0 + e * (anomaly + centre.to_radians()).cos()),
        }
    }

    /// Direction vraie -> direction vue de la Terre (ICRS).
    fn seen(&self, p: Vector) -> Vector {
        // Près du Soleil, la lumière est déviée ; borné comme dans la bibliothèque SOFA
        let near = (dot(p, self.earth) + 1.0).max(1e-6);
        let w = 1.97412574336e-8 / self.distance / near;
        let bend = cross(p, cross(self.earth, p));
        let p: Vector = std::array::from_fn(|i| p[i] + w * bend[i]);
        // Aberration, formule relativiste
        let slow = (1.0 - dot(self.speed, self.speed)).sqrt();
        let k = 1.0 + dot(p, self.speed) / (1.0 + slow);
        normal(std::array::from_fn(|i| slow * p[i] + k * self.speed[i]))
    }
}

/// J2000 -> position apparente de la date, attendue par les montures (degrés, temps Unix).
pub fn to_date(ra: f64, dec: f64, t: f64) -> (f64, f64) {
    let day = Day::new(t);
    angles(apply(&day.date, day.seen(unit(ra, dec))))
}

/// Position apparente de la date -> J2000.
pub fn from_date(ra: f64, dec: f64, t: f64) -> (f64, f64) {
    let day = Day::new(t);
    let goal = apply(&transpose(&day.date), unit(ra, dec));
    let mut p = goal;
    for _ in 0..4 {
        let seen = day.seen(p);
        p = normal(std::array::from_fn(|i| p[i] + goal[i] - seen[i]));
    }
    angles(p)
}

/// ICRS -> équateur moyen J2000 (FK5), à 23 millièmes de seconde près le même.
fn fk5() -> Matrix {
    multiply(&turn(0, 0.0199 * ARCSEC), &multiply(&turn(1, 0.0091 * ARCSEC), &turn(2, -0.0229 * ARCSEC)))
}

/// ICRS -> FK5, équinoxe J2050 (précession de Capitaine et al., 2003).
fn j2050() -> &'static Matrix {
    static M: OnceLock<Matrix> = OnceLock::new();
    M.get_or_init(|| {
        let c = 0.5;
        let zeta = 2.650545 + (2306.083227 + (0.2988499 + 0.01801828 * c) * c) * c;
        let z = -2.650545 + (2306.077181 + (1.0927348 + 0.01826837 * c) * c) * c;
        let theta = (2004.191903 + (-0.4294934 - 0.04182264 * c) * c) * c;
        let turned = multiply(&turn(1, theta * ARCSEC), &turn(2, -zeta * ARCSEC));
        multiply(&multiply(&turn(2, -z * ARCSEC), &turned), &fk5())
    })
}

pub fn to_j2050(ra: f64, dec: f64) -> (f64, f64) {
    angles(apply(j2050(), unit(ra, dec)))
}

pub fn from_j2050(ra: f64, dec: f64) -> (f64, f64) {
    angles(apply(&transpose(j2050()), unit(ra, dec)))
}

/// ICRS -> équateur B1950 sans termes elliptiques (Murray, 1989).
fn b1950() -> Matrix {
    let to_j2000 = [[0.9999256794956877, -0.0111814832204662, -0.0048590038153592],
                    [0.0111814832391717, 0.9999374848933135, -0.0000271625947142],
                    [0.0048590037723143, -0.0000271702937440, 0.9999881946023742]];
    multiply(&transpose(&to_j2000), &fk5())
}

/// Part constante de l'aberration, laissée dans les catalogues FK4.
fn elliptic() -> Vector {
    let k = 0.0056932f64.to_radians() * 0.01673011;
    let g = (1_015_489.951f64 / 3600.0).to_radians();
    let tilt = 84404.836 * ARCSEC;
    [k * g.sin(), -k * g.cos() * tilt.cos(), -k * g.cos() * tilt.sin()]
}

pub fn to_b1950(ra: f64, dec: f64) -> (f64, f64) {
    let (p, a) = (apply(&b1950(), unit(ra, dec)), elliptic());
    angles(normal(std::array::from_fn(|i| p[i] + a[i] - dot(a, p) * p[i])))
}

pub fn from_b1950(ra: f64, dec: f64) -> (f64, f64) {
    let (p, a) = (unit(ra, dec), elliptic());
    let p = normal(std::array::from_fn(|i| p[i] - a[i] + dot(a, p) * p[i]));
    angles(apply(&transpose(&b1950()), p))
}
