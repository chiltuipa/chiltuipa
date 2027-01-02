//! Bounded repeat capture and echo bus for `echo_and_drop` (and any `Repeat` entries).
//!
//! Captured slices never click at their ends. Where one time follows the other, the end of the
//! first and the few milliseconds that lie before the piece in the song are crossed (up to 5 ms),
//! so a loop has no dent at its joints and the hit it begins with stays whole. Where nothing can
//! be crossed, the piece fades in and out within the same time.
//!
//! Repeats marked `without_bass` sum onto a shared wet bus filtered by a 4th-order Linkwitz-Riley
//! high-pass at `chilpa_chiltuipa_mixer::BASS_HZ` (190 Hz), so the filter's tail rings out naturally
//! instead of being truncated at slice boundaries. The others go the way of the old song, also when
//! the bass changes over.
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
/// How long the joint between two times of a piece is, at most.
pub(crate) const JOINT_MS: f64 = 5.0;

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
    /// Interleaved samples: `lead` frames from before the piece, then the piece.
    pub samples: Vec<f64>,
    pub channels: usize,
    /// Frames that lie before the piece in the song: as many as `edge`, or none.
    pub lead: u64,
    /// Length of a joint in frames.
    pub edge: u64,
    /// The first time begins just where the old song ends, and is crossed with what follows there in the old song.
    pub joins: bool,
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

/// The way down in a joint of `edge` frames, at its frame `at`. The way up is what is missing to 1.
fn falling(at: u64, edge: u64) -> f64 { 0.5 * (1.0 + (PI * (at + 1) as f64 / (edge + 1) as f64).cos()) }

impl CapturedRepeat {
    /// Length of the piece in frames.
    pub fn len_frames(&self) -> u64 {
        ((self.samples.len() / self.channels.max(1)) as u64).saturating_sub(self.lead)
    }

    /// Every time that is heard at `clock_frame`: the frame in `samples` and its gain.
    fn heard_at(&self, clock_frame: u64) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (len, lead, edge) = (self.len_frames(), self.lead, self.edge);
        // Counted from where the first time would begin with its lead.
        let since = (clock_frame + lead).checked_sub(self.start_frame).filter(|_| len > 0 && self.times > 0);
        let times = since.map(|since| {
            let most = (since / self.every_frames).min(u64::from(self.times - 1));
            let least = since.saturating_sub(lead + len - 1).div_ceil(self.every_frames);
            (since, least..=most)
        });
        times.into_iter().flat_map(move |(since, times)| times.map(move |k| (since - k * self.every_frames, k))).filter_map(move |(at, k)| {
            if at >= lead + len { return None; }
            // The first time has no room for its lead at the beginning of the change, and none where it takes over.
            let bare = lead == 0 || (k == 0 && (self.joins || self.start_frame < lead));
            let rise = if bare { at.checked_sub(lead)? } else { at };
            let up = if rise < edge { 1.0 - falling(rise, edge) } else { 1.0 };
            let down = (at + edge).checked_sub(lead + len).map_or(1.0, |i| falling(i, edge));
            Some((at as usize, up * down * self.base_gain * self.fade.powi(k as i32 + 1)))
        })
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

/// Per-repeat capture slot keeping only the frames belonging to `[from, to)`, its lead included.
struct CaptureSlot {
    lead: u64,
    edge: u64,
    from: u64,
    to: u64,
    repeat: Repeat,
    samples: Vec<f64>,
}

/// Captures repeat buffers directly per slice so memory stays strictly bounded by
/// `MAX_TOTAL_REPEAT_SAMPLES` even when a slice lies well before `leave.begin`.
pub struct RepeatCapture {
    rate: u32,
    channels: usize,
    slots: Vec<CaptureSlot>,
}

impl RepeatCapture {
    /// Creates a bounded capture buffer after validating repeat entry count, total duration,
    /// clock span, and sample count against `(rate, channels)`.
    pub fn new(change_index: usize, repeats: &[Repeat], rate: u32, channels: usize) -> Result<Self> {
        validate_repeats_for_format(change_index, repeats, rate, channels)?;
        let ch = channels.max(1);
        let rate_f = f64::from(rate);
        let mut slots = Vec::with_capacity(repeats.len());
        for &r in repeats {
            let from = (r.from * rate_f).round().max(0.0) as u64;
            let to = (r.to * rate_f).round().max(from as f64) as u64;
            let edge = ((rate_f * JOINT_MS / 1000.0).round() as u64).min((to - from) / 10).max(1);
            let lead = if from >= edge { edge } else { 0 };
            slots.push(CaptureSlot { lead, edge, from: from - lead, to, repeat: r, samples: Vec::new() });
        }
        Ok(Self { rate, channels: ch, slots })
    }

