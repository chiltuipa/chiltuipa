//! Any song as one channel at the rate the model was taught with.
use crate::{Error, Result};
use core::f64::consts::PI;

/// Frames a second the model hears.
pub(crate) const RATE: usize = 16_000;
/// The slowest and the fastest rate taken, in frames a second.
pub const RATE_LEAST: u32 = 8_000;
pub const RATE_MOST: u32 = 768_000;
/// Zero crossings of the filter on each side.
const WIDTH: f64 = 24.0;

/// A song or a piece of one: interleaved samples, full scale at 1.
#[derive(Debug, Clone, Copy)]
pub struct Sound<'a> {
    pub samples: &'a [f32],
    pub channels: usize,
    /// Frames a second.
    pub rate: u32,
}

impl Sound<'_> {
    /// The mean of the channels at [`RATE`].
    pub(crate) fn mono(&self) -> Result<Vec<f32>> {
        let (samples, channels) = (self.samples.len(), self.channels);
        if channels == 0 || !samples.is_multiple_of(channels) { return Err(Error::Channels { samples, channels }); }
        if !(RATE_LEAST..=RATE_MOST).contains(&self.rate) { return Err(Error::Rate(self.rate)); }
        let part = 1.0 / channels as f32;
        // A broken sample is silence; one far above full scale would drown everything around it.
        let clean = |s: &f32| if s.is_finite() { s.clamp(-8.0, 8.0) } else { 0.0 };
        let mono: Vec<f32> = self.samples.chunks_exact(channels).map(|f| f.iter().map(clean).sum::<f32>() * part).collect();
        Ok(resample(mono, self.rate as usize))
    }
}

/// A windowed sinc, calculated once for each of the places a new sample can have between two old ones.
fn resample(from: Vec<f32>, rate: usize) -> Vec<f32> {
    if rate == RATE { return from; }
    let common = gcd(rate, RATE);
    let (up, down) = (RATE / common, rate / common);
    // The model hears nothing above 7 kHz, so the filter may begin below half the rate.
    let edge = 0.95 * rate.min(RATE) as f64 / rate as f64;
    let half = (WIDTH / edge).ceil() as usize;
    let taps = 2 * half;
    let mut filter = Vec::with_capacity(up * taps);
    for phase in 0..up {
        let begin = filter.len();
        filter.extend((0..taps).map(|t| {
            let x = t as f64 + 1.0 - half as f64 - phase as f64 / up as f64;
            let window = (0.5 * PI * x / half as f64).cos().powi(2);
            let angle = PI * x * edge;
            (window * if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle }) as f32
        }));
        // Each phase lets a constant through as it is.
        let sum: f32 = filter[begin..].iter().sum();
        filter[begin..].iter_mut().for_each(|f| *f /= sum);
    }
    let mut padded = vec![0.0; half - 1];
    padded.extend_from_slice(&from);
    padded.resize(from.len() + taps, 0.0);
    drop(from);
    let frames = (padded.len() - taps) * up / down;
    (0..frames)
        .map(|n| {
            let at = n * down;
            let (first, phase) = (at / up, at % up);
            padded[first..first + taps].iter().zip(&filter[phase * taps..]).map(|(s, f)| s * f).sum()
        })
        .collect()
}

fn gcd(a: usize, b: usize) -> usize { if b == 0 { a } else { gcd(b, a % b) } }

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64, seconds: f64) -> Vec<f32> {
        (0..(f64::from(rate) * seconds) as usize).map(|n| (2.0 * PI * hertz * n as f64 / f64::from(rate)).sin() as f32).collect()
    }

    #[test]
    fn a_tone_stays_where_it_is_at_every_rate() {
        let want = tone(16_000, 1_000.0, 0.5);
        for rate in [8_000, 11_025, 22_050, 44_100, 48_000, 96_000, 192_000, 44_056] {
            let got = Sound { samples: &tone(rate, 1_000.0, 0.5), channels: 1, rate }.mono().unwrap();
            assert!(got.len().abs_diff(want.len()) <= 1, "{rate}: {}", got.len());
            for (n, (a, b)) in got.iter().zip(&want).enumerate().skip(200).take(7_600) { assert!((a - b).abs() < 2e-3, "{rate} {n}: {a} {b}"); }
        }
    }

    #[test]
    fn what_the_new_rate_cannot_hold_is_gone() {
        for hertz in [8_600.0, 12_000.0, 17_000.0] {
            let got = Sound { samples: &tone(44_100, hertz, 0.5), channels: 1, rate: 44_100 }.mono().unwrap();
            assert!(got[200..7_800].iter().all(|s| s.abs() < 2e-3), "{hertz} Hz folds back");
        }
    }

    #[test]
    fn broken_input_is_refused_or_silent() {
        assert_eq!(Sound { samples: &[0.0; 3], channels: 2, rate: 44_100 }.mono(), Err(Error::Channels { samples: 3, channels: 2 }));
        assert_eq!(Sound { samples: &[], channels: 0, rate: 44_100 }.mono(), Err(Error::Channels { samples: 0, channels: 0 }));
        assert_eq!(Sound { samples: &[], channels: 1, rate: 7_999 }.mono(), Err(Error::Rate(7_999)));
        assert_eq!(Sound { samples: &[f32::NAN, f32::INFINITY], channels: 1, rate: 16_000 }.mono(), Ok(vec![0.0, 0.0]));
    }
}
