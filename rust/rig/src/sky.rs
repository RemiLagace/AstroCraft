//! Où sont les cibles dans le ciel : hauteur, meilleure heure cette nuit, distance au Soleil.
//!
//! Formules approchées (quelques centièmes de degré) : bien assez pour choisir une cible ou refuser
//! un pointage dangereux, et sans aucun téléchargement. Les positions envoyées aux montures, plus
//! exactes, sont dans `epoch`.

use crate::base::round;
use crate::sys;
use serde_json::{json, Value};
use std::sync::OnceLock;

pub const MIN_ALTITUDE: f64 = 15.0; // sous cette hauteur : toits, arbres, brume ; pointage refusé
pub const GOOD_ALTITUDE: f64 = 25.0; // hauteur à atteindre dans la nuit pour conseiller une cible
const DARK: f64 = -12.0; // hauteur du Soleil sous laquelle le ciel est assez noir
const STEP: usize = 600; // pas du calcul de la nuit, en secondes
pub const SIDEREAL: f64 = 1.00273790935; // tours du ciel par jour solaire

pub(crate) type Vector = [f64; 3];
pub(crate) type Matrix = [Vector; 3];

/// Cibles proposées, dans l'ordre du fichier.
pub fn catalogue() -> &'static [Value] {
    static LIST: OnceLock<Vec<Value>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("targets.json")).expect("targets.json"))
}

pub fn target(id: &str) -> Option<&'static Value> {
    catalogue().iter().find(|c| c["id"] == id)
}

pub(crate) fn number(c: &Value, key: &str) -> f64 {
    c[key].as_f64().unwrap_or(f64::NAN)
}

/// Vecteur unitaire depuis des degrés.
pub fn unit(ra: f64, dec: f64) -> Vector {
    let (ra, dec) = (ra.to_radians(), dec.to_radians());
    [dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin()]
}

/// (ascension droite 0 à 360, déclinaison) en degrés.
pub fn angles(v: Vector) -> (f64, f64) {
    let ra = v[1].atan2(v[0]).to_degrees().rem_euclid(360.0);
    // Un angle négatif minuscule peut s'arrondir à 360 juste
    (if ra >= 360.0 { 0.0 } else { ra }, v[2].atan2(v[0].hypot(v[1])).to_degrees())
}

pub(crate) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vector, b: Vector) -> Vector {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn norm(a: Vector) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn apply(m: &Matrix, v: Vector) -> Vector {
    m.map(|row| dot(row, v))
}

pub(crate) fn transpose(m: &Matrix) -> Matrix {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}

pub(crate) fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let columns = transpose(b);
    std::array::from_fn(|i| std::array::from_fn(|j| dot(a[i], columns[j])))
}

