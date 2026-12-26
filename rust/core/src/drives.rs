//! Clés USB, disques externes et autres disques, pour les proposer sans chercher leur dossier.

use serde_json::{json, Value};
#[cfg(any(test, not(any(target_os = "macos", target_os = "android"))))]
use std::path::Path;
use std::path::PathBuf;

/// Dossier personnel ; sur Android, la mémoire partagée du téléphone ; sur iOS, le dossier de l'application que montre
/// « Fichiers », le seul où l'on puisse déposer des photos.
pub fn home() -> PathBuf {
    if cfg!(target_os = "android") {
        return PathBuf::from("/storage/emulated/0");
    }
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = std::env::var_os(key).map_or_else(|| PathBuf::from("/"), PathBuf::from);
    if cfg!(target_os = "ios") { home.join("Documents") } else { home }
}

/// Chemin gardé d'une fois à l'autre. iOS change le dossier de l'application de place à chaque mise à jour : sans cela,
/// toutes les photos des projets seraient introuvables.
pub fn current(path: &str) -> String {
    if !cfg!(target_os = "ios") {
        return path.into();
    }
    relocate(path, &std::env::var("HOME").unwrap_or_default())
}

/// `home` : « …/Containers/Data/Application/<36 caractères> », dont seule la fin change.
fn relocate(path: &str, home: &str) -> String {
    const FOLDER: &str = "/Containers/Data/Application/";
    let split = |p: &str| p.find(FOLDER).map(|at| at + FOLDER.len() + 36).filter(|&end| p.is_char_boundary(end) && end <= p.len());
    match (split(path), split(home)) {
        (Some(end), Some(_)) if path[end..].is_empty() || path[end..].starts_with('/') => format!("{home}{}", &path[end..]),
        _ => path.into(),
    }
}

/// Un disque : son nom et son dossier.
type Drive = (String, String);

// Les règles de chaque système sont à part de ses appels : les tests les essaient toutes, partout.

/// `text` : réponse de `mount`. /Volumes contient aussi des liens et des disques cachés : elle seule fait la
/// différence.
#[cfg(any(test, target_os = "macos"))]
fn from_mount(text: &str) -> Vec<Drive> {
    text.lines().filter_map(|line| {
        let (path, options) = line.split_once(" on ")?.1.rsplit_once(" (")?;
        let name = path.strip_prefix("/Volumes/")?;
        let hidden = options.trim_end_matches(')').split(", ").any(|o| o == "nobrowse");
        (!hidden && !name.contains('/')).then(|| (name.to_string(), path.to_string()))
    }).collect()
}

/// `text` : /proc/mounts. Carte mémoire et clés USB : « /storage/1A2B-3C4D ».
#[cfg(any(test, target_os = "android"))]
fn from_storage(text: &str) -> Vec<Drive> {
    text.lines().filter_map(|l| l.split(' ').nth(1)?.strip_prefix("/storage/"))
        .filter(|name| !name.contains('/') && !["emulated", "self"].contains(name))
        .map(|name| (name.to_string(), format!("/storage/{name}"))).collect()
}

/// Dossiers de `bases` où un disque est vraiment monté : un débranchement peut en laisser un vide.
#[cfg(any(test, all(unix, not(any(target_os = "macos", target_os = "android")))))]
fn from_folders(bases: &[PathBuf], mounted: impl Fn(&Path, &Path) -> bool) -> Vec<Drive> {
    bases.iter().flat_map(|base| {
        std::fs::read_dir(base).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| mounted(p, base)).collect::<Vec<_>>()
    }).map(|p| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), p.to_string_lossy().into_owned())).collect()
}

/// Les autres lettres que `own`, celle du dossier personnel, déjà accessible en remontant.
///
/// `letters` : chaque lecteur, et s'il est en réseau. Un disque réseau est proposé sans l'ouvrir : si son serveur est
/// éteint, Windows attend 20 s. `open` : le nom d'un autre disque, vide s'il n'en a pas, ou None si le lecteur est vide.
#[cfg(any(test, windows))]
fn from_letters(own: char, letters: &[(char, bool)], open: impl Fn(&str) -> Option<String>) -> Vec<Drive> {
    letters.iter().filter(|(letter, _)| *letter != own.to_ascii_uppercase()).filter_map(|&(letter, remote)| {
        let path = format!("{letter}:\\");
        let label = if remote { String::new() } else { open(&path)? };
        Some((if label.is_empty() { format!("{letter}:") } else { format!("{label} ({letter}:)") }, path))
    }).collect()
}

