//! Ce que la bibliothèque standard ne donne pas : place libre, heure locale, adresses de diffusion.

use crate::clock::{civil, days_from_civil};
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;

/// Temps Unix en secondes.
pub fn now() -> f64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64())
}

/// (année, mois, jour, heure, minute, seconde) de l'ordinateur.
pub fn local(t: f64) -> [i64; 6] {
    #[cfg(unix)]
    {
        let whole = t.floor() as libc::time_t;
        // SAFETY : `tm` est une structure C sans pointeur à nous, remplie par `localtime_r`
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::localtime_r(&whole, &mut tm) }.is_null() {
            return [tm.tm_year as i64 + 1900, tm.tm_mon as i64 + 1, tm.tm_mday as i64,
                    tm.tm_hour as i64, tm.tm_min as i64, tm.tm_sec as i64];
        }
    }
    #[cfg(windows)]
    if let Some(v) = windows::local(t) {
        return v;
    }
    civil(t)
}

/// Décalage de l'heure locale, en heures.
pub fn utc_offset(t: f64) -> f64 {
    let [y, m, d, h, min, s] = local(t);
    let seconds = days_from_civil(y, m, d) * 86400 + h * 3600 + min * 60 + s;
    (seconds as f64 - t.floor()) / 3600.0
}

/// Octets libres pour l'utilisateur sur le disque de ce dossier (ou du plus proche qui existe).
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    let mut path = path;
    while !path.exists() {
        path = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
        // SAFETY : `name` finit par un zéro, `out` est rempli par l'appel
        let mut out: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(name.as_ptr(), &mut out) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        #[allow(clippy::unnecessary_cast)] // tailles différentes d'un système à l'autre
        Ok(out.f_bavail as u64 * out.f_frsize as u64)
    }
    #[cfg(windows)]
    {
        windows::free_space(path)
    }
}

/// Adresses de diffusion de chaque carte réseau : 255.255.255.255 n'en sert qu'une seule.
pub fn broadcasts() -> BTreeSet<Ipv4Addr> {
    // et le serveur qui tourne sur cet ordinateur
    let mut out = BTreeSet::from([Ipv4Addr::LOCALHOST]);
    if cfg!(test) {
        return out; // un essai n'interroge jamais le vrai réseau
    }
    out.insert(Ipv4Addr::BROADCAST);
    #[cfg(unix)]
    // SAFETY : la liste vient de `getifaddrs`, n'est que lue, puis rendue par `freeifaddrs`
    unsafe {
        let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut first) == 0 {
            let mut at = first;
            while let Some(card) = at.as_ref() {
                #[cfg(any(target_os = "linux", target_os = "android"))]
                let address = card.ifa_ifu;
                #[cfg(not(any(target_os = "linux", target_os = "android")))]
                let address = card.ifa_dstaddr;
                if card.ifa_flags & libc::IFF_BROADCAST as libc::c_uint != 0
                    && !address.is_null()
                    && (*address).sa_family as i32 == libc::AF_INET
                {
                    let v4 = std::ptr::read_unaligned(address as *const libc::sockaddr_in);
                    out.insert(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr)));
                }
                at = card.ifa_next;
            }
            libc::freeifaddrs(first);
        }
    }
    out.remove(&Ipv4Addr::UNSPECIFIED);
    out
}

/// Wi-Fi coupé : sans ces sondes, une connexion paraîtrait vivante pendant des heures.
pub fn keep_alive(link: &TcpStream) {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let set = |level: i32, name: i32, value: i32| {
            // SAFETY : `value` est un entier vivant, de la taille annoncée
            unsafe {
                libc::setsockopt(link.as_raw_fd(), level, name, (&raw const value).cast(),
                                 size_of::<i32>() as libc::socklen_t);
            }
        };
        set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 10);
            set(libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, 20000);
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        set(libc::IPPROTO_TCP, libc::TCP_KEEPALIVE, 10);
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios"))]
        {
            set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 5);
            set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 3);
        }
    }
    #[cfg(windows)]
    windows::keep_alive(link);
}

#[cfg(windows)]
mod windows {
    use std::net::TcpStream;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawSocket;
    use std::path::Path;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(path: *const u16, free: *mut u64, total: *mut u64, all: *mut u64) -> i32;
        fn FileTimeToSystemTime(file: *const u64, system: *mut [u16; 8]) -> i32;
        fn SystemTimeToTzSpecificLocalTime(zone: *const u8, utc: *const [u16; 8], local: *mut [u16; 8]) -> i32;
    }
    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(socket: usize, level: i32, name: i32, value: *const i32, size: i32) -> i32;
    }

    pub fn free_space(path: &Path) -> std::io::Result<u64> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY : `name` finit par un zéro ; les tailles inutiles peuvent être nulles
        match unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(free),
        }
    }

    pub fn local(t: f64) -> Option<[i64; 6]> {
        let file = ((t.floor() as i64 + 11_644_473_600) * 10_000_000) as u64;
        let (mut utc, mut here) = ([0u16; 8], [0u16; 8]);
        // SAFETY : tampons de la taille de SYSTEMTIME ; fuseau nul = celui de l'ordinateur
        let ok = unsafe {
            FileTimeToSystemTime(&file, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) != 0
        };
        // année, mois, jour de la semaine, jour, heure, minute, seconde
        ok.then(|| [0, 1, 3, 4, 5, 6].map(|i| here[i] as i64))
    }

    pub fn keep_alive(link: &TcpStream) {
        let on = 1i32;
        // SAFETY : SOL_SOCKET = 0xFFFF, SO_KEEPALIVE = 8 ; `on` vit pendant l'appel
        unsafe { setsockopt(link.as_raw_socket() as usize, 0xFFFF, 8, &on, 4) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un dossier qui sera créé plus tard : la place est celle de son disque.
    #[test]
    fn place_libre_d_un_dossier_absent() {
        let here = std::env::temp_dir();
        let (now, later) = (free_space(&here).unwrap(), free_space(&here.join("absent/plus/loin")).unwrap());
        assert!(now > 0 && now.abs_diff(later) < 1 << 30, "{now} {later}"); // d'autres programmes écrivent aussi
        assert!(free_space(Path::new("dossier-absent")).unwrap() > 0); // chemin relatif : le dossier courant
    }

    /// L'heure de l'ordinateur suit celle de Londres à un nombre entier de quarts d'heure près.
    #[test]
    fn heure_locale() {
        for t in [1_767_225_600.0, 1_782_864_000.5, now()] {
            let offset = utc_offset(t);
            assert!((-12.0..=14.0).contains(&offset) && offset * 4.0 % 1.0 == 0.0, "{offset}");
            assert_eq!(local(t), civil(t + offset * 3600.0));
        }
    }
}