/// Rotation des axes autour de x (0), y (1) ou z (2), comme `erfa.rx`, `ry` et `rz`.
pub(crate) fn turn(axis: usize, angle: f64) -> Matrix {
    let (s, c) = angle.sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]],
        1 => [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]],
        _ => [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

/// Distance angulaire en degrés ; atan2 reste précis aux très petits angles.
pub fn separation(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let (a, b) = (unit(ra1, dec1), unit(ra2, dec2));
    norm(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// Jours depuis J2000.0 (temps Unix en entrée).
pub(crate) fn days(t: f64) -> f64 {
    t / 86400.0 - 10957.5
}

/// Matrice J2000 -> équinoxe de la date (IAU 1976).
pub(crate) fn precession(t: f64) -> Matrix {
    let c = days(t) / 36525.0;
    let angle = |a: f64, b: f64| ((a * c + b * c * c) / 3600.0).to_radians();
    let (zeta, z, theta) = (angle(2306.2181, 0.30188), angle(2306.2181, 1.09468), angle(2004.3109, -0.42665));
    multiply(&turn(2, -z), &multiply(&turn(1, theta), &turn(2, -zeta)))
}

/// Temps sidéral local en degrés (longitude positive vers l'est).
pub fn sidereal(t: f64, longitude: f64) -> f64 {
    (280.46061837 + 360.98564736629 * days(t) + longitude).rem_euclid(360.0)
}

/// Direction du Soleil, équinoxe de la date (précision 0,01°).
pub(crate) fn sun_vector(t: f64) -> Vector {
    let d = days(t);
    let g = (357.529 + 0.98560028 * d).to_radians();
    let lon = (280.459 + 0.98564736 * d + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let tilt = (23.439 - 0.00000036 * d).to_radians();
    [lon.cos(), tilt.cos() * lon.sin(), tilt.sin() * lon.sin()]
}

fn altitude(v: Vector, t: f64, latitude: f64, longitude: f64) -> f64 {
    let (lst, lat) = (sidereal(t, longitude).to_radians(), latitude.to_radians());
    let toward = v[0] * lst.cos() + v[1] * lst.sin(); // cos(dec)·cos(angle horaire)
    (lat.sin() * v[2] + lat.cos() * toward).clamp(-1.0, 1.0).asin().to_degrees()
}

/// (hauteur, azimut) en degrés ; azimut compté du nord vers l'est.
pub fn altaz(ra: f64, dec: f64, t: f64, latitude: f64, longitude: f64) -> (f64, f64) {
    let v = apply(&precession(t), unit(ra, dec));
    let (lst, lat) = (sidereal(t, longitude).to_radians(), latitude.to_radians());
    let toward = v[0] * lst.cos() + v[1] * lst.sin();
    let west = v[0] * lst.sin() - v[1] * lst.cos();
    let azimuth = (-west).atan2(lat.cos() * v[2] - lat.sin() * toward).to_degrees();
    (altitude(v, t, latitude, longitude), azimuth.rem_euclid(360.0))
}

/// Heures depuis le passage au méridien, de -12 à +12 (positif = déjà passé).
pub fn hour_angle(ra: f64, dec: f64, t: f64, longitude: f64) -> f64 {
    let v = apply(&precession(t), unit(ra, dec));
    let here = v[1].atan2(v[0]).to_degrees();
    ((sidereal(t, longitude) - here + 180.0).rem_euclid(360.0) - 180.0) / 15.0
}

pub fn sun_separation(ra: f64, dec: f64, t: f64) -> f64 {
    let v = apply(&precession(t), unit(ra, dec));
    dot(v, sun_vector(t)).clamp(-1.0, 1.0).acos().to_degrees()
}

pub fn sun_altitude(t: f64, latitude: f64, longitude: f64) -> f64 {
    altitude(sun_vector(t), t, latitude, longitude)
}

/// Position J2000 du Soleil, en degrés.
pub fn sun(t: f64) -> (f64, f64) {
    angles(apply(&transpose(&precession(t)), sun_vector(t)))
}

/// Plus petite distance au Soleil pendant un pointage, en degrés.
///
/// On ne sait pas quel chemin prendra la monture : on regarde l'arc le plus court et celui de deux
/// moteurs (ascension droite, déclinaison) partant ensemble à la même vitesse. Si le tube est déjà
/// près du Soleil, le début du trajet ne compte pas tant qu'il s'en éloigne.
pub fn sun_on_path(ra1: f64, dec1: f64, ra2: f64, dec2: f64, t: f64) -> f64 {
    let (a, b) = (unit(ra1, dec1), unit(ra2, dec2));
    let (across, up) = ((ra2 - ra1 + 180.0).rem_euclid(360.0) - 180.0, dec2 - dec1);
    let sun = apply(&transpose(&precession(t)), sun_vector(t));
    let arc = |k: f64| {
        let v: Vector = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
        let length = norm(v);
        v.map(|x| if length > 1e-6 { x / length } else { x })
    };
    let motors = |k: f64| {
        let travel = k * across.abs().max(up.abs());
        unit(ra1 + travel.min(across.abs()).copysign(across), dec1 + travel.min(up.abs()).copysign(up))
    };
    let nearest = |path: &dyn Fn(f64) -> Vector| {
        let distance: Vec<f64> = (0..=180)
            .map(|i| dot(path(i as f64 / 180.0), sun).clamp(-1.0, 1.0).acos().to_degrees())
            .collect();
        // Premier rapprochement
        match distance.windows(2).position(|w| w[1] < w[0]) {
            Some(first) => distance[first..].iter().copied().fold(180.0, f64::min),
            None => 180.0,
        }
    };
    nearest(&arc).min(nearest(&motors))
}

/// Instants noirs de la nuit en cours, sinon de la prochaine ; vide s'il ne fait pas noir.
fn tonight(t: f64, latitude: f64, longitude: f64) -> Vec<f64> {
    (0..=86400 / STEP)
        .map(|i| t + (i * STEP) as f64)
        .skip_while(|t| sun_altitude(*t, latitude, longitude) >= DARK)
        .take_while(|t| sun_altitude(*t, latitude, longitude) < DARK)
        .collect()
}

/// Catalogue avec hauteur actuelle et meilleure heure (heure de l'ordinateur), à l'instant `t`.
pub fn targets(latitude: Option<f64>, longitude: Option<f64>, t: f64) -> Vec<Value> {
    let mut items = catalogue().to_vec();
    let level = |c: &Value| number(c, "difficulty");
    let (Some(latitude), Some(longitude)) = (latitude, longitude) else {
        for c in &mut items {
            for key in ["altitude", "best", "best_altitude", "visible"] {
                c[key] = Value::Null;
            }
        }
        items.sort_by(|a, b| level(a).total_cmp(&level(b)));
        return items;
    };
    let night = tonight(t, latitude, longitude);
    let date = precession(t);
    for c in &mut items {
        let v = apply(&date, unit(number(c, "ra"), number(c, "dec")));
        c["altitude"] = json!(round(altitude(v, t, latitude, longitude), 1));
        c["best"] = Value::Null;
        c["best_altitude"] = Value::Null;
        c["visible"] = json!(false);
        let mut top: Option<(f64, f64)> = None;
        for &when in &night {
            let high = altitude(v, when, latitude, longitude);
            if top.is_none_or(|(best, _)| high > best) {
                top = Some((high, when));
            }
        }
        if let Some((high, when)) = top {
            c["best_altitude"] = json!(round(high, 1));
            c["visible"] = json!(high >= GOOD_ALTITUDE);
            if high >= MIN_ALTITUDE {
                let [_, _, _, hour, minute, _] = sys::local(when);
                c["best"] = json!(format!("{hour:02}:{minute:02}"));
            }
        }
    }
    // Haut dans le ciel, mais une cible facile passe devant une autre à peine plus haute
    let rank = |c: &Value| 12.0 * level(c) - c["best_altitude"].as_f64().unwrap_or(0.0);
    items.sort_by(|a, b| {
        let hidden = |c: &Value| c["visible"] != true;
        hidden(a).cmp(&hidden(b)).then(rank(a).total_cmp(&rank(b)))
    });
    items
}
