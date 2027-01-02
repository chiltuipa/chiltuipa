//! Shared synthetic signal helpers for `chilpa-chiltuipa-lines` tests.
//! All signals are deterministic arithmetic; no audio files exist in the repository.

use chilpa_chiltuipa_beats::Beat;
use core::f64::consts::TAU;

pub const SR: u32 = 16_000;

/// Adds a harmonic sung tone (fundamental + two formants) over `[from, to)` seconds.
pub fn add_sung(buf: &mut [f32], rate: u32, from: f64, to: f64, f0: f64, amp: f32) {
    let sr = f64::from(rate);
    let a = (from * sr).max(0.0) as usize;
    let b = ((to * sr) as usize).min(buf.len());
    let fade = (0.015 * sr) as usize;
    let mut phase = 0.0_f64;
    for (offset, slot) in buf[a..b].iter_mut().enumerate() {
        let i = a + offset;
        let t = offset as f64 / sr;
        let env = if offset < fade {
            offset as f32 / fade.max(1) as f32
        } else if b - i < fade {
            (b - i) as f32 / fade.max(1) as f32
        } else {
            1.0
        };
        let vib = 1.0 + 0.008 * (TAU * 5.2 * t).sin();
        phase += TAU * (f0 * vib) / sr;
        let s = phase.sin()
            + 0.6 * (2.0 * phase).sin()
            + 0.35 * (3.0 * phase).sin()
            + 0.2 * (4.0 * phase).sin();
        *slot += amp * env * 0.45 * s as f32;
    }
}

/// Adds a sung melody sequence of `(offset_s, dur_s, f0_hz)` notes inside `[0, len)`.
#[allow(dead_code)]
pub fn add_melody(buf: &mut [f32], rate: u32, start: f64, notes: &[(f64, f64, f64)], amp: f32) {
    for &(off, dur, f0) in notes {
        add_sung(buf, rate, start + off, start + off + dur, f0, amp);
    }
}

/// Adds a chordal backing bed (bass root + triad) over `[from, to)` seconds.
pub fn add_chord(buf: &mut [f32], rate: u32, from: f64, to: f64, freqs: &[f64], amp: f32) {
    let sr = f64::from(rate);
    let a = (from * sr).max(0.0) as usize;
    let b = ((to * sr) as usize).min(buf.len());
    let per = amp / freqs.len().max(1) as f32;
    for (offset, slot) in buf[a..b].iter_mut().enumerate() {
        let t = (a + offset) as f64 / sr;
        let mut s = 0.0_f64;
        for &f in freqs {
            s += (TAU * f * t).sin();
        }
        *slot += per * s as f32;
    }
}

/// Adds deterministic pseudo-noise over `[from, to)` seconds, optionally high-pass tilted.
#[allow(dead_code)]
pub fn add_noise(buf: &mut [f32], rate: u32, from: f64, to: f64, amp: f32, seed: u64, high_only: bool) {
    let sr = f64::from(rate);
    let a = (from * sr).max(0.0) as usize;
    let b = ((to * sr) as usize).min(buf.len());
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut prev = 0.0_f32;
    for slot in &mut buf[a..b] {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let r = ((state >> 33) as f32 / (1_u64 << 31) as f32) * 2.0 - 1.0;
        let sample = if high_only {
            let d = r - prev;
            prev = r;
            d * 0.7
        } else {
            r
        };
        *slot += amp * sample;
    }
}

/// Adds a short unpitched percussive vocal-like burst (rap syllable) with broadband harmonics.
#[allow(dead_code)]
pub fn add_rap_syllable(buf: &mut [f32], rate: u32, from: f64, to: f64, amp: f32, seed: u64) {
    let sr = f64::from(rate);
    let a = (from * sr).max(0.0) as usize;
    let b = ((to * sr) as usize).min(buf.len());
    let fade = (0.01 * sr) as usize;
    // Spread energy evenly across 12 semitone pitch classes so chroma is flat (speech-like).
    let freqs: [f64; 12] = [
        220.0, 233.1, 246.9, 261.6, 277.2, 293.7, 311.1, 329.6, 349.2, 370.0, 392.0, 415.3,
    ];
    let mut state = seed.wrapping_add(17);
    for (offset, slot) in buf[a..b].iter_mut().enumerate() {
        let i = a + offset;
        let t = offset as f64 / sr;
        let env = if offset < fade {
            offset as f32 / fade.max(1) as f32
        } else if b - i < fade {
            (b - i) as f32 / fade.max(1) as f32
        } else {
            1.0
        };
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let jitter = ((state >> 40) as f64 / (1_u64 << 24) as f64) * 0.02 - 0.01;
        let mut s = 0.0_f64;
        for (k, &f) in freqs.iter().enumerate() {
            s += (TAU * (f * (1.0 + jitter)) * t + k as f64 * 0.7).sin();
        }
        *slot += amp * env * (s / 12.0) as f32;
    }
}

/// Adds a short exponential kick hit (pitch dropping 130 -> 50 Hz over 120 ms).
#[allow(dead_code)]
pub fn add_kick(buf: &mut [f32], rate: u32, at: f64, amp: f32) {
    let sr = f64::from(rate);
    let a = (at * sr).max(0.0) as usize;
    let len = (0.12 * sr) as usize;
    let b = (a + len).min(buf.len());
    let mut phase = 0.0_f64;
    for (offset, slot) in buf[a..b].iter_mut().enumerate() {
        let u = offset as f64 / len.max(1) as f64;
        let f = 50.0 + 80.0 * (-u * 6.0).exp();
        phase += TAU * f / sr;
        let env = (-u * 5.0).exp() as f32;
        *slot += amp * env * phase.sin() as f32;
    }
}

/// Builds steady 4/4 beats across `[0, duration)` at `bpm`.
pub fn steady_beats(duration: f64, bpm: f64, certainty: f64) -> Vec<Beat> {
    let bl = 60.0 / bpm;
    let mut out = Vec::new();
    let mut k = 0usize;
    while (k as f64) * bl < duration {
        out.push(Beat {
            time: k as f64 * bl,
            place: (k % 4 + 1) as u8,
            certainty,
            place_certainty: certainty * 0.9,
            stretch_certainty: 0.0,
        });
        k += 1;
    }
    out
}

/// Adds a decaying reverb tail after `at` for `tail_s` seconds.
#[allow(dead_code)]
pub fn add_reverb_tail(buf: &mut [f32], rate: u32, at: f64, tail_s: f64, f0: f64, amp: f32) {
    let sr = f64::from(rate);
    let a = (at * sr).max(0.0) as usize;
    let len = (tail_s * sr) as usize;
    let b = (a + len).min(buf.len());
    for (offset, slot) in buf[a..b].iter_mut().enumerate() {
        let u = offset as f64 / len.max(1) as f64;
        let env = (-u * 6.0).exp() as f32;
        let t = offset as f64 / sr;
        let s = (TAU * f0 * t).sin() + 0.4 * (TAU * 2.0 * f0 * t).sin();
        *slot += amp * env * 0.4 * s as f32;
    }
}
