//! Clés USB, disques externes et autres disques, pour les proposer sans chercher leur dossier.

use serde_json::{json, Value};
use std::path::PathBuf;

/// Dossier personnel ; sur Android, la mémoire partagée du téléphone.
pub fn home() -> PathBuf {
    if cfg!(target_os = "android") {
        return PathBuf::from("/storage/emulated/0");
    }
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key).map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

#[cfg(target_os = "macos")]
fn found() -> Vec<(String, String)> {
    // /Volumes contient aussi des liens et des disques cachés : seul mount fait la différence
    let Ok(out) = std::process::Command::new("/sbin/mount").output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().filter_map(|line| {
        let (path, options) = line.split_once(" on ")?.1.rsplit_once(" (")?;
        let name = path.strip_prefix("/Volumes/")?;
        let hidden = options.trim_end_matches(')').split(", ").any(|o| o == "nobrowse");
        (!hidden && !name.contains('/')).then(|| (name.to_string(), path.to_string()))
    }).collect()
}

#[cfg(target_os = "android")]
fn found() -> Vec<(String, String)> {
    // Carte mémoire et clés USB : « /storage/1A2B-3C4D »
    let entries = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    entries.lines().filter_map(|l| l.split(' ').nth(1)?.strip_prefix("/storage/"))
        .filter(|name| !name.contains('/') && !["emulated", "self"].contains(name))
        .map(|name| (name.to_string(), format!("/storage/{name}"))).collect()
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn found() -> Vec<(String, String)> {
    use std::os::unix::fs::MetadataExt;
    let user = home().file_name().unwrap_or_default().to_string_lossy().into_owned();
    ["/run/media", "/media"].iter().flat_map(|base| {
        let base = PathBuf::from(base).join(&user);
        let own = base.metadata().map(|m| m.dev()).ok();
        std::fs::read_dir(base).into_iter().flatten().flatten().filter(move |e| {
            e.path().metadata().is_ok_and(|m| Some(m.dev()) != own) // un vrai disque, pas un dossier resté là
        }).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().to_string_lossy().into_owned())).collect::<Vec<_>>()
    }).collect()
}

/// Les autres lettres que celle du dossier personnel, déjà accessible en remontant.
///
/// Un disque réseau est proposé sans l'ouvrir : si son serveur est éteint, Windows attend 20 s.
#[cfg(windows)]
fn found() -> Vec<(String, String)> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(root: *const u16, name: *mut u16, size: u32, serial: *mut u32, longest: *mut u32,
                                 flags: *mut u32, kind: *mut u16, kind_size: u32) -> i32;
    }
    const REMOTE: u32 = 4;
    let own = home().to_string_lossy().chars().next().unwrap_or('C').to_ascii_uppercase();
    // SAFETY : sans argument
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z').enumerate().filter(|(i, letter)| present >> i & 1 == 1 && *letter != own).filter_map(|(_, letter)| {
        let path = format!("{letter}:\\");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY : `wide` finit par zéro
        let remote = unsafe { GetDriveTypeW(wide.as_ptr()) } == REMOTE;
        if !remote && !std::path::Path::new(&path).is_dir() {
            return None; // lecteur vide
        }
        let mut name = [0u16; 261];
        if !remote {
            let none = std::ptr::null_mut();
            // SAFETY : `name` a la taille annoncée ; les autres pointeurs peuvent être nuls
            unsafe { GetVolumeInformationW(wide.as_ptr(), name.as_mut_ptr(), 261, none, none, none, std::ptr::null_mut(), 0) };
        }
        let label = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]);
        Some((if label.is_empty() { format!("{letter}:") } else { format!("{label} ({letter}:)") }, path))
    }).collect()
}

/// `[{name, path}]`, dans l'ordre des noms.
pub fn drives() -> Vec<Value> {
    let mut all = found();
    all.sort_by_key(|d| d.0.to_lowercase());
    all.into_iter().map(|(name, path)| json!({"name": name, "path": path})).collect()
}
