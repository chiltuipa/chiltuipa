//! SC-Former Small four-part separator (vocals, bass, drums, other) behind [`Separator`].
//!
//! STFT and ISTFT match `ZFTurbo/Music-Source-Separation-Training` (`models/sc_former/sc_former.py`):
//! symmetric Hann window `0.5 * (1 - cos(2*pi*(i+1)/(nfft+1)))`, `nfft = 4096`, `hop = 1024`,
//! Nyquist bin dropped on input and zero-padded on output, and envelope-normalized overlap-add.
use crate::fft::{Complex, Fft, FFT_SIZE, HOP_SIZE};
use crate::sound::{resample_stereo, FourStems, MODEL_RATE};
use crate::{Cancel, Error, Result, Separated, Separator, Sound};
use core::f64::consts::PI;

/// Frequency bins fed into the SC-Former graph (`nfft / 2`, Nyquist dropped).
pub const SCFORMER_FREQ_BINS: usize = FFT_SIZE / 2;
/// Number of separated stems in SC-Former Small (`vocals`, `bass`, `drums`, `other`).
pub const SCFORMER_STEMS: usize = 4;
/// Default chunk size in stereo frames at 44.1 kHz (8 s, matching the model yaml).
pub const SCFORMER_DEFAULT_CHUNK: usize = 352_800;
/// Default overlap divisor (`step = chunk_size / num_overlap`, matching the model yaml).
pub const SCFORMER_DEFAULT_OVERLAP: usize = 2;
/// Left padding matching `SCFormer.stft` (`nfft - hop_size = 3072`).
const PAD_LEFT: usize = FFT_SIZE - HOP_SIZE;

/// Returns the even STFT frame count expected by SC-Former for a chunk of `chunk_samples` frames.
pub fn scformer_frame_count(chunk_samples: usize) -> usize {
    let frames = chunk_samples.div_ceil(HOP_SIZE) + FFT_SIZE / HOP_SIZE - 1;
    frames + (frames % 2)
}

/// Symmetric Hann window matching `sc_former.py`:
/// `0.5 * (1 - cos(2 * pi * (i + 1) / (nfft + 1)))`.
fn symmetric_hann() -> Vec<f32> {
    let n = FFT_SIZE;
    (0..n)
        .map(|i| (0.5 * (1.0 - (2.0 * PI * (i as f64 + 1.0) / (n as f64 + 1.0)).cos())) as f32)
        .collect()
}

/// Backend executing the exported STFT-free SC-Former ONNX graph.
///
/// Input: `spec` float32 `[1, 4, 2048, frames]` ordered `[L_re, L_im, R_re, R_im]`.
/// Output: `masks` float32 `[1, 4, 4, 2048, frames]` ordered `[vocals, bass, drums, other]`.
pub trait ScFormerRunner {
    fn name(&self) -> &str;
    fn run_spec(&self, spec: &[f32], frames: usize) -> Result<Vec<f32>>;
}

/// SC-Former four-part separator wrapping any [`ScFormerRunner`].
pub struct ScFormer<R> {
    runner: R,
    fft: Fft,
    window: Vec<f32>,
    chunk_samples: usize,
    num_overlap: usize,
    step_samples: Option<usize>,
    fade_samples: Option<usize>,
    border_pad: bool,
    hann_fade: bool,
}

impl<R: ScFormerRunner> ScFormer<R> {
    /// Creates a separator using the given runner and fixed chunk length in 44.1 kHz frames.
    pub fn from_runner(runner: R, chunk_samples: usize) -> Self {
        Self {
            runner,
            fft: Fft::new(),
            window: symmetric_hann(),
            chunk_samples: chunk_samples.max(HOP_SIZE),
            num_overlap: SCFORMER_DEFAULT_OVERLAP,
            step_samples: None,
            fade_samples: None,
            border_pad: true,
            hann_fade: false,
        }
    }

    /// Sets the chunk overlap divisor (e.g. 2 = 50% overlap, 4 = 75% overlap).
    pub fn with_num_overlap(mut self, num_overlap: usize) -> Self {
        self.num_overlap = num_overlap.max(1);
        self.step_samples = None;
        self
    }

