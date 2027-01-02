//! Small DSP toolbox shared by the analysis modules: STFT, biquads, statistics.
//!
//! Adapted from ClubCraft (`crates/analysis/src/dsp.rs`, <https://github.com/beneaze/ClubCraft>),
//! copyright (c) 2026 The ClubCraft contributors, licensed under MIT OR Apache-2.0.
//!
//! Changes from ClubCraft:
//! - Replaced `rayon` parallel iteration with deterministic sequential iteration.
//! - Replaced `realfft` with an internal radix-2 forward FFT so this crate adds no external
//!   dependencies to the workspace lock.
//! - Added non-finite and zero-length guards so arbitrary input never panics.
//! - Removed `MelBank` and `autocorr` (not used by `vocals` or `mashup`).

use core::f64::consts::{PI, TAU};

/// Minimal complex number matching the `norm()` / `norm_sqr()` surface used by ClubCraft.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    #[inline]
    pub fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    #[inline]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    #[inline]
    pub fn norm(self) -> f32 {
        self.norm_sqr().sqrt()
    }
}

/// Periodic Hann window (ClubCraft `hann`).
pub fn hann(n: usize) -> Vec<f32> {
    if n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()) as f32)
        .collect()
}

/// Number of centred STFT frames for `len` samples (frame `i` is centred on sample `i * hop`).
pub fn n_frames(len: usize, hop: usize) -> usize {
    if len == 0 || hop == 0 {
        0
    } else {
        len.div_ceil(hop)
    }
}

/// Internal radix-2 Cooley-Tukey forward FFT for power-of-two lengths.
struct Radix2Fft {
    len: usize,
    turns: Vec<(f32, f32)>,
    work: Vec<(f32, f32)>,
}

impl Radix2Fft {
    fn new(len: usize) -> Self {
        let len = len.max(2).next_power_of_two();
        let turns = (0..len / 2)
            .map(|i| {
                let (s, c) = (-PI * i as f64 / (len / 2) as f64).sin_cos();
                (c as f32, s as f32)
            })
            .collect();
        Self { len, turns, work: vec![(0.0, 0.0); len] }
    }

    fn forward(&mut self, inp: &[f32], out: &mut [Complex]) {
        let len = self.len;
        let bits = len.trailing_zeros();
        for (i, &x) in inp.iter().take(len).enumerate() {
            let idx = i.reverse_bits() >> (usize::BITS - bits);
            self.work[idx] = (x, 0.0);
        }
        for i in inp.len()..len {
            let idx = i.reverse_bits() >> (usize::BITS - bits);
            self.work[idx] = (0.0, 0.0);
        }
        let mut half = 1;
        while half < len {
            let step = len / 2 / half;
            for block in self.work.chunks_exact_mut(half * 2) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), &(cos, sin)) in low.iter_mut().zip(high).zip(self.turns.iter().step_by(step)) {
                    let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - turned.0, a.1 - turned.1);
                    *a = (a.0 + turned.0, a.1 + turned.1);
                }
            }
            half *= 2;
        }
        for (dst, &(re, im)) in out.iter_mut().zip(self.work.iter().take(len / 2 + 1)) {
            *dst = Complex::new(re, im);
        }
    }
}

