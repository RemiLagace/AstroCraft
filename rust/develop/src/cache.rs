//! Mémoire des résultats : les moins récents s'en vont quand il y en a trop, ou qu'ils pèsent trop.

use astrocraft_core::Result;
use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

const ENTRIES: usize = 90;

struct Entry {
    value: Arc<dyn Any + Send + Sync>,
    size: usize,
    used: u64,
}

#[derive(Default)]
struct Inside {
    entries: HashMap<String, Entry>,
    clock: u64,
}

pub struct Cache {
    inside: Mutex<Inside>,
    limit: usize,
}

/// Verrou, même si un calcul précédent s'est arrêté sur un défaut.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Cache {
    /// `limit` : taille totale à ne pas dépasser, en octets.
    pub fn new(limit: usize) -> Cache {
        Cache { inside: Mutex::default(), limit }
    }

    fn find<T: Any + Send + Sync>(&self, key: &str) -> Option<Arc<T>> {
        let mut inside = lock(&self.inside);
        inside.clock += 1;
        let now = inside.clock;
        let entry = inside.entries.get_mut(key)?;
        entry.used = now;
        entry.value.clone().downcast().ok()
    }

    /// Résultat déjà connu, ou calculé puis gardé. `compute` rend aussi sa taille en octets.
    pub fn get<T: Any + Send + Sync>(&self, key: &str, compute: impl FnOnce() -> Result<(T, usize)>) -> Result<Arc<T>> {
        if let Some(found) = self.find(key) {
            return Ok(found);
        }
        let (value, size) = compute()?;
        let value = Arc::new(value);
        let mut inside = lock(&self.inside);
        inside.clock += 1;
        let used = inside.clock;
        inside.entries.insert(key.into(), Entry { value: value.clone(), size, used });
        let mut total: usize = inside.entries.values().map(|e| e.size).sum();
        while inside.entries.len() > ENTRIES || total > self.limit {
            // Les nombres ne pèsent rien : les jeter n'aiderait pas
            let light = inside.entries.len() <= ENTRIES;
            let Some(old) = inside.entries.iter().filter(|(k, e)| *k != key && !(light && e.size == 0))
                .min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) else { break };
            total -= inside.entries.remove(&old).map_or(0, |e| e.size);
        }
        Ok(value)
    }

    /// Ne garde que les mesures : les images se recalculent vite.
    pub fn lighten(&self) {
        lock(&self.inside).entries.retain(|_, e| e.size == 0);
    }

    pub fn clear(&self) {
        lock(&self.inside).entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_plus_anciens_partent_d_abord() {
        let cache = Cache::new(25);
        let get = |key: &str| {
            let mut fresh = false;
            cache.get(key, || { fresh = true; Ok((1u8, 10)) }).unwrap();
            fresh
        };
        assert!(get("a") && get("b") && !get("a") && get("c"));
        assert!(!get("a"), "« a » a servi il y a peu");
        assert!(get("b"));
    }
}
