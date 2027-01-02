//! Spleeter 2-stems implementation of [`Separator`].
use crate::fft::{Complex, Fft, FREQ_BINS_FULL, HOP_SIZE};
use crate::format::{ModelWeights, CHUNK_FRAMES, FREQ_BINS};
use crate::sound::{resample_stereo, MODEL_RATE};
use crate::unet::{run_stem, Workspace};
use crate::{Cancel, Error, Result, Separated, Separator, Sound};

/// Epsilon used in Spleeter's soft ratio mask `(V^2 + eps/2) / (V^2 + A^2 + eps)`.
const MASK_EPS: f32 = 1e-10;
/// Left padding for exact overlap-add edge reconstruction (3 * hop = 3072 samples).
const PAD_LEFT: usize = 3 * HOP_SIZE;
/// Overlap between adjacent U-Net chunks in STFT frames (~0.74 s at 44.1 kHz).
/// Crossfading across this band suppresses zero-padding discontinuities at chunk edges.
const OVERLAP_FRAMES: usize = 32;
/// Advance between adjacent U-Net chunks in STFT frames (`512 - 32 = 480`).
const CHUNK_STRIDE: usize = CHUNK_FRAMES - OVERLAP_FRAMES;
/// Default worker thread count when separating on the CPU.
pub const DEFAULT_THREADS: usize = 4;

/// How frequencies above ~11 kHz (outside the model's 1024-bin band) are handled for the voice stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HighBand {
    /// Leave bins above 11 kHz out of the voice stem (all high-frequency energy goes to music).
    #[default]
    Mute,
    /// Repeat the average mask of the top 64 modelled bins (~10.3-11.0 kHz) upwards.
    RepeatTop,
}

/// Spleeter 2-stems voice/music separator.
///
/// Holds the packed model weights (37.5 MiB in f16) and runs entirely on the CPU without network,
/// filesystem, GPU or Python access.
pub struct Spleeter {
    weights: ModelWeights,
    fft: Fft,
    high_band: HighBand,
    threads: usize,
}

impl Spleeter {
    /// Reads the converted fp16 model file and checks its SHA-256 against [`crate::MODEL_FP16_SHA256`].
    pub fn read(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            weights: ModelWeights::read(bytes)?,
            fft: Fft::new(),
            high_band: HighBand::default(),
            threads: DEFAULT_THREADS,
        })
    }

    /// Reads a `CSPL` model file without verifying the SHA-256 (for tests and experiments).
    #[doc(hidden)]
    pub fn unchecked(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            weights: ModelWeights::unchecked(bytes)?,
            fft: Fft::new(),
            high_band: HighBand::default(),
            threads: DEFAULT_THREADS,
        })
    }

    /// Sets how frequencies above 11 kHz are treated for the voice stem.
    pub fn with_high_band(mut self, high_band: HighBand) -> Self {
        self.high_band = high_band;
        self
    }

    /// Sets the number of CPU threads (clamped to `1..=8`).
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads.clamp(1, 8);
        self
    }

    /// Separates only the requested frame range `start..start+count`, returning stems of that exact length.
    pub fn separate_range(&self, sound: Sound<'_>, start: usize, count: usize, cancel: &Cancel) -> Result<Separated> {
        let sub = sound.slice_frames(start, count)?;
        self.separate(sub, cancel)
    }

    /// Runs the two U-Net stems directly on a single `[CHUNK_FRAMES, FREQ_BINS, 2]` magnitude chunk.
    ///
    /// Exposed for verification against reference TensorFlow outputs.
    #[doc(hidden)]
    pub fn run_masks(&self, mag_chunk: &[f32], cancel: &Cancel) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let elems = CHUNK_FRAMES * FREQ_BINS * 2;
        if mag_chunk.len() != elems {
            return Err(Error::BrokenModel);
        }
        let mut ws = Workspace::new(self.weights.max_kernel_elems);
        let mut mv = vec![0.0f32; elems];
        let mut ma = vec![0.0f32; elems];
        run_stem(&self.weights.vocals, mag_chunk, &mut mv, &mut ws, self.threads, cancel)?;
        run_stem(&self.weights.accomp, mag_chunk, &mut ma, &mut ws, self.threads, cancel)?;
        let mut ratio_v = vec![0.0f32; elems];
        for i in 0..elems {
            let v = mv[i] * mag_chunk[i];
            let a = ma[i] * mag_chunk[i];
            let v2 = v * v;
            let a2 = a * a;
            ratio_v[i] = (v2 + 0.5 * MASK_EPS) / (v2 + a2 + MASK_EPS);
        }
        Ok((mv, ma, ratio_v))
    }
}

