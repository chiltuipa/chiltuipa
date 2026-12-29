//! Pure-Rust extraction of the 48-float acoustic feature vector.

use crate::decode::{decode_window, resample_linear, DecodeError};
use crate::{SoundVec, TARGET_SR};
use realfft::RealFftPlanner;
use std::f32::consts::PI;
use std::path::Path;

const FFT_SIZE: usize = 2048;
const HOP_SIZE: usize = 512;
const NUM_BINS: usize = FFT_SIZE / 2 + 1;
const NUM_MEL_BANDS: usize = 26;
const NUM_MFCC: usize = 10;
const NUM_CONTRAST_BANDS: usize = 6;
const NUM_CHROMA: usize = 12;
const EPS: f32 = 1e-10;

/// Extracts a [`SoundVec`] directly from a local audio file.
pub fn extract_features_from_file(path: &Path) -> Result<SoundVec, DecodeError> {
    let audio = decode_window(path)?;
    Ok(extract_features(&audio.samples, audio.sample_rate))
}

/// Extracts a 48-float [`SoundVec`] from mono `f32` audio samples.
///
/// Resamples to [`TARGET_SR`] if `sample_rate != TARGET_SR`. Returns a zeroed
/// vector for empty or too-short input.
pub fn extract_features(samples: &[f32], sample_rate: u32) -> SoundVec {
    if samples.is_empty() || sample_rate == 0 {
        return SoundVec::default();
    }
    let owned;
    let signal = if sample_rate == TARGET_SR {
        samples
    } else {
        owned = resample_linear(samples, sample_rate, TARGET_SR);
        &owned
    };
    if signal.len() < FFT_SIZE {
        let mut vec = SoundVec::default();
        vec.0[47] = crest_factor_db(signal);
        return vec;
    }

    let sr = TARGET_SR as f32;
    let window = hann_window(FFT_SIZE);
    let mel_filters = build_mel_filterbank(NUM_MEL_BANDS, FFT_SIZE, sr);
    let dct_table = build_dct_table(NUM_MFCC, NUM_MEL_BANDS);
    let contrast_ranges = build_contrast_bands(NUM_CONTRAST_BANDS, sr, FFT_SIZE);

    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();

    let mut mag = vec![0.0f32; NUM_BINS];
    let mut prev_mag = vec![0.0f32; NUM_BINS];
    let mut mel_energies = [0.0f32; NUM_MEL_BANDS];
    let mut mfcc_stats = [Welford::default(); NUM_MFCC];
    let mut centroid_stat = Welford::default();
    let mut rolloff_stat = Welford::default();
    let mut flatness_stat = Welford::default();
    let mut contrast_sum = [0.0f64; NUM_CONTRAST_BANDS];
    let mut chroma_sum = [0.0f64; NUM_CHROMA];
    let mut onset_strength = Vec::new();
    let mut onset_stat = Welford::default();

    let nyquist = sr * 0.5;
    let bin_hz = sr / FFT_SIZE as f32;
    let mut frames = 0usize;

    let mut start = 0usize;
    while start + FFT_SIZE <= signal.len() {
        for i in 0..FFT_SIZE {
            input[i] = signal[start + i] * window[i];
        }
        if fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch).is_err() {
            break;
        }
        let mut mag_sum = 0.0f64;
        let mut log_sum = 0.0f64;
        let mut weighted_hz = 0.0f64;
        for (k, c) in spectrum.iter().enumerate() {
            let m = c.norm();
            mag[k] = m;
            let md = m as f64;
            mag_sum += md;
            log_sum += (md + EPS as f64).ln();
            weighted_hz += md * (k as f64 * bin_hz as f64);
        }

        // Spectral centroid (normalized to [0, 1])
        let centroid = if mag_sum > EPS as f64 {
            ((weighted_hz / mag_sum) / nyquist as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        centroid_stat.push(centroid);

        // Spectral rolloff 85% (normalized to [0, 1])
        let rolloff_target = 0.85 * mag_sum;
        let mut cum = 0.0f64;
        let mut rolloff_bin = 0usize;
        for (k, &m) in mag.iter().enumerate() {
            cum += m as f64;
            if cum >= rolloff_target {
                rolloff_bin = k;
                break;
            }
        }
        let rolloff = (rolloff_bin as f64 / (NUM_BINS - 1) as f64).clamp(0.0, 1.0);
        rolloff_stat.push(rolloff);

        // Spectral flatness (geometric mean / arithmetic mean)
        let arith = mag_sum / NUM_BINS as f64;
        let geom = (log_sum / NUM_BINS as f64).exp();
        let flatness = if arith > EPS as f64 { (geom / arith).clamp(0.0, 1.0) } else { 0.0 };
        flatness_stat.push(flatness);

        // Log-mel filterbank -> MFCCs 1..=10 (dropping c0 energy for volume invariance)
        for (b, filter) in mel_filters.iter().enumerate() {
            let mut e = 0.0f64;
            for &(bin, w) in filter {
                e += (mag[bin] as f64) * (w as f64);
            }
            mel_energies[b] = (e as f32 + EPS).ln();
        }
        for c in 0..NUM_MFCC {
            let mut val = 0.0f64;
            for (b, &me) in mel_energies.iter().enumerate() {
                val += me as f64 * dct_table[c][b] as f64;
            }
            mfcc_stats[c].push(val);
        }

        // Spectral contrast (peak-minus-valley in log magnitude per octave band)
        for (b, &(lo, hi)) in contrast_ranges.iter().enumerate() {
            contrast_sum[b] += band_contrast(&mag[lo..hi]) as f64;
        }

        // Chroma (12 pitch classes, skipping DC / sub-bass below ~55 Hz)
        for (k, &m) in mag.iter().enumerate().skip(1) {
            let freq = k as f32 * bin_hz;
            if !(55.0..=5000.0).contains(&freq) {
                continue;
            }
            let midi = 12.0 * (freq / 440.0).log2() + 69.0;
            let pc = (midi.round() as i32).rem_euclid(NUM_CHROMA as i32) as usize;
            chroma_sum[pc] += (m * m) as f64;
        }

        // Onset strength (half-wave rectified spectral flux)
        if frames > 0 {
            let mut flux = 0.0f64;
            for k in 0..NUM_BINS {
                let diff = mag[k] - prev_mag[k];
                if diff > 0.0 {
                    flux += diff as f64;
                }
            }
            onset_strength.push(flux as f32);
            onset_stat.push(flux);
        }
        prev_mag.copy_from_slice(&mag);
        frames += 1;
        start += HOP_SIZE;
    }

    let mut out = [0.0f32; 48];
    if frames == 0 {
        return SoundVec(out);
    }

    // 0..20: timbre (10 MFCC means, 10 MFCC stds)
    for c in 0..NUM_MFCC {
        out[c] = mfcc_stats[c].mean() as f32;
        out[NUM_MFCC + c] = mfcc_stats[c].std_dev() as f32;
    }

    // 20..26: spectral shape
    out[20] = centroid_stat.mean() as f32;
    out[21] = centroid_stat.std_dev() as f32;
    out[22] = rolloff_stat.mean() as f32;
    out[23] = rolloff_stat.std_dev() as f32;
    out[24] = flatness_stat.mean() as f32;
    out[25] = flatness_stat.std_dev() as f32;

    // 26..32: spectral contrast
    let inv_frames = 1.0 / frames as f64;
    for b in 0..NUM_CONTRAST_BANDS {
        out[26 + b] = (contrast_sum[b] * inv_frames) as f32;
    }

    // 32..44: L2-normalized chroma
    let chroma_norm = chroma_sum.iter().map(|v| v * v).sum::<f64>().sqrt();
    if chroma_norm > EPS as f64 {
        for pc in 0..NUM_CHROMA {
            out[32 + pc] = (chroma_sum[pc] / chroma_norm) as f32;
        }
    }

    // 44..48: rhythm & dynamics
    out[44] = estimate_bpm(&onset_strength, sr / HOP_SIZE as f32);
    out[45] = onset_stat.mean() as f32;
    out[46] = onset_stat.std_dev() as f32;
    out[47] = crest_factor_db(signal);

    // Ensure no NaN/Inf ever leaves the extractor.
    for v in &mut out {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    SoundVec(out)
}

#[derive(Clone, Copy, Default)]
struct Welford {
    count: u64,
    mean: f64,
    m2: f64,
}

impl Welford {
    fn push(&mut self, x: f64) {
        self.count += 1;
        let delta = x - self.mean;
        self.mean += delta / self.count as f64;
        let delta2 = x - self.mean;
        self.m2 += delta * delta2;
    }

    fn mean(self) -> f64 {
        self.mean
    }

    fn std_dev(self) -> f64 {
        if self.count < 2 {
            0.0
        } else {
            (self.m2 / self.count as f64).max(0.0).sqrt()
        }
    }
}

fn hann_window(n: usize) -> Vec<f32> {
    let denom = (n.saturating_sub(1)).max(1) as f32;
    (0..n).map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / denom).cos())).collect()
}

