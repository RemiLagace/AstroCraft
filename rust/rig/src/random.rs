//! Hasard de NumPy (`default_rng` : SeedSequence, PCG64, ziggourat) : mêmes graines, mêmes tirages.
//! Le ciel simulé garde ainsi les mêmes étoiles partout, d'une version à l'autre.

use std::sync::OnceLock;

const TAIL: f64 = 3.654152885361009; // début de la queue de la courbe en cloche
const AREA: f64 = 0.004928673233974658; // aire de chacun des 256 étages

/// Étages de la courbe : (limite sans calcul, largeur, hauteur), pour `scale` valeurs entières.
struct Steps {
    limit: Vec<u64>,
    width: Vec<f64>,
    height: Vec<f64>,
}

impl Steps {
    fn new(scale: f64) -> Steps {
        let bell = |x: f64| (-0.5 * x * x).exp();
        let (mut limit, mut width, mut height) = (vec![0; 256], vec![0.0; 256], vec![0.0; 256]);
        let base = AREA / bell(TAIL);
        limit[0] = (TAIL / base * scale).round() as u64;
        width[0] = base / scale;
        width[255] = TAIL / scale;
        height[0] = 1.0;
        height[255] = bell(TAIL);
        let (mut x, mut above) = (TAIL, TAIL);
        for i in (1..255).rev() {
            x = (-2.0 * (AREA / x + bell(x)).ln()).sqrt();
            limit[i + 1] = (x / above * scale).round() as u64;
            above = x;
            height[i] = bell(x);
            width[i] = x / scale;
        }
        Steps { limit, width, height }
    }
}

pub struct Random {
    state: u128,
    step: u128,
    half: Option<u32>, // seconde moitié d'un tirage de 64 bits
}

impl Random {
    /// `np.random.default_rng([a, b, ...])`
    pub fn new(seed: &[u32]) -> Random {
        // SeedSequence : quatre mots où toutes les graines sont mélangées
        let mut key = 0x43b0_d7e5u32;
        let mut hash = |mut v: u32| {
            v ^= key;
            key = key.wrapping_mul(0x931e_8875);
            v = v.wrapping_mul(key);
            v ^ (v >> 16)
        };
        let mix = |x: u32, y: u32| {
            let v = x.wrapping_mul(0xca01_f9dd).wrapping_sub(y.wrapping_mul(0x4973_f715));
            v ^ (v >> 16)
        };
        let mut pool: [u32; 4] = [0; 4];
        for (i, p) in pool.iter_mut().enumerate() {
            *p = hash(seed.get(i).copied().unwrap_or(0));
        }
        for from in 0..4 {
            for to in 0..4 {
                if from != to {
                    pool[to] = mix(pool[to], hash(pool[from]));
                }
            }
        }
        for &extra in seed.iter().skip(4) {
            for p in &mut pool {
                *p = mix(*p, hash(extra));
            }
        }
        let mut key = 0x8b51_f9ddu32;
        let words: Vec<u64> = (0..8)
            .map(|i| {
                let mut v = pool[i % 4] ^ key;
                key = key.wrapping_mul(0x58f3_8ded);
                v = v.wrapping_mul(key);
                (v ^ (v >> 16)) as u64
            })
            .collect();
        let wide = |i: usize| ((words[2 * i] | words[2 * i + 1] << 32) as u128) << 64
            | (words[2 * i + 2] | words[2 * i + 3] << 32) as u128;
        let mut out = Random { state: 0, step: wide(2) << 1 | 1, half: None };
        out.advance();
        out.state = out.state.wrapping_add(wide(0));
        out.advance();
        out
    }

    fn advance(&mut self) {
        const MULTIPLIER: u128 = 2549297995355413924 << 64 | 4865540595714422341;
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(self.step);
    }

    fn bits64(&mut self) -> u64 {
        self.advance();
        ((self.state >> 64) as u64 ^ self.state as u64).rotate_right((self.state >> 122) as u32)
    }

    fn bits32(&mut self) -> u32 {
        self.half.take().unwrap_or_else(|| {
            let v = self.bits64();
            self.half = Some((v >> 32) as u32);
            v as u32
        })
    }

    /// Entre 0 et 1, 1 exclu.
    pub fn unit(&mut self) -> f64 {
        (self.bits64() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    /// Entier de 0 à `n` exclu.
    pub fn below(&mut self, n: u32) -> u32 {
        let mut m = self.bits32() as u64 * n as u64;
        if (m as u32) < n {
            let least = n.wrapping_neg() % n;
            while (m as u32) < least {
                m = self.bits32() as u64 * n as u64;
            }
        }
        (m >> 32) as u32
    }

    pub fn normal(&mut self, middle: f64, spread: f64) -> f64 {
        middle + spread * self.standard()
    }

    /// Courbe en cloche, sur 64 bits.
    pub fn standard(&mut self) -> f64 {
        static STEPS: OnceLock<Steps> = OnceLock::new();
        let steps = STEPS.get_or_init(|| Steps::new((1u64 << 52) as f64));
        loop {
            let r = self.bits64();
            let i = (r & 0xff) as usize;
            let whole = (r >> 9) & 0xf_ffff_ffff_ffff;
            let x = whole as f64 * steps.width[i];
            let x = if r >> 8 & 1 == 1 { -x } else { x };
            if whole < steps.limit[i] {
                return x;
            }
            if i == 0 {
                loop {
                    let a = -(-self.unit()).ln_1p() / TAIL;
                    let b = -(-self.unit()).ln_1p();
                    if b + b > a * a {
                        return if whole >> 8 & 1 == 1 { -(TAIL + a) } else { TAIL + a };
                    }
                }
            }
            let (high, low) = (steps.height[i - 1], steps.height[i]);
            if (high - low) * self.unit() + low < (-0.5 * x * x).exp() {
                return x;
            }
        }
    }

    /// Courbe en cloche, sur 32 bits (`dtype=np.float32`).
    pub fn standard32(&mut self) -> f32 {
        static STEPS: OnceLock<Steps> = OnceLock::new();
        let steps = STEPS.get_or_init(|| Steps::new((1u64 << 23) as f64));
        let part = |r: u32| (r >> 8) as f32 / (1u32 << 24) as f32;
        loop {
            let r = self.bits32();
            let i = (r & 0xff) as usize;
            let whole = (r >> 9) & 0x7f_ffff;
            let x = whole as f32 * steps.width[i] as f32;
            let x = if r >> 8 & 1 == 1 { -x } else { x };
            if (whole as u64) < steps.limit[i] {
                return x;
            }
            if i == 0 {
                loop {
                    let a = -(-part(self.bits32())).ln_1p() / TAIL as f32;
                    let b = -(-part(self.bits32())).ln_1p();
                    if b + b > a * a {
                        return if whole >> 8 & 1 == 1 { -(TAIL as f32 + a) } else { TAIL as f32 + a };
                    }
                }
            }
            let (high, low) = (steps.height[i - 1] as f32, steps.height[i] as f32);
            if (((high - low) * part(self.bits32()) + low) as f64) < (-0.5 * x as f64 * x as f64).exp() {
                return x;
            }
        }
    }
}