    /// Sets an explicit step size in 44.1 kHz frames (allowing fractional overlap such as 1.33 or 1.15).
    pub fn with_step_samples(mut self, step_samples: usize) -> Self {
        self.step_samples = Some(step_samples.clamp(1, self.chunk_samples));
        self
    }

    /// Sets an explicit cross-fade length in 44.1 kHz frames at each chunk edge.
    pub fn with_fade_samples(mut self, fade_samples: usize) -> Self {
        self.fade_samples = Some(fade_samples.min(self.chunk_samples / 2));
        self
    }

    /// Enables or disables reflect-padding both ends by `chunk_samples - step`.
    pub fn with_border_pad(mut self, border_pad: bool) -> Self {
        self.border_pad = border_pad;
        self
    }

    /// Uses a raised-cosine (Hann half-period) cross-fade curve instead of a linear ramp.
    pub fn with_hann_fade(mut self, hann_fade: bool) -> Self {
        self.hann_fade = hann_fade;
        self
    }

    /// Returns the STFT frame count expected for this separator's chunk size.
    pub fn chunk_frames(&self) -> usize {
        scformer_frame_count(self.chunk_samples)
    }

    /// Runs the underlying graph directly on a `[1, 4, 2048, T]` spectrogram (for parity tests).
    #[doc(hidden)]
    pub fn run_masks(&self, spec: &[f32]) -> Result<Vec<f32>> {
        let frames = self.chunk_frames();
        let expected = 4 * SCFORMER_FREQ_BINS * frames;
        if spec.len() != expected {
            return Err(Error::BrokenModel);
        }
        self.runner.run_spec(spec, frames)
    }

    /// Separates stereo input into four interleaved stems (`vocals`, `bass`, `drums`, `other`).
    pub fn separate_four(&self, sound: Sound<'_>, cancel: &Cancel) -> Result<FourStems> {
        let in_frames = sound.validate()?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if in_frames == 0 {
            return Ok(FourStems {
                vocals: Vec::new(),
                bass: Vec::new(),
                drums: Vec::new(),
                other: Vec::new(),
                channels: 2,
                rate: sound.rate,
            });
        }

        let cleaned_owned;
        let cleaned: &[f32] = if sound.samples.iter().all(|s| s.is_finite()) {
            sound.samples
        } else {
            cleaned_owned = sound.cleaned();
            &cleaned_owned
        };
        let resampled;
        let at_44k: &[f32] = if sound.rate == MODEL_RATE {
            cleaned
        } else {
            resampled = resample_stereo(cleaned, sound.rate, MODEL_RATE, None);
            &resampled
        };
        let stems_44k = self.demix_44k(at_44k, cancel)?;

        if sound.rate == MODEL_RATE {
            let [vocals, bass, drums, other] = stems_44k;
            return Ok(FourStems { vocals, bass, drums, other, channels: 2, rate: sound.rate });
        }
        let resample_one = |s: &[f32]| resample_stereo(s, MODEL_RATE, sound.rate, Some(in_frames));
        Ok(FourStems {
            vocals: resample_one(&stems_44k[0]),
            bass: resample_one(&stems_44k[1]),
            drums: resample_one(&stems_44k[2]),
            other: resample_one(&stems_44k[3]),
            channels: 2,
            rate: sound.rate,
        })
    }

