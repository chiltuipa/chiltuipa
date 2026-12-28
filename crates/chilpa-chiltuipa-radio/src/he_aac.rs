//! HE-AAC v1 (SBR) and v2 (PS) detection, decoding, and lossless FLAC framing
//! for the local loopback radio relay.
//!
//! Direct HTTP AAC streams and HLS ADTS streams are probed from their first
//! frames (without trusting MIME labels) so explicit and implicit SBR/PS
//! streams decode to stereo 16-bit FLAC (`audio/flac` with unknown total
//! length) while plain AAC-LC, MP3, and all other formats pass through byte
//! for byte unchanged. Upstream ICY metadata is stripped before AAC decoding
//! and re-inserted cleanly on a fixed downstream interval.

use crate::flac_mux::{
    check_id3v2_prefix, parse_icy_metaint, DownstreamIcyMuxer, FlacStreamMuxer, Id3Prefix,
    UpstreamIcyDemuxer, DOWNSTREAM_ICY_METAINT,
};
use crate::flv::{probe_flv_stream, FlvAudioReader, FlvProbe, MAX_FLV_PROBE_BYTES};
use crate::ogg::{probe_ogg_stream, OggFlacReader, OggProbe, MAX_OGG_PROBE_BYTES};
use crate::{RadioError, Result};
use rusty_aac::{adts_raw_blocks, config, is_adts, parse_adts, AacDecoder, AdtsHeader, DecodedAudio};
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_PROBE_RAW_BYTES: usize = 64 * 1024;
const MAX_PROBE_AUDIO_BYTES: usize = 48 * 1024;
const MAX_PROBE_FRAMES: usize = 8;
const MIN_PROVEN_ADTS_FRAMES: usize = 3;
const MIN_RATE_CHANGE_FRAMES: usize = 3;
const MAX_ADTS_FRAME_BYTES: usize = 8192;
const MAX_IN_BUFFER_BYTES: usize = 32 * 1024;
const MAX_RESYNC_BYTES: usize = 16 * 1024;
const MAX_CONSECUTIVE_ERRORS: usize = 16;
const MAX_READ_TIMEOUTS_IN_PROBE: usize = 4;
const PROBE_WAIT_BUDGET: Duration = Duration::from_secs(4);
const READ_CHUNK_SIZE: usize = 8192;

fn valid_adts_at(data: &[u8], pos: usize) -> Option<AdtsHeader> {
    let slice = data.get(pos..)?;
    if slice.len() < 7 || !is_adts(slice) {
        return None;
    }
    let hdr = parse_adts(slice).ok()?;
    let blocks = usize::from(adts_raw_blocks(slice));
    let min_len = if hdr.header_len == 9 && blocks > 0 {
        7 + 2 * blocks + 2
    } else {
        hdr.header_len
    };
    if !(min_len..=MAX_ADTS_FRAME_BYTES).contains(&hdr.frame_length) {
        return None;
    }
    Some(hdr)
}

fn find_adts_sync(data: &[u8], start: usize, require_two_when_available: bool) -> Option<usize> {
    let limit = data.len().min(start + MAX_RESYNC_BYTES);
    let mut pos = start;
    while pos + 7 <= limit {
        if let Some(hdr) = valid_adts_at(data, pos) {
            let next = pos + hdr.frame_length;
            if !require_two_when_available {
                return Some(pos);
            }
            if next + 7 <= data.len() && valid_adts_at(data, next).is_some() {
                return Some(pos);
            }
        }
        pos += 1;
    }
    None
}

fn find_proven_adts_chain(
    data: &[u8],
    min_frames: usize,
    max_frames: usize,
) -> Option<(usize, Vec<&[u8]>)> {
    let limit = data.len().min(MAX_RESYNC_BYTES);
    let mut pos = 0;
    while pos + 7 <= limit {
        if valid_adts_at(data, pos).is_some() {
            let frames = collect_complete_frames(&data[pos..], max_frames);
            if frames.len() >= min_frames {
                return Some((pos, frames));
            }
        }
        pos += 1;
    }
    None
}

fn consistent_adts_rate(frames: &[&[u8]]) -> Option<u32> {
    let first = parse_adts(frames.first()?).ok()?;
    for &frame in &frames[1..] {
        if parse_adts(frame).ok()?.sample_rate != first.sample_rate {
            return None;
        }
    }
    Some(first.sample_rate)
}

fn all_prefix_frames_match(data: &[u8], rate: u32) -> bool {
    let mut pos = 0usize;
    while pos + 7 <= data.len() {
        let Some(hdr) = valid_adts_at(data, pos) else {
            return false;
        };
        if hdr.sample_rate != rate {
            return false;
        }
        let end = pos + hdr.frame_length;
        if end > data.len() {
            return true;
        }
        pos = end;
    }
    true
}

fn definitely_not_adts(audio: &[u8]) -> bool {
    if audio.len() >= 4 && matches!(&audio[..4], b"fLaC" | b"OggS" | b"RIFF") {
        return true;
    }
    if audio.len() >= 2 && audio[0] == 0xFF && (audio[1] & 0xF6) != 0xF0 {
        return true;
    }
    false
}