    pub fn is_empty(&self) -> bool { self.slots.is_empty() }

    /// Feeds interleaved frames from the old song ending at `next_frame` (exclusive).
    pub fn push(&mut self, samples: &[f64], next_frame: u64) {
        if self.slots.is_empty() || samples.is_empty() || self.channels == 0 {
            return;
        }
        let ch = self.channels;
        let frames = samples.len() / ch;
        let first_frame = next_frame.saturating_sub(frames as u64);
        let end_frame = first_frame.saturating_add(frames as u64);
        for slot in &mut self.slots {
            let lo = first_frame.max(slot.from);
            let hi = end_frame.min(slot.to);
            if lo < hi {
                let s = (lo - first_frame) as usize * ch;
                let e = (hi - first_frame) as usize * ch;
                let cap_samples = (slot.to.saturating_sub(slot.from) as usize).saturating_mul(ch);
                // What was not heard of the piece is silence in it, so that the rest keeps its place.
                let missed = (lo - slot.from) as usize * ch;
                if slot.samples.len() < missed { slot.samples.resize(missed, 0.0); }
                let room = cap_samples.saturating_sub(slot.samples.len());
                let take = (e - s).min(room);
                if take > 0 {
                    slot.samples.extend_from_slice(&samples[s..s + take]);
                }
            }
        }
    }

    /// Extracts all captured repeat slices once the old song reaches `leave.begin`. It is heard for
    /// `old_frames` more.
    pub fn finalize(&self, base_gain: f64, old_frames: u64) -> Vec<CapturedRepeat> {
        let rate_f = f64::from(self.rate);
        let captured = self.slots.iter().map(|slot| {
            let start_frame = (slot.repeat.at * rate_f).round().max(0.0) as u64;
            CapturedRepeat {
                samples: slot.samples.clone(),
                channels: self.channels,
                lead: slot.lead,
                edge: slot.edge,
                // Both places are rounded by themselves.
                joins: start_frame.abs_diff(old_frames) <= 1,
                start_frame,
                every_frames: (slot.repeat.every * rate_f).round().max(1.0) as u64,
                times: slot.repeat.times,
                fade: slot.repeat.fade,
                base_gain,
                without_bass: slot.repeat.without_bass,
            }
        });
        captured.collect()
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
    /// `filtered`: the pieces that keep their bass go through a filter behind this bus.
    pub fn new(repeats: Vec<CapturedRepeat>, rate: u32, channels: usize, filtered: bool) -> Self {
        let max_end = repeats.iter().map(CapturedRepeat::end_frame).max().unwrap_or(0);
        let tail_frames = if !repeats.is_empty() && (filtered || repeats.iter().any(|r| r.without_bass)) {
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
            let on_a_piece = clock_frame.checked_sub(r.start_frame).is_some_and(|since| {
                let k = (since / r.every_frames).min(u64::from(r.times.saturating_sub(1)));
                since - k * r.every_frames < r.len_frames()
            });
            if on_a_piece {
                return true;
            }
        }
        false
    }

    /// How many frames of the old song are heard behind its end, crossed with the first time of a piece.
    pub fn joint_frames(&self) -> u64 {
        self.repeats.iter().filter(|r| r.joins && r.len_frames() > 0).map(|r| r.edge).max().unwrap_or(0)
    }

    /// The gain of the old song at frame `at` of that joint.
    pub fn old_in_joint(&self, at: u64) -> f64 { falling(at, self.joint_frames()) }

    /// Sums all pieces heard at `clock_frame`: into `out_frame` those without bass, into `full_frame` those that keep
    /// it (length of both = `channels`).
    pub fn mix_frame(&mut self, clock_frame: u64, out_frame: &mut [f64], full_frame: &mut [f64]) {
        let ch = self.channels.min(8);
        let mut wet = [0.0_f64; 8];
        for r in &self.repeats {
            let to = if r.without_bass { &mut wet[..ch] } else { &mut full_frame[..ch] };
            for (at, gain) in r.heard_at(clock_frame) {
                for (o, s) in to.iter_mut().zip(&r.samples[at * ch..(at + 1) * ch]) {
                    *o += s * gain;
                }
            }
        }
        if self.repeats.iter().any(|r| r.without_bass) {
            self.hp.process_frame(&mut wet[..ch]);
            for (o, w) in out_frame.iter_mut().zip(&wet[..ch]) {
                *o += *w;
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

    /// True while the guard is still lowering level below unity and releasing back to `1.0`.
    pub fn is_active(&self) -> bool { self.guard < 1.0 }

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