impl Separator for Spleeter {
    fn name(&self) -> &str {
        "spleeter-2stems"
    }

    fn separate(&self, sound: Sound<'_>, cancel: &Cancel) -> Result<Separated> {
        let in_frames = sound.validate()?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if in_frames == 0 {
            return Ok(Separated { voice: Vec::new(), music: Vec::new(), channels: 2, rate: sound.rate });
        }

        let cleaned = sound.cleaned();
        let at_44k = resample_stereo(&cleaned, sound.rate, MODEL_RATE, None);
        let frames_44k = at_44k.len() / 2;
        // Include left padding frames so the first sample has full 4-frame overlap-add coverage.
        let n_stft = (frames_44k + PAD_LEFT).div_ceil(HOP_SIZE) + 1;

        let mut spec_l = vec![Complex::default(); n_stft * FREQ_BINS_FULL];
        let mut spec_r = vec![Complex::default(); n_stft * FREQ_BINS_FULL];
        self.fft.stft_channel(&at_44k, 2, 0, PAD_LEFT, n_stft, &mut spec_l);
        self.fft.stft_channel(&at_44k, 2, 1, PAD_LEFT, n_stft, &mut spec_r);

        let chunk_elems = CHUNK_FRAMES * FREQ_BINS * 2;
        let mut ws = Workspace::new(self.weights.max_kernel_elems);
        let mut mag = vec![0.0f32; chunk_elems];
        let mut mv = vec![0.0f32; chunk_elems];
        let mut ma = vec![0.0f32; chunk_elems];
        let mut tail_l = vec![0.0f32; OVERLAP_FRAMES * FREQ_BINS];
        let mut tail_r = vec![0.0f32; OVERLAP_FRAMES * FREQ_BINS];
        let mut tail_hi_l = [0.0f32; OVERLAP_FRAMES];
        let mut tail_hi_r = [0.0f32; OVERLAP_FRAMES];

        let mut f_start = 0usize;
        let mut chunk_idx = 0usize;
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let has_prev = chunk_idx > 0;
            let has_next = f_start + CHUNK_FRAMES < n_stft;
            let f_end = (f_start + CHUNK_FRAMES).min(n_stft);
            let valid = f_end - f_start;
            mag.fill(0.0);
            for t in 0..valid {
                let sf = f_start + t;
                let row_l = &spec_l[sf * FREQ_BINS_FULL..sf * FREQ_BINS_FULL + FREQ_BINS];
                let row_r = &spec_r[sf * FREQ_BINS_FULL..sf * FREQ_BINS_FULL + FREQ_BINS];
                let dst = &mut mag[t * FREQ_BINS * 2..(t + 1) * FREQ_BINS * 2];
                for b in 0..FREQ_BINS {
                    dst[b * 2] = row_l[b].mag();
                    dst[b * 2 + 1] = row_r[b].mag();
                }
            }

            run_stem(&self.weights.vocals, &mag, &mut mv, &mut ws, self.threads, cancel)?;
            run_stem(&self.weights.accomp, &mag, &mut ma, &mut ws, self.threads, cancel)?;

            for t in 0..valid {
                let base = t * FREQ_BINS * 2;
                let (hl_new, hr_new) = match self.high_band {
                    HighBand::Mute => (0.0, 0.0),
                    HighBand::RepeatTop => {
                        let (mut sl, mut sr) = (0.0f32, 0.0f32);
                        for b in (FREQ_BINS - 64)..FREQ_BINS {
                            let i0 = base + b * 2;
                            let i1 = i0 + 1;
                            sl += ratio_mask(mv[i0], ma[i0], mag[i0]);
                            sr += ratio_mask(mv[i1], ma[i1], mag[i1]);
                        }
                        (sl / 64.0, sr / 64.0)
                    }
                };
                if has_next && t >= CHUNK_STRIDE {
                    let ti = t - CHUNK_STRIDE;
                    let off = ti * FREQ_BINS;
                    for b in 0..FREQ_BINS {
                        let i0 = base + b * 2;
                        let i1 = i0 + 1;
                        tail_l[off + b] = ratio_mask(mv[i0], ma[i0], mag[i0]);
                        tail_r[off + b] = ratio_mask(mv[i1], ma[i1], mag[i1]);
                    }
                    tail_hi_l[ti] = hl_new;
                    tail_hi_r[ti] = hr_new;
                    continue;
                }
                let sf = f_start + t;
                let row_l = &mut spec_l[sf * FREQ_BINS_FULL..(sf + 1) * FREQ_BINS_FULL];
                let row_r = &mut spec_r[sf * FREQ_BINS_FULL..(sf + 1) * FREQ_BINS_FULL];
                if has_prev && t < OVERLAP_FRAMES {
                    let off = t * FREQ_BINS;
                    let w = overlap_weight(t);
                    for b in 0..FREQ_BINS {
                        let i0 = base + b * 2;
                        let i1 = i0 + 1;
                        let rl = blend_mask(tail_l[off + b], ratio_mask(mv[i0], ma[i0], mag[i0]), w);
                        let rr = blend_mask(tail_r[off + b], ratio_mask(mv[i1], ma[i1], mag[i1]), w);
                        row_l[b].re *= rl;
                        row_l[b].im *= rl;
                        row_r[b].re *= rr;
                        row_r[b].im *= rr;
                    }
                    let hl = blend_mask(tail_hi_l[t], hl_new, w);
                    let hr = blend_mask(tail_hi_r[t], hr_new, w);
                    for b in FREQ_BINS..FREQ_BINS_FULL {
                        row_l[b].re *= hl;
                        row_l[b].im *= hl;
                        row_r[b].re *= hr;
                        row_r[b].im *= hr;
                    }
                } else {
                    for b in 0..FREQ_BINS {
                        let i0 = base + b * 2;
                        let i1 = i0 + 1;
                        let rl = ratio_mask(mv[i0], ma[i0], mag[i0]);
                        let rr = ratio_mask(mv[i1], ma[i1], mag[i1]);
                        row_l[b].re *= rl;
                        row_l[b].im *= rl;
                        row_r[b].re *= rr;
                        row_r[b].im *= rr;
                    }
                    for b in FREQ_BINS..FREQ_BINS_FULL {
                        row_l[b].re *= hl_new;
                        row_l[b].im *= hl_new;
                        row_r[b].re *= hr_new;
                        row_r[b].im *= hr_new;
                    }
                }
            }
            if !has_next {
                break;
            }
            f_start += CHUNK_STRIDE;
            chunk_idx += 1;
        }

        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut voice_44k = vec![0.0f32; frames_44k * 2];
        self.fft.istft_channel(&spec_l, n_stft, PAD_LEFT, frames_44k, &mut voice_44k, 2, 0);
        self.fft.istft_channel(&spec_r, n_stft, PAD_LEFT, frames_44k, &mut voice_44k, 2, 1);

