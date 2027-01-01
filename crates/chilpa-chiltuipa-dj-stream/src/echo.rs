//! Bounded repeat capture and echo bus for `echo_and_drop` (and any `Repeat` entries).
//!
//! Captured slices get a short raised-cosine micro-window (up to 5 ms) at both ends so
//! cuts never click. Repeats marked `without_bass` sum onto a shared wet bus filtered by a
//! 4th-order Linkwitz-Riley high-pass at `chilpa_chiltuipa_mixer::BASS_HZ` (190 Hz), so the
//! filter's tail rings out naturally instead of being truncated at slice boundaries.
use crate::error::{Error, Result};
use chilpa_chiltuipa_dj::Repeat;
use chilpa_chiltuipa_mixer::BASS_HZ;
use core::f64::consts::PI;

/// Maximum number of repeat entries allowed on one change.
pub const MAX_REPEATS_PER_CHANGE: usize = 32;
/// Maximum seconds buffered per repeat slice (keeps memory strictly bounded).
pub const MAX_SLICE_SECONDS: f64 = 10.0;
/// Maximum total captured seconds across all repeat entries of one change.
pub const MAX_TOTAL_REPEAT_SECONDS: f64 = 20.0;
/// Maximum total captured samples (`f64` values) across all repeat entries of one change (~128 MiB).
pub const MAX_TOTAL_REPEAT_SAMPLES: usize = 16_000_000;
/// Maximum span (in seconds) on the change clock covered by repeats (guards against silent disk bombs).
pub const MAX_REPEAT_SPAN_SECONDS: f64 = 120.0;
/// Micro-window fade at each edge of a captured repeat slice to avoid edge clicks.
const WINDOW_MS: f64 = 5.0;

/// Checks repeat counts, slice lengths, and change-clock spans before anything is captured.
pub fn validate_repeats(change_index: usize, repeats: &[Repeat]) -> Result<()> {
    if repeats.len() > MAX_REPEATS_PER_CHANGE {
        return Err(Error::BadSheet(format!(
            "changes[{change_index}].repeats has {} entries (maximum {MAX_REPEATS_PER_CHANGE})",
            repeats.len()
        )));
    }
    let mut total_sec = 0.0_f64;
    for (r_idx, r) in repeats.iter().enumerate() {
        let len = (r.to - r.from).max(0.0);
        if len > MAX_SLICE_SECONDS + 1e-6 {
            return Err(Error::BadSheet(format!(
                "changes[{change_index}].repeats[{r_idx}] is {len:.2} s long (maximum {MAX_SLICE_SECONDS:.0} s)"
            )));
        }
        total_sec += len;
        if total_sec > MAX_TOTAL_REPEAT_SECONDS + 1e-6 {
            return Err(Error::BadSheet(format!(
                "changes[{change_index}].repeats captures {total_sec:.2} s in total (maximum {MAX_TOTAL_REPEAT_SECONDS:.0} s)"
            )));
        }
        let span = r.at + r.every * f64::from(r.times.saturating_sub(1)) + len;
        if !span.is_finite() || span > MAX_REPEAT_SPAN_SECONDS + 1e-6 {
            return Err(Error::BadSheet(format!(
                "changes[{change_index}].repeats[{r_idx}] runs until {span:.2} s (maximum {MAX_REPEAT_SPAN_SECONDS:.0} s)"
            )));
        }
    }
    Ok(())
}

