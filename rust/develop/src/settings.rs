//! Réglages : étapes, palettes, styles, et recette toujours complète et valide.

use astrocraft_core::{json, Map, Value};

pub const STEPS: [&str; 9] = ["crop", "gradient", "palette", "light", "denoise", "detail", "colour", "tone", "stars"];
/// Étapes lourdes, visibles elles aussi.
pub const HEAVY: [&str; 3] = ["stack", "optics", "starless"];
pub const GLOW: &str = "glow"; // vue de la lueur enlevée par « gradient »
pub const MASK: &str = "mask"; // vue de ce qui a été retiré avec les étoiles
pub const BURNT: &str = "burnt"; // vue des zones de l'objet devenues toutes blanches
pub const CAN_SKIP: [&str; 6] = ["gradient", "denoise", "detail", "colour", "tone", "stars"];

pub const SHO3: [&str; 3] = ["SII", "Ha", "OIII"];
pub const DUO_SOURCES: [&str; 3] = ["RGB.r", "RGB.g", "RGB.b"];

/// Palette et filtres requis ; l'ordre est celui des préférences automatiques.
/// Les noms de trois lettres se lisent rouge-vert-bleu : SHO = SII rouge, Ha vert, OIII bleu.
pub const PALETTES: [(&str, &[&str]); 15] = [
    ("SHO", &SHO3),
    ("GOLD", &SHO3),
    ("FORAXX", &SHO3),
    ("BLUEGOLD", &SHO3),
    ("HSO", &SHO3),
    ("HOS", &SHO3),
    ("OHS", &SHO3),
    ("NATURAL", &SHO3),
    ("HOO", &["Ha", "OIII"]),
    ("HALRGB", &["L", "R", "G", "B", "Ha"]),
    ("LRGB", &["L", "R", "G", "B"]),
    ("HARGB", &["R", "G", "B", "Ha"]),
    ("RGB3", &["R", "G", "B"]),
    ("RGB", &["RGB"]),
    ("DUO", &["RGB"]),
];
/// Ha ajouté aux vraies couleurs : rouge, et un peu de bleu (raie Hb).
pub const HYDROGEN: [f64; 3] = [1.0, 0.0, 0.1];
/// Palette « Bleu et orange » : parts de SII, Ha et OIII dans le rouge, le vert et le bleu.
pub const BLUEGOLD: [[f64; 3]; 3] = [[2.8, 0.95, -1.65], [-0.05, 0.95, 0.25], [-1.9, 0.45, 2.6]];

/// Couleurs dont la saturation se règle à part, et leur place sur le cercle des teintes (degrés).
pub const HUES: [(&str, f64); 7] = [("red", 0.0), ("orange", 30.0), ("yellow", 60.0), ("green", 120.0),
                                    ("cyan", 180.0), ("blue", 240.0), ("magenta", 300.0)];

type Limits = Option<(i64, i64, i64)>;

/// Réglages de chaque étape : (minimum, maximum, défaut) ; None = pas un simple nombre.
pub const PARAMS: [(&str, &[(&str, Limits)]); 9] = [
    ("crop", &[("autocrop", Some((0, 1, 1))), ("mirror", Some((0, 1, 0))), ("angle", Some((-180, 180, 0))),
               ("crop_left", Some((0, 45, 0))), ("crop_right", Some((0, 45, 0))), ("crop_top", Some((0, 45, 0))),
               ("crop_bottom", Some((0, 45, 0)))]),
    ("gradient", &[("gradient", Some((0, 5, 5))), ("zones", None)]), // 4 : sur mesure, 5 : auto (surface.rs)
    ("palette", &[("palette", None), ("mix", None), ("base", None)]),
    ("light", &[("brightness", Some((0, 100, 50))), ("core", Some((0, 100, 50)))]),
    ("denoise", &[("denoise", Some((0, 100, 50)))]),
    ("detail", &[("detail", Some((0, 100, 35)))]),
    ("colour", &[("saturation", Some((0, 100, 55))), ("degreen", Some((0, 100, 70))), ("red", Some((-50, 50, 0))),
                 ("green", Some((-50, 50, 0))), ("blue", Some((-50, 50, 0))), ("vivid", None)]),
    ("tone", &[("contrast", Some((0, 100, 35)))]),
    ("stars", &[("stars", Some((0, 100, 70))), ("starcolour", Some((0, 100, 40)))]),
];