        let voice = resample_stereo(&voice_44k, MODEL_RATE, sound.rate, Some(in_frames));
        // Defining music as input - voice guarantees exact reconstruction at every sample and rate.
        let music: Vec<f32> = cleaned.iter().zip(&voice).map(|(&x, &v)| x - v).collect();
        Ok(Separated { voice, music, channels: 2, rate: sound.rate })
    }
}

#[inline]
fn ratio_mask(mv: f32, ma: f32, mag: f32) -> f32 {
    let v = mv * mag;
    let a = ma * mag;
    let v2 = v * v;
    let a2 = a * a;
    (v2 + 0.5 * MASK_EPS) / (v2 + a2 + MASK_EPS)
}

/// Raised-cosine blend weight for frame `t` inside the `OVERLAP_FRAMES` seam band.
#[inline]
fn overlap_weight(t: usize) -> f32 {
    0.5 - 0.5 * (core::f32::consts::PI * (t as f32 + 0.5) / OVERLAP_FRAMES as f32).cos()
}

/// Blends the previous chunk's tail mask (`prev`) into the new chunk's head mask (`next`).
#[inline]
fn blend_mask(prev: f32, next: f32, weight: f32) -> f32 {
    prev * (1.0 - weight) + next * weight
}

#[cfg(test)]
mod tests {
    use super::{blend_mask, overlap_weight, OVERLAP_FRAMES};

    #[test]
    fn overlap_blend_moves_smoothly_from_previous_mask_to_new_mask() {
        let mut prev_out = blend_mask(0.0, 1.0, overlap_weight(0));
        assert!(prev_out < 0.01, "start of seam should keep previous mask, got {prev_out}");
        for t in 1..OVERLAP_FRAMES {
            let cur = blend_mask(0.0, 1.0, overlap_weight(t));
            assert!(cur > prev_out, "blend must increase across overlap at t={t}: {prev_out} -> {cur}");
            assert!(cur - prev_out < 0.06, "unexpected seam step at t={t}: {}", cur - prev_out);
            prev_out = cur;
        }
        assert!(prev_out > 0.99, "end of seam should adopt new mask, got {prev_out}");

        // Distinct previous and new masks must never swap weights.
        assert!(blend_mask(0.9, 0.1, overlap_weight(0)) > 0.89);
        assert!(blend_mask(0.9, 0.1, overlap_weight(OVERLAP_FRAMES - 1)) < 0.11);
    }
}