/// Checks repeat caps including exact sample count at `(rate, channels)`.
pub fn validate_repeats_for_format(change_index: usize, repeats: &[Repeat], rate: u32, channels: usize) -> Result<()> {
    validate_repeats(change_index, repeats)?;
    let ch = channels.max(1) as u128;
    let rate_f = f64::from(rate);
    let mut total_samples = 0u128;
    for r in repeats {
        let from = (r.from * rate_f).round().max(0.0) as u64;
        let to = (r.to * rate_f).round().max(from as f64) as u64;
        let frames = u128::from(to.saturating_sub(from));
        total_samples = total_samples.saturating_add(frames.saturating_mul(ch));
        if total_samples > MAX_TOTAL_REPEAT_SAMPLES as u128 {
            return Err(Error::BadSheet(format!(
                "changes[{change_index}].repeats exceeds {MAX_TOTAL_REPEAT_SAMPLES} captured samples"
            )));
        }
    }
    Ok(())
}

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
    fn highpass_butterworth(hz: f64, rate: f64) -> Self {
        let w = 2.0 * PI * hz.clamp(10.0, rate * 0.45) / rate;
        let (sin_w, cos_w) = w.sin_cos();
        let alpha = sin_w / core::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos_w) * 0.5 / a0,
            b1: -(1.0 + cos_w) / a0,
            b2: (1.0 + cos_w) * 0.5 / a0,
            a1: -2.0 * cos_w / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn lowpass_butterworth(hz: f64, rate: f64) -> Self {
        let w = 2.0 * PI * hz.clamp(10.0, rate * 0.45) / rate;
        let (sin_w, cos_w) = w.sin_cos();
        let alpha = sin_w / core::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos_w) * 0.5 / a0,
            b1: (1.0 - cos_w) / a0,
            b2: (1.0 - cos_w) * 0.5 / a0,
            a1: -2.0 * cos_w / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// 4th-order Linkwitz-Riley high-pass (two cascaded 2nd-order Butterworth HPFs).
pub(crate) struct Lr4Highpass {
    stages: Vec<(Biquad, Biquad)>,
}

impl Lr4Highpass {
    pub fn new(hz: f64, rate: u32, channels: usize) -> Self {
        let r = f64::from(rate.max(1));
        let stages = (0..channels)
            .map(|_| (Biquad::highpass_butterworth(hz, r), Biquad::highpass_butterworth(hz, r)))
            .collect();
        Self { stages }
    }

    pub fn process_frame(&mut self, frame: &mut [f64]) {
        for (s, (a, b)) in frame.iter_mut().zip(&mut self.stages) {
            *s = b.process(a.process(*s));
        }
    }
}

/// 4th-order Linkwitz-Riley low-pass (two cascaded 2nd-order Butterworth LPFs), used for
/// short `< 1 s` bass handovers where `chilpa-chiltuipa-mixer::SHORTEST_SECONDS` does not apply.
pub(crate) struct Lr4Lowpass {
    stages: Vec<(Biquad, Biquad)>,
}

impl Lr4Lowpass {
    pub fn new(hz: f64, rate: u32, channels: usize) -> Self {
        let r = f64::from(rate.max(1));
        let stages = (0..channels)
            .map(|_| (Biquad::lowpass_butterworth(hz, r), Biquad::lowpass_butterworth(hz, r)))
            .collect();
        Self { stages }
    }

    pub fn process_frame(&mut self, frame: &mut [f64]) {
        for (s, (a, b)) in frame.iter_mut().zip(&mut self.stages) {
            *s = b.process(a.process(*s));
        }
    }
}

/// Captured repeat slice ready for scheduled playback on the echo bus.
pub struct CapturedRepeat {
    /// Interleaved samples, already micro-windowed at both ends.
    pub samples: Vec<f64>,
    pub channels: usize,
    /// First repeat onset in frames relative to `change` clock 0.
    pub start_frame: u64,
    /// Spacing between consecutive repeat onsets in frames.
    pub every_frames: u64,
    pub times: u32,
    pub fade: f64,
    /// Base gain of the old song where the change begins.
    pub base_gain: f64,
    pub without_bass: bool,
}

impl CapturedRepeat {
    /// Length of the captured slice in frames.
    pub fn len_frames(&self) -> u64 {
        (self.samples.len() / self.channels.max(1)) as u64
    }

    /// Last frame (exclusive) covered by the scheduled repeats on the change clock.
    pub fn end_frame(&self) -> u64 {
        if self.times == 0 {
            return self.start_frame;
        }
        self.start_frame
            .saturating_add(self.every_frames.saturating_mul(u64::from(self.times - 1)))
            .saturating_add(self.len_frames())
    }
}

/// Captures repeat buffers from a bounded ring buffer of the old song's recent frames.
pub struct RepeatCapture {
    rate: u32,
    channels: usize,
    /// `(from_frame, to_frame, repeat)` in frames of the old song.
    specs: Vec<(u64, u64, Repeat)>,
    /// Bounded circular history holding the earliest needed `from_frame` up to current frame.
    buf: Vec<f64>,
    buf_start_frame: u64,
    max_frames: usize,
}

