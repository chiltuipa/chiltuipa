//! The strength of each frequency in a short stretch of sound: a Hann window and a radix-2 transform. Chilpa's
//! tree has no such crate, and these few lines are enough for frames of a power of two.
use std::f64::consts::{PI, TAU};

pub struct Fft {
    window: Vec<f64>,
    /// `e^(-i TAU k / len)` for the first half of the circle.
    turns: Vec<(f64, f64)>,
    work: Vec<(f64, f64)>,
}

impl Fft {
    /// For frames of at least `least` samples: the next power of two.
    pub fn new(least: f64) -> Fft {
        let mut len = 2usize;
        while (len as f64) < least { len *= 2; }
        let window = (0..len).map(|i| 0.5 - 0.5 * (TAU * i as f64 / len as f64).cos()).collect();
        let turns = (0..len / 2).map(|i| (-PI * i as f64 / (len / 2) as f64).sin_cos()).map(|(sin, cos)| (cos, sin)).collect();
        Fft { window, turns, work: vec![(0.0, 0.0); len] }
    }

    pub fn len(&self) -> usize { self.window.len() }

    /// The power in each of the `len / 2 + 1` frequencies of the frame around sample `middle`. What lies outside
    /// the samples is silence.
    pub fn power(&mut self, samples: &[f64], middle: usize, power: &mut Vec<f64>) {
        let len = self.len();
        let bits = len.trailing_zeros();
        for (i, w) in self.window.iter().enumerate() {
            let sample = (middle + i).checked_sub(len / 2).and_then(|at| samples.get(at)).copied().unwrap_or(0.0);
            self.work[i.reverse_bits() >> (usize::BITS - bits)] = (sample * w, 0.0);
        }
        let mut half = 1;
        while half < len {
            let step = len / 2 / half;
            for block in self.work.chunks_exact_mut(half * 2) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), (cos, sin)) in low.iter_mut().zip(high).zip(self.turns.iter().step_by(step)) {
                    let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - turned.0, a.1 - turned.1);
                    *a = (a.0 + turned.0, a.1 + turned.1);
                }
            }
            half *= 2;
        }
        power.clear();
        power.extend(self.work[..=len / 2].iter().map(|(re, im)| re * re + im * im));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transform_agrees_with_its_definition() {
        let mut fft = Fft::new(60.0);
        assert_eq!(fft.len(), 64);
        let samples: Vec<f64> = (0..64).map(|i| ((i * i * 7 + 3 * i) % 31) as f64 / 15.0 - 1.0).collect();
        let mut power = Vec::new();
        fft.power(&samples, 32, &mut power);
        assert_eq!(power.len(), 33);
        for (k, got) in power.iter().enumerate() {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, s) in samples.iter().enumerate() {
                let windowed = s * (0.5 - 0.5 * (TAU * i as f64 / 64.0).cos());
                let angle = -TAU * (i * k) as f64 / 64.0;
                re += windowed * angle.cos();
                im += windowed * angle.sin();
            }
            assert!((got - (re * re + im * im)).abs() < 1e-9, "frequency {k}: {got}");
        }
    }

    #[test]
    fn a_frame_beyond_the_samples_is_silence() {
        let mut fft = Fft::new(64.0);
        let mut power = Vec::new();
        fft.power(&[1.0; 10], 1000, &mut power);
        assert!(power.iter().all(|p| *p == 0.0));
    }
}
