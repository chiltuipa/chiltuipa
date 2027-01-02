//! Samples as they come from a file.
use crate::{Error, Result};

/// A piece of sound: interleaved samples, 1 is full scale.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    rate: u32,
    channels: usize,
    samples: Vec<f32>,
}

impl Take {
    /// Samples that are not numbers become silence, and none is more than a thousand times full scale. A last frame that is not whole is left out.
    pub fn new(rate: u32, channels: usize, mut samples: Vec<f32>) -> Result<Take> {
        if !(8_000..=384_000).contains(&rate) { return Err(Error::Rate(rate)); }
        let channels = channels.max(1);
        samples.truncate(samples.len() / channels * channels);
        for s in &mut samples {
            *s = if s.is_nan() { 0.0 } else { s.clamp(-1_000.0, 1_000.0) };
        }
        Ok(Take { rate, channels, samples })
    }

    pub fn rate(&self) -> u32 { self.rate }
    pub fn channels(&self) -> usize { self.channels }
    pub fn samples(&self) -> &[f32] { &self.samples }
    pub fn seconds(&self) -> f64 { (self.samples.len() / self.channels) as f64 / f64::from(self.rate) }

    /// The frames from one second to another, as far as they are there.
    pub(crate) fn piece(&self, from: f64, to: f64) -> &[f32] {
        let at = |t: f64| ((t.max(0.0) * f64::from(self.rate)) as usize * self.channels).min(self.samples.len());
        &self.samples[at(from)..at(to).max(at(from))]
    }

    /// The mean of the channels at [`RATE`] frames a second.
    pub(crate) fn mono(&self) -> Vec<f32> {
        let n = self.channels as f32;
        let mono: Vec<f32> = self.samples.chunks_exact(self.channels).map(|f| f.iter().sum::<f32>() / n).collect();
        resample(&mono, f64::from(self.rate), RATE)
    }

    /// The power of each 10 ms, all channels together, in decibels of full scale.
    pub(crate) fn levels(&self) -> Vec<f64> {
        let blocks = (self.seconds() / BLOCK) as usize;
        let level = |i: usize| {
            let block = self.piece(i as f64 * BLOCK, (i + 1) as f64 * BLOCK);
            decibels(block.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / block.len().max(1) as f64)
        };
        (0..blocks).map(level).collect()
    }
}

/// Everything but clicks and clipping is looked at with this many samples a second.
pub(crate) const RATE: f64 = 20_000.0;
/// The seconds of one entry of [`Take::levels`].
pub(crate) const BLOCK: f64 = 0.01;

/// Decibels of a power; nothing is lower than -120.
pub(crate) fn decibels(power: f64) -> f64 { 10.0 * power.max(1e-12).log10() }

/// Bends samples from one rate to another with a windowed sinc.
pub(crate) fn resample(samples: &[f32], rate: f64, to: f64) -> Vec<f32> {
    const REACH: f64 = 12.0;
    const FINE: f64 = 256.0;
    let step = rate / to;
    // The kernel in units of its own zeros, from 0 to REACH.
    let zeros = 0.94 * (to / rate).min(1.0);
    let kernel: Vec<f32> = (0..=(REACH * FINE) as usize + 1).map(|i| {
        let x = i as f64 / FINE * std::f64::consts::PI;
        let window = 0.5 + 0.5 * (x / REACH).cos();
        (if i == 0 { 1.0 } else { x.sin() / x } * window * zeros) as f32
    }).collect();
    let reach = REACH / zeros;
    (0..(samples.len() as f64 / step) as usize).map(|n| {
        let at = n as f64 * step;
        let first = (at - reach).ceil().max(0.0) as usize;
        let last = ((at + reach) as usize + 1).min(samples.len());
        let piece = samples.get(first..last).unwrap_or(&[]);
        piece.iter().enumerate().map(|(i, s)| s * kernel[(((first + i) as f64 - at).abs() * zeros * FINE) as usize]).sum()
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_keeps_its_level_and_its_place_and_what_is_too_high_is_gone() {
        for rate in [8_000u32, 22_050, 44_100, 96_000] {
            let tone = |hz: f64, rate: f64| (0..rate as usize).map(move |i| (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32);
            let bent = Take::new(rate, 1, tone(1_000.0, f64::from(rate)).collect()).unwrap().mono();
            for (n, (got, want)) in bent.iter().zip(tone(1_000.0, RATE)).enumerate().skip(100).take(19_700) {
                assert!((got - want).abs() < 0.01, "{rate} Hz, sample {n}: {got} is not {want}");
            }
        }
        let high: Vec<f32> = (0..44_100).map(|i| (std::f64::consts::TAU * 13_000.0 * f64::from(i) / 44_100.0).sin() as f32).collect();
        let bent = Take::new(44_100, 1, high).unwrap().mono();
        assert!(bent[200..19_800].iter().all(|s| s.abs() < 0.02));
    }
}