    fn demix_44k(&self, input: &[f32], cancel: &Cancel) -> Result<[Vec<f32>; SCFORMER_STEMS]> {
        let length_init = input.len() / 2;
        let chunk_size = self.chunk_samples;
        let step = self.step_samples.unwrap_or_else(|| (chunk_size / self.num_overlap).max(1));
        let border = if self.border_pad { chunk_size - step } else { 0 };
        let overlap_len = chunk_size - step;
        let fade_size = self.fade_samples.unwrap_or_else(|| {
            if overlap_len > 0 { (chunk_size / 10).min(overlap_len) } else { chunk_size / 10 }
        });

        let use_border = self.border_pad && length_init > 2 * border && border > 0;
        let pad_off = if use_border { border } else { 0 };
        let total = length_init + 2 * pad_off;
        let base_win = if use_border { make_window_curve(chunk_size, fade_size, self.hann_fade) } else { Vec::new() };
        let frames = scformer_frame_count(chunk_size);
        let envelope = build_envelope(&self.window, frames);
        let inv_env: Vec<f32> = envelope.iter().map(|&e| if e > 0.0 { 1.0 / e } else { 0.0 }).collect();
        let istft_total = (frames - 1) * HOP_SIZE + FFT_SIZE;

        // Accumulate directly into output-sized buffers (saves padded + second output copy).
        // When border padding is off, chunks blend directly with unit-sum crossfades so no
        // per-sample normalization counter buffer is allocated.
        let mut acc: [Vec<f32>; SCFORMER_STEMS] = core::array::from_fn(|_| vec![0.0f32; length_init * 2]);
        let mut counter = if use_border { Some(vec![0.0f32; length_init]) } else { None };
        let mut spec = vec![0.0f32; 4 * SCFORMER_FREQ_BINS * frames];
        let mut chunk_buf = vec![0.0f32; chunk_size * 2];
        let mut istft_acc = vec![0.0f32; istft_total];
        let mut covered_end = 0usize;

        let mut pos = 0usize;
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if !use_border && total > chunk_size && pos + chunk_size >= total {
                pos = total - chunk_size;
            }
            let seg_len = (total - pos).min(chunk_size);
            fill_chunk_reflected(input, length_init, pos, pad_off, seg_len, chunk_size, &mut chunk_buf);

            let first = pos == 0;
            let last = if use_border { pos + step >= total } else { pos + chunk_size >= total };
            let i_start = pad_off.saturating_sub(pos);
            let i_end = seg_len.min((pad_off + length_init).saturating_sub(pos));

            // Skip silent chunks (peak <= -120 dBFS) without invoking the neural graph.
            let is_silent = chunk_buf.iter().all(|&s| s.abs() < 1e-6);
            if is_silent {
                if i_start < i_end {
                    let out_base = pos + i_start - pad_off;
                    if let Some(cnt) = counter.as_mut() {
                        for (k, i) in (i_start..i_end).enumerate() {
                            cnt[out_base + k] += chunk_weight(&base_win, i, fade_size, first, last);
                        }
                    } else {
                        let out_end = out_base + (i_end - i_start);
                        if !first && out_base < covered_end {
                            let ov_len = covered_end - out_base;
                            let f_len = fade_size.min(ov_len);
                            let f_off = (ov_len - f_len) / 2;
                            for k in 0..ov_len {
                                let t = fade_ramp(k, f_off, f_len, self.hann_fade);
                                let old_w = 1.0 - t;
                                for stem_acc in &mut acc {
                                    let idx = (out_base + k) * 2;
                                    stem_acc[idx] *= old_w;
                                    stem_acc[idx + 1] *= old_w;
                                }
                            }
                        }
                        covered_end = covered_end.max(out_end);
                    }
                }
                if last || pos + step >= total {
                    break;
                }
                pos += step;
                continue;
            }

            self.stft_chunk(&chunk_buf, frames, &mut spec);
            let masks = self.runner.run_spec(&spec, frames)?;
            let expected_masks = SCFORMER_STEMS * 4 * SCFORMER_FREQ_BINS * frames;
            if masks.len() != expected_masks {
                return Err(Error::BrokenModel);
            }

            if i_start < i_end {
                let out_base = pos + i_start - pad_off;
                let out_end = out_base + (i_end - i_start);
                let direct_ov = if counter.is_none() && !first && out_base < covered_end {
                    let ov_len = covered_end - out_base;
                    let f_len = fade_size.min(ov_len);
                    Some((ov_len, (ov_len - f_len) / 2, f_len))
                } else if counter.is_none() {
                    Some((0, 0, 0))
                } else {
                    None
                };
                let stem_stride = 4 * SCFORMER_FREQ_BINS * frames;
                for stem in 0..SCFORMER_STEMS {
                    let stem_mask = &masks[stem * stem_stride..(stem + 1) * stem_stride];
                    self.istft_masked_into(
                        &spec,
                        stem_mask,
                        frames,
                        &inv_env,
                        &base_win,
                        fade_size,
                        first,
                        last,
                        i_start,
                        i_end,
                        out_base,
                        direct_ov,
                        self.hann_fade,
                        &mut istft_acc,
                        &mut acc[stem],
                    );
                }
                if let Some(cnt) = counter.as_mut() {
                    for (k, i) in (i_start..i_end).enumerate() {
                        cnt[out_base + k] += chunk_weight(&base_win, i, fade_size, first, last);
                    }
                } else {
                    covered_end = covered_end.max(out_end);
                }
            }
            if last || pos + step >= total {
                break;
            }
            pos += step;
        }

