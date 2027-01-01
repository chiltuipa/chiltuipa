//! Shared synthetic signals and fake `AudioSource` implementations for tests.
#![allow(dead_code)]
use chilpa_chiltuipa_dj_stream::{AudioFormat, AudioSource, ReadState, Result, StreamSink};
use core::f64::consts::PI;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Simple in-memory interleaved `f64` source.
pub struct MemSource {
    pub format: AudioFormat,
    pub samples: Vec<f64>,
    pub pos: usize,
    pub known_len: bool,
    pub seekable: bool,
}

impl MemSource {
    pub fn new(rate: u32, channels: usize, samples: Vec<f64>) -> Self {
        Self { format: AudioFormat { rate, channels }, samples, pos: 0, known_len: true, seekable: true }
    }

    pub fn unknown_length(mut self) -> Self {
        self.known_len = false;
        self
    }
}

impl AudioSource for MemSource {
    fn format(&self) -> AudioFormat { self.format }

    fn total_frames(&self) -> Option<u64> {
        if self.known_len {
            Some((self.samples.len() / self.format.channels) as u64)
        } else {
            None
        }
    }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        let ch = self.format.channels;
        let total = self.samples.len() / ch;
        if self.pos >= total {
            return ReadState::Ended;
        }
        let want = out.len() / ch;
        let take = want.min(total - self.pos);
        let lo = self.pos * ch;
        let hi = lo + take * ch;
        out[..take * ch].copy_from_slice(&self.samples[lo..hi]);
        self.pos += take;
        ReadState::Frames(take)
    }

    fn seek_frame(&mut self, frame: u64) -> Result<bool> {
        if !self.seekable {
            return Ok(false);
        }
        let total = (self.samples.len() / self.format.channels) as u64;
        self.pos = frame.min(total) as usize;
        Ok(true)
    }
}

/// Source that alternates returning `Waiting` a few times between real chunks.
pub struct SlowSource {
    inner: MemSource,
    waits_per_chunk: usize,
    wait_count: usize,
    max_chunk_frames: usize,
}

impl SlowSource {
    pub fn new(inner: MemSource, waits_per_chunk: usize, max_chunk_frames: usize) -> Self {
        Self { inner, waits_per_chunk, wait_count: 0, max_chunk_frames }
    }
}

impl AudioSource for SlowSource {
    fn format(&self) -> AudioFormat { self.inner.format() }
    fn total_frames(&self) -> Option<u64> { self.inner.total_frames() }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        if self.wait_count < self.waits_per_chunk {
            self.wait_count += 1;
            return ReadState::Waiting;
        }
        self.wait_count = 0;
        let cap = (self.max_chunk_frames * self.inner.format.channels).min(out.len());
        self.inner.read_frames(&mut out[..cap])
    }
}

/// Source that fails abruptly after emitting `fail_after_frames`.
pub struct FailingSource {
    inner: MemSource,
    fail_after_frames: usize,
    emitted: usize,
}

impl FailingSource {
    pub fn new(inner: MemSource, fail_after_frames: usize) -> Self {
        Self { inner, fail_after_frames, emitted: 0 }
    }
}

impl AudioSource for FailingSource {
    fn format(&self) -> AudioFormat { self.inner.format() }
    fn total_frames(&self) -> Option<u64> { self.inner.total_frames() }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        if self.emitted >= self.fail_after_frames {
            return ReadState::Failed("simulated drop".to_string());
        }
        let ch = self.inner.format.channels;
        let remain = (self.fail_after_frames - self.emitted) * ch;
        let limit = out.len().min(remain);
        match self.inner.read_frames(&mut out[..limit]) {
            ReadState::Frames(n) => {
                self.emitted += n;
                ReadState::Frames(n)
            }
            other => other,
        }
    }
}

/// Generates an interleaved stereo sine wave.
pub fn stereo_sine(rate: u32, seconds: f64, freq: f64, amp: f64) -> Vec<f64> {
    let frames = (f64::from(rate) * seconds).round() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let v = amp * (2.0 * PI * freq * i as f64 / f64::from(rate)).sin();
        out.push(v);
        out.push(v);
    }
    out
}

/// Generates a synthetic stereo drum/tone signal with explicit BPM and ending shape.
pub fn synth_song(rate: u32, seconds: f64, bpm: f64, base_hz: f64, amp: f64) -> Vec<f64> {
    let frames = (f64::from(rate) * seconds).round() as usize;
    let beat_s = 60.0 / bpm;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f64 / f64::from(rate);
        let beat_phase = (t % beat_s) / beat_s;
        let kick = (-beat_phase * 25.0).exp() * (2.0 * PI * 65.0 * t).sin() * 0.7;
        let tone = (2.0 * PI * base_hz * t).sin() * 0.3;
        let v = (kick + tone) * amp;
        out.push(v);
        out.push(v);
    }
    out
}

