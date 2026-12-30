//! Decode a local audio file to mono `f32` at [`TARGET_SR`] using `symphonia`.
//!
//! For tracks at least [`SHORT_TRACK_SECS`] long, decodes a [`WINDOW_SECS`]
//! centered slice (skipping intros and outros). Shorter tracks are decoded in full.

use crate::{SHORT_TRACK_SECS, TARGET_SR, WINDOW_SECS};
use std::fmt;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Maximum output sample count (~45 s safety cap at 22 050 Hz).
const MAX_OUTPUT_SAMPLES: usize = (TARGET_SR as usize) * 45;
/// Maximum input sample rate accepted (384 kHz covers high-res PCM/DXD).
const MAX_SAMPLE_RATE: u32 = 384_000;
/// Maximum channel count accepted from a single decoded packet.
const MAX_CHANNELS: usize = 32;
/// Maximum frame capacity accepted when allocating a transient `SampleBuffer`.
const MAX_PACKET_CAPACITY: usize = 1_048_576;
/// Maximum transient mono input samples (~48 MB at 4 bytes/sample).
const MAX_SRC_SAMPLES: usize = 12_000_000;

#[derive(Debug)]
pub enum DecodeError {
    Io(std::io::Error),
    NoAudioTrack,
    UnknownSampleRate,
    LimitExceeded(&'static str),
    Format(SymphoniaError),
    Empty,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::NoAudioTrack => f.write_str("no supported audio track"),
            Self::UnknownSampleRate => f.write_str("missing sample rate"),
            Self::LimitExceeded(msg) => write!(f, "decode limit exceeded: {msg}"),
            Self::Format(e) => write!(f, "decode error: {e}"),
            Self::Empty => f.write_str("no decoded audio samples"),
        }
    }
}

impl std::error::Error for DecodeError {}

fn validate_sample_rate(src_sr: u32) -> crate::Result<u32, DecodeError> {
    if src_sr == 0 {
        return Err(DecodeError::UnknownSampleRate);
    }
    if src_sr > MAX_SAMPLE_RATE {
        return Err(DecodeError::LimitExceeded("sample rate exceeds cap"));
    }
    Ok(src_sr)
}

fn validate_packet_limits(channels: usize, capacity: usize) -> crate::Result<usize, DecodeError> {
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(DecodeError::LimitExceeded("channel count exceeds cap"));
    }
    if capacity > MAX_PACKET_CAPACITY {
        return Err(DecodeError::LimitExceeded("packet capacity exceeds cap"));
    }
    Ok(channels)
}

fn compute_max_src_samples(want_secs: f64, src_sr: u32) -> crate::Result<usize, DecodeError> {
    if !want_secs.is_finite() || want_secs < 0.0 {
        return Err(DecodeError::LimitExceeded("invalid window duration"));
    }
    let raw = (want_secs * src_sr as f64).ceil() + src_sr as f64;
    if !raw.is_finite() || raw > MAX_SRC_SAMPLES as f64 {
        return Err(DecodeError::LimitExceeded("source sample count exceeds cap"));
    }
    Ok(raw as usize)
}