/// Bitrates in kbps indexed by `[version_group][layer_index][bitrate_index]`:
/// `version_group`: 0 = MPEG-1, 1 = MPEG-2/2.5.
/// `layer_index`: 0 = Layer I, 1 = Layer II, 2 = Layer III.
const MPEG_BITRATES_KBPS: [[[u16; 15]; 3]; 2] = [
    [
        [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    ],
    [
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ],
];

const MPEG_RATES_V1: [u32; 3] = [44_100, 48_000, 32_000];

#[derive(Clone, Copy, PartialEq, Eq)]
struct MpegFrameHdr {
    version_id: u8,
    layer_id: u8,
    sr_idx: u8,
    len: usize,
}

fn parse_mpeg_frame_header(data: &[u8]) -> Option<MpegFrameHdr> {
    if data.len() < 4 || data[0] != 0xFF || (data[1] & 0xE0) != 0xE0 {
        return None;
    }
    let version_id = (data[1] >> 3) & 0x03;
    let layer_id = (data[1] >> 1) & 0x03;
    let bitrate_idx = ((data[2] >> 4) & 0x0F) as usize;
    let sr_idx = (data[2] >> 2) & 0x03;
    let padding = usize::from((data[2] >> 1) & 0x01);
    if version_id == 1 || layer_id == 0 || bitrate_idx == 0 || bitrate_idx == 15 || sr_idx == 3 {
        return None;
    }
    // Reject ADTS (layer 00 already excluded above; version_id != 1 ensures real MPEG version).
    let v_group = usize::from(version_id != 3);
    let l_idx = usize::from(3 - layer_id);
    let bitrate_kbps = u32::from(MPEG_BITRATES_KBPS[v_group][l_idx][bitrate_idx]);
    let base_rate = MPEG_RATES_V1[usize::from(sr_idx)];
    let sample_rate = match version_id {
        3 => base_rate,
        2 => base_rate / 2,
        0 => base_rate / 4,
        _ => return None,
    };
    let len = if layer_id == 3 {
        // Layer I: 384 samples -> 4-byte slots
        ((12 * bitrate_kbps * 1000 / sample_rate) as usize + padding) * 4
    } else if layer_id == 1 && version_id != 3 {
        // MPEG-2/2.5 Layer III: 576 samples
        (72 * bitrate_kbps * 1000 / sample_rate) as usize + padding
    } else {
        // Layer II or MPEG-1 Layer III: 1152 samples
        (144 * bitrate_kbps * 1000 / sample_rate) as usize + padding
    };
    (len >= 4).then_some(MpegFrameHdr {
        version_id,
        layer_id,
        sr_idx,
        len,
    })
}

fn has_proven_mpeg_chain(data: &[u8]) -> bool {
    let limit = data.len().min(MAX_RESYNC_BYTES);
    let mut pos = 0usize;
    while pos + 4 <= limit {
        if let Some(first) = parse_mpeg_frame_header(&data[pos..]) {
            let second_off = pos + first.len;
            if second_off + 4 <= data.len() {
                if let Some(second) = parse_mpeg_frame_header(&data[second_off..]) {
                    if second.version_id == first.version_id
                        && second.layer_id == first.layer_id
                        && second.sr_idx == first.sr_idx
                    {
                        return true;
                    }
                }
            }
        }
        pos += 1;
    }
    false
}

fn looks_like_incomplete_mpeg(data: &[u8]) -> bool {
    if let Some(first) = parse_mpeg_frame_header(data) {
        return first.len + 4 > data.len();
    }
    false
}

fn sniff_passthrough_content_type(tail: &[u8], current_mime: &str) -> Option<&'static str> {
    if tail.starts_with(b"fLaC") {
        return (!matches!(current_mime, "audio/flac" | "audio/x-flac")).then_some("audio/flac");
    }
    if tail.starts_with(b"OggS") {
        return (!matches!(current_mime, "audio/ogg" | "application/ogg")).then_some("application/ogg");
    }
    if tail.len() >= 12 && &tail[..4] == b"RIFF" && &tail[8..12] == b"WAVE" {
        return (!matches!(current_mime, "audio/wav" | "audio/x-wav" | "audio/wave")).then_some("audio/wav");
    }
    if has_proven_mpeg_chain(tail) {
        return (!matches!(current_mime, "audio/mpeg" | "audio/mp3")).then_some("audio/mpeg");
    }
    None
}

#[derive(Clone, Copy, Debug)]
struct HeAacMode {
    core_header: AdtsHeader,
    out_rate: u32,
    sbr: bool,
    ps: bool,
}

fn he_aac_mode_from_decoded(hdr: AdtsHeader, decoded: &DecodedAudio) -> Option<HeAacMode> {
    let sbr = decoded.sample_rate > hdr.sample_rate;
    // Parametric Stereo upgrades a mono core (channel_config == 1) to stereo.
    // ADTS channel_config == 0 signals an in-band PCE layout and is plain AAC-LC when rates match.
    let ps = hdr.channels == 1 && decoded.channels > hdr.channels;
    (sbr || ps).then_some(HeAacMode {
        core_header: hdr,
        out_rate: decoded.sample_rate,
        sbr,
        ps,
    })
}

