//! ITU-R BS.1770-4 streaming loudness meter, 100 ms level curve, song marks and ending kind.
//!
//! Adapted from the workspace prototype (`chilpa-chiltuipa-dj-change`) and extended with
//! loudness-only mark/ending detection matching the shared `SongNotes` format.
use chilpa_chiltuipa_dj::{Ending, EndingKind, Mark, Marks, LEVEL_SECONDS, LOUDEST, SILENCE};
use core::f64::consts::PI;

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
    total_frames: u64,
}

/// Integrated loudness and 100 ms level curve for one song.
#[derive(Debug, Clone)]
pub struct LoudnessResult {
    pub integrated_lufs: f64,
    pub level: Vec<f64>,
    pub total_frames: u64,
}

impl Meter {
    pub fn new(rate: u32, channels: usize) -> Self {
        let ch = channels.clamp(1, 8);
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
            total_frames: 0,
        }
    }

    /// Channel weight per BS.1770-4 (surround channels +1.5 dB, LFE excluded for 6+ channels).
    fn weight(&self, ch: usize) -> f64 {
        if self.channels >= 6 && ch == 3 {
            0.0 // LFE
        } else if self.channels >= 5 && (ch == 4 || ch == 5) {
            1.41
        } else {
            1.0
        }
    }

    /// Feeds interleaved `f64` samples matching the meter's channel count.
    pub fn push_interleaved(&mut self, samples: &[f64]) {
        let ch = self.channels;
        for frame in samples.chunks_exact(ch) {
            let mut power = 0.0_f64;
            for (c, &raw) in frame.iter().enumerate() {
                let x = if raw.is_finite() { raw } else { 0.0 };
                let (ref mut f1, ref mut f2) = self.filters[c];
                let y = f2.process(f1.process(x));
                let w = self.weight(c);
                power += w * y * y;
            }
            self.sub_sum += power;
            self.sub_pos += 1;
            self.total_frames += 1;
            if self.sub_pos >= self.sub_frames {
                self.flush_sub();
            }
        }
    }

    fn flush_sub(&mut self) {
        if self.sub_pos > 0 {
            self.sub_powers.push(self.sub_sum / self.sub_pos as f64);
            self.sub_sum = 0.0;
            self.sub_pos = 0;
        }
    }

    /// Finalizes the measurement with two-stage BS.1770-4 gating (-70 LKFS abs, -10 LU rel).
    pub fn finish(mut self) -> LoudnessResult {
        if self.sub_pos > 0 && self.sub_pos >= (self.rate as usize / 100).max(1) {
            self.flush_sub();
        }
        let level: Vec<f64> = self
            .sub_powers
            .iter()
            .map(|&p| {
                if p > 1e-12 {
                    (-0.691 + 10.0 * p.log10()).clamp(SILENCE, LOUDEST)
                } else {
                    SILENCE
                }
            })
            .collect();

        let integrated_lufs = integrated_from_powers(&self.sub_powers);
        LoudnessResult { integrated_lufs, level, total_frames: self.total_frames }
    }
}

fn integrated_from_powers(sub_powers: &[f64]) -> f64 {
    if sub_powers.is_empty() {
        return SILENCE;
    }
    let mut blocks = Vec::with_capacity(sub_powers.len());
    if sub_powers.len() < 4 {
        blocks.push(sub_powers.iter().sum::<f64>() / sub_powers.len() as f64);
    } else {
        for w in sub_powers.windows(4) {
            blocks.push(0.25 * (w[0] + w[1] + w[2] + w[3]));
        }
    }
    let abs_thresh = 10.0_f64.powf((-70.0 + 0.691) / 10.0);
    let above_abs: Vec<f64> = blocks.iter().copied().filter(|&p| p > abs_thresh).collect();
    if above_abs.is_empty() {
        return SILENCE;
    }
    let mean_abs = above_abs.iter().sum::<f64>() / above_abs.len() as f64;
    let rel_lufs = -0.691 + 10.0 * mean_abs.log10() - 10.0;
    let rel_thresh = 10.0_f64.powf((rel_lufs + 0.691) / 10.0);
    let above_rel: Vec<f64> = above_abs.into_iter().filter(|&p| p > rel_thresh).collect();
    if above_rel.is_empty() {
        return SILENCE;
    }
    let mean_rel = above_rel.iter().sum::<f64>() / above_rel.len() as f64;
    (-0.691 + 10.0 * mean_rel.log10()).clamp(SILENCE, LOUDEST)
}