/// Decoded mono audio at [`TARGET_SR`].
#[derive(Clone, Debug)]
pub struct DecodedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// Decodes a local audio file to mono `f32` at [`TARGET_SR`].
pub fn decode_window(path: &Path) -> Result<DecodedAudio, DecodeError> {
    let file = File::open(path).map_err(DecodeError::Io)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(DecodeError::Format)?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or(DecodeError::NoAudioTrack)?;

    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let src_sr = validate_sample_rate(codec_params.sample_rate.ok_or(DecodeError::UnknownSampleRate)?)?;
    let total_secs = match (codec_params.n_frames, codec_params.time_base) {
        (Some(frames), Some(tb)) => {
            let t = tb.calc_time(frames);
            t.seconds as f64 + t.frac
        }
        (Some(frames), None) => frames as f64 / src_sr as f64,
        _ => 0.0,
    };

    let want_secs = if total_secs >= SHORT_TRACK_SECS as f64 {
        let start_secs = ((total_secs - WINDOW_SECS as f64) * 0.5).max(0.0);
        let whole = start_secs.trunc() as u64;
        let frac = start_secs - whole as f64;
        // Seek failure is non-fatal: fall back to decoding from the start.
        let _ = format.seek(
            SeekMode::Coarse,
            SeekTo::Time {
                time: Time::new(whole, frac),
                track_id: Some(track_id),
            },
        );
        WINDOW_SECS as f64
    } else if total_secs > 0.0 {
        total_secs.min(SHORT_TRACK_SECS as f64)
    } else {
        WINDOW_SECS as f64
    };

    let target_len = ((want_secs * TARGET_SR as f64).round() as usize).clamp(1, MAX_OUTPUT_SAMPLES);
    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(DecodeError::Format)?;

    let max_src_samples = compute_max_src_samples(want_secs, src_sr)?;
    let mut mono = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        if mono.len() >= max_src_samples {
            break;
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = validate_packet_limits(spec.channels.count(), decoded.capacity())?;
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }
        let needed = frames
            .checked_mul(channels)
            .ok_or(DecodeError::LimitExceeded("packet sample count overflow"))?;
        if needed > MAX_PACKET_CAPACITY.saturating_mul(MAX_CHANNELS) {
            return Err(DecodeError::LimitExceeded("packet buffer exceeds cap"));
        }
        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        if buf.len() < needed {
            *buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let interleaved = buf.samples();
        let inv_ch = 1.0 / channels as f32;
        let remaining = max_src_samples - mono.len();
        for frame in interleaved.chunks_exact(channels).take(remaining) {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum * inv_ch);
        }
    }

    if mono.is_empty() {
        return Err(DecodeError::Empty);
    }

    let mut samples = resample_linear(&mono, src_sr, TARGET_SR);
    if samples.len() > target_len {
        samples.truncate(target_len);
    }
    Ok(DecodedAudio { samples, sample_rate: TARGET_SR })
}

/// Simple linear resampler adequate for music-similarity features up to 11 kHz Nyquist.
pub fn resample_linear(input: &[f32], src_sr: u32, dst_sr: u32) -> Vec<f32> {
    if input.is_empty() || src_sr == 0 || dst_sr == 0 {
        return Vec::new();
    }
    if src_sr == dst_sr {
        return input.to_vec();
    }
    let ratio = src_sr as f64 / dst_sr as f64;
    let out_len = ((input.len() as f64) / ratio).round() as usize;
    let out_len = out_len.clamp(1, MAX_OUTPUT_SAMPLES);
    let mut out = Vec::with_capacity(out_len);
    let last = input.len() - 1;
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        if idx >= last {
            out.push(input[last]);
        } else {
            let frac = (pos - idx as f64) as f32;
            out.push(input[idx] + frac * (input[idx + 1] - input[idx]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_rate_validation_enforces_bounds() {
        assert!(matches!(validate_sample_rate(0), Err(DecodeError::UnknownSampleRate)));
        assert!(matches!(
            validate_sample_rate(MAX_SAMPLE_RATE + 1),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert_eq!(validate_sample_rate(TARGET_SR).unwrap(), TARGET_SR);
        assert_eq!(validate_sample_rate(MAX_SAMPLE_RATE).unwrap(), MAX_SAMPLE_RATE);
    }

    #[test]
    fn packet_limits_reject_excessive_channels_and_capacity() {
        assert!(matches!(
            validate_packet_limits(0, 1024),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert!(matches!(
            validate_packet_limits(MAX_CHANNELS + 1, 1024),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert!(matches!(
            validate_packet_limits(2, MAX_PACKET_CAPACITY + 1),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert_eq!(validate_packet_limits(2, 4096).unwrap(), 2);
        assert_eq!(
            validate_packet_limits(MAX_CHANNELS, MAX_PACKET_CAPACITY).unwrap(),
            MAX_CHANNELS
        );
    }

    #[test]
    fn max_src_samples_rejects_oversized_or_invalid_windows() {
        assert!(matches!(
            compute_max_src_samples(f64::NAN, 44_100),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert!(matches!(
            compute_max_src_samples(-1.0, 44_100),
            Err(DecodeError::LimitExceeded(_))
        ));
        assert!(matches!(
            compute_max_src_samples(45.0, MAX_SAMPLE_RATE),
            Err(DecodeError::LimitExceeded(_))
        ));
        let ok = compute_max_src_samples(30.0, 44_100).unwrap();
        assert_eq!(ok, 31 * 44_100);
        assert!(ok <= MAX_SRC_SAMPLES);
    }
}
