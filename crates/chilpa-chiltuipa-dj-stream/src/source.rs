//! Decoded audio source interface and local file implementation backed by Symphonia.
//!
//! A song is not always a file: servers and plugins arrive behind the same [`AudioSource`]
//! trait without changing the loudness meter, planner or renderer.
use crate::error::{Error, Result};
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{
    Decoder, DecoderOptions, CODEC_TYPE_NULL, CODEC_TYPE_PCM_F32BE, CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64BE,
    CODEC_TYPE_PCM_F64LE,
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Sample rate and channel count of an interleaved stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub rate: u32,
    pub channels: usize,
}

/// Outcome of one pull from an [`AudioSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadState {
    /// Wrote this many interleaved **frames** into the output slice.
    Frames(usize),
    /// No frames are available right now, but the source has not ended.
    Waiting,
    /// The source reached its natural end.
    Ended,
    /// The source failed mid-stream; the caller transitions cleanly without a gap.
    Failed(String),
}

/// Streaming interface for one decoded song.
///
/// Implementations yield interleaved `f64` samples in `[-1.0, 1.0]` (native precision so
/// 24-bit and 32-bit PCM pass through without rounding) and may return [`ReadState::Waiting`],
/// end before [`AudioSource::total_frames`], or report unknown length (`None`).
pub trait AudioSource {
    /// Rate and channel count of the decoded stream.
    fn format(&self) -> AudioFormat;

    /// Total frames if known up front, or `None` for a live/unknown-length source.
    fn total_frames(&self) -> Option<u64>;

    /// Reads up to `out.len() / self.format().channels` interleaved frames.
    fn read_frames(&mut self, out: &mut [f64]) -> ReadState;

    /// Seeks to `frame` if supported. Returns `Ok(true)` when the seek succeeded.
    fn seek_frame(&mut self, frame: u64) -> Result<bool> {
        let _ = frame;
        Ok(false)
    }

    /// Optional display name for diagnostics.
    fn name(&self) -> &str { "<stream>" }
}

    /// Local audio file decoded frame-by-frame with Symphonia (same decoder crate Chilpa uses).
pub struct FileSource {
    name: String,
    format: AudioFormat,
    bits_per_sample: Option<u32>,
    is_float: bool,
    total_frames: Option<u64>,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    /// Residual interleaved samples from the last decoded packet.
    pending: Vec<f64>,
    pending_pos: usize,
    ended: bool,
    /// Frames already emitted before the first seek, used to drop decoder pre-roll cleanly.
    skip_frames: u64,
}

impl FileSource {
    /// Opens a local audio file (FLAC, WAV, AIFF, MP3, AAC/M4A, ALAC, Ogg Vorbis, CAF, MKV).
    pub fn open(path: &Path) -> Result<Self> {
        let display = path.display().to_string();
        let file = File::open(path).map_err(|e| Error::Io(format!("{display}: {e}")))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
            .map_err(|e| Error::Decode(format!("{display}: {e}")))?;
        let reader = probed.format;
        let track = reader
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| Error::NoAudioTrack(display.clone()))?;
        let track_id = track.id;
        let params = track.codec_params.clone();
        let rate = params.sample_rate.ok_or_else(|| Error::Decode(format!("{display}: missing sample rate")))?;
        if !(8_000..=768_000).contains(&rate) {
            return Err(Error::BadRate(rate));
        }
        let channels = params.channels.map(|c| c.count()).unwrap_or(2);
        if !(1..=8).contains(&channels) {
            return Err(Error::BadChannels(channels));
        }
        let is_float = matches!(
            params.codec,
            CODEC_TYPE_PCM_F32LE | CODEC_TYPE_PCM_F32BE | CODEC_TYPE_PCM_F64LE | CODEC_TYPE_PCM_F64BE
        );
        let bits_per_sample = params.bits_per_sample.or(match params.codec {
            CODEC_TYPE_PCM_F32LE | CODEC_TYPE_PCM_F32BE => Some(32),
            CODEC_TYPE_PCM_F64LE | CODEC_TYPE_PCM_F64BE => Some(64),
            _ => None,
        });
        let total_frames = params.n_frames;
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| Error::Decode(format!("{display}: {e}")))?;
        Ok(Self {
            name: display,
            format: AudioFormat { rate, channels },
            bits_per_sample,
            is_float,
            total_frames,
            reader,
            decoder,
            track_id,
            pending: Vec::new(),
            pending_pos: 0,
            ended: false,
            skip_frames: 0,
        })
    }

    /// Source sample bit depth if reported by the container/codec.
    pub fn bits_per_sample(&self) -> Option<u32> { self.bits_per_sample }

    /// True if the source codec is IEEE floating-point PCM.
    pub fn is_float(&self) -> bool { self.is_float }

    fn fill_pending(&mut self) -> ReadState {
        if self.ended {
            return ReadState::Ended;
        }
        loop {
            let packet = match self.reader.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.ended = true;
                    return ReadState::Ended;
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => {
                    self.ended = true;
                    return ReadState::Failed(format!("{}: {e}", self.name));
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(buf) => buf,
                Err(SymError::DecodeError(_)) => continue,
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => {
                    self.ended = true;
                    return ReadState::Failed(format!("{}: {e}", self.name));
                }
            };
            self.pending.clear();
            self.pending_pos = 0;
            copy_interleaved_f64(&decoded, self.format.channels, &mut self.pending);
            let frames = self.pending.len() / self.format.channels;
            if frames == 0 {
                continue;
            }
            if self.skip_frames > 0 {
                let drop = self.skip_frames.min(frames as u64) as usize;
                self.skip_frames -= drop as u64;
                self.pending_pos = drop * self.format.channels;
                if self.pending_pos >= self.pending.len() {
                    continue;
                }
            }
            return ReadState::Frames((self.pending.len() - self.pending_pos) / self.format.channels);
        }
    }
}