/// Derives the four loudness marks and the ending kind from the 100 ms level curve alone.
///
/// Matches the rules in `SongNotes`: all times are clamped inside `0..=duration` and ordered
/// `first_sound <= intro_end <= outro_start <= last_sound`.
pub fn marks_and_ending(level: &[f64], duration: f64, integrated_lufs: f64) -> (Marks, Ending) {
    if level.is_empty() || duration <= 0.0 || integrated_lufs <= -70.0 {
        let m = Marks {
            first_sound: Some(Mark { time: 0.0, certainty: 0.2 }),
            intro_end: Some(Mark { time: 0.0, certainty: 0.1 }),
            outro_start: Some(Mark { time: duration.max(0.0), certainty: 0.1 }),
            last_sound: Some(Mark { time: duration.max(0.0), certainty: 0.2 }),
        };
        return (m, Ending { kind: EndingKind::Unknown, certainty: 0.2 });
    }
    let clamp_t = |idx: usize| (idx as f64 * LEVEL_SECONDS).clamp(0.0, duration);
    let sound_thresh = (integrated_lufs - 35.0).max(-65.0);
    let full_thresh = (integrated_lufs - 6.0).max(-55.0);

    let first_idx = level.iter().position(|&l| l > sound_thresh).unwrap_or(0);
    let last_idx = level.iter().rposition(|&l| l > sound_thresh).unwrap_or(level.len() - 1);
    let first_sound = clamp_t(first_idx);
    // The bucket covers [last_idx * 0.1, (last_idx + 1) * 0.1].
    let last_sound = ((last_idx + 1) as f64 * LEVEL_SECONDS).clamp(first_sound, duration);

    let intro_idx = level[first_idx..=last_idx]
        .iter()
        .position(|&l| l >= full_thresh)
        .map(|o| first_idx + o)
        .unwrap_or(first_idx);
    let intro_end = clamp_t(intro_idx).clamp(first_sound, last_sound);

    let outro_idx = level[intro_idx..=last_idx]
        .iter()
        .rposition(|&l| l >= full_thresh)
        .map(|o| intro_idx + o)
        .unwrap_or(last_idx);
    let outro_start = clamp_t(outro_idx).clamp(intro_end, last_sound);

    let marks = Marks {
        first_sound: Some(Mark { time: first_sound, certainty: 0.85 }),
        intro_end: Some(Mark { time: intro_end, certainty: if intro_idx > first_idx { 0.65 } else { 0.4 } }),
        outro_start: Some(Mark { time: outro_start, certainty: if outro_idx < last_idx { 0.65 } else { 0.4 } }),
        last_sound: Some(Mark { time: last_sound, certainty: 0.85 }),
    };
    let ending = classify_ending(level, first_idx, last_idx, integrated_lufs);
    (marks, ending)
}

/// Classifies the tail of the level curve as `Hit`, `LongChord`, `Fade`, `Cut`, or `Unknown`.
fn classify_ending(level: &[f64], first_idx: usize, last_idx: usize, loud: f64) -> Ending {
    let active = &level[first_idx..=last_idx];
    if active.len() < 4 {
        return Ending { kind: EndingKind::Unknown, certainty: 0.3 };
    }
    let tail_start = active.len().saturating_sub(30); // last 3.0 s of sound
    let tail = &active[tail_start..];
    let last_val = tail[tail.len() - 1];
    let body_mean = {
        let b = &active[active.len() / 4..(active.len() * 3 / 4).max(active.len() / 4 + 1)];
        b.iter().sum::<f64>() / b.len() as f64
    };
    let has_silence_after = level.len().saturating_sub(last_idx + 1) >= 2;
    let peak_idx = tail
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let peak_val = tail[peak_idx];
    let decay_len = tail.len() - 1 - peak_idx;

    // Sharp downward trend across the last >= 2.0 s of sound => Fade.
    if active.len() >= 25 {
        let win_len = active.len().min(60); // up to 6 s
        let win = &active[active.len() - win_len..];
        let mut falling_steps = 0usize;
        let mut total_steps = 0usize;
        for pair in win.windows(5) {
            let a = pair[0..2].iter().sum::<f64>() * 0.5;
            let b = pair[3..5].iter().sum::<f64>() * 0.5;
            if b < a - 0.15 {
                falling_steps += 1;
            }
            total_steps += 1;
        }
        let drop = win[0] - last_val;
        if drop >= 10.0 && total_steps > 0 && (falling_steps as f64 / total_steps as f64) >= 0.55 {
            return Ending { kind: EndingKind::Fade, certainty: 0.78 };
        }
    }

    // Ends abruptly right at full loudness with no trailing silence => Cut.
    if !has_silence_after && last_val >= (loud - 6.0).min(body_mean - 4.0) {
        return Ending { kind: EndingKind::Cut, certainty: 0.7 };
    }

    // Peak followed by short crisp decay (<= 1.2 s) down by >= 10 dB => Hit.
    if peak_val >= loud - 8.0 && (1..=12).contains(&decay_len) && peak_val - last_val >= 10.0 {
        return Ending { kind: EndingKind::Hit, certainty: 0.75 };
    }

    // Peak followed by longer ring-out (> 1.2 s) => LongChord.
    if peak_val >= loud - 12.0 && decay_len > 12 && peak_val - last_val >= 4.0 {
        return Ending { kind: EndingKind::LongChord, certainty: 0.7 };
    }

    // If it ends loudly even with a tiny trailing silence, treat as a cut.
    if last_val >= loud - 5.0 {
        return Ending { kind: EndingKind::Cut, certainty: 0.55 };
    }
    Ending { kind: EndingKind::Unknown, certainty: 0.4 }
}
