//! Moteur vu de l'interface : les routes de docs/API.md, sans réseau. Voir `include/astrocraft.h`.

mod engine;
mod photos;
mod projects;
mod request;
mod system;

pub use engine::Engine;
pub use request::{Reply, Request};

use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::OnceLock;

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Réponse vue du C. `own` garde les données jusqu'à `ac_free`.
#[repr(C)]
pub struct AcReply {
    status: i32,
    kind: *const c_char,
    data: *const u8,
    size: usize,
    headers: *const c_char,
    own: *mut c_void,
}

struct Own {
    _kind: CString,
    _headers: CString,
    _data: Vec<u8>,
}

fn hand_over(reply: Reply) -> *mut AcReply {
    let kind = CString::new(reply.kind).unwrap_or_default();
    let headers = CString::new(reply.headers.to_string()).unwrap_or_default();
    let mut out = AcReply {
        status: reply.status,
        kind: kind.as_ptr(),
        data: reply.data.as_ptr(),
        size: reply.data.len(),
        headers: headers.as_ptr(),
        own: std::ptr::null_mut(),
    };
    // Déplacer ces valeurs ne déplace pas ce qu'elles contiennent : les pointeurs restent bons
    out.own = Box::into_raw(Box::new(Own { _kind: kind, _headers: headers, _data: reply.data })).cast();
    Box::into_raw(Box::new(out))
}

/// # Safety
/// `p` est nul ou finit par zéro.
unsafe fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

/// # Safety
/// Les deux textes finissent par zéro.
#[no_mangle]
pub unsafe extern "C" fn ac_start(home: *const c_char, locales: *const c_char) {
    let (home, locales) = (text(home), text(locales));
    let _ = catch_unwind(|| ENGINE.get_or_init(|| Engine::new(Path::new(&home), Path::new(&locales))));
}

/// # Safety
/// `method` et `path` finissent par zéro ; `body` pointe sur `size` octets, ou est nul.
#[no_mangle]
pub unsafe extern "C" fn ac_request(method: *const c_char, path: *const c_char, body: *const u8, size: usize) -> *mut AcReply {
    let (method, path) = (text(method), text(path));
    let body = if body.is_null() || size == 0 { &[][..] } else { std::slice::from_raw_parts(body, size) };
    // Un défaut du moteur ne doit pas fermer l'application : il devient une erreur « inattendue »
    let reply = catch_unwind(AssertUnwindSafe(|| match ENGINE.get() {
        Some(engine) => engine.answer(&Request::new(&method, &path, body)),
        None => Reply::broken("ac_start"),
    }));
    hand_over(reply.unwrap_or_else(|_| Reply::broken("panic")))
}

/// # Safety
/// `reply` vient de `ac_request` et n'a pas déjà été rendu.
#[no_mangle]
pub unsafe extern "C" fn ac_free(reply: *mut AcReply) {
    if !reply.is_null() {
        let reply = Box::from_raw(reply);
        drop(Box::from_raw(reply.own.cast::<Own>()));
    }
}

#[no_mangle]
pub extern "C" fn ac_stop() {
    if let Some(engine) = ENGINE.get() {
        let _ = catch_unwind(AssertUnwindSafe(|| engine.stop()));
    }
}
