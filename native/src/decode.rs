//! Pixels d'un fichier FITS -> nombres décimaux à l'échelle de travail, en un seul passage.

use crate::dispatch;
use numpy::ndarray::ArrayView2;
use rayon::prelude::*;

#[derive(Clone, Copy)]
pub enum Kind {
    U8,
    I16,
    I32,
    I64,
    F32,
    F64,
}

impl Kind {
    pub fn from_bitpix(bitpix: i32) -> Option<Kind> {
        Some(match bitpix {
            8 => Kind::U8,
            16 => Kind::I16,
            32 => Kind::I32,
            64 => Kind::I64,
            -32 => Kind::F32,
            -64 => Kind::F64,
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            Kind::U8 => 1,
            Kind::I16 => 2,
            Kind::I32 | Kind::F32 => 4,
            Kind::I64 | Kind::F64 => 8,
        }
    }
}

/// Ce que le calcul suivant ne supporte pas : pas de donnée -> 0, infini -> très grand.
#[inline(always)]
fn finite(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(-f32::MAX, f32::MAX) }
}

macro_rules! convert {
    ($raw:ident, $out:ident, $scale:ident, $zero:ident, $t:ty, $n:literal) => {
        for (o, b) in $out.iter_mut().zip($raw.chunks_exact($n)) {
            let b: [u8; $n] = b.try_into().unwrap();
            *o = finite(<$t>::from_be_bytes(b) as f32 * $scale + $zero);
        }
    };
}

#[inline(always)]
fn row_body(raw: &[u8], kind: Kind, scale: f32, zero: f32, out: &mut [f32]) {
    match kind {
        Kind::U8 => convert!(raw, out, scale, zero, u8, 1),
        Kind::I16 => convert!(raw, out, scale, zero, i16, 2),
        Kind::I32 => convert!(raw, out, scale, zero, i32, 4),
        Kind::I64 => convert!(raw, out, scale, zero, i64, 8),
        Kind::F32 => convert!(raw, out, scale, zero, f32, 4),
        Kind::F64 => convert!(raw, out, scale, zero, f64, 8),
    }
}

dispatch! { fn row(raw: &[u8], kind: Kind, scale: f32, zero: f32, out: &mut [f32]) => row_body }

/// `raw` : une ligne d'octets (gros-boutistes, comme dans le fichier) par ligne de l'image.
pub fn decode(raw: ArrayView2<u8>, kind: Kind, scale: f32, zero: f32, out: &mut [f32]) {
    let width = raw.ncols() / kind.bytes();
    out.par_chunks_mut(width).with_min_len(16).enumerate().for_each(|(y, out)| {
        let line = raw.row(y);
        row(line.to_slice().expect("ligne d'un seul tenant"), kind, scale, zero, out);
    });
}
