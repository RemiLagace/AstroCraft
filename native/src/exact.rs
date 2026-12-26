//! Transformées de Fourier d'une ligne réelle, pareilles sur tous les processeurs.
//!
//! `realfft` laisse `rustfft` choisir une version AVX, SSE ou NEON, qui arrondissent chacune à leur façon. Ici, le même
//! calcul que dans `realfft` 3.5.1 (Henrik Enquist et contributeurs, licence MIT), avec la version commune de `rustfft`.

use crate::math;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, FftError, RealToComplex};
use rustfft::{Fft, FftPlannerScalar};
use std::sync::Arc;

type Outcome = Result<(), FftError>;

/// `n` pair : la ligne est lue comme `n / 2` nombres complexes, puis démêlée.
pub struct Line {
    n: usize,
    fft: Arc<dyn Fft<f32>>,
    twiddles: Vec<Complex32>,
}

impl Line {
    fn new(n: usize, fft: Arc<dyn Fft<f32>>, twiddle: impl Fn(f64) -> Complex32) -> Line {
        assert!(n > 0 && n % 2 == 0, "longueur paire");
        let step = -2.0 * std::f64::consts::PI / n as f64;
        Line { n, fft, twiddles: (1..n.div_ceil(4)).map(|i| twiddle(step * i as f64)).collect() }
    }

    pub fn forward(n: usize, planner: &mut FftPlannerScalar<f32>) -> Line {
        Line::new(n, planner.plan_fft_forward(n / 2), |a| Complex32::new(math::cos(a) as f32, math::sin(a) as f32) * 0.5)
    }

    pub fn backward(n: usize, planner: &mut FftPlannerScalar<f32>) -> Line {
        Line::new(n, planner.plan_fft_inverse(n / 2), |a| Complex32::new(math::cos(a) as f32, -(math::sin(a) as f32)))
    }

    fn check(&self, real: usize, complex: usize, scratch: usize) -> Outcome {
        let need = self.fft.get_outofplace_scratch_len();
        if real != self.n || complex != self.n / 2 + 1 {
            return Err(FftError::InputBuffer(self.n, real));
        }
        if scratch < need { Err(FftError::ScratchBuffer(need, scratch)) } else { Ok(()) }
    }
}

/// La ligne, vue comme des nombres complexes.
fn halves(line: &mut [f32]) -> &mut [Complex32] {
    // SAFETY : un Complex32 est fait de deux f32 à la suite, avec le même alignement
    unsafe { std::slice::from_raw_parts_mut(line.as_mut_ptr().cast(), line.len() / 2) }
}

/// Ce que `twiddle` change à la somme et à la différence de deux valeurs opposées.
#[inline(always)]
fn turned(sum: Complex32, diff: Complex32, twiddle: &Complex32) -> (f32, f32) {
    (sum.im * twiddle.re + diff.re * twiddle.im, sum.im * twiddle.im - diff.re * twiddle.re)
}

impl RealToComplex<f32> for Line {
    fn process(&self, input: &mut [f32], output: &mut [Complex32]) -> Outcome {
        RealToComplex::process_with_scratch(self, input, output, &mut RealToComplex::make_scratch_vec(self))
    }

    fn process_with_scratch(&self, input: &mut [f32], output: &mut [Complex32], scratch: &mut [Complex32]) -> Outcome {
        self.check(input.len(), output.len(), scratch.len())?;
        let half = self.n / 2;
        self.fft.process_outofplace_with_scratch(halves(input), &mut output[..half], scratch);
        let first = output[0];
        output[0] = Complex32::new(first.re + first.im, 0.0);
        output[half] = Complex32::new(first.re - first.im, 0.0);
        for (i, twiddle) in self.twiddles.iter().enumerate() {
            let (a, b) = (output[i + 1], output[half - 1 - i]);
            let (sum, diff) = (a + b, a - b);
            let (re, im) = turned(sum, diff, twiddle);
            output[i + 1] = Complex32::new(0.5 * sum.re + re, 0.5 * diff.im + im);
            output[half - 1 - i] = Complex32::new(0.5 * sum.re - re, im - 0.5 * diff.im);
        }
        if half % 2 == 0 {
            output[half / 2].im = -output[half / 2].im;
        }
        Ok(())
    }