        if let Some(cnt) = counter {
            for (i, &c) in cnt.iter().enumerate() {
                let inv = if c > 0.0 { 1.0 / c } else { 0.0 };
                for stem_acc in &mut acc {
                    let l = stem_acc[i * 2] * inv;
                    let r = stem_acc[i * 2 + 1] * inv;
                    stem_acc[i * 2] = if l.is_finite() { l } else { 0.0 };
                    stem_acc[i * 2 + 1] = if r.is_finite() { r } else { 0.0 };
                }
            }
        } else {
            for stem in &mut acc {
                for v in stem.iter_mut() {
                    if !v.is_finite() {
                        *v = 0.0;
                    }
                }
            }
        }
        Ok(acc)
    }

    fn stft_chunk(&self, chunk: &[f32], frames: usize, out_spec: &mut [f32]) {
        let len = chunk.len() / 2;
        let stride_c = SCFORMER_FREQ_BINS * frames;
        let mut buf = [Complex::default(); FFT_SIZE];
        for ch in 0..2usize {
            let re_off = (ch * 2) * stride_c;
            let im_off = (ch * 2 + 1) * stride_c;
            let mut t = 0usize;
            while t < frames {
                let has_pair = t + 1 < frames;
                let s0 = t * HOP_SIZE;
                let s1 = (t + 1) * HOP_SIZE;
                for (i, slot) in buf.iter_mut().enumerate() {
                    let w = self.window[i];
                    let i0 = (s0 + i) as isize - PAD_LEFT as isize;
                    let x0 = if i0 >= 0 && (i0 as usize) < len { chunk[(i0 as usize) * 2 + ch] } else { 0.0 };
                    let x1 = if has_pair {
                        let i1 = (s1 + i) as isize - PAD_LEFT as isize;
                        if i1 >= 0 && (i1 as usize) < len { chunk[(i1 as usize) * 2 + ch] } else { 0.0 }
                    } else {
                        0.0
                    };
                    *slot = Complex { re: x0 * w, im: x1 * w };
                }
                self.fft.transform(&mut buf, false);
                out_spec[re_off + t] = buf[0].re;
                out_spec[im_off + t] = 0.0;
                if has_pair {
                    out_spec[re_off + t + 1] = buf[0].im;
                    out_spec[im_off + t + 1] = 0.0;
                    for f in 1..SCFORMER_FREQ_BINS {
                        let a = buf[f];
                        let b = buf[FFT_SIZE - f];
                        let idx = f * frames + t;
                        out_spec[re_off + idx] = 0.5 * (a.re + b.re);
                        out_spec[im_off + idx] = 0.5 * (a.im - b.im);
                        out_spec[re_off + idx + 1] = 0.5 * (a.im + b.im);
                        out_spec[im_off + idx + 1] = 0.5 * (b.re - a.re);
                    }
                } else {
                    for (f, c) in buf.iter().enumerate().take(SCFORMER_FREQ_BINS).skip(1) {
                        let idx = f * frames + t;
                        out_spec[re_off + idx] = c.re;
                        out_spec[im_off + idx] = c.im;
                    }
                }
                t += 2;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn istft_masked_into(
        &self,
        spec: &[f32],
        mask: &[f32],
        frames: usize,
        inv_env: &[f32],
        base_win: &[f32],
        fade_size: usize,
        first: bool,
        last: bool,
        i_start: usize,
        i_end: usize,
        out_base: usize,
        direct_ov: Option<(usize, usize, usize)>,
        hann_fade: bool,
        acc: &mut [f32],
        dst: &mut [f32],
    ) {
        let stride_c = SCFORMER_FREQ_BINS * frames;
        let mut buf = [Complex::default(); FFT_SIZE];

        for ch in 0..2usize {
            acc.fill(0.0);
            let re_off = (ch * 2) * stride_c;
            let im_off = (ch * 2 + 1) * stride_c;
            let mut t = 0usize;
            while t < frames {
                let has_pair = t + 1 < frames;
                let x0_dc = spec[re_off + t] * mask[re_off + t] - spec[im_off + t] * mask[im_off + t];
                let x1_dc = if has_pair {
                    spec[re_off + t + 1] * mask[re_off + t + 1] - spec[im_off + t + 1] * mask[im_off + t + 1]
                } else {
                    0.0
                };
                buf[0] = Complex { re: x0_dc, im: x1_dc };
                buf[SCFORMER_FREQ_BINS] = Complex::default();
                if has_pair {
                    for f in 1..SCFORMER_FREQ_BINS {
                        let i0 = f * frames + t;
                        let i1 = i0 + 1;
                        let x0_re = spec[re_off + i0] * mask[re_off + i0] - spec[im_off + i0] * mask[im_off + i0];
                        let x0_im = spec[re_off + i0] * mask[im_off + i0] + spec[im_off + i0] * mask[re_off + i0];
                        let x1_re = spec[re_off + i1] * mask[re_off + i1] - spec[im_off + i1] * mask[im_off + i1];
                        let x1_im = spec[re_off + i1] * mask[im_off + i1] + spec[im_off + i1] * mask[re_off + i1];
                        buf[f] = Complex { re: x0_re - x1_im, im: x0_im + x1_re };
                        buf[FFT_SIZE - f] = Complex { re: x0_re + x1_im, im: x1_re - x0_im };
                    }
                } else {
                    for f in 1..SCFORMER_FREQ_BINS {
                        let i0 = f * frames + t;
                        let re = spec[re_off + i0] * mask[re_off + i0] - spec[im_off + i0] * mask[im_off + i0];
                        let im = spec[re_off + i0] * mask[im_off + i0] + spec[im_off + i0] * mask[re_off + i0];
                        buf[f] = Complex { re, im };
                        buf[FFT_SIZE - f] = Complex { re, im: -im };
                    }
                }
                self.fft.transform(&mut buf, true);
                let base0 = t * HOP_SIZE;
                for i in 0..FFT_SIZE {
                    acc[base0 + i] += buf[i].re * self.window[i];
                }
                if has_pair {
                    let base1 = base0 + HOP_SIZE;
                    for i in 0..FFT_SIZE {
                        acc[base1 + i] += buf[i].im * self.window[i];
                    }
                }
                t += 2;
            }
            if let Some((ov_len, f_off, f_len)) = direct_ov {
                for (k, i) in (i_start..i_end).enumerate() {
                    let s = acc[PAD_LEFT + i] * inv_env[PAD_LEFT + i];
                    let idx = (out_base + k) * 2 + ch;
                    if k < ov_len {
                        let t = fade_ramp(k, f_off, f_len, hann_fade);
                        dst[idx] = dst[idx] * (1.0 - t) + s * t;
                    } else {
                        dst[idx] = s;
                    }
                }
            } else {
                for (k, i) in (i_start..i_end).enumerate() {
                    let ie = inv_env[PAD_LEFT + i];
                    if ie > 0.0 {
                        let w = chunk_weight(base_win, i, fade_size, first, last);
                        dst[(out_base + k) * 2 + ch] += acc[PAD_LEFT + i] * ie * w;
                    }
                }
            }
        }
    }
}

impl<R: ScFormerRunner> Separator for ScFormer<R> {
    fn name(&self) -> &str {
        self.runner.name()
    }

    fn separate(&self, sound: Sound<'_>, cancel: &Cancel) -> Result<Separated> {
        let in_frames = sound.validate()?;
        if in_frames == 0 {
            return Ok(Separated { voice: Vec::new(), music: Vec::new(), channels: 2, rate: sound.rate });
        }
        let cleaned = sound.cleaned();
        let four = self.separate_four(sound, cancel)?;
        Ok(four.into_separated(&cleaned))
    }
}

fn reflect_index(idx: isize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let period = (2 * (len - 1)) as isize;
    let m = idx.rem_euclid(period);
    if m < len as isize { m as usize } else { (period - m) as usize }
}

fn fill_chunk_reflected(input: &[f32], input_len: usize, pos: usize, pad_off: usize, seg_len: usize, chunk_size: usize, dst: &mut [f32]) {
    if pad_off == 0 {
        let src = &input[pos * 2..(pos + seg_len) * 2];
        dst[..seg_len * 2].copy_from_slice(src);
    } else {
        for i in 0..seg_len {
            let idx = reflect_index((pos + i) as isize - pad_off as isize, input_len);
            dst[i * 2] = input[idx * 2];
            dst[i * 2 + 1] = input[idx * 2 + 1];
        }
    }
    if seg_len >= chunk_size {
        return;
    }
    if seg_len > chunk_size / 2 {
        for i in seg_len..chunk_size {
            let idx = reflect_index(i as isize, seg_len);
            dst[i * 2] = dst[idx * 2];
            dst[i * 2 + 1] = dst[idx * 2 + 1];
        }
    } else {
        dst[seg_len * 2..].fill(0.0);
    }
}

fn make_window_curve(size: usize, fade: usize, hann_fade: bool) -> Vec<f32> {
    let mut w = vec![1.0f32; size];
    if fade == 0 || fade * 2 > size {
        return w;
    }
    let denom = fade.saturating_sub(1).max(1) as f64;
    for i in 0..fade {
        let t = i as f64 / denom;
        let v = if hann_fade { (0.5 * (1.0 - (PI * t).cos())) as f32 } else { t as f32 };
        w[i] = v;
        w[size - 1 - i] = v;
    }
    w
}

#[inline]
fn fade_ramp(k: usize, f_off: usize, f_len: usize, hann_fade: bool) -> f32 {
    if k < f_off {
        return 0.0;
    }
    let j = k - f_off;
    if j >= f_len {
        return 1.0;
    }
    let t = j as f64 / f_len.saturating_sub(1).max(1) as f64;
    if hann_fade { (0.5 * (1.0 - (PI * t).cos())) as f32 } else { t as f32 }
}

#[inline]
fn chunk_weight(base_win: &[f32], i: usize, fade: usize, first: bool, last: bool) -> f32 {
    if (first && i < fade) || (last && i + fade >= base_win.len()) {
        1.0
    } else {
        base_win[i]
    }
}

fn build_envelope(window: &[f32], frames: usize) -> Vec<f32> {
    let total = (frames - 1) * HOP_SIZE + FFT_SIZE;
    let mut env = vec![0.0f32; total];
    for t in 0..frames {
        let base = t * HOP_SIZE;
        for i in 0..FFT_SIZE {
            env[base + i] += window[i] * window[i];
        }
    }
    env
}

/// Pure-Rust `rten` backend for SC-Former Small.
#[cfg(feature = "scformer-rten")]
pub struct RtenRunner {
    model: rten::Model,
    pool: std::sync::Arc<rten::ThreadPool>,
    in_id: rten::NodeId,
    out_id: rten::NodeId,
}

#[cfg(feature = "scformer-rten")]
impl RtenRunner {
    /// Loads a float32 ONNX SC-Former model from disk and configures CPU thread count.
    pub fn load_file(path: impl AsRef<std::path::Path>, threads: usize) -> Result<Self> {
        Self::load_file_opts(path, threads, false)
    }

    /// Loads a float32 ONNX SC-Former model with optional weight prepacking.
    pub fn load_file_opts(path: impl AsRef<std::path::Path>, threads: usize, prepack: bool) -> Result<Self> {
        let mut opts = rten::ModelOptions::with_all_ops();
        opts.prepack_weights(prepack);
        let model = opts.load_file(path).map_err(|_| Error::Runner)?;
        Self::from_model(model, threads)
    }

    /// Loads a float32 ONNX SC-Former model from memory bytes.
    pub fn load_bytes(bytes: Vec<u8>, threads: usize) -> Result<Self> {
        let model = rten::Model::load(bytes).map_err(|_| Error::Runner)?;
        Self::from_model(model, threads)
    }

    fn from_model(model: rten::Model, threads: usize) -> Result<Self> {
        let in_id = model.node_id("spec").map_err(|_| Error::BrokenModel)?;
        let out_id = model.node_id("masks").map_err(|_| Error::BrokenModel)?;
        let pool = std::sync::Arc::new(rten::ThreadPool::with_num_threads(threads.clamp(1, 16)));
        Ok(Self { model, pool, in_id, out_id })
    }
}

#[cfg(feature = "scformer-rten")]
impl ScFormerRunner for RtenRunner {
    fn name(&self) -> &str {
        "scformer-4stem-rten"
    }

    fn run_spec(&self, spec: &[f32], frames: usize) -> Result<Vec<f32>> {
        let input = rten::ValueView::from_shape([1, 4, SCFORMER_FREQ_BINS, frames], spec)
            .map_err(|_| Error::BrokenModel)?;
        let opts = rten::RunOptions::default().with_thread_pool(Some(self.pool.clone()));
        let [out] = self
            .model
            .run_n(vec![(self.in_id, input.into())], [self.out_id], Some(opts))
            .map_err(|_| Error::Runner)?;
        let (_shape, data) = out.into_shape_vec::<f32, 5>().map_err(|_| Error::BrokenModel)?;
        Ok(data)
    }
}

/// ONNX Runtime dynamic-loader backend for SC-Former Small.
#[cfg(feature = "scformer-ort")]
pub struct OrtRunner {
    _env: ort::environment::Environment,
    session: std::sync::Mutex<ort::session::Session>,
}

#[cfg(feature = "scformer-ort")]
impl OrtRunner {
    /// Initializes the dynamic ONNX Runtime library from `dylib_path` and loads the ONNX model.
    pub fn load_file(
        dylib_path: impl AsRef<std::path::Path>,
        model_path: impl AsRef<std::path::Path>,
        threads: usize,
    ) -> Result<Self> {
        let env = ort::init_from(dylib_path).map_err(|_| Error::Runner)?.build().map_err(|_| Error::Runner)?;
        let mut builder = ort::session::Session::builder(&env).map_err(|_| Error::Runner)?;
        builder = builder.with_intra_threads(threads.clamp(1, 16)).map_err(|_| Error::Runner)?;
        let session = builder.commit_from_file(model_path).map_err(|_| Error::Runner)?;
        Ok(Self { _env: env, session: std::sync::Mutex::new(session) })
    }
}

#[cfg(feature = "scformer-ort")]
impl ScFormerRunner for OrtRunner {
    fn name(&self) -> &str {
        "scformer-4stem-ort"
    }

    fn run_spec(&self, spec: &[f32], frames: usize) -> Result<Vec<f32>> {
        let input = ort::value::TensorRef::from_array_view(([1usize, 4, SCFORMER_FREQ_BINS, frames], spec))
            .map_err(|_| Error::BrokenModel)?;
        let mut guard = self.session.lock().map_err(|_| Error::Runner)?;
        let outputs = guard.run(ort::inputs!["spec" => input]).map_err(|_| Error::Runner)?;
        let val = outputs.get("masks").ok_or(Error::BrokenModel)?;
        let (_shape, slice) = val.try_extract_tensor::<f32>().map_err(|_| Error::BrokenModel)?;
        Ok(slice.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct IdentityRunner;

    impl ScFormerRunner for IdentityRunner {
        fn name(&self) -> &str {
            "identity-test"
        }

        fn run_spec(&self, _spec: &[f32], frames: usize) -> Result<Vec<f32>> {
            let stride = SCFORMER_FREQ_BINS * frames;
            let mut masks = vec![0.0f32; SCFORMER_STEMS * 4 * stride];
            // Put real mask = 1.0 (imag = 0.0) on stem 0 (vocals) for both channels.
            for stem in 0..SCFORMER_STEMS {
                let gain = if stem == 0 { 1.0 } else { 0.0 };
                let base = stem * 4 * stride;
                masks[base..base + stride].fill(gain);
                masks[base + 2 * stride..base + 3 * stride].fill(gain);
            }
            Ok(masks)
        }
    }

    #[test]
    fn frame_counts_match_msst() {
        assert_eq!(scformer_frame_count(352_800), 348);
        assert_eq!(scformer_frame_count(176_400), 176);
        assert_eq!(scformer_frame_count(88_200), 90);
    }

    #[test]
    fn stft_istft_round_trip_identity_mask() {
        let len = 88_200;
        let samples: Vec<f32> = (0..len * 2)
            .map(|i| {
                let t = (i / 2) as f32 / 44_100.0;
                let f = if i % 2 == 0 { 440.0 } else { 660.0 };
                0.25 * (2.0 * core::f32::consts::PI * f * t).sin()
            })
            .collect();
        let sep = ScFormer::from_runner(IdentityRunner, 88_200);
        let four = sep
            .separate_four(Sound { samples: &samples, channels: 2, rate: 44_100 }, &Cancel::new())
            .expect("separate_four");
        assert_eq!(four.vocals.len(), samples.len());
        let max_err = four
            .vocals
            .iter()
            .zip(&samples)
            .map(|(&a, &b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1e-4, "round-trip max_err={max_err}");
        let bass_max = four.bass.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert_eq!(bass_max, 0.0);
    }

    #[test]
    fn separate_four_respects_cancel() {
        let sep = ScFormer::from_runner(IdentityRunner, 88_200);
        let cancel = Cancel::new();
        cancel.cancel();
        let res = sep.separate_four(Sound { samples: &[0.0, 0.0], channels: 2, rate: 44_100 }, &cancel);
        assert_eq!(res, Err(Error::Cancelled));
    }

    #[test]
    fn no_border_pad_direct_crossfade_round_trip() {
        let len = 180_000;
        let samples: Vec<f32> = (0..len * 2)
            .map(|i| {
                let t = (i / 2) as f32 / 44_100.0;
                let f = if i % 2 == 0 { 440.0 } else { 660.0 };
                0.25 * (2.0 * core::f32::consts::PI * f * t).sin()
            })
            .collect();
        for hann in [false, true] {
            let sep = ScFormer::from_runner(IdentityRunner, 88_200)
                .with_step_samples(70_000)
                .with_fade_samples(8_192)
                .with_border_pad(false)
                .with_hann_fade(hann);
            let four = sep
                .separate_four(Sound { samples: &samples, channels: 2, rate: 44_100 }, &Cancel::new())
                .expect("separate_four");
            assert_eq!(four.vocals.len(), samples.len());
            let max_err = four
                .vocals
                .iter()
                .zip(&samples)
                .map(|(&a, &b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(max_err < 1e-4, "hann={hann} max_err={max_err}");
        }
    }

    #[test]
    fn silent_chunk_skips_runner() {
        struct PanicRunner;
        impl ScFormerRunner for PanicRunner {
            fn name(&self) -> &str { "panic-runner" }
            fn run_spec(&self, _spec: &[f32], _frames: usize) -> Result<Vec<f32>> {
                Err(Error::BrokenModel)
            }
        }
        let samples = vec![0.0f32; 88_200 * 2];
        let sep = ScFormer::from_runner(PanicRunner, 88_200).with_border_pad(false);
        let four = sep
            .separate_four(Sound { samples: &samples, channels: 2, rate: 44_100 }, &Cancel::new())
            .expect("silent chunk should skip runner");
        assert!(four.vocals.iter().all(|&v| v == 0.0));
    }
}