/// Centred, Hann-windowed STFT evaluated sequentially. Frame `i` is centred on sample `i * hop`
/// (zero padded at the edges); `f(i, spectrum)` maps each spectrum (`n_fft/2 + 1` bins) to a
/// result. Spectra are scaled so that a full-scale sine has a peak magnitude of ~0.5.
///
/// `n_fft` is rounded up to a power of two (minimum 2).
pub fn stft_map<T, F>(x: &[f32], n_fft: usize, hop: usize, mut f: F) -> Vec<T>
where
    F: FnMut(usize, &[Complex]) -> T,
{
    let frames = n_frames(x.len(), hop);
    if frames == 0 {
        return Vec::new();
    }
    let n_fft = n_fft.max(2).next_power_of_two();
    let mut fft = Radix2Fft::new(n_fft);
    let win_raw = hann(n_fft);
    let win_sum: f32 = win_raw.iter().sum();
    let scale = if win_sum > 0.0 { 1.0 / win_sum } else { 0.0 };
    let win: Vec<f32> = win_raw.iter().map(|w| w * scale).collect();
    let half = (n_fft / 2) as isize;
    let mut inp = vec![0.0_f32; n_fft];
    let mut out = vec![Complex::default(); n_fft / 2 + 1];
    let mut results = Vec::with_capacity(frames);

    for i in 0..frames {
        let start = (i * hop) as isize - half;
        if start >= 0 && start as usize + n_fft <= x.len() {
            let s = start as usize;
            for ((o, &xv), &w) in inp.iter_mut().zip(&x[s..s + n_fft]).zip(&win) {
                *o = if xv.is_finite() { xv * w } else { 0.0 };
            }
        } else {
            for (j, o) in inp.iter_mut().enumerate() {
                let idx = start + j as isize;
                *o = if idx >= 0 && (idx as usize) < x.len() {
                    let xv = x[idx as usize];
                    if xv.is_finite() { xv * win[j] } else { 0.0 }
                } else {
                    0.0
                };
            }
        }
        fft.forward(&inp, &mut out);
        results.push(f(i, &out));
    }
    results
}

/// RBJ cookbook biquad (direct form I, f64 state for low-frequency precision).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn from(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Biquad {
        let a0 = if a0.abs() > 1e-12 && a0.is_finite() { a0 } else { 1.0 };
        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    pub fn lowpass(fc: f64, q: f64, sr: f64) -> Biquad {
        let sr = sr.max(1.0);
        let fc = fc.clamp(1.0, 0.49 * sr);
        let q = q.max(1e-3);
        let w = TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        Biquad::from(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + a,
            -2.0 * c,
            1.0 - a,
        )
    }

    pub fn highpass(fc: f64, q: f64, sr: f64) -> Biquad {
        let sr = sr.max(1.0);
        let fc = fc.clamp(1.0, 0.49 * sr);
        let q = q.max(1e-3);
        let w = TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        Biquad::from(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + a,
            -2.0 * c,
            1.0 - a,
        )
    }

    /// Raw coefficients `(b0, b1, b2, a1, a2)` with `a0 = 1`.
    pub fn raw(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Biquad {
        Biquad { b0, b1, b2, a1, a2, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let x = if x.is_finite() { x } else { 0.0 };
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = if y.is_finite() { y } else { 0.0 };
        self.y1
    }
}

/// 4th-order Linkwitz-Riley style filter (two cascaded Butterworth biquads).
pub fn lr4(x: &[f32], fc: f64, sr: f64, high: bool) -> Vec<f32> {
    let q = core::f64::consts::FRAC_1_SQRT_2;
    let mk = || {
        if high {
            Biquad::highpass(fc, q, sr)
        } else {
            Biquad::lowpass(fc, q, sr)
        }
    };
    let (mut a, mut b) = (mk(), mk());
    x.iter().map(|&v| b.tick(a.tick(f64::from(v))) as f32).collect()
}

/// Mono downmix of a stereo pair.
pub fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

/// Percentile (`0..=100`) of a slice (copies + sorts).
pub fn percentile(x: &[f32], p: f64) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    let mut v: Vec<f32> = x.iter().copied().filter(|v| v.is_finite()).collect();
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let idx = ((p.clamp(0.0, 100.0) / 100.0) * (v.len() - 1) as f64).round() as usize;
    v[idx.min(v.len() - 1)]
}

/// Arithmetic mean of a slice (0.0 if empty).
pub fn mean(x: &[f32]) -> f32 {
    if x.is_empty() {
        0.0
    } else {
        x.iter().sum::<f32>() / x.len() as f32
    }
}

/// Centred moving average with window `w` (samples).
pub fn moving_average(x: &[f32], w: usize) -> Vec<f32> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let h = w / 2;
    let mut pre = vec![0.0_f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + f64::from(x[i]);
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(h);
            let b = (i + h + 1).min(n);
            ((pre[b] - pre[a]) / (b - a).max(1) as f64) as f32
        })
        .collect()
}

