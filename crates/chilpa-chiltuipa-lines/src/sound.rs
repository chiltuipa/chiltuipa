//! Two-stem audio input (voice and music), replacing ClubCraft's four-stem `StemsRef`.
//!
//! Accepts any sample rate in [`RATES`], mono or stereo slices, and treats non-finite samples
//! as silence. When the sample rate exceeds [`ANALYSIS_RATE_MAX`], an integer box-filter
//! decimation brings it into `22_050..=44_100` Hz so FFT buffers stay bounded even at 768 kHz;
//! at 44.1 kHz and below, samples pass through unchanged.

use crate::error::{Error, Result};
use core::ops::RangeInclusive;

/// Supported input sample rates, in Hz (matches `chilpa-chiltuipa-beats`).
pub const RATES: RangeInclusive<u32> = 8_000..=768_000;

/// Above this rate, audio is decimated by an integer factor before STFT analysis.
pub const ANALYSIS_RATE_MAX: u32 = 44_100;

/// A word boundary known from lyrics alignment or speech recognition (seconds from start of the
/// stretch, matching `chilpa-chiltuipa-voices::Word`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WordTime {
    pub from: f64,
    pub to: f64,
}

impl WordTime {
    /// Returns a cleaned span inside `[0.0, duration]`, or `None` if empty or non-finite.
    pub fn clean(self, duration: f64) -> Option<WordTime> {
        if !self.from.is_finite() || !self.to.is_finite() || !duration.is_finite() || duration <= 0.0 {
            return None;
        }
        let from = self.from.clamp(0.0, duration);
        let to = self.to.clamp(0.0, duration);
        (to > from).then_some(WordTime { from, to })
    }
}

/// Cleans, clamps and sorts word spans; strictly overlapping or unsorted input is merged safely.
/// Touching spans (`w.from == last.to`) stay separate so a whole verse of aligned words does not
/// collapse into a single word.
pub(crate) fn clean_words(words: &[WordTime], duration: f64) -> Vec<WordTime> {
    let mut out: Vec<WordTime> = words.iter().filter_map(|w| w.clean(duration)).collect();
    out.sort_by(|a, b| a.from.total_cmp(&b.from).then_with(|| a.to.total_cmp(&b.to)));
    let mut merged: Vec<WordTime> = Vec::with_capacity(out.len());
    for w in out {
        if let Some(last) = merged.last_mut() {
            if w.from < last.to {
                last.to = last.to.max(w.to);
                continue;
            }
        }
        merged.push(w);
    }
    merged
}

/// Two separated parts of a stretch of a song: the voice stem and the music stem.
///
/// Both slices are one mono channel (callers with stereo audio can use [`TwoStems::from_stereo`]
/// or attach the vocal side channel `0.5 * (L - R)` via [`TwoStems::with_vocal_side`] so the
/// voice gate can reject overly wide stereo vocals).
/// If one slice is shorter than the other, the common length is used so indexing never panics.
#[derive(Debug, Clone, Copy)]
pub struct TwoStems<'a> {
    /// Separated voice channel (mid when stereo is downmixed).
    pub vocal: &'a [f32],
    /// Optional separated vocal side channel (`0.5 * (L - R)`) for stereo-width checks.
    pub vocal_side: Option<&'a [f32]>,
    /// Separated music channel (drums, bass and instruments together).
    pub music: &'a [f32],
    /// Sample rate in Hz.
    pub rate: u32,
    /// Offset in seconds of the start of this stretch within the song.
    pub begins_at: f64,
}

impl<'a> TwoStems<'a> {
    /// Constructs a [`TwoStems`] from mono slices starting at `0.0` s.
    pub fn new(vocal: &'a [f32], music: &'a [f32], rate: u32) -> Self {
        Self { vocal, vocal_side: None, music, rate, begins_at: 0.0 }
    }

    /// Sets the start offset in seconds within the song.
    pub fn with_begins_at(mut self, begins_at: f64) -> Self {
        self.begins_at = begins_at;
        self
    }

    /// Attaches the vocal stereo side channel (`0.5 * (L - R)`) for width gating.
    pub fn with_vocal_side(mut self, side: &'a [f32]) -> Self {
        self.vocal_side = Some(side);
        self
    }

