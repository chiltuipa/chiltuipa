//! Decoded audio source interface and local file implementation backed by Symphonia.
//!
//! A song is not always a file: servers and plugins arrive behind the same [`AudioSource`]
//! trait without changing the loudness meter, planner or renderer.
use crate::error::{Error, Result};
use crate::wav::SampleOut;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{
    CodecType, Decoder, DecoderOptions, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_NULL, CODEC_TYPE_PCM_F32BE,
    CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64BE, CODEC_TYPE_PCM_F64LE, CODEC_TYPE_PCM_S16BE, CODEC_TYPE_PCM_S16LE,
    CODEC_TYPE_PCM_S24BE, CODEC_TYPE_PCM_S24LE, CODEC_TYPE_PCM_S32BE, CODEC_TYPE_PCM_S32LE, CODEC_TYPE_PCM_S8,
    CODEC_TYPE_PCM_U16BE, CODEC_TYPE_PCM_U16LE, CODEC_TYPE_PCM_U24BE, CODEC_TYPE_PCM_U24LE, CODEC_TYPE_PCM_U32BE,
    CODEC_TYPE_PCM_U32LE, CODEC_TYPE_PCM_U8,
};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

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

    /// Total duration in seconds if known up front (converted with the track's time base).
    fn total_duration_seconds(&self) -> Option<f64> {
        let rate = self.format().rate;
        if rate == 0 {
            return None;
        }
        self.total_frames().map(|f| f as f64 / f64::from(rate))
    }

    /// True only when [`total_duration_seconds`](Self::total_duration_seconds) is an exact
    /// length (not an estimate from a few lossy frames).
    fn duration_is_exact(&self) -> bool { false }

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

/// Converts Symphonia's `n_frames` to seconds using `time_base` when available.
///
/// Containers such as MKV/MKA and MP4/M4A store `n_frames` in track time-base units
/// (for example milliseconds) rather than audio samples at `rate`.
pub fn duration_from_params(n_frames: Option<u64>, time_base: Option<TimeBase>, rate: u32) -> Option<f64> {
    let n = n_frames?;
    if let Some(tb) = time_base {
        if tb.numer == 0 || tb.denom == 0 {
            return None;
        }
        let t = tb.calc_time(n);
        Some(t.seconds as f64 + t.frac)
    } else if rate > 0 {
        Some(n as f64 / f64::from(rate))
    } else {
        None
    }
}

/// Extracts bit depth from an Apple Lossless (`alac`) magic cookie (`ALACSpecificConfig`).
///
/// Accepts both the bare 24-byte `ALACSpecificConfig` (bit depth at byte 5) and a full
/// 36-byte `alac` atom box (bit depth at byte 17).
pub fn alac_bits_from_extra_data(extra: &[u8]) -> Option<u32> {
    let depth = if extra.len() >= 36 && &extra[4..8] == b"alac" {
        extra[17]
    } else if extra.len() >= 24 {
        extra[5]
    } else {
        return None;
    };
    match depth {
        16 | 20 | 24 | 32 => Some(u32::from(depth)),
        _ => None,
    }
}

/// Container families whose reported header duration may not match the full decoded stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// ISO BMFF / MP4 / M4A / MOV (fragmented files report 0 or only the first part in `mdhd`).
    Mp4,
    /// Ogg container (chained logical streams report only the first stream's granule length).
    Ogg,
    /// Any other container format.
    Other,
}

/// Detects the container family from the first bytes of a file (ignoring its extension).
pub fn detect_container_kind(head: &[u8]) -> ContainerKind {
    if head.len() >= 3 && &head[..3] == b"ID3" {
        return ContainerKind::Other;
    }
    if head.len() >= 4 {
        if &head[..4] == b"OggS" {
            return ContainerKind::Ogg;
        }
        if matches!(&head[..4], b"RIFF" | b"RF64" | b"FORM" | b"fLaC" | b"caff" | b"\x1a\x45\xdf\xa3") {
            return ContainerKind::Other;
        }
    }
    if head.len() >= 8
        && matches!(
            &head[4..8],
            b"ftyp" | b"moov" | b"moof" | b"styp" | b"free" | b"skip" | b"wide" | b"mdat" | b"uuid"
        )
    {
        return ContainerKind::Mp4;
    }
    ContainerKind::Other
}

/// True only when the container and codec guarantee `total_duration` is the exact
/// decoded length rather than an estimate, zero, or a first-part/header-only value.
pub fn is_duration_exact(
    is_lossless: bool,
    container: ContainerKind,
    n_frames: Option<u64>,
    total_duration: Option<f64>,
) -> bool {
    if !is_lossless || matches!(container, ContainerKind::Mp4 | ContainerKind::Ogg) {
        return false;
    }
    n_frames.is_some_and(|n| n > 0) && total_duration.is_some_and(|d| d.is_finite() && d > 0.0)
}

