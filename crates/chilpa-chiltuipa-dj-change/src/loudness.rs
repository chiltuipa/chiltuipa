//! ITU-R BS.1770-4 integrated loudness and 100 ms level curve.
//!
//! No dedicated loudness crate exists in the workspace yet, so this implements the standard
//! K-weighting filter pair (pre-filter high-shelf + RLB high-pass, bilinear-transformed for
//! arbitrary sample rates) and two-stage gating (-70 LKFS absolute, -10 LU relative) directly.

use core::f64::consts::PI;

/// Length of one level curve bucket, matching `chilpa_chiltuipa_dj_plan::LEVEL_SECONDS`.
pub const LEVEL_SECONDS: f64 = 0.1;

/// Floor returned for digital silence, in LUFS.
const SILENCE_LUFS: f64 = -120.0;

#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Stage 1 K-weighting pre-filter (high shelf, +4 dB above ~1.5 kHz) for any sample rate.
fn k_shelf(rate: f64) -> Biquad {
    let f0 = 1681.974450955533;
    let g_db = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (PI * f0 / rate).tan();
    let vh = 10.0_f64.powf(g_db / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    Biquad {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
        z1: 0.0,
        z2: 0.0,
    }
}

/// Stage 2 K-weighting RLB high-pass filter (~38 Hz) for any sample rate.
fn k_rlb(rate: f64) -> Biquad {
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    Biquad {
        b0: 1.0 / a0,
        b1: -2.0 / a0,
        b2: 1.0 / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
        z1: 0.0,
        z2: 0.0,
    }
}

/// Streaming BS.1770-4 loudness meter accumulating 100 ms sub-blocks.
pub struct Meter {
    rate: u32,
    channels: usize,
    sub_frames: usize,
    filters: Vec<(Biquad, Biquad)>,
    sub_sum: f64,
    sub_pos: usize,
    sub_powers: Vec<f64>,
}

/// Result of measuring a song's loudness.
#[derive(Debug, Clone)]
pub struct LoudnessResult {
    pub integrated_lufs: f64,
    /// One value per 100 ms bucket.
    pub level: Vec<f64>,
}

impl Meter {
    pub fn new(rate: u32, channels: usize) -> Self {
        let ch = channels.clamp(1, 2);
        let r = f64::from(rate.max(1));
        let filters = (0..ch).map(|_| (k_shelf(r), k_rlb(r))).collect();
        let sub_frames = ((r * LEVEL_SECONDS).round() as usize).max(1);
        Self {
            rate,
            channels: ch,
            sub_frames,
            filters,
            sub_sum: 0.0,
            sub_pos: 0,
            sub_powers: Vec::new(),
        }
    }

    /// Feeds interleaved stereo frames as `f32`.
    pub fn push_stereo_f32(&mut self, samples: &[f32]) {
        if self.channels == 1 {
            for s in samples.as_chunks::<2>().0 {
                let x = f64::from(if s[0].is_finite() { s[0] } else { 0.0 });
                let (ref mut f1, ref mut f2) = self.filters[0];
                let y = f2.process(f1.process(x));
                self.sub_sum += y * y;
                self.sub_pos += 1;
                if self.sub_pos >= self.sub_frames {
                    self.flush_sub();
                }
            }
            return;
        }
        for s in samples.as_chunks::<2>().0 {
            let l = f64::from(if s[0].is_finite() { s[0] } else { 0.0 });
            let r = f64::from(if s[1].is_finite() { s[1] } else { 0.0 });
            let t0 = self.filters[0].0.process(l);
            let yl = self.filters[0].1.process(t0);
            let t1 = self.filters[1].0.process(r);
            let yr = self.filters[1].1.process(t1);
            self.sub_sum += yl * yl + yr * yr;
            self.sub_pos += 1;
            if self.sub_pos >= self.sub_frames {
                self.flush_sub();
            }
        }
    }

    /// Feeds interleaved stereo frames as `i16`.
    pub fn push_stereo_i16(&mut self, samples: &[i16]) {
        let scale = 1.0 / 32_768.0;
        for s in samples.as_chunks::<2>().0 {
            let l = f64::from(s[0]) * scale;
            let r = f64::from(s[1]) * scale;
            let t0 = self.filters[0].0.process(l);
            let yl = self.filters[0].1.process(t0);
            let t1 = self.filters[1].0.process(r);
            let yr = self.filters[1].1.process(t1);
            self.sub_sum += yl * yl + yr * yr;
            self.sub_pos += 1;
            if self.sub_pos >= self.sub_frames {
                self.flush_sub();
            }
        }
    }

    /// Feeds planar `i32` samples directly from `rusty_flac` without full-song buffering.
    pub fn push_planar_i32(&mut self, planar: &[Vec<i32>], frames: usize, bps: u8) {
        let scale = 1.0 / ((1_u64 << bps.saturating_sub(1).max(1)) as f64);
        let ch_count = planar.len();
        if ch_count == 0 {
            return;
        }
        let l_ch = &planar[0];
        let r_ch = if ch_count >= 2 { &planar[1] } else { &planar[0] };
        let limit = frames.min(l_ch.len()).min(r_ch.len());
        for i in 0..limit {
            let l = f64::from(l_ch[i]) * scale;
            let r = f64::from(r_ch[i]) * scale;
            let t0 = self.filters[0].0.process(l);
            let yl = self.filters[0].1.process(t0);
            let yr = if self.channels >= 2 {
                let t1 = self.filters[1].0.process(r);
                self.filters[1].1.process(t1)
            } else {
                0.0
            };
            self.sub_sum += yl * yl + yr * yr;
            self.sub_pos += 1;
            if self.sub_pos >= self.sub_frames {
                self.flush_sub();
            }
        }
    }

    fn flush_sub(&mut self) {
        if self.sub_pos > 0 {
            let mean_sq = self.sub_sum / (self.sub_pos as f64);
            self.sub_powers.push(mean_sq);
            self.sub_sum = 0.0;
            self.sub_pos = 0;
        }
    }

    pub fn finish(mut self) -> LoudnessResult {
        if self.sub_pos > 0 && self.sub_pos >= (self.rate as usize / 100).max(1) {
            self.flush_sub();
        }
        let level: Vec<f64> = self
            .sub_powers
            .iter()
            .map(|&p| if p > 1e-12 { (-0.691 + 10.0 * p.log10()).max(SILENCE_LUFS) } else { SILENCE_LUFS })
            .collect();

        // 400 ms gating blocks stepping by 100 ms (4 sub-blocks per window).
        if self.sub_powers.is_empty() {
            return LoudnessResult { integrated_lufs: SILENCE_LUFS, level };
        }
        let mut blocks = Vec::with_capacity(self.sub_powers.len());
        if self.sub_powers.len() < 4 {
            let mean = self.sub_powers.iter().sum::<f64>() / self.sub_powers.len() as f64;
            blocks.push(mean);
        } else {
            for w in self.sub_powers.windows(4) {
                blocks.push(0.25 * (w[0] + w[1] + w[2] + w[3]));
            }
        }

        let abs_thresh = 10.0_f64.powf((-70.0 + 0.691) / 10.0);
        let above_abs: Vec<f64> = blocks.iter().copied().filter(|&p| p > abs_thresh).collect();
        if above_abs.is_empty() {
            return LoudnessResult { integrated_lufs: SILENCE_LUFS, level };
        }
        let mean_abs = above_abs.iter().sum::<f64>() / above_abs.len() as f64;
        let rel_lufs = -0.691 + 10.0 * mean_abs.log10() - 10.0;
        let rel_thresh = 10.0_f64.powf((rel_lufs + 0.691) / 10.0);
        let above_rel: Vec<f64> = above_abs.into_iter().filter(|&p| p > rel_thresh).collect();
        if above_rel.is_empty() {
            return LoudnessResult { integrated_lufs: SILENCE_LUFS, level };
        }
        let mean_rel = above_rel.iter().sum::<f64>() / above_rel.len() as f64;
        let integrated_lufs = (-0.691 + 10.0 * mean_rel.log10()).max(SILENCE_LUFS);
        LoudnessResult { integrated_lufs, level }
    }
}

/// Measures interleaved stereo `f32` audio.
pub fn measure_stereo_f32(samples: &[f32], rate: u32) -> LoudnessResult {
    let mut meter = Meter::new(rate, 2);
    meter.push_stereo_f32(samples);
    meter.finish()
}

/// Measures interleaved stereo `i16` audio.
pub fn measure_stereo_i16(samples: &[i16], rate: u32) -> LoudnessResult {
    let mut meter = Meter::new(rate, 2);
    meter.push_stereo_i16(samples);
    meter.finish()
}
