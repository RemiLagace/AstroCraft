//! Dates du calendrier et temps Unix.

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year = y - era * 400;
    let day = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

/// (année, mois, jour, heure, minute, seconde) en temps universel.
pub fn civil(t: f64) -> [i64; 6] {
    let whole = t.floor() as i64;
    let (days, rest) = (whole.div_euclid(86400), whole.rem_euclid(86400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year, month, doy - (153 * mp + 2) / 5 + 1, rest / 3600, rest / 60 % 60, rest % 60]
}

/// « 2026-01-31T23:59:59.123 » ; `digits` décimales, coupées et non arrondies.
pub fn stamp(t: f64, digits: usize) -> String {
    let [y, m, d, h, min, s] = civil(t);
    let mut out = format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}");
    if digits > 0 {
        // Au millionième, comme Python : 0,2999999 seconde est bien 0,3
        let micro = (((t - t.floor()) * 1e6).round_ties_even() as i64).min(999_999);
        out.push('.');
        out.push_str(&format!("{micro:06}")[..digits.min(6)]);
    }
    out
}

fn digits(text: &[u8]) -> Option<i64> {
    (!text.is_empty() && text.iter().all(u8::is_ascii_digit))
        .then(|| text.iter().fold(0, |n, c| n * 10 + (c - b'0') as i64))
}

fn date(b: &[u8]) -> Option<[i64; 3]> {
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (digits(&b[..4])?, digits(&b[5..7])?, digits(&b[8..])?);
    // Un jour qui n'existe pas ne se retrouve pas au retour
    let back = civil(days_from_civil(y, m, d) as f64 * 86400.0);
    (y > 0 && (1..=12).contains(&m) && back[..3] == [y, m, d]).then_some([y, m, d])
}

/// Date ISO 8601 en UTC, avec ou sans « Z », avec un nombre quelconque de décimales.
pub fn parse_utc(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    if b.len() < 19 || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let [y, m, d] = date(&b[..10])?;
    let (h, min, s) = (digits(&b[11..13])?, digits(&b[14..16])?, digits(&b[17..19])?);
    if h > 23 || min > 59 || s > 59 {
        return None;
    }
    let part = match b.get(19) {
        Some(b'.') => {
            let n = b[20..].iter().take_while(|c| c.is_ascii_digit()).count();
            text[19..20 + n].parse().unwrap_or(0.0)
        }
        _ => 0.0,
    };
    Some((days_from_civil(y, m, d) * 86400 + h * 3600 + min * 60 + s) as f64 + part)
}

/// Vrai pour une date ISO 8601 lisible, seule ou suivie d'une heure plus ou moins complète.
pub fn is_iso(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() < 10 || date(&b[..10]).is_none() {
        return false;
    }
    if b.len() == 10 {
        return true;
    }
    let Some(time) = text.get(11..) else { return false };
    let time = time.strip_suffix(['Z', 'z']).unwrap_or(time);
    let (time, zone) = match time.find(['+', '-']) {
        Some(at) => (&time[..at], Some(&time[at + 1..])),
        None => (time, None),
    };
    let clock = |text: &str| {
        let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
        let fields: Vec<_> = whole.split(':').collect();
        let good = |(i, f): (usize, &&str)| f.len() == 2 && digits(f.as_bytes()).is_some_and(|v| v < [24, 60, 60][i]);
        fields.len() <= 3 && fields.iter().enumerate().all(good) && digits(part.as_bytes()).is_some()
            && (fields.len() == 3 || !text.contains('.'))
    };
    clock(time) && zone.is_none_or(clock)
}