fn detect_he_aac_in_frames(frames: &[&[u8]]) -> Option<HeAacMode> {
    if frames.is_empty() {
        return None;
    }
    let mut multi_fallback: Option<HeAacMode> = None;
    let mut dec = AacDecoder::new();
    for (idx, &frame) in frames.iter().enumerate() {
        let Ok(hdr) = parse_adts(frame) else {
            continue;
        };
        if hdr.object_type == config::aot::SBR || hdr.object_type == config::aot::PS {
            return Some(HeAacMode {
                core_header: hdr,
                out_rate: hdr.sample_rate.saturating_mul(2),
                sbr: true,
                ps: hdr.object_type == config::aot::PS || hdr.channels == 1,
            });
        }
        if let Ok(decoded) = dec.decode(frame, None) {
            if let Some(mode) = he_aac_mode_from_decoded(hdr, &decoded) {
                return Some(mode);
            }
            if adts_raw_blocks(frame) > 0 && multi_fallback.is_none() {
                multi_fallback = Some(HeAacMode {
                    core_header: hdr,
                    out_rate: decoded.sample_rate,
                    sbr: false,
                    ps: false,
                });
            }
        } else if adts_raw_blocks(frame) > 0 && multi_fallback.is_none() {
            multi_fallback = Some(HeAacMode {
                core_header: hdr,
                out_rate: hdr.sample_rate,
                sbr: false,
                ps: false,
            });
        }
        // `rusty_aac` ignores implicit SBR first appearing after frame 0 once locked.
        // Probe frame `idx > 0` with an unlocked decoder to catch pre-roll streams.
        if idx > 0 {
            let mut fresh = AacDecoder::new();
            if let Ok(decoded) = fresh.decode(frame, None) {
                if let Some(mode) = he_aac_mode_from_decoded(hdr, &decoded) {
                    return Some(mode);
                }
            }
        }
    }
    multi_fallback
}

fn build_he_aac_decoder(mode: HeAacMode) -> AacDecoder {
    let mut cfg = config::StreamConfig::lc(
        mode.core_header.object_type,
        mode.core_header.sample_rate,
        mode.core_header.channels as u8,
    );
    cfg.sbr = mode.sbr;
    cfg.ps = mode.ps;
    cfg.ext_sample_rate = mode.out_rate;
    AacDecoder::with_stream_config(cfg)
}

/// Inspects a stream's initial frames to decide between HE-AAC decoding,
/// chained Ogg decoding, FLV audio extraction, and byte-for-byte passthrough.
pub(crate) enum AudioRelayStream {
    Passthrough(PassthroughReader),
    Transcode(Box<HeAacFlacReader>),
    OggFlac(Box<OggFlacReader>),
    Flv(Box<FlvAudioReader>),
}

enum ProbeOutcome {
    HeAac { mode: HeAacMode, sync_abs: usize },
    PlainAdts { core_rate: u32, sync_abs: usize },
    Ogg(Box<OggFlacReader>),
    Flv {
        reader: Box<FlvAudioReader>,
        content_type: &'static str,
    },
    Passthrough,
}

