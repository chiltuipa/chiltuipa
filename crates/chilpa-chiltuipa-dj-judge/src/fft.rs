//! The strength of each frequency in a short stretch of sound. The judge has its own transform, as it shares no
//! code with the parts it judges.
use std::f32::consts::{PI, TAU};

pub struct Fft {
    window: Vec<f32>,
    turns: Vec<(f32, f32)>,
    work: Vec<(f32, f32)>,
}

impl Fft {
    /// For frames of `len` samples, a power of two.
    pub fn new(len: usize) -> Fft {
        debug_assert!(len.is_power_of_two() && len > 1);
        let window = (0..len).map(|i| 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos()).collect();
        let turns = (0..len / 2).map(|i| (-PI * i as f32 / (len / 2) as f32).sin_cos()).map(|(sin, cos)| (cos, sin)).collect();
        Fft { window, turns, work: vec![(0.0, 0.0); len] }
    }

    /// Adds the power of the first `bins` frequencies of the frame around sample `middle` to `out`. What lies
    /// outside the samples is silence.
    pub fn power(&mut self, samples: &[f32], middle: usize, bins: usize, out: &mut Vec<f32>) {
        let len = self.window.len();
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
        out.extend(self.work[..bins.min(len / 2 + 1)].iter().map(|(re, im)| re * re + im * im));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_found_at_its_frequency_and_silence_is_nothing() {
        let tone: Vec<f32> = (0..4096).map(|i| (TAU * 64.0 * i as f32 / 1024.0).sin()).collect();
        let mut power = Vec::new();
        Fft::new(1024).power(&tone, 2048, 513, &mut power);
        // The window leaves half of the amplitude, and a sine is split between two sides: (1024 / 4)^2.
        assert!((power[64] / 65_536.0 - 1.0).abs() < 1e-3, "{}", power[64]);
        assert!(power.iter().enumerate().all(|(k, p)| k.abs_diff(64) < 2 || *p < 1.0));
        power.clear();
        Fft::new(1024).power(&tone, 100_000, 513, &mut power);
        assert!(power.iter().all(|p| *p == 0.0));
    }
}
