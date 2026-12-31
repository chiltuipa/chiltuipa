//! Radix-2 Cooley-Tukey FFT, periodic Hann window, STFT and overlap-add ISTFT matching Spleeter's TensorFlow graph.
use core::f64::consts::PI;

pub(crate) const FFT_SIZE: usize = 4096;
pub(crate) const HOP_SIZE: usize = 1024;
pub(crate) const FREQ_BINS_FULL: usize = FFT_SIZE / 2 + 1;
/// Inverse-STFT scaling factor for a periodic Hann window at hop = N/4: `1 / sum(w^2) = 2 / 3`.
/// Matches `mul_2/y` in Spleeter's `model.meta`.
const INV_WIN_NORM: f32 = 2.0 / 3.0;

#[derive(Clone, Copy, Default)]
pub(crate) struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    #[inline]
    pub(crate) fn mag(self) -> f32 {
        (self.re * self.re + self.im * self.im).sqrt()
    }
}

pub(crate) struct Fft {
    bit_rev: Vec<u16>,
    twiddles: Vec<Complex>,
    window: Vec<f32>,
}

impl Fft {
    pub(crate) fn new() -> Self {
        let n = FFT_SIZE;
        let bits = n.trailing_zeros();
        let bit_rev = (0..n).map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16).collect();
        let twiddles = (0..n / 2)
            .map(|k| {
                let angle = -2.0 * PI * k as f64 / n as f64;
                Complex { re: angle.cos() as f32, im: angle.sin() as f32 }
            })
            .collect();
        // Periodic Hann window matching `tf.signal.hann_window(4096, periodic=True)`.
        let window = (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32).collect();
        Self { bit_rev, twiddles, window }
    }

    pub(crate) fn transform(&self, buf: &mut [Complex], inverse: bool) {
        let n = FFT_SIZE;
        for (i, &rev) in self.bit_rev.iter().enumerate() {
            let j = usize::from(rev);
            if i < j {
                buf.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let tw = self.twiddles[k * step];
                    let (wr, wi) = if inverse { (tw.re, -tw.im) } else { (tw.re, tw.im) };
                    let a = buf[start + k];
                    let b = buf[start + k + half];
                    let tr = wr * b.re - wi * b.im;
                    let ti = wr * b.im + wi * b.re;
                    buf[start + k] = Complex { re: a.re + tr, im: a.im + ti };
                    buf[start + k + half] = Complex { re: a.re - tr, im: a.im - ti };
                }
            }
            len <<= 1;
        }
        if inverse {
            let scale = 1.0 / n as f32;
            for c in buf.iter_mut() {
                c.re *= scale;
                c.im *= scale;
            }
        }
    }

    /// Computes forward STFT for a single channel.
    ///
    /// Pads `input` with `FFT_SIZE - HOP_SIZE` zeros on the end (matching Spleeter's `stft` framing,
    /// where frame `t` starts at `t * HOP_SIZE`). Wait: to ensure exact edge reconstruction with
    /// `mask = 1`, `pad_left` zeros are placed before sample 0 and normalized in `istft`.
    pub(crate) fn stft_channel(&self, samples: &[f32], stride: usize, offset: usize, pad_left: usize, frames: usize, out: &mut [Complex]) {
        let mut buf = [Complex::default(); FFT_SIZE];
        let in_len = samples.len() / stride;
        for f in 0..frames {
            let base = f * HOP_SIZE;
            for (i, slot) in buf.iter_mut().enumerate() {
                let sidx = (base + i) as isize - pad_left as isize;
                let x = if sidx >= 0 && (sidx as usize) < in_len {
                    samples[(sidx as usize) * stride + offset]
                } else {
                    0.0
                };
                *slot = Complex { re: x * self.window[i], im: 0.0 };
            }
            self.transform(&mut buf, false);
            let dst = &mut out[f * FREQ_BINS_FULL..(f + 1) * FREQ_BINS_FULL];
            dst.copy_from_slice(&buf[..FREQ_BINS_FULL]);
        }
    }

    /// Computes inverse STFT for a single channel with exact window-squared normalization.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn istft_channel(&self, spec: &[Complex], frames: usize, pad_left: usize, out_len: usize, out: &mut [f32], stride: usize, offset: usize) {
        let mut buf = [Complex::default(); FFT_SIZE];
        let mut acc = vec![0.0f32; frames * HOP_SIZE + FFT_SIZE];
        for f in 0..frames {
            let src = &spec[f * FREQ_BINS_FULL..(f + 1) * FREQ_BINS_FULL];
            buf[..FREQ_BINS_FULL].copy_from_slice(src);
            buf[0].im = 0.0;
            buf[FFT_SIZE / 2].im = 0.0;
            for k in 1..FFT_SIZE / 2 {
                let c = src[k];
                buf[FFT_SIZE - k] = Complex { re: c.re, im: -c.im };
            }
            self.transform(&mut buf, true);
            let base = f * HOP_SIZE;
            for i in 0..FFT_SIZE {
                acc[base + i] += buf[i].re * self.window[i] * INV_WIN_NORM;
            }
        }
        for n in 0..out_len {
            let idx = n + pad_left;
            let v = if idx < acc.len() { acc[idx] } else { 0.0 };
            out[n * stride + offset] = v;
        }
    }
}
