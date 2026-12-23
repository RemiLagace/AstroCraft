//! Interface commune aux pilotes de matériel.
//!
//! Les opérations longues bloquent jusqu'à la fin et reçoivent un événement `cancel` : le
//! gestionnaire les lance dans un fil à part. `status` et `abort` restent rapides et peuvent être
//! appelés pendant qu'une autre opération est en cours. Une opération interrompue par l'utilisateur
//! rend `Error::Cancelled`.

use astrocraft_core::fits::Card;
use astrocraft_core::{Error, Result, UserError};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Verrou qui survit à un défaut dans un autre fil : l'arrêt d'urgence doit toujours passer.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Signal qu'un autre fil peut attendre.
#[derive(Default)]
pub struct Event {
    raised: Mutex<bool>,
    changed: Condvar,
}

impl Event {
    pub fn new() -> Event {
        Event::default()
    }

    pub fn set(&self) {
        *lock(&self.raised) = true;
        self.changed.notify_all();
    }

    pub fn clear(&self) {
        *lock(&self.raised) = false;
    }

    pub fn is_set(&self) -> bool {
        *lock(&self.raised)
    }

    /// Attend au plus `seconds` ; vrai si le signal est levé.
    pub fn wait(&self, seconds: f64) -> bool {
        let time = Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX);
        let end = Instant::now().checked_add(time);
        let mut raised = lock(&self.raised);
        while !*raised {
            let left = end.map_or(Duration::from_secs(3600), |e| e.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                break;
            }
            raised = self.changed.wait_timeout(raised, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        *raised
    }

    /// `Cancelled` si le signal est levé.
    pub fn check(&self) -> Result<()> {
        if self.is_set() { Err(Error::Cancelled) } else { Ok(()) }
    }
}

/// Une pose, en 16 bits.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Une image, ou trois à la suite si la caméra rend des couleurs
    pub planes: usize,
    pub data: Vec<u16>,
    /// Mots-clés FITS utiles venant du matériel
    pub header: Vec<(String, Card)>,
}

impl Frame {
    pub fn get(&self, key: &str) -> Option<&Card> {
        self.header.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn set(&mut self, key: &str, value: impl Into<Card>) {
        let value = value.into();
        match self.header.iter_mut().find(|(k, _)| k == key) {
            Some(card) => card.1 = value,
            None => self.header.push((key.into(), value)),
        }
    }

    /// Vrai si l'image porte une grille de Bayer.
    pub fn bayer(&self) -> bool {
        self.get("BAYERPAT").is_some_and(Card::truthy)
    }
}

/// Nom de chaque appareil.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub mount: Option<String>,
    pub camera: Option<String>,
    pub wheel: Option<String>,
    pub focuser: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    /// Degrés J2000
    pub ra: f64,
    pub dec: f64,
    pub tracking: bool,
    pub slewing: bool,
    pub parked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub temperature: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Focuser {
    pub position: Option<i64>,
    pub max: Option<i64>,
    pub moving: bool,
}

/// État du matériel ; `None` : appareil absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub mount: Option<Mount>,
    pub camera: Option<Camera>,
    /// Rang dans la roue
    pub filter: Option<i64>,
    pub focuser: Option<Focuser>,
}

pub const EXPOSURE_LIMITS: (f64, f64) = (0.001, 3600.0);

pub trait Driver: Send + Sync {
    fn name(&self) -> &'static str;

    /// Du vrai matériel peut heurter son trépied : protections supplémentaires.
    fn real(&self) -> bool {
        true
    }

    /// Peut heurter son pied au-delà du méridien (faux pour une altazimutale).
    fn meridian(&self) -> bool {
        true
    }

    /// Secondes de pose simulées par seconde réelle.
    fn speed(&self) -> f64 {
        1.0
    }

    fn alive(&self) -> bool {
        true
    }

    fn names(&self) -> Names;

    /// Noms bruts des filtres, dans l'ordre de la roue.
    fn filters(&self) -> Vec<String> {
        Vec::new()
    }

    fn status(&self) -> State;

    fn exposure_limits(&self) -> (f64, f64) {
        EXPOSURE_LIMITS
    }

    /// Arrête tout tout de suite, suivi compris.
    fn abort(&self) -> Result<()>;
    fn stop_tracking(&self) -> Result<()>;

    /// Répète l'arrêt, pour la monture seulement : la caméra peut déjà servir à autre chose.
    fn stop_mount(&self) -> Result<()> {
        self.abort()
    }

    /// La monture dit-elle, maintenant, qu'elle ne bouge plus et ne suit plus ? None : pas de réponse.
    /// Jamais d'après un état supposé ou gardé en mémoire.
    fn still(&self) -> Option<bool> {
        Some(self.status().mount.is_none_or(|m| !m.slewing && !m.tracking))
    }

    fn slew(&self, ra: f64, dec: f64, cancel: &Event) -> Result<()>;
    fn park(&self, cancel: &Event) -> Result<()>;
    fn unpark(&self, cancel: &Event) -> Result<()>;
    fn move_focus(&self, position: i64, cancel: &Event) -> Result<()>;
    fn select_filter(&self, index: usize, cancel: &Event) -> Result<()>;
    fn expose(&self, seconds: f64, cancel: &Event) -> Result<Frame>;
    fn close(&self) {}
}

/// Code d'une erreur destinée à l'utilisateur, vide pour les autres.
pub(crate) fn code(e: &Error) -> &str {
    match e {
        Error::User(UserError { code, .. }) => code,
        _ => "",
    }
}

/// `round(x, digits)` de Python : le plus proche en décimal, exactement.
pub(crate) fn round(x: f64, digits: usize) -> f64 {
    if x.is_finite() { format!("{x:.digits$}").parse().unwrap_or(x) } else { x }
}