impl AudioSource for FileSource {
    fn format(&self) -> AudioFormat { self.format }

    fn total_frames(&self) -> Option<u64> { self.total_frames }

    fn name(&self) -> &str { &self.name }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        let ch = self.format.channels;
        let want_frames = out.len() / ch;
        if want_frames == 0 {
            return ReadState::Frames(0);
        }
        let mut written = 0usize;
        while written < want_frames {
            if self.pending_pos >= self.pending.len() {
                match self.fill_pending() {
                    ReadState::Frames(_) => {}
                    ReadState::Ended => {
                        return if written > 0 { ReadState::Frames(written) } else { ReadState::Ended };
                    }
                    ReadState::Waiting => {
                        return if written > 0 { ReadState::Frames(written) } else { ReadState::Waiting };
                    }
                    ReadState::Failed(m) => {
                        return if written > 0 { ReadState::Frames(written) } else { ReadState::Failed(m) };
                    }
                }
            }
            let avail_samples = self.pending.len() - self.pending_pos;
            let need_samples = (want_frames - written) * ch;
            let take = avail_samples.min(need_samples);
            out[written * ch..written * ch + take]
                .copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + take]);
            self.pending_pos += take;
            written += take / ch;
        }
        ReadState::Frames(written)
    }

    fn seek_frame(&mut self, frame: u64) -> Result<bool> {
        let seconds = frame as f64 / f64::from(self.format.rate);
        let whole = seconds.floor() as u64;
        let frac = (seconds - whole as f64).clamp(0.0, 0.999_999_999);
        let target = SeekTo::Time { time: Time::new(whole, frac), track_id: Some(self.track_id) };
        match self.reader.seek(SeekMode::Accurate, target) {
            Ok(seeked) => {
                self.decoder.reset();
                self.pending.clear();
                self.pending_pos = 0;
                self.ended = false;
                let tb = self.reader.tracks().iter().find(|t| t.id == self.track_id).and_then(|t| t.codec_params.time_base);
                let landed_frame = tb
                    .map(|b| (b.calc_time(seeked.actual_ts).seconds as f64 + b.calc_time(seeked.actual_ts).frac) * f64::from(self.format.rate))
                    .map(|x| x.round() as u64)
                    .unwrap_or(frame);
                self.skip_frames = frame.saturating_sub(landed_frame);
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }
}

/// Copies any Symphonia audio buffer into interleaved `f64` samples without clipping or rounding 24-bit PCM.
fn copy_interleaved_f64(buf: &AudioBufferRef<'_>, channels: usize, out: &mut Vec<f64>) {
    match buf {
        AudioBufferRef::F64(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    let s = b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i];
                    out.push(if s.is_finite() { s } else { 0.0 });
                }
            }
        }
        AudioBufferRef::F32(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    let s = f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]);
                    out.push(if s.is_finite() { s } else { 0.0 });
                }
            }
        }
        AudioBufferRef::S32(b) => {
            let scale = 1.0 / 2_147_483_648.0;
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push(f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) * scale);
                }
            }
        }
        AudioBufferRef::S24(b) => {
            let scale = 1.0 / 8_388_608.0;
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push(f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i].inner()) * scale);
                }
            }
        }
        AudioBufferRef::S16(b) => {
            let scale = 1.0 / 32_768.0;
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push(f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) * scale);
                }
            }
        }
        AudioBufferRef::U8(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push((f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) - 128.0) / 128.0);
                }
            }
        }
        AudioBufferRef::U16(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push((f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) - 32_768.0) / 32_768.0);
                }
            }
        }
        AudioBufferRef::U24(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push((f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i].inner()) - 8_388_608.0) / 8_388_608.0);
                }
            }
        }
        AudioBufferRef::U32(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push((f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) - 2_147_483_648.0) / 2_147_483_648.0);
                }
            }
        }
        AudioBufferRef::S8(b) => {
            let frames = b.frames();
            out.reserve(frames * channels);
            for i in 0..frames {
                for c in 0..channels {
                    out.push(f64::from(b.chan(c.min(b.spec().channels.count().saturating_sub(1)))[i]) / 128.0);
                }
            }
        }
    }
}

