//! Stereo audio validation, clamping of non-finite values, and windowed-sinc resampling to and from 44.1 kHz.
use crate::{Error, Result};
use core::f64::consts::PI;

/// Sample rate the Spleeter 2-stems model expects.
pub(crate) const MODEL_RATE: u32 = 44_100;
/// Slowest and fastest sample rate accepted, in frames a second.
pub const RATE_LEAST: u32 = 8_000;
pub const RATE_MOST: u32 = 768_000;
/// Longest excerpt separated in a single call, keeping total runtime and buffers bounded.
pub const MAX_SECONDS: usize = 120;
/// Zero crossings of the sinc kernel on each side.
const WIDTH: f64 = 16.0;

/// Interleaved stereo audio, full scale at 1.0.
#[derive(Debug, Clone, Copy)]
pub struct Sound<'a> {
    pub samples: &'a [f32],
    pub channels: usize,
    /// Frames a second.
    pub rate: u32,
}

/// Output of separating a [`Sound`]: voice and music with the same length, channel count and rate.
///
/// Always satisfies `voice[i] + music[i] == input[i]` (after clamping non-finite input samples to 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Separated {
    pub voice: Vec<f32>,
    pub music: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

/// Output of separating a [`Sound`] into four stems: vocals, bass, drums and other.
///
/// All four vectors hold interleaved stereo samples at `rate` with the same length as the input.
#[derive(Debug, Clone, PartialEq)]
pub struct FourStems {
    pub vocals: Vec<f32>,
    pub bass: Vec<f32>,
    pub drums: Vec<f32>,
    pub other: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

impl FourStems {
    /// Converts four stems into the two-stem [`Separated`] view with exact reconstruction
    /// against `cleaned_input` (`music = cleaned_input - vocals`).
    pub fn into_separated(self, cleaned_input: &[f32]) -> Separated {
        let music: Vec<f32> = cleaned_input.iter().zip(&self.vocals).map(|(&x, &v)| x - v).collect();
        Separated { voice: self.vocals, music, channels: self.channels, rate: self.rate }
    }
}

impl Sound<'_> {
    /// Checks channel count, sample alignment, rate and maximum duration.
    pub(crate) fn validate(&self) -> Result<usize> {
        let (samples, channels) = (self.samples.len(), self.channels);
        if channels != 2 || !samples.is_multiple_of(2) {
            return Err(Error::Channels { samples, channels });
        }
        if !(RATE_LEAST..=RATE_MOST).contains(&self.rate) {
            return Err(Error::Rate(self.rate));
        }
        let frames = samples / 2;
        let seconds = frames as f64 / f64::from(self.rate);
        if frames > MAX_SECONDS.saturating_mul(self.rate as usize) {
            return Err(Error::TooLong { seconds, limit: MAX_SECONDS });
        }
        Ok(frames)
    }

    /// Returns cleaned interleaved stereo samples (non-finite mapped to 0, clamped to `[-8, 8]`).
    pub(crate) fn cleaned(&self) -> Vec<f32> {
        let clean = |s: &f32| if s.is_finite() { s.clamp(-8.0, 8.0) } else { 0.0 };
        self.samples.iter().map(clean).collect()
    }

    /// Slices a sub-range of stereo frames, validating bounds without panicking.
    pub(crate) fn slice_frames(&self, start: usize, count: usize) -> Result<Sound<'_>> {
        let frames = self.validate()?;
        let end = start.checked_add(count).ok_or(Error::Range { start, count, frames })?;
        if end > frames {
            return Err(Error::Range { start, count, frames });
        }
        let s = start.checked_mul(2).ok_or(Error::Range { start, count, frames })?;
        let e = end.checked_mul(2).ok_or(Error::Range { start, count, frames })?;
        let samples = self.samples.get(s..e).ok_or(Error::Range { start, count, frames })?;
        Ok(Sound { samples, channels: self.channels, rate: self.rate })
    }
}

/// Resamples interleaved stereo audio from `from_rate` to `to_rate`.
///
/// When `target_frames` is `Some(n)`, the output is trimmed or zero-padded to exactly `n` frames.
pub(crate) fn resample_stereo(input: &[f32], from_rate: u32, to_rate: u32, target_frames: Option<usize>) -> Vec<f32> {
    let in_frames = input.len() / 2;
    if in_frames == 0 {
        return vec![0.0; target_frames.unwrap_or(0) * 2];
    }
    if from_rate == to_rate {
        let mut out = input.to_vec();
        if let Some(n) = target_frames {
            out.resize(n * 2, 0.0);
        }
        return out;
    }

    let (fr, tr) = (from_rate as usize, to_rate as usize);
    let common = gcd(fr, tr);
    let (up, down) = (tr / common, fr / common);
    // Cap filter phases for unusual rates (e.g. 44056 Hz) so memory stays bounded.
    let (poly, step) = if up <= 256 {
        (up, 1.0)
    } else {
        (256, (fr as f64) / (tr as f64))
    };
    let edge = 0.92 * fr.min(tr) as f64 / fr as f64;
    let half = (WIDTH / edge).ceil() as usize;
    let taps = 2 * half;

    let mut filter = Vec::with_capacity(poly * taps);
    for phase in 0..poly {
        let begin = filter.len();
        let frac = phase as f64 / poly as f64;
        for t in 0..taps {
            let x = t as f64 + 1.0 - half as f64 - frac;
            let window = (0.5 * PI * x / half as f64).cos().powi(2);
            let angle = PI * x * edge;
            let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
            filter.push((window * sinc) as f32);
        }
        let sum: f32 = filter[begin..].iter().sum();
        if sum.abs() > 1e-6 {
            for f in &mut filter[begin..] {
                *f /= sum;
            }
        }
    }

    let out_frames = target_frames.unwrap_or_else(|| ((in_frames as u128 * tr as u128).div_ceil(fr as u128)) as usize);
    let mut out = vec![0.0f32; out_frames * 2];
    for n in 0..out_frames {
        let (base, phase) = if up <= 256 {
            let at = n as u128 * down as u128;
            ((at / up as u128) as isize, (at % up as u128) as usize)
        } else {
            let pos = n as f64 * step;
            let b = pos.floor() as isize;
            let p = ((pos - b as f64) * poly as f64).round() as usize;
            if p >= poly { (b + 1, 0) } else { (b, p) }
        };
        let coeff = &filter[phase * taps..(phase + 1) * taps];
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        let start = base + 1 - half as isize;
        for (k, &c) in coeff.iter().enumerate() {
            let idx = start + k as isize;
            if idx >= 0 && (idx as usize) < in_frames {
                let s = (idx as usize) * 2;
                l += input[s] * c;
                r += input[s + 1] * c;
            }
        }
        out[n * 2] = l;
        out[n * 2 + 1] = r;
    }
    out
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}