impl RepeatCapture {
    /// Creates a bounded capture buffer after validating repeat entry count, total duration,
    /// clock span, and sample count against `(rate, channels)`.
    pub fn new(change_index: usize, repeats: &[Repeat], rate: u32, channels: usize) -> Result<Self> {
        validate_repeats_for_format(change_index, repeats, rate, channels)?;
        let ch = channels.max(1);
        let rate_f = f64::from(rate);
        let mut specs = Vec::with_capacity(repeats.len());
        let mut max_span = 0u64;
        for &r in repeats {
            let from = (r.from * rate_f).round().max(0.0) as u64;
            let to = (r.to * rate_f).round().max(from as f64) as u64;
            max_span = max_span.max(to.saturating_sub(from));
            specs.push((from, to, r));
        }
        // Keep enough margin for chunked delivery plus the longest repeat slice,
        // capped strictly by MAX_TOTAL_REPEAT_SAMPLES even at 768 kHz / 8 ch.
        let ring_cap = MAX_TOTAL_REPEAT_SAMPLES / ch;
        let max_frames = (max_span as usize)
            .saturating_add(rate as usize * 2)
            .min(ring_cap);
        Ok(Self { rate, channels: ch, specs, buf: Vec::new(), buf_start_frame: 0, max_frames })
    }

    pub fn is_empty(&self) -> bool { self.specs.is_empty() }

    /// Feeds interleaved frames from the old song ending at `next_frame` (exclusive).
    pub fn push(&mut self, samples: &[f64], next_frame: u64) {
        if self.specs.is_empty() || samples.is_empty() || self.channels == 0 {
            return;
        }
        let ch = self.channels;
        let frames = samples.len() / ch;
        let first_frame = next_frame.saturating_sub(frames as u64);
        if self.buf.is_empty() {
            self.buf_start_frame = first_frame;
        }
        self.buf.extend_from_slice(&samples[..frames * ch]);
        let have_frames = self.buf.len() / ch;
        if have_frames > self.max_frames {
            let drop = have_frames - self.max_frames;
            self.buf.drain(0..drop * ch);
            self.buf_start_frame += drop as u64;
        }
    }

    /// Extracts all captured repeat slices once the old song reaches `leave.begin`.
    pub fn finalize(&self, base_gain: f64) -> Vec<CapturedRepeat> {
        let ch = self.channels;
        let rate_f = f64::from(self.rate);
        let have_end = self.buf_start_frame + (self.buf.len() / ch) as u64;
        let mut out = Vec::with_capacity(self.specs.len());
        for &(from, to, r) in &self.specs {
            let s = from.max(self.buf_start_frame).min(have_end);
            let e = to.min(have_end).max(s);
            let lo = (s - self.buf_start_frame) as usize * ch;
            let hi = (e - self.buf_start_frame) as usize * ch;
            let mut slice = self.buf[lo..hi].to_vec();
            apply_micro_window(&mut slice, ch, self.rate);
            let start_frame = (r.at * rate_f).round().max(0.0) as u64;
            let every_frames = (r.every * rate_f).round().max(1.0) as u64;
            out.push(CapturedRepeat {
                samples: slice,
                channels: ch,
                start_frame,
                every_frames,
                times: r.times,
                fade: r.fade,
                base_gain,
                without_bass: r.without_bass,
            });
        }
        out
    }
}

/// Applies a short Hann fade-in and fade-out (up to 5 ms, capped at 10% of the slice length)
/// so unaligned repeat slices never click at start or end.
fn apply_micro_window(samples: &mut [f64], channels: usize, rate: u32) {
    let frames = samples.len() / channels.max(1);
    if frames < 4 {
        return;
    }
    let want = ((f64::from(rate) * WINDOW_MS / 1000.0).round() as usize).max(2);
    let fade = want.min(frames / 10).max(1);
    for i in 0..fade {
        let w = 0.5 * (1.0 - (PI * i as f64 / fade as f64).cos());
        let head = i * channels;
        let tail = (frames - 1 - i) * channels;
        for c in 0..channels {
            samples[head + c] *= w;
            samples[tail + c] *= w;
        }
    }
}

/// Plays any number of (possibly overlapping) [`CapturedRepeat`] slices on the change clock.
pub struct EchoBus {
    channels: usize,
    repeats: Vec<CapturedRepeat>,
    hp: Lr4Highpass,
    /// Extra tail frames kept after the last repeat sample so the LR4 HPF rings out cleanly.
    tail_frames: u64,
    end_frame: u64,
}

