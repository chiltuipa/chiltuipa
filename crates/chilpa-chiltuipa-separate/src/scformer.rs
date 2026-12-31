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
        }
    }

    /// Sets the chunk overlap divisor (e.g. 2 = 50% overlap, 4 = 75% overlap).
    pub fn with_num_overlap(mut self, num_overlap: usize) -> Self {
        self.num_overlap = num_overlap.max(1);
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

        let cleaned = sound.cleaned();
        let at_44k = resample_stereo(&cleaned, sound.rate, MODEL_RATE, None);
        let stems_44k = self.demix_44k(&at_44k, cancel)?;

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
        let step = (chunk_size / self.num_overlap).max(1);
        let border = chunk_size - step;
        let fade_size = if border > 0 { (chunk_size / 10).min(border) } else { chunk_size / 10 };

        let padded = if length_init > 2 * border && border > 0 {
            reflect_pad_stereo(input, border, border)
        } else {
            input.to_vec()
        };
        let total = padded.len() / 2;
        let base_win = make_window(chunk_size, fade_size);
        let frames = scformer_frame_count(chunk_size);
        let envelope = build_envelope(&self.window, frames);

        let mut acc: [Vec<f32>; SCFORMER_STEMS] = core::array::from_fn(|_| vec![0.0f32; total * 2]);
        let mut counter = vec![0.0f32; total];
        let mut spec = vec![0.0f32; 4 * SCFORMER_FREQ_BINS * frames];
        let mut chunk_buf = vec![0.0f32; chunk_size * 2];

        let mut pos = 0usize;
        while pos < total {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let seg_len = (total - pos).min(chunk_size);
            fill_chunk(&padded[pos * 2..(pos + seg_len) * 2], seg_len, chunk_size, &mut chunk_buf);

            self.stft_chunk(&chunk_buf, frames, &mut spec);
            let masks = self.runner.run_spec(&spec, frames)?;
            let expected_masks = SCFORMER_STEMS * 4 * SCFORMER_FREQ_BINS * frames;
            if masks.len() != expected_masks {
                return Err(Error::BrokenModel);
            }

            let first = pos == 0;
            let last = pos + step >= total;
            for stem in 0..SCFORMER_STEMS {
                let stem_mask = &masks[stem * 4 * SCFORMER_FREQ_BINS * frames..(stem + 1) * 4 * SCFORMER_FREQ_BINS * frames];
                let out_stem = self.istft_masked(&spec, stem_mask, frames, chunk_size, &envelope);
                for i in 0..seg_len {
                    let w = chunk_weight(&base_win, i, fade_size, first, last);
                    acc[stem][(pos + i) * 2] += out_stem[i * 2] * w;
                    acc[stem][(pos + i) * 2 + 1] += out_stem[i * 2 + 1] * w;
                }
            }
            for i in 0..seg_len {
                counter[pos + i] += chunk_weight(&base_win, i, fade_size, first, last);
            }
            pos += step;
        }

        let (trim_s, trim_e) = if length_init > 2 * border && border > 0 {
            (border, border + length_init)
        } else {
            (0, length_init)
        };
        let mut out: [Vec<f32>; SCFORMER_STEMS] = core::array::from_fn(|_| Vec::with_capacity(length_init * 2));
        for stem in 0..SCFORMER_STEMS {
            for i in trim_s..trim_e {
                let c = counter[i];
                let inv = if c > 0.0 { 1.0 / c } else { 0.0 };
                let l = acc[stem][i * 2] * inv;
                let r = acc[stem][i * 2 + 1] * inv;
                out[stem].push(if l.is_finite() { l } else { 0.0 });
                out[stem].push(if r.is_finite() { r } else { 0.0 });
            }
        }
        Ok(out)
    }

    fn stft_chunk(&self, chunk: &[f32], frames: usize, out_spec: &mut [f32]) {
        let len = chunk.len() / 2;
        let stride_c = SCFORMER_FREQ_BINS * frames;
        let mut buf = [Complex::default(); FFT_SIZE];
        for ch in 0..2usize {
            for t in 0..frames {
                let start = t * HOP_SIZE;
                for (i, slot) in buf.iter_mut().enumerate() {
                    let sidx = (start + i) as isize - PAD_LEFT as isize;
                    let x = if sidx >= 0 && (sidx as usize) < len {
                        chunk[(sidx as usize) * 2 + ch]
                    } else {
                        0.0
                    };
                    *slot = Complex { re: x * self.window[i], im: 0.0 };
                }
                self.fft.transform(&mut buf, false);
                let re_off = (ch * 2) * stride_c;
                let im_off = (ch * 2 + 1) * stride_c;
                for f in 0..SCFORMER_FREQ_BINS {
                    out_spec[re_off + f * frames + t] = buf[f].re;
                    out_spec[im_off + f * frames + t] = buf[f].im;
                }
            }
        }
    }

    fn istft_masked(&self, spec: &[f32], mask: &[f32], frames: usize, out_len: usize, envelope: &[f32]) -> Vec<f32> {
        let stride_c = SCFORMER_FREQ_BINS * frames;
        let total = (frames - 1) * HOP_SIZE + FFT_SIZE;
        let mut out = vec![0.0f32; out_len * 2];
        let mut buf = [Complex::default(); FFT_SIZE];
        let mut acc = vec![0.0f32; total];

        for ch in 0..2usize {
            acc.fill(0.0);
            let re_off = (ch * 2) * stride_c;
            let im_off = (ch * 2 + 1) * stride_c;
            for t in 0..frames {
                buf[0] = {
                    let sr = spec[re_off + t];
                    let si = spec[im_off + t];
                    let mr = mask[re_off + t];
                    let mi = mask[im_off + t];
                    Complex { re: sr * mr - si * mi, im: 0.0 }
                };
                for f in 1..SCFORMER_FREQ_BINS {
                    let idx = f * frames + t;
                    let sr = spec[re_off + idx];
                    let si = spec[im_off + idx];
                    let mr = mask[re_off + idx];
                    let mi = mask[im_off + idx];
                    let re = sr * mr - si * mi;
                    let im = sr * mi + si * mr;
                    buf[f] = Complex { re, im };
                    buf[FFT_SIZE - f] = Complex { re, im: -im };
                }
                buf[SCFORMER_FREQ_BINS] = Complex::default();
                self.fft.transform(&mut buf, true);
                let base = t * HOP_SIZE;
                for i in 0..FFT_SIZE {
                    acc[base + i] += buf[i].re * self.window[i];
                }
            }
            for i in 0..out_len {
                let env = envelope[PAD_LEFT + i];
                out[i * 2 + ch] = if env > 0.0 { acc[PAD_LEFT + i] / env } else { 0.0 };
            }
        }
        out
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

fn reflect_pad_stereo(input: &[f32], pad_l: usize, pad_r: usize) -> Vec<f32> {
    let len = input.len() / 2;
    let total = len + pad_l + pad_r;
    let mut out = Vec::with_capacity(total * 2);
    for i in 0..total {
        let idx = reflect_index(i as isize - pad_l as isize, len);
        out.push(input[idx * 2]);
        out.push(input[idx * 2 + 1]);
    }
    out
}

fn fill_chunk(src: &[f32], seg_len: usize, chunk_size: usize, dst: &mut [f32]) {
    let copy = seg_len * 2;
    dst[..copy].copy_from_slice(&src[..copy]);
    if seg_len >= chunk_size {
        return;
    }
    if seg_len > chunk_size / 2 {
        for i in seg_len..chunk_size {
            let idx = reflect_index(i as isize, seg_len);
            dst[i * 2] = src[idx * 2];
            dst[i * 2 + 1] = src[idx * 2 + 1];
        }
    } else {
        dst[copy..].fill(0.0);
    }
}

fn make_window(size: usize, fade: usize) -> Vec<f32> {
    let mut w = vec![1.0f32; size];
    if fade == 0 || fade * 2 > size {
        return w;
    }
    for i in 0..fade {
        let v = i as f32 / (fade.saturating_sub(1).max(1)) as f32;
        w[i] = v;
        w[size - 1 - i] = v;
    }
    w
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
        let model = rten::Model::load_file(path).map_err(|_| Error::Runner)?;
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
}