    /// Downmixes stereo vocal and music channels into owned mono buffers plus the vocal side
    /// channel (`0.5 * (L - R)`), treating non-finite samples as silence.
    pub fn from_stereo_with_side(
        vocal_l: &[f32],
        vocal_r: &[f32],
        music_l: &[f32],
        music_r: &[f32],
    ) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let vn = vocal_l.len().min(vocal_r.len());
        let mut vocal_mid = Vec::with_capacity(vn);
        let mut vocal_side = Vec::with_capacity(vn);
        for i in 0..vn {
            let a = finite_or_zero(vocal_l[i]);
            let b = finite_or_zero(vocal_r[i]);
            vocal_mid.push(0.5 * (a + b));
            vocal_side.push(0.5 * (a - b));
        }
        let mn = music_l.len().min(music_r.len());
        let mut music_mid = Vec::with_capacity(mn);
        for i in 0..mn {
            let a = finite_or_zero(music_l[i]);
            let b = finite_or_zero(music_r[i]);
            music_mid.push(0.5 * (a + b));
        }
        (vocal_mid, vocal_side, music_mid)
    }

    /// Downmixes stereo vocal and music channels into owned mono buffers, treating non-finite
    /// samples as silence.
    pub fn from_stereo(
        vocal_l: &[f32],
        vocal_r: &[f32],
        music_l: &[f32],
        music_r: &[f32],
    ) -> (Vec<f32>, Vec<f32>) {
        let down = |l: &[f32], r: &[f32]| -> Vec<f32> {
            let n = l.len().min(r.len());
            (0..n)
                .map(|i| {
                    let a = finite_or_zero(l[i]);
                    let b = finite_or_zero(r[i]);
                    0.5 * (a + b)
                })
                .collect()
        };
        (down(vocal_l, vocal_r), down(music_l, music_r))
    }

    /// Common sample count across both channels.
    pub fn frames(&self) -> usize {
        self.vocal.len().min(self.music.len())
    }

    /// Duration in seconds of the common stretch (0.0 if rate is invalid).
    pub fn duration(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames() as f64 / f64::from(self.rate)
        }
    }

    /// Validates rate and offset, sanitises non-finite values, and decimates if rate > 44.1 kHz.
    pub(crate) fn prepare(&self) -> Result<PreparedStems> {
        if !RATES.contains(&self.rate) {
            return Err(Error::Rate(self.rate));
        }
        if !self.begins_at.is_finite() || self.begins_at < 0.0 {
            return Err(Error::begin(self.begins_at));
        }
        let n = self.frames();
        let duration = n as f64 / f64::from(self.rate);
        let factor = decimation_factor(self.rate);
        let (vocal, vocal_side, music, rate) = if factor <= 1 {
            (
                self.vocal.iter().take(n).copied().map(finite_or_zero).collect(),
                self.vocal_side.map(|s| {
                    s.iter().take(n).copied().map(finite_or_zero).collect()
                }),
                self.music.iter().take(n).copied().map(finite_or_zero).collect(),
                f64::from(self.rate),
            )
        } else {
            (
                decimate(self.vocal, n, factor),
                self.vocal_side.map(|s| decimate(s, n.min(s.len()), factor)),
                decimate(self.music, n, factor),
                f64::from(self.rate) / factor as f64,
            )
        };
        Ok(PreparedStems {
            vocal,
            vocal_side,
            music,
            rate,
            duration,
            begins_at: self.begins_at,
        })
    }
}

/// Sanitised, possibly decimated mono buffers (plus optional vocal side channel) ready for STFT
/// analysis.
#[derive(Debug, Clone)]
pub(crate) struct PreparedStems {
    pub vocal: Vec<f32>,
    pub vocal_side: Option<Vec<f32>>,
    pub music: Vec<f32>,
    pub rate: f64,
    pub duration: f64,
    pub begins_at: f64,
}

#[inline]
pub(crate) fn finite_or_zero(x: f32) -> f32 {
    if x.is_finite() {
        // Clamp absurdly large finite floats (e.g. 1e38 from property tests) so squared
        // energies do not overflow to infinity.
        x.clamp(-1.0e6, 1.0e6)
    } else {
        0.0
    }
}

fn decimation_factor(rate: u32) -> usize {
    if rate <= ANALYSIS_RATE_MAX {
        1
    } else {
        rate.div_ceil(ANALYSIS_RATE_MAX) as usize
    }
}

fn decimate(src: &[f32], len: usize, factor: usize) -> Vec<f32> {
    let out_len = len / factor;
    let mut out = Vec::with_capacity(out_len);
    let inv = 1.0 / factor as f32;
    for chunk in src[..out_len * factor].chunks_exact(factor) {
        let sum: f32 = chunk.iter().copied().map(finite_or_zero).sum();
        out.push(sum * inv);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimate_keeps_duration_and_sanitises() {
        let v = vec![1.0_f32, f32::NAN, f32::INFINITY, 1.0, 0.0, 0.0, 0.0, 0.0];
        let m = vec![0.5_f32; 8];
        let stems = TwoStems::new(&v, &m, 88_200);
        let prep = stems.prepare().unwrap();
        assert!((prep.rate - 44_100.0).abs() < 1e-6);
        assert_eq!(prep.vocal.len(), 4);
        assert!((prep.vocal[0] - 0.5).abs() < 1e-6);
        assert!((prep.vocal[1] - 0.5).abs() < 1e-6);
        assert_eq!(prep.vocal[2], 0.0);
        assert!((prep.duration - 8.0 / 88_200.0).abs() < 1e-9);
    }

    #[test]
    fn clean_words_merges_overlaps_and_drops_invalid() {
        let words = [
            WordTime { from: 2.0, to: 3.0 },
            WordTime { from: 2.5, to: 4.0 },
            WordTime { from: 5.0, to: 4.0 },
            WordTime { from: f64::NAN, to: 1.0 },
            WordTime { from: -1.0, to: 0.5 },
            WordTime { from: 9.0, to: 12.0 },
        ];
        let cleaned = clean_words(&words, 10.0);
        assert_eq!(cleaned, vec![
            WordTime { from: 0.0, to: 0.5 },
            WordTime { from: 2.0, to: 4.0 },
            WordTime { from: 9.0, to: 10.0 },
        ]);
    }

    #[test]
    fn clean_words_keeps_touching_words_separate() {
        let words = [
            WordTime { from: 1.0, to: 2.0 },
            WordTime { from: 2.0, to: 3.0 },
            WordTime { from: 3.0, to: 4.0 },
        ];
        assert_eq!(clean_words(&words, 10.0), words);
    }
}