impl EchoBus {
    pub fn new(repeats: Vec<CapturedRepeat>, rate: u32, channels: usize) -> Self {
        let max_end = repeats.iter().map(CapturedRepeat::end_frame).max().unwrap_or(0);
        let tail_frames = if repeats.iter().any(|r| r.without_bass) {
            (u64::from(rate) / 20).max(1) // 50 ms IIR ring-out tail
        } else {
            0
        };
        let end_frame = if max_end > 0 { max_end.saturating_add(tail_frames) } else { 0 };
        Self {
            channels,
            repeats,
            hp: Lr4Highpass::new(BASS_HZ, rate, channels),
            tail_frames,
            end_frame,
        }
    }

    pub fn is_empty(&self) -> bool { self.repeats.is_empty() }

    pub fn end_frame(&self) -> u64 { self.end_frame }

    /// Remaining tail frames after the last scheduled repeat sample.
    pub fn tail_frames(&self) -> u64 { self.tail_frames }

    /// True if any repeat slice is actively sounding at `clock_frame` (excluding HPF tail).
    pub fn covers_frame(&self, clock_frame: u64) -> bool {
        for r in &self.repeats {
            let len = r.len_frames();
            if len == 0 || clock_frame < r.start_frame {
                continue;
            }
            let rel = clock_frame - r.start_frame;
            let k_max = (rel / r.every_frames).min(u64::from(r.times.saturating_sub(1)));
            let k_min = rel.saturating_sub(len - 1).div_ceil(r.every_frames);
            for k in k_min..=k_max {
                if k < u64::from(r.times) && rel - k * r.every_frames < len {
                    return true;
                }
            }
        }
        false
    }

    /// Sums all active repeat contributions at `clock_frame` into `out_frame` (length = `channels`).
    pub fn mix_frame(&mut self, clock_frame: u64, out_frame: &mut [f64]) {
        let ch = self.channels.min(8);
        let mut wet = [0.0_f64; 8];
        let mut dry = [0.0_f64; 8];
        let mut has_wet = false;
        let mut has_dry = false;
        for r in &self.repeats {
            let len = r.len_frames();
            if len == 0 || clock_frame < r.start_frame {
                continue;
            }
            let rel = clock_frame - r.start_frame;
            // Visit every repeat occurrence k that overlaps clock_frame (handles every < len too).
            let k_max = (rel / r.every_frames).min(u64::from(r.times.saturating_sub(1)));
            let k_min = rel.saturating_sub(len - 1).div_ceil(r.every_frames);
            for k in k_min..=k_max {
                if k >= u64::from(r.times) {
                    continue;
                }
                let offset = rel - k * r.every_frames;
                if offset >= len {
                    continue;
                }
                let gain = r.base_gain * r.fade.powi((k + 1) as i32);
                let base = offset as usize * ch;
                if r.without_bass {
                    has_wet = true;
                    for c in 0..ch {
                        wet[c] += r.samples[base + c] * gain;
                    }
                } else {
                    has_dry = true;
                    for c in 0..ch {
                        dry[c] += r.samples[base + c] * gain;
                    }
                }
            }
        }
        if has_wet || self.tail_frames > 0 {
            self.hp.process_frame(&mut wet[..ch]);
            for (o, w) in out_frame.iter_mut().zip(&wet[..ch]) {
                *o += *w;
            }
        }
        if has_dry {
            for (o, d) in out_frame.iter_mut().zip(&dry[..ch]) {
                *o += *d;
            }
        }
    }
}

/// Non-lookahead peak guard matching `chilpa-chiltuipa-mixer`: instant gain reduction on
/// all channels together when peak > 1.0, linear release over 0.2 s.
pub struct PeakGuard {
    guard: f64,
    release: f64,
}

impl PeakGuard {
    pub fn new(rate: u32) -> Self {
        Self { guard: 1.0, release: 1.0 / (f64::from(rate.max(1)) * 0.2) }
    }

    pub fn apply(&mut self, frame: &mut [f64]) {
        let peak = frame.iter().fold(0.0_f64, |p, s| p.max(s.abs()));
        self.guard = (self.guard + self.release).min(1.0);
        if peak * self.guard > 1.0 {
            self.guard = 1.0 / peak;
        }
        for s in frame.iter_mut() {
            *s = (*s * self.guard).clamp(-1.0, 1.0);
        }
    }
}
