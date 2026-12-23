//! Mémoire et cœurs disponibles : un téléphone de 4 Go doit pouvoir empiler comme un ordinateur.

const GIGA: u64 = 1 << 30;

/// Mémoire libre en octets ; valeur prudente si le système ne la dit pas.
fn free() -> u64 {
    // Linux et Android
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    text.lines()
        .find_map(|l| l.strip_prefix("MemAvailable:")?.trim().split(' ').next()?.parse::<u64>().ok())
        .map_or(2 * GIGA, |kilo| kilo * 1024)
}

/// Mémoire que les calculs peuvent se partager. `ASTROCRAFT_MEMORY_MB` la fixe, pour les essais.
pub fn budget() -> u64 {
    if let Some(mega) = std::env::var("ASTROCRAFT_MEMORY_MB").ok().and_then(|v| v.parse::<u64>().ok()) {
        return mega << 20;
    }
    // Un tiers de ce qui est libre : sur un téléphone, le système ferme les programmes trop gourmands
    (free() / 3).clamp(GIGA / 4, 4 * GIGA)
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get())
}

/// Combien de calculs de `each` octets mener ensemble.
pub fn workers(each: u64) -> usize {
    ((budget() / each.max(1)) as usize).clamp(1, cores())
}

/// `work(0..count)` sur `threads` fils ; s'arrête à la première erreur.
///
/// Chaque fil a sa part des cœurs pour ses propres calculs : s'ils se disputaient les mêmes, tout
/// serait deux fois plus lent.
pub fn share<T: Send>(count: usize, threads: usize, work: impl Fn(usize) -> crate::Result<T> + Sync) -> crate::Result<Vec<T>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let run = || {
        let mut out = Vec::new();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= count {
                return Ok(out);
            }
            match work(n) {
                Ok(v) => out.push((n, v)),
                Err(e) => {
                    next.store(count, Ordering::Relaxed);
                    return Err(e);
                }
            }
        }
    };
    let mut all = Vec::with_capacity(count);
    let mut failed = None;
    let threads = threads.clamp(1, count.max(1));
    if threads == 1 {
        return run().map(|v| v.into_iter().map(|v| v.1).collect());
    }
    let own = rayon::current_num_threads().div_ceil(threads);
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(|| {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(own).build();
            pool.map_err(|e| crate::Error::data(e.to_string()))?.install(run)
        })).collect();
        for t in threads {
            match t.join().unwrap_or_else(|_| Err(crate::Error::data("panic"))) {
                Ok(part) => all.extend(part),
                Err(e) => failed = Some(e),
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    all.sort_by_key(|v| v.0);
    Ok(all.into_iter().map(|v| v.1).collect())
}