/// True for lossless codecs whose bit depth must not be silently truncated to 16-bit in `pass`.
fn is_lossless_codec(codec: CodecType) -> bool {
    matches!(
        codec,
        CODEC_TYPE_FLAC
            | CODEC_TYPE_ALAC
            | CODEC_TYPE_PCM_S8
            | CODEC_TYPE_PCM_S16LE
            | CODEC_TYPE_PCM_S16BE
            | CODEC_TYPE_PCM_S24LE
            | CODEC_TYPE_PCM_S24BE
            | CODEC_TYPE_PCM_S32LE
            | CODEC_TYPE_PCM_S32BE
            | CODEC_TYPE_PCM_U8
            | CODEC_TYPE_PCM_U16LE
            | CODEC_TYPE_PCM_U16BE
            | CODEC_TYPE_PCM_U24LE
            | CODEC_TYPE_PCM_U24BE
            | CODEC_TYPE_PCM_U32LE
            | CODEC_TYPE_PCM_U32BE
            | CODEC_TYPE_PCM_F32LE
            | CODEC_TYPE_PCM_F32BE
            | CODEC_TYPE_PCM_F64LE
            | CODEC_TYPE_PCM_F64BE
    )
}

/// Chooses the output sample encoding (and optional warning) for `pass`.
pub fn choose_pass_sample_out(
    bits_per_sample: Option<u32>,
    is_float: bool,
    is_lossless: bool,
    float_wav: bool,
) -> (SampleOut, Option<&'static str>) {
    if float_wav {
        return (SampleOut::F32, None);
    }
    if is_float {
        if bits_per_sample.unwrap_or(32) > 32 {
            return (
                SampleOut::F32,
                Some("warning: 64-bit float input written as 32-bit float; output is not bit-identical"),
            );
        }
        return (SampleOut::F32, None);
    }
    match bits_per_sample {
        Some(bits) if bits > 24 => (
            SampleOut::F32,
            Some("warning: integer input above 24-bit written as 32-bit float; output may lose precision"),
        ),
        Some(bits) if bits > 16 => (SampleOut::I24, None),
        Some(_) => (SampleOut::I16, None),
        None if is_lossless => (
            SampleOut::F32,
            Some("warning: lossless input has no stated bit depth; written as 32-bit float"),
        ),
        None => (SampleOut::I16, None),
    }
}

/// Local audio file decoded frame-by-frame with Symphonia (same decoder crate Chilpa uses).
pub struct FileSource {
    name: String,
    format: AudioFormat,
    bits_per_sample: Option<u32>,
    is_float: bool,
    is_lossless: bool,
    total_frames: Option<u64>,
    total_duration: Option<f64>,
    duration_exact: bool,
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
        let mut file = File::open(path).map_err(|e| Error::Io(format!("{display}: {e}")))?;
        let mut head = [0u8; 16];
        let head_len = file.read(&mut head).map_err(|e| Error::Io(format!("{display}: {e}")))?;
        file.seek(SeekFrom::Start(0)).map_err(|e| Error::Io(format!("{display}: {e}")))?;
        let container = detect_container_kind(&head[..head_len]);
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
        let is_lossless = is_lossless_codec(params.codec);
        let bits_per_sample = params
            .bits_per_sample
            .or_else(|| {
                if params.codec == CODEC_TYPE_ALAC {
                    params.extra_data.as_deref().and_then(alac_bits_from_extra_data)
                } else {
                    None
                }
            })
            .or(match params.codec {
                CODEC_TYPE_PCM_F32LE | CODEC_TYPE_PCM_F32BE => Some(32),
                CODEC_TYPE_PCM_F64LE | CODEC_TYPE_PCM_F64BE => Some(64),
                _ => None,
            });
        let total_duration = duration_from_params(params.n_frames, params.time_base, rate);
        let total_frames = match (params.n_frames, params.time_base, total_duration) {
            (Some(n), Some(tb), _) if tb.numer == 1 && tb.denom == rate => Some(n),
            (_, _, Some(sec)) => Some((sec * f64::from(rate)).round() as u64),
            _ => None,
        };
        let duration_exact = is_duration_exact(is_lossless, container, params.n_frames, total_duration);
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| Error::Decode(format!("{display}: {e}")))?;
        Ok(Self {
            name: display,
            format: AudioFormat { rate, channels },
            bits_per_sample,
            is_float,
            is_lossless,
            total_frames,
            total_duration,
            duration_exact,
            reader,
            decoder,
            track_id,
            pending: Vec::new(),
            pending_pos: 0,
            ended: false,
            skip_frames: 0,
        })
    }

    /// Source sample bit depth if reported by the container/codec (or ALAC config).
    pub fn bits_per_sample(&self) -> Option<u32> { self.bits_per_sample }

    /// True if the source codec is IEEE floating-point PCM.
    pub fn is_float(&self) -> bool { self.is_float }

    /// True if the source codec is lossless PCM/FLAC/ALAC.
    pub fn is_lossless(&self) -> bool { self.is_lossless }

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

    fn total_duration_seconds(&self) -> Option<f64> { self.total_duration }

    fn duration_is_exact(&self) -> bool { self.duration_exact }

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