fn hz_to_mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz(mel: f32) -> f32 {
    700.0 * (10.0f32.powf(mel / 2595.0) - 1.0)
}

fn build_mel_filterbank(num_bands: usize, fft_size: usize, sr: f32) -> Vec<Vec<(usize, f32)>> {
    let min_mel = hz_to_mel(20.0);
    let max_mel = hz_to_mel(sr * 0.5);
    let points = num_bands + 2;
    let bins: Vec<f32> = (0..points)
        .map(|i| {
            let mel = min_mel + (max_mel - min_mel) * (i as f32 / (points - 1) as f32);
            let hz = mel_to_hz(mel);
            hz * fft_size as f32 / sr
        })
        .collect();

    let max_bin = fft_size / 2;
    let mut filters = Vec::with_capacity(num_bands);
    for b in 0..num_bands {
        let left = bins[b];
        let center = bins[b + 1];
        let right = bins[b + 2];
        let lo = left.floor().max(0.0) as usize;
        let hi = (right.ceil() as usize).min(max_bin);
        let mut weights = Vec::new();
        for k in lo..=hi {
            let kf = k as f32;
            let w = if kf >= left && kf <= center && center > left {
                (kf - left) / (center - left)
            } else if kf > center && kf <= right && right > center {
                (right - kf) / (right - center)
            } else {
                0.0
            };
            if w > 0.0 {
                weights.push((k, w));
            }
        }
        filters.push(weights);
    }
    filters
}