/// Converts interleaved frames from `in_ch` to `out_ch`.
///
/// Exact copy when `in_ch == out_ch`. Mono expands identically to all output channels;
/// multichannel folds into stereo using balanced ITU-R coefficients normalized against clipping.
pub fn normalize_channels(input: &[f64], in_ch: usize, out_ch: usize, out: &mut Vec<f64>) {
    if in_ch == 0 || out_ch == 0 {
        return;
    }
    if in_ch == out_ch {
        out.extend_from_slice(input);
        return;
    }
    let frames = input.len() / in_ch;
    out.reserve(frames * out_ch);
    for frame in input.chunks_exact(in_ch) {
        if out_ch == 1 {
            let sum: f64 = frame.iter().copied().sum();
            out.push(sum / in_ch as f64);
        } else if in_ch == 1 {
            let s = frame[0];
            for _ in 0..out_ch {
                out.push(s);
            }
        } else if out_ch == 2 {
            let (l, r) = match in_ch {
                2 => (frame[0], frame[1]),
                3 => {
                    let norm = 1.0 / (1.0 + core::f64::consts::FRAC_1_SQRT_2);
                    ((frame[0] + core::f64::consts::FRAC_1_SQRT_2 * frame[2]) * norm,
                     (frame[1] + core::f64::consts::FRAC_1_SQRT_2 * frame[2]) * norm)
                }
                4 => {
                    let norm = 1.0 / (1.0 + core::f64::consts::FRAC_1_SQRT_2);
                    ((frame[0] + core::f64::consts::FRAC_1_SQRT_2 * frame[2]) * norm,
                     (frame[1] + core::f64::consts::FRAC_1_SQRT_2 * frame[3]) * norm)
                }
                _ => {
                    // 5.1 / 6+ layout: FL, FR, FC, LFE (omitted from fold), SL, SR, ...
                    let c = frame[2] * core::f64::consts::FRAC_1_SQRT_2;
                    let sl = frame.get(4).copied().unwrap_or(0.0) * core::f64::consts::FRAC_1_SQRT_2;
                    let sr = frame.get(5).copied().unwrap_or(0.0) * core::f64::consts::FRAC_1_SQRT_2;
                    let norm = 1.0 / (1.0 + 2.0 * core::f64::consts::FRAC_1_SQRT_2);
                    ((frame[0] + c + sl) * norm, (frame[1] + c + sr) * norm)
                }
            };
            out.push(l);
            out.push(r);
        } else {
            for c in 0..out_ch {
                out.push(frame.get(c).copied().unwrap_or(0.0));
            }
        }
    }
}

/// Mixes interleaved `f64` samples down to mono `f32` for beat and voice analysis.
pub fn downmix_mono_f32(input: &[f64], channels: usize) -> Vec<f32> {
    if channels == 0 {
        return Vec::new();
    }
    let inv = 1.0 / channels as f64;
    input
        .chunks_exact(channels)
        .map(|frame| (frame.iter().copied().sum::<f64>() * inv) as f32)
        .collect()
}
