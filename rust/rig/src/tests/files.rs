//! Fichiers FITS des poses et noms.

use super::{has_no_place, Folder};
use crate::base::Frame;
use crate::canonical_filter;
use crate::save::{read, save_frame};
use astrocraft_core::fits::{image_header, FitsImage, Header};

fn frame(header: &[(&str, &str)]) -> Frame {
    let header = header.iter().map(|(k, v)| (k.to_string(), (*v).into())).collect();
    Frame { width: 32, height: 30, planes: 1, data: (0..960).map(|v| v * 68).collect(), header }
}

#[test]
fn rien_n_est_jamais_remplace() {
    let folder = Folder::new();
    let f = frame(&[("DATE-OBS", "2026-01-01T00:00:00"), ("BAYERPAT", "RGGB"), ("ROWORDER", "TOP-DOWN"), ("INSTRUME", "Caméra été")]);
    let paths: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8).map(|_| scope.spawn(|| save_frame(&folder.0, &f, "M31", None, 1.0, None).unwrap())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(folder.files().len(), 8); // aucun fichier provisoire oublié
    assert!(paths.iter().all(|p| p.parent().unwrap().ends_with("M31/RGB")));
    assert!(paths.iter().any(|p| p.ends_with("M31_RGB_1s_2026-01-01T00-00-00.fits")));
    let image = FitsImage::open(&paths[0]).unwrap();
    let h = &image.header;
    assert_eq!((h.text("BAYERPAT"), h.text("ROWORDER"), h.text("INSTRUME")), ("RGGB".into(), "TOP-DOWN".into(), "Camera ete".into()));
    assert!(h.get("FILTER").is_none() && h.get("RA").is_none() && has_no_place(h));
    assert_eq!((image.read(0).unwrap().at(5, 2) * 65535.0).round(), 69.0 * 68.0);
}

#[test]
fn noms_des_dossiers() {
    let folder = Folder::new();
    let f = frame(&[("DATE-OBS", "2026-01-01T00:00:00")]);
    for (filter, seconds, name) in [("Ha", 60.0, "M31/Ha/M31_Ha_60s_"), ("Ha 7nm", 0.05, "M31/Ha-7nm/M31_Ha-7nm_0.05s_"),
                                    ("Été/../x", 1.5, "M31/Ete-x/M31_Ete-x_1.5s_")] {
        let path = save_frame(&folder.0, &f, "M31", Some(filter), seconds, Some((10.0, 41.0))).unwrap();
        let text = path.to_string_lossy().replace('\\', "/"); // Windows sépare les dossiers par « \ »
        assert!(path.starts_with(&folder.0) && text.contains(name), "{path:?}");
    }
}

#[test]
fn noms_des_filtres() {
    for (raw, name) in [("Ha 7nm", "Ha"), ("H-Alpha", "Ha"), ("Hα", "Ha"), ("O III 3.5nm", "OIII"), ("rouge", "R"), ("LP", "LP"),
                        ("", "Mono"), ("nm", "nm"), ("7nm", "7nm"), ("Quad Band (Ultra) 2", "QuadBandUltr")] {
        assert_eq!(canonical_filter(raw, false), name, "{raw}");
    }
    assert_eq!(canonical_filter("Ha", true), "RGB");
}

/// Images des caméras INDI : chaque type de nombre est ramené à 16 bits.
#[test]
fn lecture_en_memoire() {
    let file = |bitpix: i32, zero: f64, data: Vec<u8>| {
        let mut first = Header::default();
        first.set("SIMPLE", true);
        first.set("BITPIX", 8);
        first.set("NAXIS", 0);
        let mut h = image_header(bitpix, 2, 2, 1);
        h.cards[0] = ("XTENSION".into(), "IMAGE".into());
        if zero != 0.0 {
            h.set("BZERO", zero);
        }
        let mut out = [first.bytes(), h.bytes(), data].concat();
        out.resize(out.len().next_multiple_of(2880), 0);
        out
    };
    let pixels = |bitpix, zero, data| read(&file(bitpix, zero, data)).unwrap().1.data;
    assert_eq!(pixels(8, 0.0, vec![0, 1, 128, 255]), [0, 257, 128 * 257, 65535]);
    let words = [-32768i16, 0, 5, 32767].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>();
    assert_eq!(pixels(16, 32768.0, words.clone()), [0, 32768, 32773, 65535]);
    assert_eq!(pixels(16, 0.0, words), [0, 0, 5, 32767]);
    let real = [f32::NAN, -3.0, 12.7, 1e9].iter().flat_map(|v| v.to_be_bytes()).collect();
    assert_eq!(pixels(-32, 0.0, real), [0, 0, 12, 65535]);
    let good = file(16, 0.0, vec![0; 8]);
    for bad in [&b""[..], b"SIMPLE", &good[..2880], &good[..5760]] {
        assert!(read(bad).is_err());
    }
}
