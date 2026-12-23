//! Une image d'une seule couleur, ligne 0 en haut.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plane<T = f32> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

impl<T: Copy + Default> Plane<T> {
    pub fn new(width: usize, height: usize) -> Plane<T> {
        Plane::filled(width, height, T::default())
    }

    pub fn filled(width: usize, height: usize, value: T) -> Plane<T> {
        Plane { width, height, data: vec![value; width * height] }
    }

    pub fn from_vec(width: usize, height: usize, data: Vec<T>) -> Plane<T> {
        assert_eq!(data.len(), width * height, "taille de l'image");
        Plane { width, height, data }
    }

    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> T) -> Plane<T> {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            data.extend((0..width).map(|x| f(x, y)));
        }
        Plane { width, height, data }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> T {
        self.data[y * self.width + x]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, v: T) {
        self.data[y * self.width + x] = v;
    }

    pub fn row(&self, y: usize) -> &[T] {
        &self.data[y * self.width..(y + 1) * self.width]
    }

    pub fn row_mut(&mut self, y: usize) -> &mut [T] {
        &mut self.data[y * self.width..(y + 1) * self.width]
    }

    /// Comme `a[y0:y1, x0:x1]` : la zone est ramenée dans l'image.
    pub fn cut(&self, y0: usize, y1: usize, x0: usize, x1: usize) -> Plane<T> {
        let (y1, x1) = (y1.min(self.height), x1.min(self.width));
        let (y0, x0) = (y0.min(y1), x0.min(x1));
        let mut data = Vec::with_capacity((y1 - y0) * (x1 - x0));
        for y in y0..y1 {
            data.extend_from_slice(&self.row(y)[x0..x1]);
        }
        Plane { width: x1 - x0, height: y1 - y0, data }
    }

    /// Comme `a[y0::sy, x0::sx]`.
    pub fn every(&self, y0: usize, sy: usize, x0: usize, sx: usize) -> Plane<T> {
        let mut data = Vec::new();
        for y in (y0..self.height).step_by(sy) {
            data.extend(self.row(y).iter().skip(x0).step_by(sx).copied());
        }
        let width = self.width.saturating_sub(x0).div_ceil(sx);
        Plane { width, height: self.height.saturating_sub(y0).div_ceil(sy), data }
    }

    pub fn map<U: Copy + Default>(&self, f: impl Fn(T) -> U) -> Plane<U> {
        Plane { width: self.width, height: self.height, data: self.data.iter().map(|&v| f(v)).collect() }
    }

    pub fn zip<U: Copy, V: Copy + Default>(&self, other: &Plane<U>, f: impl Fn(T, U) -> V) -> Plane<V> {
        assert_eq!((self.width, self.height), (other.width, other.height));
        Plane {
            width: self.width,
            height: self.height,
            data: self.data.iter().zip(&other.data).map(|(&a, &b)| f(a, b)).collect(),
        }
    }

    pub fn turned(&self) -> Plane<T> {
        Plane::from_fn(self.height, self.width, |x, y| self.at(y, x))
    }
}