    fn get_scratch_len(&self) -> usize {
        self.fft.get_outofplace_scratch_len()
    }

    fn len(&self) -> usize {
        self.n
    }

    fn make_input_vec(&self) -> Vec<f32> {
        vec![0.0; self.n]
    }

    fn make_output_vec(&self) -> Vec<Complex32> {
        vec![Complex32::default(); self.n / 2 + 1]
    }

    fn make_scratch_vec(&self) -> Vec<Complex32> {
        vec![Complex32::default(); self.fft.get_outofplace_scratch_len()]
    }
}

impl ComplexToReal<f32> for Line {
    fn process(&self, input: &mut [Complex32], output: &mut [f32]) -> Outcome {
        ComplexToReal::process_with_scratch(self, input, output, &mut ComplexToReal::make_scratch_vec(self))
    }

    /// Les parties imaginaires du début et de la fin, nulles pour une image réelle, sont ignorées.
    fn process_with_scratch(&self, input: &mut [Complex32], output: &mut [f32], scratch: &mut [Complex32]) -> Outcome {
        self.check(output.len(), input.len(), scratch.len())?;
        let half = self.n / 2;
        let (first, last) = (input[0].re, input[half].re);
        input[0] = Complex32::new(first + last, first - last);
        for (i, twiddle) in self.twiddles.iter().enumerate() {
            let (a, b) = (input[i + 1], input[half - 1 - i]);
            let (sum, diff) = (a + b, a - b);
            let (re, im) = turned(sum, diff, twiddle);
            input[i + 1] = Complex32::new(sum.re - re, diff.im - im);
            input[half - 1 - i] = Complex32::new(sum.re + re, -im - diff.im);
        }
        if half % 2 == 0 {
            input[half / 2] = (input[half / 2] + input[half / 2]).conj();
        }
        self.fft.process_outofplace_with_scratch(&mut input[..half], halves(output), scratch);
        Ok(())
    }

    fn get_scratch_len(&self) -> usize {
        self.fft.get_outofplace_scratch_len()
    }

    fn len(&self) -> usize {
        self.n
    }

    fn make_input_vec(&self) -> Vec<Complex32> {
        vec![Complex32::default(); self.n / 2 + 1]
    }

    fn make_output_vec(&self) -> Vec<f32> {
        vec![0.0; self.n]
    }

    fn make_scratch_vec(&self) -> Vec<Complex32> {
        vec![Complex32::default(); self.fft.get_outofplace_scratch_len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_et_retour() {
        let mut planner = FftPlannerScalar::new();
        for n in [2, 4, 6, 10, 12, 90, 800, 810] {
            let (go, back) = (Line::forward(n, &mut planner), Line::backward(n, &mut planner));
            let line: Vec<f32> = (0..n).map(|i| ((i * 37) % 19) as f32 - 9.0).collect();
            let (mut found, mut again) = (RealToComplex::make_output_vec(&go), vec![0.0; n]);
            RealToComplex::process(&go, &mut line.clone(), &mut found).unwrap();
            for (k, v) in found.iter().enumerate() {
                let direct: (f64, f64) = line.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, x)| {
                    let a = -2.0 * std::f64::consts::PI * (i * k % n) as f64 / n as f64;
                    (re + *x as f64 * a.cos(), im + *x as f64 * a.sin())
                });
                assert!((v.re as f64 - direct.0).hypot(v.im as f64 - direct.1) < 1e-2, "{n} {k}");
            }
            ComplexToReal::process(&back, &mut found, &mut again).unwrap();
            assert!(line.iter().zip(&again).all(|(a, b)| (a - b / n as f32).abs() < 1e-3), "{n}");
        }
    }
}