/// Writes an interleaved stereo `f64` buffer as a 16-bit PCM WAV file for CLI/Symphonia tests.
pub fn write_wav_i16(path: &Path, rate: u32, channels: usize, samples: &[f64]) {
    let data_bytes = (samples.len() * 2) as u32;
    let file = File::create(path).unwrap();
    let mut w = BufWriter::new(file);
    let ch = channels as u16;
    let block_align = ch * 2;
    w.write_all(b"RIFF").unwrap();
    w.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    w.write_all(b"WAVEfmt ").unwrap();
    w.write_all(&16u32.to_le_bytes()).unwrap();
    w.write_all(&1u16.to_le_bytes()).unwrap();
    w.write_all(&ch.to_le_bytes()).unwrap();
    w.write_all(&rate.to_le_bytes()).unwrap();
    w.write_all(&(rate * u32::from(block_align)).to_le_bytes()).unwrap();
    w.write_all(&block_align.to_le_bytes()).unwrap();
    w.write_all(&16u16.to_le_bytes()).unwrap();
    w.write_all(b"data").unwrap();
    w.write_all(&data_bytes.to_le_bytes()).unwrap();
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        w.write_all(&v.to_le_bytes()).unwrap();
    }
    w.flush().unwrap();
}

/// Writes an interleaved stereo `f64` buffer as a 24-bit PCM WAV file for bit-identity tests.
pub fn write_wav_i24(path: &Path, rate: u32, channels: usize, samples_i24: &[i32]) {
    let data_bytes = (samples_i24.len() * 3) as u32;
    let file = File::create(path).unwrap();
    let mut w = BufWriter::new(file);
    let ch = channels as u16;
    let block_align = ch * 3;
    w.write_all(b"RIFF").unwrap();
    w.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    w.write_all(b"WAVEfmt ").unwrap();
    w.write_all(&16u32.to_le_bytes()).unwrap();
    w.write_all(&1u16.to_le_bytes()).unwrap();
    w.write_all(&ch.to_le_bytes()).unwrap();
    w.write_all(&rate.to_le_bytes()).unwrap();
    w.write_all(&(rate * u32::from(block_align)).to_le_bytes()).unwrap();
    w.write_all(&block_align.to_le_bytes()).unwrap();
    w.write_all(&24u16.to_le_bytes()).unwrap();
    w.write_all(b"data").unwrap();
    w.write_all(&data_bytes.to_le_bytes()).unwrap();
    for &s in samples_i24 {
        let clamped = s.clamp(-8_388_608, 8_388_607);
        let b = clamped.to_le_bytes();
        w.write_all(&[b[0], b[1], b[2]]).unwrap();
    }
    w.flush().unwrap();
}

/// Computes RMS power of an interleaved slice.
pub fn rms(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f64).sqrt()
}

/// A folder of its own for one test.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chiltuipa-dj-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Keeps what is written.
pub struct CaptureSink<'a>(pub &'a mut Vec<f64>);

impl StreamSink for CaptureSink<'_> {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()> {
        self.0.extend_from_slice(samples);
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<()> { Ok(()) }
}

/// Whether no stretch of silence is longer than `max_silent_frames`.
pub fn has_no_long_silence(samples: &[f64], ch: usize, max_silent_frames: usize) -> bool {
    let mut run = 0usize;
    for frame in samples.chunks_exact(ch) {
        if frame.iter().all(|s| s.abs() < 1e-4) {
            run += 1;
            if run > max_silent_frames {
                return false;
            }
        } else {
            run = 0;
        }
    }
    true
}

/// The power of two tones in the first channel.
pub fn goertzel_pair(samples: &[f64], ch: usize, rate: f64, f1: f64, f2: f64) -> (f64, f64) {
    let g = |freq: f64| -> f64 {
        let w = 2.0 * PI * freq / rate;
        let coeff = 2.0 * w.cos();
        let (mut q1, mut q2) = (0.0, 0.0);
        for frame in samples.chunks_exact(ch) {
            let x = frame[0];
            let q0 = coeff * q1 - q2 + x;
            q2 = q1;
            q1 = q0;
        }
        q1 * q1 + q2 * q2 - q1 * q2 * coeff
    };
    (g(f1), g(f2))
}

/// The largest step from one frame to the next between two places.
pub fn max_step(samples: &[f64], ch: usize, start_frame: usize, end_frame: usize) -> f64 {
    let lo = start_frame.max(1);
    let hi = end_frame.min(samples.len() / ch);
    let mut best = 0.0_f64;
    for f in lo..hi {
        for c in 0..ch {
            let d = (samples[f * ch + c] - samples[(f - 1) * ch + c]).abs();
            if d > best {
                best = d;
            }
        }
    }
    best
}