type Style = (&'static str, [i64; 7]);
const STYLE_KEYS: [&str; 7] = ["brightness", "core", "contrast", "saturation", "detail", "denoise", "stars"];
pub const STYLES: [Style; 4] = [
    ("natural", [50, 50, 35, 55, 35, 50, 70]),
    ("vivid", [60, 50, 60, 78, 55, 55, 55]),
    ("soft", [48, 50, 12, 42, 8, 80, 45]),
    ("starless", [58, 50, 50, 68, 45, 60, 0]),
];

pub fn place(step: &str) -> usize {
    STEPS.iter().position(|s| *s == step).unwrap_or(STEPS.len())
}

/// Champs `steps` et `styles` de l'état d'un projet.
pub fn describe() -> Value {
    let steps: Vec<Value> = PARAMS.iter().map(|(step, params)| {
        let params: Map<String, Value> = params.iter()
            .filter_map(|(k, limits)| limits.map(|(low, high, usual)| (k.to_string(), json!([low, high, usual]))))
            .collect();
        json!({"id": step, "can_skip": CAN_SKIP.contains(step), "params": params})
    }).collect();
    let styles: Map<String, Value> = STYLES.iter().map(|(name, values)| {
        let style: Map<String, Value> = STYLE_KEYS.iter().zip(values).map(|(k, v)| (k.to_string(), json!(v))).collect();
        (name.to_string(), Value::Object(style))
    }).collect();
    json!({"steps": steps, "styles": styles})
}

// --------------------------------------------------------------- palettes et mélanges

/// Parts de rouge, de vert et de bleu de chaque pile.
pub type Mix = Vec<(String, [f64; 3])>;

pub fn part<'a>(mix: &'a Mix, name: &str) -> Option<&'a [f64; 3]> {
    mix.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

pub fn mix_value(mix: &Mix) -> Value {
    Value::Object(mix.iter().map(|(n, v)| (n.clone(), json!(v))).collect())
}

pub fn broad(palette: &str) -> bool {
    ["HALRGB", "LRGB", "HARGB", "RGB3", "RGB"].contains(&palette)
}

fn needs(palette: &str) -> Option<&'static [&'static str]> {
    PALETTES.iter().find(|(p, _)| *p == palette).map(|(_, need)| *need)
}

fn has<S: AsRef<str>>(names: &[S], name: &str) -> bool {
    names.iter().any(|n| n.as_ref() == name)
}

pub fn available_palettes<S: AsRef<str>>(filters: &[S]) -> Vec<&'static str> {
    let mut found: Vec<&str> =
        PALETTES.iter().filter(|(_, need)| need.iter().all(|n| has(filters, n))).map(|(p, _)| *p).collect();
    let mut different: Vec<&str> = filters.iter().map(AsRef::as_ref).collect();
    different.sort_unstable();
    different.dedup();
    // Une seule pile en noir et blanc : la teinter au hasard n'aurait pas de sens
    if found.is_empty() && different.len() < 2 {
        return vec!["MONO", "CUSTOM"];
    }
    found.extend(["CUSTOM", "MONO"]);
    found
}