/// Linear interpolation into `x` at fractional index `pos` (0 outside).
#[inline]
pub fn lerp_at(x: &[f32], pos: f64) -> f32 {
    if !pos.is_finite() || pos < 0.0 {
        return 0.0;
    }
    let i = pos.floor() as usize;
    if i + 1 >= x.len() {
        return if i < x.len() { x[i] } else { 0.0 };
    }
    let f = (pos - i as f64) as f32;
    x[i] * (1.0 - f) + x[i + 1] * f
}

/// Parabolic peak interpolation around index `i`; returns fractional offset in `-0.5..=0.5`.
pub fn parabolic(ym: f64, y0: f64, yp: f64) -> f64 {
    let d = ym - 2.0 * y0 + yp;
    if d.abs() < 1e-12 || !d.is_finite() {
        0.0
    } else {
        (0.5 * (ym - yp) / d).clamp(-0.5, 0.5)
    }
}

/// Median of a small buffer (destroys order).
pub fn median_inplace(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let m = v.len() / 2;
    let (_, x, _) = v.select_nth_unstable_by(m, |a, b| a.total_cmp(b));
    *x
}

/// Chooses a power-of-two FFT size for roughly `target_ms` at `rate` Hz, clamped to `[256, max_fft]`.
pub(crate) fn fft_size_for(rate: f64, target_ms: f64, max_fft: usize) -> usize {
    let want = (rate * target_ms / 1000.0).ceil().max(256.0) as usize;
    want.next_power_of_two().min(max_fft.max(256).next_power_of_two())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stft_peaks_at_sine_frequency() {
        let sr = 44_100.0;
        let n_fft = 2048;
        // Pick an exact bin frequency so Hann-window scalloping loss does not skew peak magnitude.
        let freq = 20.0 * sr / n_fft as f64;
        let n = 4096;
        let x: Vec<f32> = (0..n).map(|i| (TAU * freq * i as f64 / sr).sin() as f32).collect();
        let specs = stft_map(&x, n_fft, 512, |_, s| {
            s.iter()
                .enumerate()
                .max_by(|a, b| a.1.norm_sqr().total_cmp(&b.1.norm_sqr()))
                .map(|(k, v)| (k, v.norm()))
                .unwrap_or((0, 0.0))
        });
        let (peak_bin, peak_mag) = specs[4];
        let got_hz = peak_bin as f64 * sr / n_fft as f64;
        assert!((got_hz - freq).abs() < sr / n_fft as f64, "got {got_hz} Hz");
        assert!((peak_mag - 0.5).abs() < 0.05, "got mag {peak_mag}");
    }

    #[test]
    fn lr4_separates_bass_and_treble() {
        let sr = 44_100.0;
        let n = 4410;
        let low: Vec<f32> = (0..n).map(|i| (TAU * 80.0 * i as f64 / sr).sin() as f32).collect();
        let high: Vec<f32> = (0..n).map(|i| (TAU * 2000.0 * i as f64 / sr).sin() as f32).collect();
        let lp_low = lr4(&low, 260.0, sr, false);
        let lp_high = lr4(&high, 260.0, sr, false);
        let rms = |s: &[f32]| (s[1000..].iter().map(|v| v * v).sum::<f32>() / (s.len() - 1000) as f32).sqrt();
        assert!(rms(&lp_low) > 0.65);
        assert!(rms(&lp_high) < 0.05);
    }

    #[test]
    fn handles_empty_and_non_finite() {
        assert!(stft_map(&[], 2048, 512, |_, _| ()).is_empty());
        assert_eq!(n_frames(0, 512), 0);
        assert_eq!(n_frames(100, 0), 0);
        let out = stft_map(&[f32::NAN, f32::INFINITY, 0.0, -f32::INFINITY], 64, 16, |_, s| {
            s.iter().map(|c| c.norm_sqr()).sum::<f32>()
        });
        assert!(out.iter().all(|&v| v == 0.0));
    }
}