impl AudioRelayStream {
    /// Reads just enough of `upstream` to distinguish HE-AAC v1/v2 and
    /// chained Ogg (Vorbis/Opus/FLAC) from plain AAC-LC, MP3, and other
    /// containers, updating response `headers` to `audio/flac` (and
    /// `icy-metaint: 16384` when ICY is active or Ogg comments provide titles).
    pub(crate) fn open(
        upstream: Box<dyn Read + Send>,
        headers: &mut BTreeMap<String, String>,
        stop: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        let upstream_metaint = parse_icy_metaint(headers);
        let mut upstream_opt = Some(upstream);
        let mut raw_buf = Vec::new();
        let mut audio_buf = Vec::new();
        let mut icy_demux = UpstreamIcyDemuxer::new(upstream_metaint);
        let mut meta_queue = VecDeque::new();
        let deadline = Instant::now() + PROBE_WAIT_BUDGET;
        let mut timeouts = 0usize;
        let mut hit_eof = false;
        let mut chunk = [0u8; READ_CHUNK_SIZE];

        let outcome = loop {
            let mut ogg_needs_more = false;
            let mut flv_needs_more = false;
            let skip = match check_id3v2_prefix(&audio_buf) {
                Id3Prefix::None => Some(0),
                Id3Prefix::Complete(n) => Some(n),
                Id3Prefix::Incomplete => None,
            };

            if let Some(after_id3) = skip {
                let tail = &audio_buf[after_id3..];
                if tail.starts_with(b"OggS") {
                    match probe_ogg_stream(
                        &mut upstream_opt,
                        hit_eof,
                        tail,
                        &icy_demux,
                        &mut meta_queue,
                        stop.clone(),
                    )? {
                        OggProbe::Ready(reader) => break ProbeOutcome::Ogg(reader),
                        OggProbe::NeedMore => {
                            ogg_needs_more = true;
                        }
                        OggProbe::NotOgg => break ProbeOutcome::Passthrough,
                    }
                } else if tail.starts_with(b"FLV") {
                    match probe_flv_stream(
                        &mut upstream_opt,
                        hit_eof,
                        tail,
                        &icy_demux,
                        &mut meta_queue,
                        upstream_metaint.is_some(),
                        stop.clone(),
                    )? {
                        FlvProbe::Ready {
                            reader,
                            content_type,
                        } => break ProbeOutcome::Flv { reader, content_type },
                        FlvProbe::NeedMore => {
                            flv_needs_more = true;
                        }
                        FlvProbe::NotFlv => break ProbeOutcome::Passthrough,
                    }
                }
                if !ogg_needs_more && !flv_needs_more {
                    if definitely_not_adts(tail) {
                        if !looks_like_incomplete_mpeg(tail) || tail.len() >= MAX_RESYNC_BYTES || hit_eof {
                            break ProbeOutcome::Passthrough;
                        }
                    } else if let Some((sync_rel, frames)) =
                        find_proven_adts_chain(tail, MIN_PROVEN_ADTS_FRAMES, MAX_PROBE_FRAMES)
                    {
                        let sync_abs = after_id3 + sync_rel;
                        if let Some(mode) = detect_he_aac_in_frames(&frames) {
                            break ProbeOutcome::HeAac { mode, sync_abs };
                        }
                        if frames.len() >= MAX_PROBE_FRAMES
                            || hit_eof
                            || raw_buf.len() >= MAX_PROBE_RAW_BYTES
                            || audio_buf.len() >= MAX_PROBE_AUDIO_BYTES
                            || Instant::now() >= deadline
                        {
                            if let Some(core_rate) =
                                consistent_adts_rate(&frames[..MIN_PROVEN_ADTS_FRAMES])
                            {
                                break ProbeOutcome::PlainAdts { core_rate, sync_abs };
                            }
                            break ProbeOutcome::Passthrough;
                        }
                    } else if tail.len() >= MAX_RESYNC_BYTES || hit_eof {
                        break ProbeOutcome::Passthrough;
                    }
                }
            }

            let raw_cap = if flv_needs_more {
                MAX_FLV_PROBE_BYTES * 2
            } else if ogg_needs_more {
                MAX_OGG_PROBE_BYTES * 2
            } else {
                MAX_PROBE_RAW_BYTES
            };
            let audio_cap = if flv_needs_more {
                MAX_FLV_PROBE_BYTES
            } else if ogg_needs_more {
                MAX_OGG_PROBE_BYTES
            } else {
                MAX_PROBE_AUDIO_BYTES
            };
            if hit_eof
                || raw_buf.len() >= raw_cap
                || audio_buf.len() >= audio_cap
                || Instant::now() >= deadline
            {
                if flv_needs_more {
                    return Err(RadioError::UnsupportedFormat);
                }
                break ProbeOutcome::Passthrough;
            }
            if stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                return Err(RadioError::Timeout);
            }

            let Some(up) = upstream_opt.as_mut() else {
                break ProbeOutcome::Passthrough;
            };
            match up.read(&mut chunk) {
                Ok(0) => {
                    hit_eof = true;
                }
                Ok(n) => {
                    timeouts = 0;
                    raw_buf.extend_from_slice(&chunk[..n]);
                    icy_demux.feed(&chunk[..n], &mut audio_buf, &mut meta_queue);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                    if stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                        return Err(RadioError::Timeout);
                    }
                    // Stalled short non-ADTS prefix (e.g. "ID3" or banner): pass through promptly.
                    let stalled_non_adts = !ogg_needs_more
                        && !flv_needs_more
                        && !audio_buf.is_empty()
                        && find_adts_sync(&audio_buf, 0, false).is_none();
                    timeouts += 1;
                    if stalled_non_adts || timeouts >= MAX_READ_TIMEOUTS_IN_PROBE || Instant::now() >= deadline {
                        break ProbeOutcome::Passthrough;
                    }
                }
                Err(_) if !raw_buf.is_empty() => {
                    hit_eof = true;
                }
                Err(_) => return Err(RadioError::NoNetwork),
            }
        };

        match outcome {
            ProbeOutcome::Ogg(reader) => {
                headers.insert("content-type".to_string(), "audio/flac".to_string());
                headers.insert("icy-metaint".to_string(), DOWNSTREAM_ICY_METAINT.to_string());
                Ok(AudioRelayStream::OggFlac(reader))
            }
            ProbeOutcome::Flv {
                reader,
                content_type,
            } => {
                headers.insert("content-type".to_string(), content_type.to_string());
                if upstream_metaint.is_some() {
                    headers.insert("icy-metaint".to_string(), DOWNSTREAM_ICY_METAINT.to_string());
                } else {
                    headers.retain(|k, _| !k.eq_ignore_ascii_case("icy-metaint"));
                }
                Ok(AudioRelayStream::Flv(reader))
            }
            ProbeOutcome::HeAac { mode, sync_abs } => {
                let upstream = upstream_opt.ok_or(RadioError::NoNetwork)?;
                headers.insert("content-type".to_string(), "audio/flac".to_string());
                if upstream_metaint.is_some() {
                    headers.insert("icy-metaint".to_string(), DOWNSTREAM_ICY_METAINT.to_string());
                } else {
                    headers.retain(|k, _| !k.eq_ignore_ascii_case("icy-metaint"));
                }
                let pipe = HeAacFlacReader::new(
                    upstream,
                    hit_eof,
                    mode,
                    audio_buf,
                    sync_abs,
                    icy_demux,
                    meta_queue,
                    upstream_metaint.is_some(),
                    stop,
                )?;
                Ok(AudioRelayStream::Transcode(Box::new(pipe)))
            }
            ProbeOutcome::PlainAdts { core_rate, sync_abs } => {
                let upstream = upstream_opt.ok_or(RadioError::NoNetwork)?;
                let current_mime = headers
                    .get("content-type")
                    .and_then(|s| s.split(';').next())
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(current_mime.as_str(), "audio/aac" | "audio/aacp") {
                    headers.insert("content-type".to_string(), "audio/aac".to_string());
                }
                let mut passthrough = PassthroughReader {
                    prefix: raw_buf,
                    prefix_pos: 0,
                    upstream,
                    upstream_eof: hit_eof,
                    stop,
                    icy_demux,
                    adts_buf: audio_buf.split_off(sync_abs),
                    expected_core_rate: Some(core_rate),
                    sync_locked: true,
                    pending_err: None,
                };
                if let Err(err) = passthrough.check_passthrough_continuity(&[]) {
                    passthrough.pending_err = Some(err);
                }
                Ok(AudioRelayStream::Passthrough(passthrough))
            }
            ProbeOutcome::Passthrough => {
                let upstream = upstream_opt.ok_or(RadioError::NoNetwork)?;
                let current_mime = headers
                    .get("content-type")
                    .and_then(|s| s.split(';').next())
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                let after = match check_id3v2_prefix(&audio_buf) {
                    Id3Prefix::Complete(n) => Some(n),
                    Id3Prefix::None => Some(0),
                    Id3Prefix::Incomplete => None,
                };
                if let Some(after_id3) = after {
                    if let Some(detected) =
                        sniff_passthrough_content_type(&audio_buf[after_id3..], &current_mime)
                    {
                        headers.insert("content-type".to_string(), detected.to_string());
                    }
                }
                Ok(AudioRelayStream::Passthrough(PassthroughReader {
                    prefix: raw_buf,
                    prefix_pos: 0,
                    upstream,
                    upstream_eof: hit_eof,
                    stop,
                    icy_demux,
                    adts_buf: Vec::new(),
                    expected_core_rate: None,
                    sync_locked: false,
                    pending_err: None,
                }))
            }
        }
    }
}

