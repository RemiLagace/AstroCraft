//! Position céleste écrite dans un en-tête, avec les mêmes mots-clés, valeurs et commentaires que
//! `WCS.to_header()` d'astropy.

use crate::cards::Cards;
use crate::text::{date, days_from_civil};
use crate::wcs::Wcs;
use astrocraft_core::fits::{Card, Header};

/// Nombre à 14 chiffres significatifs, comme `%20.14G`.
fn digits(v: f64) -> String {
    if v == 0.0 {
        return "0.0".into();
    }
    let text = format!("{v:.13e}");
    let (mantissa, power) = text.split_once('e').expect("exposant");
    let power: i32 = power.parse().expect("exposant");
    if !(-4..14).contains(&power) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        return format!("{mantissa}E{}{:02}", if power < 0 { '-' } else { '+' }, power.abs());
    }
    let text = format!("{v:.*}", (13 - power) as usize);
    let text = if text.contains('.') { text.trim_end_matches('0') } else { &text };
    if text.ends_with('.') || !text.contains('.') { format!("{}.0", text.trim_end_matches('.')) } else { text.into() }
}

/// Jour julien modifié d'une date « AAAA-MM-JJ » ou « AAAA-MM-JJThh:mm:ss ».
fn julian(date: &str) -> Option<f64> {
    let (day, hour) = date.trim().split_once('T').unwrap_or((date.trim(), "0:0:0"));
    let mut parts = day.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let mut parts = hour.trim_end_matches('Z').splitn(3, ':').map(|p| p.parse::<f64>().ok());
    let seconds = parts.next()?? * 3600.0 + parts.next()?? * 60.0 + parts.next()??;
    Some(days_from_civil(y, m, d) as f64 + 40587.0 + seconds / 86400.0)
}

/// Date d'un jour julien modifié, à la milliseconde ; l'heure est omise à minuit.
fn calendar(mjd: f64) -> String {
    let ms = ((mjd - mjd.floor()) * 86_400_000.0).round() as i64;
    let day = date(mjd.floor() as i64 - 40587 + ms / 86_400_000);
    let ms = ms % 86_400_000;
    let hour = format!("T{:02}:{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    match ms {
        0 => day,
        _ if ms % 1000 == 0 => day + &hour,
        _ => format!("{day}{hour}.{:03}", ms % 1000),
    }
}

/// Mots-clés recopiés s'ils sont là, dans l'ordre d'astropy.
const BEFORE: [(&str, &str); 23] = [
    ("RESTFRQ", "[Hz] Line rest frequency"),
    ("RESTWAV", "[Hz] Line rest wavelength"),
    ("CNAME1", "Axis name for labelling purposes"),
    ("CNAME2", "Axis name for labelling purposes"),
    ("CRDER1", "[deg] Random error in coordinate"),
    ("CRDER2", "[deg] Random error in coordinate"),
    ("CSYER1", "[deg] Systematic error in coordinate"),
    ("CSYER2", "[deg] Systematic error in coordinate"),
    ("WCSNAME", "Coordinate system title"),
    ("TIMESYS", "Time scale"),
    ("TREFPOS", "Time reference position"),
    ("TREFDIR", "Time reference direction"),
    ("PLEPHEM", "Ephemerides used for pathlength delays"),
    ("TIMEUNIT", "Time units"),
    ("DATEREF", "ISO-8601 fiducial time"),
    ("MJDREF", "[d] MJD of fiducial time"),
    ("TIMEOFFS", "[s] Clock correction"),
    ("DATE-OBS", "ISO-8601 time of observation"),
    ("MJD-OBS", "[d] MJD of observation"),
    ("JEPOCH", "[a] Julian epoch of observation"),
    ("BEPOCH", "[a] Besselian epoch of observation"),
    ("DATE-BEG", "ISO-8601 time at start of observation"),
    ("MJD-BEG", "[d] MJD at start of observation"),
];
const AFTER: [(&str, &str); 16] = [
    ("TSTART", "[s] Time elapsed since fiducial time at start"),
    ("DATE-AVG", "ISO-8601 time at midpoint of observation"),
    ("MJD-AVG", "[d] MJD at midpoint of observation"),
    ("DATE-END", "ISO-8601 time at end of observation"),
    ("MJD-END", "[d] MJD at end of observation"),
    ("TSTOP", "[s] Time elapsed since fiducial time at end"),
    ("XPOSURE", "[s] Exposure (integration) time"),
    ("TELAPSE", "[s] Elapsed time (start to stop)"),
    ("TIMSYER", "[s] Systematic error in time measurements"),
    ("TIMRDER", "[s] Relative error in time measurements"),
    ("TIMEDEL", "[s] Time resolution"),
    ("TIMEPIXR", "Reference position of timestamp in binned data"),
    ("OBSGEO-X", "[m] observatory X-coordinate"),
    ("OBSGEO-Y", "[m] observatory Y-coordinate"),
    ("OBSGEO-Z", "[m] observatory Z-coordinate"),
    ("OBSORBIT", "Spacecraft orbit ephemeris file"),
];
const LAST: [(&str, &str); 6] = [
    ("SPECSYS", "Reference frame of spectral coordinates"),
    ("SSYSOBS", "Reference frame of spectral observation"),
    ("VELOSYS", "[m/s] Velocity towards source"),
    ("ZSOURCE", "Redshift of the source"),
    ("SSYSSRC", "Reference frame of source redshift"),
    ("VELANGL", "[deg] Velocity orientation angle"),
];

