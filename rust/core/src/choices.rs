//! Ce que l'utilisateur accepte de corriger. Un choix peut venir d'une recette inconnue : seules les
//! valeurs valides sont gardées.

use serde_json::{json, Value};
use std::collections::BTreeSet;

fn on(raw: &Value, key: &str) -> bool {
    raw.get(key) != Some(&Value::Bool(false))
}

fn list(raw: &Value) -> impl Iterator<Item = &Value> {
    raw.get("keep").and_then(Value::as_array).into_iter().flatten()
}

fn whole(v: &Value, low: i64, high: i64) -> Option<i64> {
    v.as_i64().filter(|v| *v > low && *v < high)
}

/// Défauts du capteur ; `keep` = zones laissées telles quelles : [x0, y0, x1, y1] compris.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixes {
    pub dead: bool,
    pub isolated: bool,
    pub keep: Vec<[i64; 4]>,
}

impl Fixes {
    pub fn clean(raw: &Value) -> Fixes {
        let keep: BTreeSet<[i64; 4]> = list(raw)
            .filter_map(|b| b.as_array()?.iter().map(|v| whole(v, -1, 1_000_000)).collect::<Option<Vec<_>>>()?.try_into().ok()).collect();
        Fixes { dead: on(raw, "dead"), isolated: on(raw, "isolated"), keep: keep.into_iter().take(1000).collect() }
    }

    pub fn as_value(&self) -> Value {
        json!({"dead": self.dead, "isolated": self.isolated, "keep": self.keep})
    }

    pub fn usual(&self) -> bool {
        self.dead && self.isolated && self.keep.is_empty()
    }
}

/// Traces de satellites ; `keep` = celles que l'utilisateur garde : (photo, extrémités).
#[derive(Clone, Debug, PartialEq)]
pub struct TrailChoice {
    pub mask: bool,
    pub keep: Vec<(String, [i64; 4])>,
}

impl TrailChoice {
    pub fn clean(raw: &Value) -> TrailChoice {
        let one = |item: &Value| -> Option<(String, [i64; 4])> {
            let item = item.as_array().filter(|a| a.len() == 5)?;
            let ends: Vec<i64> = item[1..].iter().map(|v| whole(v, -1_000_000, 1_000_000)).collect::<Option<_>>()?;
            Some((item[0].as_str()?.chars().take(64).collect(), ends.try_into().ok()?))
        };
        let keep: BTreeSet<_> = list(raw).filter_map(one).collect();
        TrailChoice { mask: on(raw, "mask"), keep: keep.into_iter().take(1000).collect() }
    }

    pub fn as_value(&self) -> Value {
        let keep: Vec<Value> = self.keep.iter().map(|(p, e)| json!([p, e[0], e[1], e[2], e[3]])).collect();
        json!({"mask": self.mask, "keep": keep})
    }

    pub fn usual(&self) -> bool {
        self.mask && self.keep.is_empty()
    }

    /// Ce qui compte pour ces photos seulement : le reste ne doit rien recalculer.
    pub fn only(&self, known: impl Fn(&str) -> bool) -> TrailChoice {
        TrailChoice { mask: self.mask, keep: self.keep.iter().filter(|k| self.mask && known(&k.0)).cloned().collect() }
    }
}

/// Nuages ; `keep` = photos dont on garde aussi la partie voilée.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudChoice {
    pub mask: bool,
    pub keep: Vec<String>,
}

impl CloudChoice {
    pub fn clean(raw: &Value) -> CloudChoice {
        let keep: BTreeSet<String> = list(raw).filter_map(|k| Some(k.as_str()?.chars().take(64).collect())).collect();
        CloudChoice { mask: on(raw, "mask"), keep: keep.into_iter().take(5000).collect() }
    }

    pub fn as_value(&self) -> Value {
        json!({"mask": self.mask, "keep": self.keep})
    }

    pub fn usual(&self) -> bool {
        self.mask && self.keep.is_empty()
    }

    pub fn only(&self, known: impl Fn(&str) -> bool) -> CloudChoice {
        CloudChoice { mask: self.mask, keep: self.keep.iter().filter(|k| self.mask && known(k)).cloned().collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_choix_abime_est_nettoye() {
        let f = Fixes::clean(&json!({"dead": false, "keep": [[1, 2, 3, 4], [1, 2, 3], "x", [1, 2, 3, -4], [1, 2, 3, 4]]}));
        assert_eq!(f, Fixes { dead: false, isolated: true, keep: vec![[1, 2, 3, 4]] });
        assert!(Fixes::clean(&Value::Null).usual());
        let t = TrailChoice::clean(&json!({"keep": [["a", 1, 2, 3, 4], ["a", 1.5, 2, 3, 4], [1, 1, 2, 3, 4]]}));
        assert_eq!(t.as_value(), json!({"mask": true, "keep": [["a", 1, 2, 3, 4]]}));
        assert_eq!(CloudChoice::clean(&json!({"mask": false, "keep": ["b", 3, "a"]})).keep, ["a", "b"]);
    }
}