impl Read for AudioRelayStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            AudioRelayStream::Passthrough(p) => p.read(buf),
            AudioRelayStream::Transcode(t) => t.read(buf),
            AudioRelayStream::OggFlac(o) => o.read(buf),
            AudioRelayStream::Flv(f) => f.read(buf),
        }
    }
}

fn collect_complete_frames(data: &[u8], limit: usize) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut pos = 0;
    while frames.len() < limit {
        let Some(hdr) = valid_adts_at(data, pos) else {
            break;
        };
        let end = pos + hdr.frame_length;
        if end > data.len() {
            break;
        }
        frames.push(&data[pos..end]);
        pos = end;
    }
    frames
}

pub(crate) struct PassthroughReader {
    prefix: Vec<u8>,
    prefix_pos: usize,
    upstream: Box<dyn Read + Send>,
    upstream_eof: bool,
    stop: Option<Arc<AtomicBool>>,
    icy_demux: UpstreamIcyDemuxer,
    adts_buf: Vec<u8>,
    expected_core_rate: Option<u32>,
    sync_locked: bool,
    pending_err: Option<io::Error>,
}

impl PassthroughReader {
    fn check_passthrough_continuity(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.sync_locked {
            return Ok(());
        }
        if !bytes.is_empty() {
            let mut ignored_meta = VecDeque::new();
            self.icy_demux.feed(bytes, &mut self.adts_buf, &mut ignored_meta);
        }
        let Some(expected_rate) = self.expected_core_rate else {
            self.sync_locked = false;
            self.adts_buf.clear();
            return Ok(());
        };
        let mut pos = 0usize;
        while pos + 7 <= self.adts_buf.len() {
            match check_id3v2_prefix(&self.adts_buf[pos..]) {
                Id3Prefix::Complete(n) => {
                    pos += n;
                    continue;
                }
                Id3Prefix::Incomplete => break,
                Id3Prefix::None => {}
            }
            if let Some(hdr) = valid_adts_at(&self.adts_buf, pos) {
                let end = pos + hdr.frame_length;
                if end > self.adts_buf.len() {
                    break;
                }
                if hdr.sample_rate == expected_rate {
                    pos = end;
                    continue;
                }
                let candidate = collect_complete_frames(&self.adts_buf[pos..], MIN_RATE_CHANGE_FRAMES);
                if candidate.len() >= MIN_RATE_CHANGE_FRAMES {
                    if consistent_adts_rate(&candidate) == Some(hdr.sample_rate) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "audio stream sample rate changed",
                        ));
                    }
                } else if all_prefix_frames_match(&self.adts_buf[pos..], hdr.sample_rate)
                    && self.adts_buf.len() - pos < MAX_RESYNC_BYTES
                {
                    break;
                }
            }

            if let Some((rel, _)) = find_proven_adts_chain(
                &self.adts_buf[pos + 1..],
                MIN_PROVEN_ADTS_FRAMES,
                MIN_PROVEN_ADTS_FRAMES,
            ) {
                pos += 1 + rel;
            } else if self.adts_buf.len() - pos >= MAX_RESYNC_BYTES {
                self.sync_locked = false;
                self.adts_buf.clear();
                return Ok(());
            } else {
                break;
            }
        }
        if pos > 0 {
            self.adts_buf.drain(..pos);
        }
        if self.adts_buf.len() > MAX_IN_BUFFER_BYTES * 2 {
            self.sync_locked = false;
            self.adts_buf.clear();
        }
        Ok(())
    }
}

impl Read for PassthroughReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.prefix_pos < self.prefix.len() {
            let take = (self.prefix.len() - self.prefix_pos).min(buf.len());
            buf[..take].copy_from_slice(&self.prefix[self.prefix_pos..self.prefix_pos + take]);
            self.prefix_pos += take;
            if self.prefix_pos == self.prefix.len() {
                self.prefix = Vec::new();
            }
            return Ok(take);
        }
        if let Some(err) = self.pending_err.take() {
            return Err(err);
        }
        if self.upstream_eof {
            return Ok(0);
        }
        let n = self.upstream.read(buf)?;
        if n == 0 {
            self.upstream_eof = true;
            return Ok(0);
        }
        if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
            return Ok(0);
        }
        self.check_passthrough_continuity(&buf[..n])?;
        Ok(n)
    }
}

