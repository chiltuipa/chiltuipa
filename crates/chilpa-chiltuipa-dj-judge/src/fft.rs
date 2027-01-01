//! The strength of each frequency in a short stretch of sound. The judge has its own transform, as it shares no
//! code with the parts it judges.
use std::f32::consts::{PI, TAU};

pub struct Fft {
    window: Vec<f32>,
    /// Where each sample of a frame goes: its number with the bits the other way round.
    order: Vec<usize>,
    /// The cosines and sines of each round after the first two, beside each other, so that several are calculated at once.
    turns: Vec<(Vec<f32>, Vec<f32>)>,
    /// The one turn of the second round that is not 1.
    quarter: (f32, f32),
    frame: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Fft {
    /// For frames of `len` samples, a power of two and at least 4.
    pub fn new(len: usize) -> Fft {
        debug_assert!(len.is_power_of_two() && len >= 4);
        let bits = len.trailing_zeros();
        let turn = |i: usize| (-PI * i as f32 / (len / 2) as f32).sin_cos();
        let turns = (2..bits).map(|round| {
            let half = 1usize << round;
            (0..half).map(|i| turn(i * (len / 2 / half))).map(|(sin, cos)| (cos, sin)).unzip()
        }).collect();
        let (sin, cos) = turn(len / 4);
        Fft {
            window: (0..len).map(|i| 0.5 - 0.5 * (TAU * i as f32 / len as f32).cos()).collect(),
            order: (0..len).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect(),
            turns,
            quarter: (cos, sin),
            frame: vec![0.0; len],
            re: vec![0.0; len],
            im: vec![0.0; len],
        }
    }

    /// Adds the power of the first `bins` frequencies of the frame around sample `middle` to `out`. What lies
    /// outside the samples is silence.
    pub fn power(&mut self, samples: &[f32], middle: usize, bins: usize, out: &mut Vec<f32>) {
        let len = self.window.len();
        let before = (len / 2).saturating_sub(middle);
        let there = samples.get(middle.saturating_sub(len / 2)..).unwrap_or(&[]);
        let there = &there[..there.len().min(len - before)];
        self.frame.fill(0.0);
        self.frame[before..before + there.len()].copy_from_slice(there);
        for ((sample, w), to) in self.frame.iter().zip(&self.window).zip(&self.order) { self.re[*to] = sample * w; }
        // The first two rounds are short: nothing is imaginary yet, and all turns but one are 1.
        let (cos, sin) = self.quarter;
        for (re, im) in self.re.as_chunks_mut::<4>().0.iter_mut().zip(self.im.as_chunks_mut::<4>().0) {
            let [a, b, c, d] = *re;
            let (a, b, c, d) = (a + b, a - b, c + d, c - d);
            *re = [a + c, b + d * cos, a - c, b - d * cos];
            *im = [0.0, d * sin, 0.0, -(d * sin)];
        }
        for (cos, sin) in &self.turns {
            let half = cos.len();
            let sin = &sin[..half];
            for (re, im) in self.re.chunks_exact_mut(half * 2).zip(self.im.chunks_exact_mut(half * 2)) {
                let ((a_re, b_re), (a_im, b_im)) = (re.split_at_mut(half), im.split_at_mut(half));
                // All of one length, which spares a look at it for each number.
                let (b_re, a_im, b_im) = (&mut b_re[..half], &mut a_im[..half], &mut b_im[..half]);
                for i in 0..half {
                    let (re, im) = (b_re[i] * cos[i] - b_im[i] * sin[i], b_re[i] * sin[i] + b_im[i] * cos[i]);
                    b_re[i] = a_re[i] - re;
                    b_im[i] = a_im[i] - im;
                    a_re[i] += re;
                    a_im[i] += im;
                }
            }
        }
        out.extend(self.re.iter().zip(&self.im).take(bins.min(len / 2 + 1)).map(|(re, im)| re * re + im * im));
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

    /// Against the plain sum, for frames inside the samples and over both ends of them.
    #[test]
    fn every_frequency_is_what_the_sum_says() {
        let samples: Vec<f32> = (0..100u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5).collect();
        for len in [4usize, 8, 64] {
            for middle in [0, 1, 50, 99, 120, 500] {
                let mut power = Vec::new();
                Fft::new(len).power(&samples, middle, len, &mut power);
                assert_eq!(power.len(), len / 2 + 1);
                for (k, got) in power.iter().enumerate() {
                    let (mut re, mut im) = (0.0f64, 0.0f64);
                    for i in 0..len {
                        let sample = (middle + i).checked_sub(len / 2).and_then(|at| samples.get(at)).copied().unwrap_or(0.0);
                        let turn = std::f64::consts::TAU * i as f64 / len as f64;
                        let value = f64::from(sample) * (0.5 - 0.5 * turn.cos());
                        re += value * (turn * k as f64).cos();
                        im -= value * (turn * k as f64).sin();
                    }
                    assert!((f64::from(*got) - (re * re + im * im)).abs() < 1e-4, "{len} samples around {middle}, frequency {k}: {got}");
                }
            }
        }
    }
}