/// Type-II DCT matrix for MFCC coefficients `1..=num_mfcc` (c0 skipped).
fn build_dct_table(num_mfcc: usize, num_bands: usize) -> Vec<Vec<f32>> {
    let scale = (2.0 / num_bands as f32).sqrt();
    (1..=num_mfcc)
        .map(|k| {
            (0..num_bands)
                .map(|n| scale * (PI * k as f32 * (n as f32 + 0.5) / num_bands as f32).cos())
                .collect()
        })
        .collect()
}

fn build_contrast_bands(num_bands: usize, sr: f32, fft_size: usize) -> Vec<(usize, usize)> {
    let bin_hz = sr / fft_size as f32;
    let mut f_lo = 200.0f32;
    let mut bands = Vec::with_capacity(num_bands);
    for _ in 0..num_bands {
        let f_hi = (f_lo * 2.0).min(sr * 0.5);
        let lo = ((f_lo / bin_hz).floor() as usize).clamp(1, fft_size / 2 - 1);
        let hi = ((f_hi / bin_hz).ceil() as usize).clamp(lo + 1, fft_size / 2 + 1);
        bands.push((lo, hi));
        f_lo = f_hi;
    }
    bands
}

fn band_contrast(slice: &[f32]) -> f32 {
    if slice.is_empty() {
        return 0.0;
    }
    let mut vals: Vec<f32> = slice.iter().map(|&v| (v + EPS).ln()).collect();
    vals.sort_by(|a, b| a.total_cmp(b));
    let k = ((vals.len() as f32 * 0.2).ceil() as usize).max(1).min(vals.len());
    let valley: f32 = vals[..k].iter().sum::<f32>() / k as f32;
    let peak: f32 = vals[vals.len() - k..].iter().sum::<f32>() / k as f32;
    (peak - valley).max(0.0)
}

fn estimate_bpm(onset: &[f32], frames_per_sec: f32) -> f32 {
    if onset.len() < 16 || frames_per_sec <= 0.0 {
        return 0.0;
    }
    // Light smoothing prevents narrow transients from falling between hop frames.
    let mut smoothed = Vec::with_capacity(onset.len());
    for i in 0..onset.len() {
        let prev = if i > 0 { onset[i - 1] } else { onset[i] };
        let next = if i + 1 < onset.len() { onset[i + 1] } else { onset[i] };
        smoothed.push(0.25 * prev + 0.5 * onset[i] + 0.25 * next);
    }
    let mean = smoothed.iter().sum::<f32>() / smoothed.len() as f32;
    let centered: Vec<f32> = smoothed.iter().map(|&x| x - mean).collect();
    let energy: f32 = centered.iter().map(|&x| x * x).sum();
    if energy <= EPS {
        return 0.0;
    }

    // Search lags corresponding to 60..180 BPM.
    let min_lag = (frames_per_sec * 60.0 / 180.0).floor() as usize;
    let max_lag = ((frames_per_sec * 60.0 / 60.0).ceil() as usize).min(centered.len() / 2);
    if min_lag == 0 || min_lag >= max_lag {
        return 0.0;
    }

    let mut corrs = Vec::with_capacity(max_lag - min_lag + 1);
    let mut best_corr = 0.0f32;
    let inv_len = 1.0 / centered.len() as f32;
    let mean_energy = energy * inv_len;
    for lag in min_lag..=max_lag {
        let count = centered.len() - lag;
        let mut corr = 0.0f32;
        for i in 0..count {
            corr += centered[i] * centered[i + lag];
        }
        let norm_corr = corr / count as f32;
        corrs.push((lag, norm_corr));
        if norm_corr > best_corr {
            best_corr = norm_corr;
        }
    }
    if best_corr / mean_energy < 0.05 {
        return 0.0;
    }
    // Prefer the shortest lag (fundamental beat, not 2x sub-harmonic) within 90% of the peak.
    let threshold = best_corr * 0.90;
    let Some(&(best_lag, _)) = corrs.iter().find(|&&(_, c)| c >= threshold) else {
        return 0.0;
    };
    let mut bpm = frames_per_sec * 60.0 / best_lag as f32;
    while bpm < 60.0 {
        bpm *= 2.0;
    }
    while bpm >= 180.0 {
        bpm *= 0.5;
    }
    bpm
}

fn crest_factor_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut peak = 0.0f32;
    let mut sum_sq = 0.0f64;
    for &s in samples {
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += (s as f64) * (s as f64);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    if rms <= EPS || peak <= EPS {
        return 0.0;
    }
    (20.0 * (peak / rms).log10()).clamp(0.0, 60.0)
}