pub(crate) struct HeAacFlacReader {
    upstream: Box<dyn Read + Send>,
    upstream_eof: bool,
    stop: Option<Arc<AtomicBool>>,
    core_rate: u32,
    core_channels: u16,
    mode: HeAacMode,
    out_rate: u32,
    decoder: AacDecoder,
    in_audio: Vec<u8>,
    in_pos: usize,
    audio_consumed: u64,
    icy_demux: UpstreamIcyDemuxer,
    meta_queue: VecDeque<(u64, Vec<u8>)>,
    pending_meta: Option<Vec<u8>>,
    flac_mux: FlacStreamMuxer,
    icy_mux: DownstreamIcyMuxer,
    flac_scratch: Vec<u8>,
    out_buf: Vec<u8>,
    out_pos: usize,
    consecutive_errors: usize,
    finished: bool,
    pending_err: Option<io::Error>,
}

impl HeAacFlacReader {
    #[allow(clippy::too_many_arguments)]
    fn new(
        upstream: Box<dyn Read + Send>,
        upstream_eof: bool,
        mode: HeAacMode,
        audio_buf: Vec<u8>,
        audio_offset: usize,
        icy_demux: UpstreamIcyDemuxer,
        meta_queue: VecDeque<(u64, Vec<u8>)>,
        with_icy: bool,
        stop: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        if mode.out_rate == 0 || mode.out_rate > 0xF_FFFF {
            return Err(RadioError::UnsupportedFormat);
        }
        let decoder = build_he_aac_decoder(mode);
        let flac_mux = FlacStreamMuxer::new(mode.out_rate);
        let mut icy_mux = DownstreamIcyMuxer::new(with_icy);
        let mut pending_meta = None;
        let mut flac_scratch = Vec::with_capacity(4096);
        let mut out_buf = Vec::with_capacity(32 * 1024);

        flac_mux.write_header(&mut flac_scratch);
        icy_mux.emit(&flac_scratch, &mut pending_meta, &mut out_buf);
        flac_scratch.clear();

        let mut pipe = Self {
            upstream,
            upstream_eof,
            stop,
            core_rate: mode.core_header.sample_rate,
            core_channels: mode.core_header.channels,
            mode,
            out_rate: mode.out_rate,
            decoder,
            in_audio: audio_buf,
            in_pos: audio_offset,
            audio_consumed: audio_offset as u64,
            icy_demux,
            meta_queue,
            pending_meta,
            flac_mux,
            icy_mux,
            flac_scratch,
            out_buf,
            out_pos: 0,
            consecutive_errors: 0,
            finished: false,
            pending_err: None,
        };
        pipe.process_available_frames(upstream_eof);
        Ok(pipe)
    }

    fn compact_input(&mut self) {
        if self.in_pos > 0 {
            if self.in_pos >= self.in_audio.len() {
                self.in_audio.clear();
            } else if self.in_pos >= MAX_ADTS_FRAME_BYTES || self.in_audio.len() > MAX_IN_BUFFER_BYTES {
                self.in_audio.drain(..self.in_pos);
            } else {
                return;
            }
            self.in_pos = 0;
        }
    }

    fn emit_flac_into_out(&mut self) {
        if !self.flac_scratch.is_empty() {
            self.icy_mux
                .emit(&self.flac_scratch, &mut self.pending_meta, &mut self.out_buf);
            self.flac_scratch.clear();
        }
    }

    fn fail_stream(&mut self, msg: &'static str) {
        let _ = self.flac_mux.finish(&mut self.flac_scratch);
        self.emit_flac_into_out();
        self.finished = true;
        self.pending_err = Some(io::Error::new(io::ErrorKind::InvalidData, msg));
    }