/// Rang d'un filtre du bleu vers le rouge, lu dans son nom pour ceux des télescopes spatiaux.
pub fn wavelength(name: &str) -> f64 {
    const INFRARED: [&str; 9] = ["F098M", "F105W", "F110W", "F125W", "F127M", "F139M", "F140W", "F153M", "F160W"];
    match name {
        "B" => return 445.0,
        "OIII" => return 501.0,
        "G" => return 540.0,
        "L" => return 550.0,
        "R" => return 640.0,
        "Ha" => return 656.0,
        "SII" => return 672.0,
        _ => {}
    }
    let Some(rest) = name.strip_prefix('F') else { return 600.0 };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if !(3..=4).contains(&digits) || !rest[digits..].bytes().all(|c| c.is_ascii_uppercase()) {
        return 600.0;
    }
    // Hubble compte en nanomètres, sauf dans l'infrarouge où il compte par dizaines
    rest[..digits].parse().unwrap_or(600.0) * if INFRARED.contains(&name) { 10.0 } else { 1.0 }
}

/// Piles séparées : une caméra couleur en donne trois. Triées par nom.
pub fn stack_names<S: AsRef<str>>(filters: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in filters {
        match f.as_ref() {
            "RGB" => out.extend(DUO_SOURCES.map(String::from)),
            other => out.push(other.into()),
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Comme `round(v, n)` en Python.
pub fn rounded(v: f64, decimals: usize) -> f64 {
    format!("{v:.decimals$}").parse().unwrap_or(v)
}

fn one_each(order: &[&str]) -> Mix {
    order.iter().enumerate().map(|(i, n)| (n.to_string(), std::array::from_fn(|c| (i == c) as u8 as f64))).collect()
}

/// Mélange de départ : les plus grandes longueurs d'onde en rouge, les plus courtes en bleu.
pub fn start_mix(names: &[String]) -> Mix {
    for order in [["R", "G", "B"], SHO3, DUO_SOURCES] {
        if order.iter().all(|n| has(names, n)) {
            return one_each(&order);
        }
    }
    let mut ranked = names.to_vec();
    ranked.sort_by(|a, b| wavelength(b).total_cmp(&wavelength(a)));
    let n = ranked.len();
    let mut parts: Vec<[f64; 3]> = (0..n).map(|i| {
        let place = if n > 1 { 2.0 * i as f64 / (n - 1) as f64 } else { 1.0 };
        std::array::from_fn(|c| if n == 2 && c == 1 { 0.5 } else { (1.0 - (place - c as f64).abs()).max(0.0) })
    }).collect();
    for c in 0..3 {
        let sum = parts.iter().map(|p| p[c]).sum::<f64>().max(1e-9);
        parts.iter_mut().for_each(|p| p[c] = rounded(p[c] / sum, 2));
    }
    ranked.into_iter().zip(parts).collect()
}

/// Pile montrée en noir et blanc.
pub fn mono<S: AsRef<str>>(available: &[S]) -> Option<String> {
    ["L", "Ha", "RGB.g"].into_iter().find(|n| has(available, n))
        .or(available.first().map(AsRef::as_ref)).map(String::from)
}

/// Parts de chaque pile dans une palette, pour en faire le départ d'un mélange.
///
/// Exactes pour les palettes simples. Les autres (calcul pixel par pixel, luminance) n'ont pas
/// d'équivalent exact : la lumière part de leur vrai rendu et n'ajoute que les écarts.
pub fn palette_mix(palette: &str, names: &[String]) -> Mix {
    let table = |rows: &[(&str, [f64; 3])]| -> Mix { rows.iter().map(|(n, v)| (n.to_string(), *v)).collect() };
    let known = match palette {
        "HOO" => table(&[("Ha", [1.0, 0.2, 0.0]), ("OIII", [0.0, 0.8, 1.0])]),
        "GOLD" => table(&[("SII", [0.3, 0.2, 0.0]), ("Ha", [0.7, 0.6, 0.0]), ("OIII", [0.0, 0.2, 1.0])]),
        "FORAXX" => table(&[("SII", [0.5, 0.0, 0.0]), ("Ha", [0.5, 0.5, 0.0]), ("OIII", [0.0, 0.5, 1.0])]),
        "NATURAL" => table(&[("SII", [0.25, 0.0, 0.0]), ("Ha", [0.75, 0.05, 0.1]), ("OIII", [0.0, 0.85, 0.9])]),
        "BLUEGOLD" => (0..3).map(|i| (SHO3[i].to_string(), BLUEGOLD.map(|row| row[i]))).collect(),
        "RGB" => one_each(&DUO_SOURCES),
        "DUO" => table(&[("RGB.r", [1.0, 0.2, 0.0]), ("RGB.g", [0.0, 0.4, 0.5]), ("RGB.b", [0.0, 0.4, 0.5])]),
        "SHO" | "HSO" | "HOS" | "OHS" => {
            let letters: Vec<char> = palette.chars().collect();
            SHO3.iter().map(|n| (n.to_string(), std::array::from_fn(|c| n.starts_with(letters[c]) as u8 as f64))).collect()
        }
        "MONO" if !names.is_empty() => vec![(mono(names).unwrap_or_default(), [1.0; 3])],
        _ if broad(palette) => {
            let mut mix = one_each(&["R", "G", "B"]);
            if needs(palette).is_some_and(|n| n.contains(&"Ha")) {
                mix.push(("Ha".into(), HYDROGEN));
            }
            mix
        }
        _ => return start_mix(names),
    };
    names.iter().map(|n| (n.clone(), part(&known, n).copied().unwrap_or([0.0; 3]))).collect()
}

/// Champ `mixes` de l'état d'un projet : le mélange équivalent à chaque palette possible.
pub fn mixes<S: AsRef<str>>(filters: &[S], stacks: &[String]) -> Value {
    if filters.is_empty() {
        return json!({});
    }
    Value::Object(available_palettes(filters).into_iter().filter(|p| *p != "CUSTOM")
        .map(|p| (p.to_string(), mix_value(&palette_mix(p, stacks)))).collect())
}

// --------------------------------------------------------------- recette

/// Recette valide. `value` en redonne la forme JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    numbers: Vec<(&'static str, f64)>,
    pub palette: Option<String>,
    pub mix: Option<Mix>,
    pub base: Option<String>,
    pub vivid: Vec<(&'static str, f64)>,
    /// Cercles protégés (x, y, rayon), en parts de l'image d'origine
    pub zones: Vec<[f64; 3]>,
    /// Cercles où rien n'est retiré avec les étoiles, dans le même repère
    pub keep: Vec<[f64; 3]>,
    pub off: Vec<&'static str>,
    pub optics: f64,
}

/// Comme `float(valeur)` en Python ; le défaut si ce n'est pas un nombre fini.
fn number(value: Option<&Value>, usual: f64) -> f64 {
    let found = match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(*b as u8 as f64),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    found.filter(|v: &f64| v.is_finite()).unwrap_or(usual)
}

pub(crate) fn cut_text(text: &str, size: usize) -> String {
    text.chars().take(size).collect()
}

fn whole(key: &str) -> bool {
    ["gradient", "autocrop", "mirror"].contains(&key)
}

impl Recipe {
    pub fn read(raw: &Value) -> Recipe {
        let mut numbers = Vec::new();
        for (_, params) in PARAMS {
            for (key, limits) in params {
                let Some((low, high, usual)) = limits else { continue };
                // Une recette d'avant ce réglage redonne la même image : elle a déjà une luminosité, l'application écrit tout
                let usual = if *key == "core" && raw.get(key).is_none() && raw.get("brightness").is_some() { 0 } else { *usual };
                let mut v = number(raw.get(key), usual as f64);
                if *key == "angle" && !(-180.0..=180.0).contains(&v) {
                    v = (v + 180.0).rem_euclid(360.0) - 180.0;
                }
                v = v.clamp(*low as f64, *high as f64);
                numbers.push((*key, if whole(key) { v.trunc() } else { v }));
            }
        }
        let list = |key: &str| raw.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let off = list("off");
        Recipe {
            numbers,
            palette: raw.get("palette").and_then(|v| match v {
                Value::String(s) if !s.is_empty() => Some(cut_text(s, 12)),
                Value::Number(n) if n.as_f64() != Some(0.0) => Some(cut_text(&n.to_string(), 12)),
                _ => None,
            }),
            mix: clean_mix(raw.get("mix")),
            base: raw.get("base").and_then(Value::as_str).filter(|b| needs(b).is_some()).map(String::from),
            vivid: HUES.iter()
                .map(|(h, _)| (*h, number(raw.get("vivid").and_then(|v| v.get(h)), 0.0).clamp(-100.0, 100.0)))
                .filter(|(_, v)| *v != 0.0).collect(),
            zones: clean_zones(&list("zones")),
            keep: clean_zones(&list("keep")),
            off: CAN_SKIP.into_iter().filter(|s| off.iter().any(|v| v.as_str() == Some(s))).collect(),
            optics: number(raw.get("optics"), 50.0).clamp(0.0, 100.0),
        }
    }

    pub fn get(&self, key: &str) -> f64 {
        self.numbers.iter().find(|(k, _)| *k == key).map_or(0.0, |(_, v)| *v)
    }

    pub fn set(&mut self, key: &str, value: f64) {
        if let Some(n) = self.numbers.iter_mut().find(|(k, _)| *k == key) {
            n.1 = value;
        }
    }

    pub fn is_off(&self, step: &str) -> bool {
        self.off.contains(&step)
    }

    pub fn is(&self, palette: &str) -> bool {
        self.palette.as_deref() == Some(palette)
    }

    /// Palette dont on suit les calculs : pour un mélange, celle dont il est parti.
    pub fn model(&self) -> &str {
        match (&self.palette, &self.base) {
            (Some(p), Some(base)) if p == "CUSTOM" => base,
            (Some(p), _) => p,
            _ => "",
        }
    }

    pub fn value(&self) -> Value {
        let mut out = Map::new();
        for (key, v) in &self.numbers {
            out.insert(key.to_string(), if whole(key) { json!(*v as i64) } else { json!(v) });
        }
        let vivid: Map<String, Value> = self.vivid.iter().map(|(h, v)| (h.to_string(), json!(v))).collect();
        out.insert("palette".into(), json!(self.palette));
        out.insert("mix".into(), self.mix.as_ref().map_or(Value::Null, mix_value));
        out.insert("base".into(), json!(self.base));
        out.insert("vivid".into(), Value::Object(vivid));
        out.insert("zones".into(), json!(self.zones));
        out.insert("keep".into(), json!(self.keep));
        out.insert("off".into(), json!(self.off));
        out.insert("optics".into(), json!(self.optics));
        Value::Object(out)
    }

    /// Réglages qui comptent pour une étape, en texte : ils servent de signature dans le cache.
    pub fn settings(&self, step: &str) -> String {
        if self.is_off(step) {
            return if step == "gradient" { "gradient 0".into() } else { "off".into() };
        }
        match step {
            "crop" if self.keep.is_empty() => format!("{}", self.get("autocrop")), // l'angle et le cadre n'agissent qu'à la fin
            "crop" => format!("{} {:?}", self.get("autocrop"), self.keep),
            "gradient" => {
                let zones: &[[f64; 3]] = if self.get("gradient") == 4.0 { &self.zones } else { &[] };
                format!("gradient {} {zones:?}", self.get("gradient"))
            }
            "palette" => format!("{:?} {:?} {:?}", self.palette, self.mix, self.base),
            _ => {
                let mut text = String::new();
                for (key, limits) in PARAMS[place(step)].1 {
                    if limits.is_some() {
                        text += &format!("{} ", self.get(key));
                    }
                }
                if step == "colour" {
                    text += &format!("{:?}", self.vivid);
                }
                if step == "light" || step == "colour" {
                    text += self.palette.as_deref().unwrap_or("");
                }
                text
            }
        }
    }

    /// Signature : réglages de cette étape et de toutes celles d'avant.
    pub fn key(&self, step: &str) -> String {
        STEPS[..=place(step)].iter().map(|s| self.settings(s)).collect::<Vec<_>>().join("|")
    }
}

/// Recette complète et valide, quelle que soit l'entrée.
pub fn sanitize(raw: &Value) -> Value {
    Recipe::read(raw).value()
}

/// Mélange personnalisé : {pile: [part de rouge, de vert, de bleu]}, parts de -4 à 4.
fn clean_mix(raw: Option<&Value>) -> Option<Mix> {
    let mut out: Mix = Vec::new();
    for (name, parts) in raw?.as_object()?.iter().take(12) {
        let Some(parts) = parts.as_array().filter(|p| p.len() == 3) else { continue };
        let name = cut_text(name, 12);
        let parts = std::array::from_fn(|c| number(Some(&parts[c]), 0.0).clamp(-4.0, 4.0));
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(old) => old.1 = parts,
            None => out.push((name, parts)),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn clean_zones(raw: &[Value]) -> Vec<[f64; 3]> {
    raw.iter().take(12)
        .filter_map(|zone| {
            let zone = zone.as_array().filter(|z| z.len() == 3)?;
            let [x, y, r] = std::array::from_fn(|i| number(Some(&zone[i]), -1.0));
            let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) && r > 0.0;
            inside.then(|| [rounded(x, 4), rounded(y, 4), rounded(r.clamp(0.01, 1.0), 4)])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_recette_vide_donne_les_defauts() {
        let r = sanitize(&json!({}));
        assert_eq!(r["gradient"], json!(5));
        assert_eq!(r["stars"], json!(70.0));
        assert_eq!(sanitize(&r), r);
    }

    #[test]
    fn chaque_style_protege_le_coeur() {
        let styles = describe()["styles"].clone();
        assert!(styles.as_object().unwrap().values().all(|s| s["core"] == json!(50) && s.as_object().unwrap().len() == 7));
        assert_eq!(styles["starless"]["stars"], json!(0));
    }

    #[test]
    fn une_recette_d_avant_ne_protege_pas_le_coeur() {
        assert_eq!(sanitize(&json!({}))["core"], json!(50.0));
        let mut old = sanitize(&json!({}));
        old.as_object_mut().unwrap().remove("core");
        assert_eq!(sanitize(&old)["core"], json!(0.0));
        assert_eq!(sanitize(&json!({"brightness": 60, "core": 30}))["core"], json!(30.0));
    }

    #[test]
    fn n_importe_quoi_devient_valide() {
        let r = sanitize(&json!({"angle": 270, "stars": "abc", "gradient": 9, "off": ["tone", "light", 3],
                                 "zones": [[0.5, 0.5, 0.1], [2, 0, 1], "x"],
                                 "keep": [[0.25, 0.5, 0.001], [0.5, -1, 1], 3], "mix": {"Ha": [9, 0, "1"], "x": 3}}));
        assert_eq!(r["angle"], json!(-90.0));
        assert_eq!(r["stars"], json!(70.0));
        assert_eq!(r["gradient"], json!(5));
        assert_eq!(r["off"], json!(["tone"]));
        assert_eq!(r["zones"], json!([[0.5, 0.5, 0.1]]));
        assert_eq!(r["keep"], json!([[0.25, 0.5, 0.01]]));
        assert_eq!(r["mix"], json!({"Ha": [4.0, 0.0, 1.0]}));
        assert_eq!(sanitize(&json!([1, 2])), sanitize(&json!({})));
    }

    #[test]
    fn filtre_de_telescope_spatial() {
        assert_eq!(wavelength("F160W"), 1600.0);
        assert_eq!(wavelength("F656N"), 656.0);
        assert_eq!(wavelength("Fxyz"), 600.0);
    }
}