pub fn write(wcs: &Wcs, from: &Header, to: &mut Cards) {
    let mut put = |key: &str, value: Card, comment: &str| {
        let text = match &value {
            Card::Text(t) => format!("{:<20}", format!("'{}'", t.replace('\'', "''"))),
            Card::Int(v) => format!("{v:>20}"),
            other => format!("{:>20}", digits(other.number().unwrap_or(0.0))),
        };
        to.merge(key, value, comment, &format!("{key:<8}= {text} / {comment}"));
    };
    let axes = |name: &str| [format!("{name}1"), format!("{name}2")];
    put("WCSAXES", 2.into(), "Number of coordinate axes");
    for (key, v) in axes("CRPIX").iter().zip(wcs.crpix) {
        put(key, v.into(), "Pixel coordinate of reference point");
    }
    for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        if wcs.pc[i][j] != (i == j) as u8 as f64 {
            put(&format!("PC{}_{}", i + 1, j + 1), wcs.pc[i][j].into(), "Coordinate transformation matrix element");
        }
    }
    for (key, v) in axes("CDELT").iter().zip(wcs.cdelt) {
        put(key, v.into(), "[deg] Coordinate increment at reference point");
    }
    for key in axes("CUNIT") {
        put(&key, "deg".into(), "Units of coordinate increment and value");
    }
    for (key, kind) in axes("CTYPE").iter().zip(&wcs.ctype) {
        let name = match kind.get(..4).unwrap_or("") {
            "RA--" => "Right ascension",
            "DEC-" => "Declination",
            "GLON" => "Galactic longitude",
            "GLAT" => "Galactic latitude",
            "ELON" => "Ecliptic longitude",
            "ELAT" => "Ecliptic latitude",
            _ => "Coordinate",
        };
        match kind.strip_suffix("-SIP") {
            Some(plain) => put(key, plain.into(), "TAN (gnomonic) projection + SIP distortions"),
            None => put(key, kind.as_str().into(), &format!("{name}, gnomonic projection")),
        }
    }
    for (key, v) in axes("CRVAL").iter().zip(wcs.crval) {
        put(key, v.into(), "[deg] Coordinate value at reference point");
    }
    put("LONPOLE", wcs.lonpole.into(), "[deg] Native longitude of celestial pole");
    put("LATPOLE", wcs.crval[1 - wcs.lon].into(), "[deg] Native latitude of celestial pole");

    let mut copy = |list: &[(&str, &str)]| {
        for (key, comment) in list {
            let value = match from.get(key) {
                Some(Card::Int(v)) => Some((*v as f64).into()),
                Some(Card::Text(t)) if t.trim().is_empty() => None,
                Some(value) => Some(value.clone()),
                None if *key == "MJDREF" => Some(0.0.into()),
                // Une date sans son jour julien, ou l'inverse : astropy calcule celui qui manque
                None => match key.split_once('-') {
                    Some(("MJD", k)) => julian(&from.text(&format!("DATE-{k}"))).map(Card::from),
                    Some(("DATE", k)) => from.number(&format!("MJD-{k}")).map(|v| calendar(v).into()),
                    _ => None,
                },
            };
            if let Some(value) = value {
                put(key, value, comment);
            }
        }
    };
    copy(&BEFORE);
    copy(&AFTER);
    let year = from.number("EQUINOX").or_else(|| from.number("EPOCH"));
    let frame = [from.text("RADESYS"), from.text("RADECSYS")].into_iter().find(|t| !t.is_empty());
    let equatorial = wcs.ctype[wcs.lon].starts_with("RA--");
    let usual = || equatorial.then(|| year.map_or("ICRS", |y| if y < 1984.0 { "FK4" } else { "FK5" }).to_string());
    if let Some(frame) = frame.or_else(usual) {
        put("RADESYS", frame.into(), "Equatorial coordinate system");
    }
    if let Some(year) = year {
        put("EQUINOX", year.into(), "[yr] Equinox of equatorial coordinates");
    }
    for (key, comment) in LAST {
        match from.get(key) {
            Some(Card::Int(v)) => put(key, (*v as f64).into(), comment),
            Some(v) => put(key, v.clone(), comment),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_ecrits_comme_wcslib() {
        for (v, text) in [(0.0, "0.0"), (630.0, "630.0"), (-1e-5, "-1E-05"), (1.7472849307911e-5, "1.7472849307911E-05"),
                          (2834.11808811451, "2834.1180881145"), (0.0001, "0.0001"), (0.75776224319270, "0.7577622431927"),
                          (-1386987450.84071, "-1386987450.8407"), (-0.000277777777777778, "-0.00027777777777778")] {
            assert_eq!(digits(v), text);
        }
        assert_eq!(julian("2020-01-02T12:00:00"), Some(58850.5));
        assert_eq!(julian("02/01/98"), None);
        for (mjd, text) in [(58850.0, "2020-01-02"), (58850.5, "2020-01-02T12:00:00"), (58850.1, "2020-01-02T02:24:00"),
                            (60461.312996631944, "2024-05-31T07:30:42.909"), (-5.5, "1858-11-11T12:00:00")] {
            assert_eq!(calendar(mjd), text);
        }
    }
}