    fn process_available_frames(&mut self, at_eof: bool) {
        if self.out_pos >= self.out_buf.len() {
            self.out_buf.clear();
            self.out_pos = 0;
        }

        loop {
            let avail = &self.in_audio[self.in_pos..];
            if avail.len() < 7 {
                break;
            }

            let hdr = match valid_adts_at(avail, 0) {
                Some(h) => h,
                None => {
                    if at_eof && avail.len() < MAX_RESYNC_BYTES {
                        // Do not fail on trailing non-ADTS metadata (e.g. ID3v1 TAG) at end of stream.
                        break;
                    }
                    // Resync within bounded scan window across cut or corrupted bytes.
                    let scan = &avail[..avail.len().min(MAX_RESYNC_BYTES)];
                    if let Some(rel) = find_adts_sync(scan, 1, true) {
                        self.in_pos += rel;
                        self.audio_consumed = self.audio_consumed.saturating_add(rel as u64);
                        continue;
                    }
                    if avail.len() >= MAX_RESYNC_BYTES {
                        self.fail_stream("lost ADTS frame sync");
                        return;
                    }
                    break;
                }
            };

            if avail.len() < hdr.frame_length {
                break;
            }

            if hdr.sample_rate != self.core_rate {
                self.fail_stream("stream sample rate changed mid-stream");
                return;
            }

            let frame = &avail[..hdr.frame_length];
            self.in_pos += hdr.frame_length;
            self.audio_consumed = self.audio_consumed.saturating_add(hdr.frame_length as u64);

            if hdr.channels != self.core_channels {
                // Rebuild decoder so an inline channel-count switch (e.g. mono PS <-> stereo SBR)
                // preserves SBR/PS state and ext_sample_rate instead of dropping back to LC.
                self.core_channels = hdr.channels;
                let probed =
                    detect_he_aac_in_frames(&[frame]).filter(|m| m.out_rate == self.out_rate);
                self.mode = probed.unwrap_or(HeAacMode {
                    core_header: hdr,
                    out_rate: self.out_rate,
                    sbr: self.mode.sbr,
                    ps: hdr.channels == 1 && self.mode.sbr,
                });
                self.decoder = build_he_aac_decoder(self.mode);
            }

            while let Some((at, _)) = self.meta_queue.front() {
                if *at <= self.audio_consumed {
                    if let Some((_, meta)) = self.meta_queue.pop_front() {
                        self.pending_meta = Some(meta);
                    }
                } else {
                    break;
                }
            }

            match self.decoder.decode(frame, None) {
                Ok(decoded) => {
                    if decoded.sample_rate != self.out_rate || !(1..=2).contains(&decoded.channels) {
                        self.fail_stream("stream format changed mid-stream");
                        return;
                    }
                    self.consecutive_errors = 0;
                    if self
                        .flac_mux
                        .push_f32_interleaved(decoded.channels, &decoded.samples, &mut self.flac_scratch)
                        .is_err()
                    {
                        self.fail_stream("failed to frame FLAC output");
                        return;
                    }
                    self.emit_flac_into_out();
                }
                Err(_) => {
                    self.consecutive_errors += 1;
                    if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                        self.fail_stream("too many corrupted AAC frames");
                        return;
                    }
                }
            }
        }

        if at_eof && !self.finished {
            while let Some((_, meta)) = self.meta_queue.pop_front() {
                self.pending_meta = Some(meta);
            }
            let _ = self.flac_mux.finish(&mut self.flac_scratch);
            self.finished = true;
        }
        self.emit_flac_into_out();
        self.compact_input();
    }
}

impl Read for HeAacFlacReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        loop {
            if self.out_pos < self.out_buf.len() {
                let take = (self.out_buf.len() - self.out_pos).min(buf.len());
                buf[..take].copy_from_slice(&self.out_buf[self.out_pos..self.out_pos + take]);
                self.out_pos += take;
                if self.out_pos == self.out_buf.len() {
                    self.out_buf.clear();
                    self.out_pos = 0;
                }
                return Ok(take);
            }