#[cfg(target_os = "macos")]
fn found() -> Vec<Drive> {
    let Ok(out) = std::process::Command::new("/sbin/mount").output() else { return Vec::new() };
    from_mount(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(target_os = "android")]
fn found() -> Vec<Drive> {
    from_storage(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn found() -> Vec<Drive> {
    use std::os::unix::fs::MetadataExt;
    let user = home().file_name().unwrap_or_default().to_owned();
    let bases = ["/run/media", "/media"].map(|base| Path::new(base).join(&user));
    let disk = |p: &Path| p.metadata().map(|m| m.dev()).ok();
    from_folders(&bases, |path, base| disk(path).is_some_and(|d| Some(d) != disk(base)))
}

#[cfg(windows)]
fn found() -> Vec<Drive> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(root: *const u16, name: *mut u16, size: u32, serial: *mut u32, longest: *mut u32,
                                 flags: *mut u32, kind: *mut u16, kind_size: u32) -> i32;
    }
    const REMOTE: u32 = 4;
    let wide = |path: &str| path.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY : sans argument
    let present = unsafe { GetLogicalDrives() };
    let letters: Vec<(char, bool)> = ('A'..='Z').enumerate().filter(|(i, _)| present >> i & 1 == 1).map(|(_, letter)| {
        let root = wide(&format!("{letter}:\\"));
        // SAFETY : `root` finit par zéro
        (letter, unsafe { GetDriveTypeW(root.as_ptr()) } == REMOTE)
    }).collect();
    from_letters(home().to_string_lossy().chars().next().unwrap_or('C'), &letters, |path| {
        if !Path::new(path).is_dir() {
            return None;
        }
        let (root, mut name, none) = (wide(path), [0u16; 261], std::ptr::null_mut());
        // SAFETY : `name` a la taille annoncée ; les autres pointeurs peuvent être nuls
        unsafe { GetVolumeInformationW(root.as_ptr(), name.as_mut_ptr(), 261, none, none, none, std::ptr::null_mut(), 0) };
        Some(String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]))
    })
}

/// `[{name, path}]`, dans l'ordre des noms.
pub fn drives() -> Vec<Value> {
    listed(found())
}

fn listed(mut all: Vec<Drive>) -> Vec<Value> {
    all.sort_by_key(|d| d.0.to_lowercase());
    all.into_iter().map(|(name, path)| json!({"name": name, "path": path})).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn pairs(found: &[Drive]) -> Vec<(&str, &str)> {
        found.iter().map(|(name, path)| (name.as_str(), path.as_str())).collect()
    }

    #[test]
    fn macos_sans_les_disques_caches() {
        let found = from_mount("\
/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
/dev/disk3s3 on /Volumes/Recovery (apfs, local, journaled, nobrowse)
/dev/disk6s1 on /Volumes/Clé d'été (2) (exfat, local, nodev, nosuid, noowners)
//moi@serveur/photos on /Volumes/photos (smbfs, nodev, nosuid, mounted by moi)
/dev/disk7s1 on /Library/Developer/Volumes/iOS (apfs, local, nobrowse)
");
        assert_eq!(pairs(&found), [("Clé d'été (2)", "/Volumes/Clé d'été (2)"), ("photos", "/Volumes/photos")]);
        assert_eq!(from_mount(""), []); // un système muet ne bloque pas le choix
    }

    #[test]
    fn android_sans_la_memoire_du_telephone() {
        let found = from_storage("\
/dev/fuse /storage/emulated fuse rw,nosuid 0 0
tmpfs /storage/self tmpfs rw 0 0
/dev/fuse /storage/1A2B-3C4D fuse rw,nosuid 0 0
/dev/block/dm-5 /data ext4 rw 0 0
/dev/fuse /storage/emulated/0/Android fuse rw 0 0
");
        assert_eq!(pairs(&found), [("1A2B-3C4D", "/storage/1A2B-3C4D")]);
    }

    /// Serveur éteint : ouvrir sa lettre bloquerait chaque clic une vingtaine de secondes.
    #[test]
    fn windows_sans_ouvrir_les_disques_reseau() {
        let opened = RefCell::new(Vec::new());
        let letters = [('C', false), ('D', false), ('E', false), ('F', false), ('P', true)];
        let found = from_letters('c', &letters, |path| {
            opened.borrow_mut().push(path.to_string());
            match path {
                "D:\\" => Some(String::new()),
                "E:\\" => None, // lecteur de DVD vide
                _ => Some("Clé USB".into()),
            }
        });
        assert_eq!(pairs(&found), [("D:", "D:\\"), ("Clé USB (F:)", "F:\\"), ("P:", "P:\\")]);
        assert_eq!(opened.into_inner(), ["D:\\", "E:\\", "F:\\"]);
    }

    #[test]
    fn linux_seulement_les_disques_montes() {
        let base = std::env::temp_dir().join(format!("astrocraft-disques-{}", std::process::id()));
        for name in ["clé", "vide"] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        let found = from_folders(&[base.join("absent"), base.clone()], |path, _| path.ends_with("clé"));
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(found, [("clé".to_string(), base.join("clé").to_string_lossy().into_owned())]);
    }

    #[test]
    fn dans_l_ordre_des_noms() {
        let all = ["photos", "Clé", "archives"].map(|n| (n.to_string(), format!("/{n}")));
        assert_eq!(listed(all.into())[..2], [json!({"name": "archives", "path": "/archives"}), json!({"name": "Clé", "path": "/Clé"})]);
    }

    #[test]
    fn ios_apres_une_mise_a_jour() {
        let at = |id: char| format!("/var/mobile/Containers/Data/Application/{}", String::from(id).repeat(36));
        assert_eq!(relocate(&format!("{}/Documents/M42/a.fit", at('A')), &at('B')), format!("{}/Documents/M42/a.fit", at('B')));
        assert_eq!(relocate(&at('A'), &at('B')), at('B'));
        for same in ["/ailleurs/a.fit", "/x/Containers/Data/Application/court", ""] {
            assert_eq!(relocate(same, &at('B')), same);
        }
        assert_eq!(relocate(&at('A'), "/Users/moi"), at('A'));
    }

    /// Le vrai système répond, et ne propose que des dossiers.
    #[test]
    fn cet_ordinateur_repond() {
        for d in drives() {
            assert!(Path::new(d["path"].as_str().unwrap()).is_absolute() && d["name"] != "", "{d}");
        }
    }
}
