//! Cadre de sortie et zone rendue.

use crate::filters::Affine;
use crate::settings::Recipe;
use astrocraft_native::math;

/// Haut, bas, gauche, droite (y0, y1, x0, x1).
pub type Region = [usize; 4];

/// Zone rendue, en pixels de la grille de travail ; `step` = pixels d'origine par pixel.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub region: Region,
    pub step: usize,
    pub width: usize,
    pub height: usize,
}

impl Area {
    /// Position de chaque colonne et de chaque ligne dans l'image d'origine, de -1 à 1.
    pub fn uv(&self) -> (Vec<f64>, Vec<f64>) {
        let [y0, y1, x0, x1] = self.region;
        let axis = |from: usize, to: usize, size: usize| {
            (from..to).map(|p| 2.0 * (p as f64 + 0.5) * self.step as f64 / size as f64 - 1.0).collect()
        };
        (axis(x0, x1, self.width), axis(y0, y1, self.height))
    }
}

/// Rectangle tourné, placé dans la zone utile de l'image.
///
/// Coordonnées continues (le pixel i couvre [i, i + 1]) ; angle positif = sens horaire. Le miroir
/// (gauche-droite) vient en premier, puis la rotation, puis le cadre.
#[derive(Clone, Copy, Debug)]
pub struct View {
    centre: (f64, f64),
    pub angle: f64,
    /// Coin du cadre, dans le repère tourné centré sur `centre`
    left: f64,
    top: f64,
    pub width: usize,
    pub height: usize,
    pub mirror: bool,
}

impl View {
    pub fn build(r: &Recipe, [y0, y1, x0, x1]: Region) -> View {
        let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
        let angle = r.get("angle");
        let quarter = (angle / 90.0).round_ties_even();
        let tilt = (angle - 90.0 * quarter).to_radians(); // -45..45 degrés
        let (c, s) = (math::cos(tilt), math::sin(tilt).abs());
        // Plus grand rectangle de même format sans coin vide
        let k = (w / (w * c + h * s)).min(h / (w * s + h * c));
        let (mut w, mut h) = (w * k, h * k);
        if quarter as i64 % 2 != 0 {
            (w, h) = (h, w);
        }
        let (w, h) = ((w + 1e-6).floor(), (h + 1e-6).floor());
        let share = |size: f64, key: &str| (size * r.get(key) / 100.0).round_ties_even();
        let (left, right) = (share(w, "crop_left"), share(w, "crop_right"));
        let (top, bottom) = (share(h, "crop_top"), share(h, "crop_bottom"));
        View {
            centre: ((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0),
            angle,
            left: left - w / 2.0,
            top: top - h / 2.0,
            width: (w - left - right).max(16.0) as usize,
            height: (h - top - bottom).max(16.0) as usize,
            mirror: r.get("mirror") != 0.0,
        }
    }

    /// Sortie -> source, en coordonnées continues.
    pub fn matrix(&self) -> Affine {
        let a = self.angle.to_radians();
        let exact = |v: f64| (v * 1e12).round() / 1e12; // un quart de tour tombe juste
        let (c, s) = (exact(math::cos(a)), exact(math::sin(a)));
        let flip = if self.mirror { -1.0 } else { 1.0 };
        let line = |a: f64, b: f64, centre: f64| [a, b, a * self.left + b * self.top + centre];
        [line(flip * c, flip * s, self.centre.0), line(-s, c, self.centre.1)]
    }
}

/// Partie de l'image (y0, y1, x0, x1) qui remplira un écran, sans la déformer.
pub fn screen_box(width: usize, height: usize, screen: &crate::output::Screen) -> Region {
    let (sw, sh) = (screen.width as f64, screen.height as f64);
    let k = (width as f64 / sw).min(height as f64 / sh) / screen.zoom.max(1.0);
    let side = |size: f64, full: usize| ((size * k).round_ties_even().max(1.0) as usize).min(full);
    let (w, h) = (side(sw, width), side(sh, height));
    let start = |at: f64, full: usize, size: usize| {
        ((at * full as f64 - size as f64 / 2.0).round_ties_even().max(0.0) as usize).min(full - size)
    };
    let (x0, y0) = (start(screen.x, width, w), start(screen.y, height, h));
    [y0, y0 + h, x0, x0 + w]
}