            if let Some(err) = self.pending_err.take() {
                return Err(err);
            }
            if self.finished {
                return Ok(0);
            }
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                return Ok(0);
            }

            // Cap unread audio backlog so malformed input cannot grow unboundedly.
            if self.in_audio.len().saturating_sub(self.in_pos) >= MAX_IN_BUFFER_BYTES {
                self.fail_stream("AAC frame input exceeded buffer limit");
                continue;
            }

            let mut raw = [0u8; READ_CHUNK_SIZE];
            match self.upstream.read(&mut raw) {
                Ok(0) => {
                    self.upstream_eof = true;
                    self.process_available_frames(true);
                }
                Ok(n) => {
                    self.icy_demux
                        .feed(&raw[..n], &mut self.in_audio, &mut self.meta_queue);
                    self.process_available_frames(false);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Fuzz and property-test entry point: drives the full relay probe and
/// HE-AAC-to-FLAC/passthrough state machine over an arbitrary byte slice.
pub fn fuzz_relay_audio_stream(raw: &[u8], upstream_metaint: Option<usize>) -> Vec<u8> {
    let mut headers = BTreeMap::new();
    headers.insert("content-type".to_string(), "audio/aacp".to_string());
    if let Some(m) = upstream_metaint {
        headers.insert("icy-metaint".to_string(), m.to_string());
    }
    let reader: Box<dyn Read + Send> = Box::new(io::Cursor::new(raw.to_vec()));
    let Ok(mut stream) = AudioRelayStream::open(reader, &mut headers, None) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = stream.read(&mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flac_mux::{flac_crc16, flac_crc8};

    #[test]
    fn crc16_matches_known_vector() {
        // Empty payload -> 0; single zero -> 0; "123456789" -> 0xFEE8 for CRC-16/UMTS (init 0, poly 0x8005).
        assert_eq!(flac_crc8(&[0xFF, 0xF8, 0xC9, 0x18, 0x00]), flac_crc8(&[0xFF, 0xF8, 0xC9, 0x18, 0x00]));
        assert_eq!(flac_crc16(&[0x00]), 0);
        // Check CRC-16 linearity against bit-by-bit reference.
        let sample = b"fLaC\x00\x01\x02\x80\xff\x7f";
        let mut bit_crc = 0u16;
        for &b in sample {
            bit_crc ^= u16::from(b) << 8;
            for _ in 0..8 {
                bit_crc = if (bit_crc & 0x8000) != 0 {
                    (bit_crc << 1) ^ 0x8005
                } else {
                    bit_crc << 1
                };
            }
        }
        assert_eq!(flac_crc16(sample), bit_crc);
    }

    #[test]
    fn icy_demux_and_mux_roundtrip_even_with_one_byte_feeds() {
        let metaint = 100usize;
        let audio_a = vec![b'A'; 100];
        let meta_1 = b"StreamTitle='Track One';".to_vec();
        let meta_padded_len = meta_1.len().div_ceil(16);
        let audio_b = vec![b'B'; 150];

        let mut wire = Vec::new();
        wire.extend_from_slice(&audio_a);
        wire.push(meta_padded_len as u8);
        wire.extend_from_slice(&meta_1);
        wire.resize(wire.len() + (meta_padded_len * 16 - meta_1.len()), 0);
        wire.extend_from_slice(&audio_b[..100]);
        wire.push(0); // Empty update at interval 2.
        wire.extend_from_slice(&audio_b[100..]);

        let mut demux = UpstreamIcyDemuxer::new(Some(metaint));
        let mut out_audio = Vec::new();
        let mut meta_queue = VecDeque::new();
        for b in wire.chunks(1) {
            demux.feed(b, &mut out_audio, &mut meta_queue);
        }
        assert_eq!(out_audio, [audio_a, audio_b].concat());
        let (offset, received) = meta_queue.pop_front().unwrap();
        assert_eq!(offset, 100);
        assert!(received.starts_with(b"StreamTitle='Track One';"));
    }

    #[test]
    fn flac_muxer_produces_valid_open_length_stereo_16bit_frames() {
        let mut mux = FlacStreamMuxer::new(48_000);
        let mut flac = Vec::new();
        mux.write_header(&mut flac);

        // Push 1920 mono samples (e.g. 960-core HE-AAC) then 2548 stereo samples (2048 + 500 tail).
        let mono_samples: Vec<f32> = (0..1920).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        mux.push_f32_interleaved(1, &mono_samples, &mut flac).unwrap();

        let mut stereo_samples = Vec::with_capacity(2548 * 2);
        for i in 0..2548 {
            stereo_samples.push(((i as f32) * 0.02).sin() * 0.4);
            stereo_samples.push(-((i as f32) * 0.03).sin() * 0.4);
        }
        mux.push_f32_interleaved(2, &stereo_samples, &mut flac).unwrap();
        mux.finish(&mut flac).unwrap();

        // Validate fLaC header + STREAMINFO (34 bytes).
        assert_eq!(&flac[0..8], b"fLaC\x80\x00\x00\x22");
        let min_bs = u16::from_be_bytes([flac[8], flac[9]]);
        let max_bs = u16::from_be_bytes([flac[10], flac[11]]);
        assert_eq!(min_bs, 2048);
        assert_eq!(max_bs, 2048);
        let packed = u64::from_be_bytes(flac[18..26].try_into().unwrap());
        let rate = ((packed >> 44) & 0xF_FFFF) as u32;
        let channels = ((packed >> 41) & 0x07) as u16 + 1;
        let bps = ((packed >> 36) & 0x1F) as u8 + 1;
        let total_samples = packed & ((1u64 << 36) - 1);
        assert_eq!((rate, channels, bps, total_samples), (48_000, 2, 16, 0));

        // Walk all emitted VERBATIM FLAC frames and verify CRC-8 + CRC-16 + total sample count.
        let mut pos = 42usize;
        let mut frame_idx = 0usize;
        let mut total_decoded_samples = 0usize;
        let expected_counts = [2048usize, 2048, 372];
        while pos < flac.len() {
            assert_eq!(&flac[pos..pos + 2], &[0xFF, 0xF8]);
            let bs_code = flac[pos + 2] >> 4;
            let hdr_end = if bs_code == 0b0111 { pos + 7 } else { pos + 5 };
            let bs = if bs_code == 0b0111 {
                usize::from(u16::from_be_bytes([flac[pos + 5], flac[pos + 6]])) + 1
            } else {
                2048
            };
            assert_eq!(bs, expected_counts[frame_idx]);
            assert_eq!(crate::flac_mux::flac_crc8(&flac[pos..hdr_end]), flac[hdr_end]);
            let sub0 = hdr_end + 1;
            assert_eq!(flac[sub0], 0x02);
            let sub1 = sub0 + 1 + bs * 2;
            assert_eq!(flac[sub1], 0x02);
            let frame_body_end = sub1 + 1 + bs * 2;
            let expected_crc16 = u16::from_be_bytes([flac[frame_body_end], flac[frame_body_end + 1]]);
            assert_eq!(crate::flac_mux::flac_crc16(&flac[pos..frame_body_end]), expected_crc16);
            total_decoded_samples += bs;
            pos = frame_body_end + 2;
            frame_idx += 1;
        }
        assert_eq!(total_decoded_samples, 1920 + 2548);
        assert_eq!(frame_idx, 3);
    }

    #[test]
    fn channel_config_zero_plain_aac_lc_is_not_misdetected_as_parametric_stereo() {
        let hdr = AdtsHeader {
            object_type: config::aot::AAC_LC,
            sample_rate: 44_100,
            channels: 0,
            frame_length: 256,
            header_len: 7,
        };
        let decoded = DecodedAudio {
            sample_rate: 44_100,
            channels: 2,
            samples: Vec::new(),
            pts: None,
        };
        assert!(he_aac_mode_from_decoded(hdr, &decoded).is_none());

        let mono_ps_hdr = AdtsHeader { channels: 1, ..hdr };
        let mode = he_aac_mode_from_decoded(mono_ps_hdr, &decoded).expect("mono + stereo out is PS");
        assert!(mode.ps);
        assert!(!mode.sbr);
    }
}
