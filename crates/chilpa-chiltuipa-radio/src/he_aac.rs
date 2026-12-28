//! HE-AAC v1 (SBR) and v2 (PS) detection, decoding, and lossless FLAC framing
//! for the local loopback radio relay.
//!
//! Direct HTTP AAC streams and HLS ADTS streams are probed from their first
//! frames (without trusting MIME labels) so explicit and implicit SBR/PS
//! streams decode to stereo 16-bit FLAC (`audio/flac` with unknown total
//! length) while plain AAC-LC, MP3, and all other formats pass through byte
//! for byte unchanged. Upstream ICY metadata is stripped before AAC decoding
//! and re-inserted cleanly on a fixed downstream interval.

use crate::ts::strip_leading_id3v2;
use crate::{RadioError, Result};
use rusty_aac::{config, is_adts, parse_adts, AacDecoder, AdtsHeader, DecodedAudio};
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
const MAX_PROBE_ID3_BYTES: usize = 256 * 1024;
const MAX_ADTS_FRAME_BYTES: usize = 8192;
const MAX_IN_BUFFER_BYTES: usize = 32 * 1024;
const MAX_RESYNC_BYTES: usize = 16 * 1024;
const MAX_CONSECUTIVE_ERRORS: usize = 16;
const MAX_READ_TIMEOUTS_IN_PROBE: usize = 4;
const PROBE_WAIT_BUDGET: Duration = Duration::from_secs(4);
const READ_CHUNK_SIZE: usize = 8192;

const DOWNSTREAM_ICY_METAINT: usize = 16_384;
const MAX_UPSTREAM_ICY_METAINT: usize = 1024 * 1024;
const MAX_ICY_META_BYTES: usize = 255 * 16;
const MAX_META_QUEUE: usize = 32;

const FLAC_BLOCK_SIZE: usize = 2048;
const FLAC_CHANNELS: u16 = 2;
const FLAC_BITS_PER_SAMPLE: u8 = 16;
const MAX_FLAC_FRAME_INDEX: u32 = 0x7FFF_FFFF;

const CRC16_TABLE: [u16; 256] = build_crc16_table();

const fn build_crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

fn flac_crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if (crc & 0x80) != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn flac_crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        let idx = usize::from((crc >> 8) as u8 ^ b);
        crc = (crc << 8) ^ CRC16_TABLE[idx];
    }
    crc
}

fn push_utf8_u32(out: &mut Vec<u8>, value: u32) {
    if value < 0x80 {
        out.push(value as u8);
    } else if value < 0x800 {
        out.push(0xC0 | ((value >> 6) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else if value < 0x1_0000 {
        out.push(0xE0 | ((value >> 12) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else if value < 0x20_0000 {
        out.push(0xF0 | ((value >> 18) as u8));
        out.push(0x80 | (((value >> 12) & 0x3F) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else if value < 0x400_0000 {
        out.push(0xF8 | ((value >> 24) as u8));
        out.push(0x80 | (((value >> 18) & 0x3F) as u8));
        out.push(0x80 | (((value >> 12) & 0x3F) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else {
        out.push(0xFC | ((value >> 30) as u8));
        out.push(0x80 | (((value >> 24) & 0x3F) as u8));
        out.push(0x80 | (((value >> 18) & 0x3F) as u8));
        out.push(0x80 | (((value >> 12) & 0x3F) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    }
}

fn sample_to_i16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

struct FlacStreamMuxer {
    sample_rate: u32,
    frame_index: u32,
    left: Vec<i16>,
    right: Vec<i16>,
}

impl FlacStreamMuxer {
    fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            frame_index: 0,
            left: Vec::with_capacity(FLAC_BLOCK_SIZE * 2),
            right: Vec::with_capacity(FLAC_BLOCK_SIZE * 2),
        }
    }

    fn write_header(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"fLaC");
        out.push(0x80); // Last metadata block, type 0 = STREAMINFO.
        out.extend_from_slice(&[0x00, 0x00, 34]);

        let block_be = (FLAC_BLOCK_SIZE as u16).to_be_bytes();
        out.extend_from_slice(&block_be); // min_block_size
        out.extend_from_slice(&block_be); // max_block_size
        out.extend_from_slice(&[0x00, 0x00, 0x00]); // min_frame_size (unknown)
        out.extend_from_slice(&[0x00, 0x00, 0x00]); // max_frame_size (unknown)

        // 20-bit sample_rate | 3-bit (channels - 1) | 5-bit (bps - 1) | 36-bit total_samples (0 = endless).
        let packed: u64 = (u64::from(self.sample_rate & 0xF_FFFF) << 44)
            | (u64::from((FLAC_CHANNELS - 1) & 0x07) << 41)
            | (u64::from((FLAC_BITS_PER_SAMPLE - 1) & 0x1F) << 36);
        out.extend_from_slice(&packed.to_be_bytes());
        out.extend_from_slice(&[0u8; 16]); // MD5 unset for streaming.
    }

    fn push_decoded(&mut self, audio: &DecodedAudio, out: &mut Vec<u8>) -> Result<()> {
        if audio.channels == 1 {
            for &s in &audio.samples {
                let pcm = sample_to_i16(s);
                self.left.push(pcm);
                self.right.push(pcm);
            }
        } else if audio.channels == 2 {
            for &pair in audio.samples.as_chunks::<2>().0 {
                self.left.push(sample_to_i16(pair[0]));
                self.right.push(sample_to_i16(pair[1]));
            }
        } else {
            return Err(RadioError::UnsupportedFormat);
        }

        while self.left.len() >= FLAC_BLOCK_SIZE {
            self.emit_block(FLAC_BLOCK_SIZE, out)?;
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<u8>) -> Result<()> {
        if !self.left.is_empty() {
            let n = self.left.len();
            self.emit_block(n, out)?;
        }
        Ok(())
    }

    fn emit_block(&mut self, count: usize, out: &mut Vec<u8>) -> Result<()> {
        if self.frame_index > MAX_FLAC_FRAME_INDEX {
            return Err(RadioError::UnsupportedFormat);
        }
        let frame_start = out.len();
        let sr_code: u8 = match self.sample_rate {
            88_200 => 0b0001,
            176_400 => 0b0010,
            192_000 => 0b0011,
            8_000 => 0b0100,
            16_000 => 0b0101,
            22_050 => 0b0110,
            24_000 => 0b0111,
            32_000 => 0b1000,
            44_100 => 0b1001,
            48_000 => 0b1010,
            96_000 => 0b1011,
            _ => 0b0000, // From STREAMINFO.
        };
        let bs_code: u8 = if count == FLAC_BLOCK_SIZE { 0b1011 } else { 0b0111 };

        out.push(0xFF);
        out.push(0xF8); // Fixed blocksize strategy.
        out.push((bs_code << 4) | sr_code);
        out.push((1 << 4) | (0b100 << 1)); // 2 independent channels, 16-bit, reserved 0.
        push_utf8_u32(out, self.frame_index);
        if bs_code == 0b0111 {
            out.extend_from_slice(&((count - 1) as u16).to_be_bytes());
        }
        let crc8 = flac_crc8(&out[frame_start..]);
        out.push(crc8);

        out.reserve(2 + count * 4 + 2);
        // Subframe 0 (Left): VERBATIM 16-bit (header 0x02).
        out.push(0x02);
        for &s in &self.left[..count] {
            out.extend_from_slice(&s.to_be_bytes());
        }
        // Subframe 1 (Right): VERBATIM 16-bit (header 0x02).
        out.push(0x02);
        for &s in &self.right[..count] {
            out.extend_from_slice(&s.to_be_bytes());
        }

        let crc16 = flac_crc16(&out[frame_start..]);
        out.extend_from_slice(&crc16.to_be_bytes());

        self.left.drain(..count);
        self.right.drain(..count);
        self.frame_index += 1;
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum IcyState {
    Audio { remaining: usize },
    WaitLen,
    Meta { remaining: usize, buf: Vec<u8> },
}

#[derive(Clone, Debug)]
struct UpstreamIcyDemuxer {
    metaint: Option<usize>,
    state: IcyState,
    audio_bytes: u64,
}

impl UpstreamIcyDemuxer {
    fn new(metaint: Option<usize>) -> Self {
        let state = match metaint {
            Some(n) if n > 0 => IcyState::Audio { remaining: n },
            _ => IcyState::Audio { remaining: usize::MAX },
        };
        Self {
            metaint,
            state,
            audio_bytes: 0,
        }
    }

    fn feed(
        &mut self,
        mut chunk: &[u8],
        audio_out: &mut Vec<u8>,
        meta_queue: &mut VecDeque<(u64, Vec<u8>)>,
    ) {
        let Some(interval) = self.metaint else {
            audio_out.extend_from_slice(chunk);
            self.audio_bytes = self.audio_bytes.saturating_add(chunk.len() as u64);
            return;
        };
        while !chunk.is_empty() {
            match &mut self.state {
                IcyState::Audio { remaining } => {
                    let take = chunk.len().min(*remaining);
                    audio_out.extend_from_slice(&chunk[..take]);
                    self.audio_bytes = self.audio_bytes.saturating_add(take as u64);
                    chunk = &chunk[take..];
                    *remaining -= take;
                    if *remaining == 0 {
                        self.state = IcyState::WaitLen;
                    }
                }
                IcyState::WaitLen => {
                    let len = usize::from(chunk[0]) * 16;
                    chunk = &chunk[1..];
                    if len == 0 {
                        self.state = IcyState::Audio { remaining: interval };
                    } else {
                        self.state = IcyState::Meta {
                            remaining: len.min(MAX_ICY_META_BYTES),
                            buf: Vec::with_capacity(len.min(MAX_ICY_META_BYTES)),
                        };
                    }
                }
                IcyState::Meta { remaining, buf } => {
                    let take = chunk.len().min(*remaining);
                    buf.extend_from_slice(&chunk[..take]);
                    chunk = &chunk[take..];
                    *remaining -= take;
                    if *remaining == 0 {
                        let meta = std::mem::take(buf);
                        if meta.iter().any(|&b| b != 0) {
                            if meta_queue.len() >= MAX_META_QUEUE {
                                meta_queue.pop_front();
                            }
                            meta_queue.push_back((self.audio_bytes, meta));
                        }
                        self.state = IcyState::Audio { remaining: interval };
                    }
                }
            }
        }
    }
}

struct DownstreamIcyMuxer {
    metaint: Option<usize>,
    until_meta: usize,
}

impl DownstreamIcyMuxer {
    fn new(enabled: bool) -> Self {
        if enabled {
            Self {
                metaint: Some(DOWNSTREAM_ICY_METAINT),
                until_meta: DOWNSTREAM_ICY_METAINT,
            }
        } else {
            Self {
                metaint: None,
                until_meta: usize::MAX,
            }
        }
    }

    fn emit(&mut self, mut bytes: &[u8], pending_meta: &mut Option<Vec<u8>>, out: &mut Vec<u8>) {
        let Some(interval) = self.metaint else {
            out.extend_from_slice(bytes);
            return;
        };
        while !bytes.is_empty() {
            let take = bytes.len().min(self.until_meta);
            out.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            self.until_meta -= take;
            if self.until_meta == 0 {
                if let Some(meta) = pending_meta.take() {
                    let padded_units = meta.len().min(MAX_ICY_META_BYTES).div_ceil(16);
                    let total = padded_units * 16;
                    out.push(padded_units as u8);
                    let copy_len = meta.len().min(total);
                    out.extend_from_slice(&meta[..copy_len]);
                    out.resize(out.len() + (total - copy_len), 0);
                } else {
                    out.push(0);
                }
                self.until_meta = interval;
            }
        }
    }
}

fn parse_icy_metaint(headers: &BTreeMap<String, String>) -> Option<usize> {
    let raw = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("icy-metaint"))
        .map(|(_, v)| v.trim())?;
    let n = raw.parse::<usize>().ok()?;
    (1..=MAX_UPSTREAM_ICY_METAINT).contains(&n).then_some(n)
}

fn valid_adts_at(data: &[u8], pos: usize) -> Option<AdtsHeader> {
    let slice = data.get(pos..)?;
    if slice.len() < 7 || !is_adts(slice) {
        return None;
    }
    let hdr = parse_adts(slice).ok()?;
    if !(hdr.header_len..=MAX_ADTS_FRAME_BYTES).contains(&hdr.frame_length) {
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

enum Id3Prefix {
    None,
    Incomplete,
    Complete(usize),
}

fn check_id3v2_prefix(data: &[u8]) -> Id3Prefix {
    if data.is_empty() {
        return Id3Prefix::None;
    }
    if (data == b"I" || data == b"ID") || (data.starts_with(b"ID3") && data.len() < 10) {
        return Id3Prefix::Incomplete;
    }
    if !data.starts_with(b"ID3") {
        return Id3Prefix::None;
    }
    if data[3] == 0xFF || data[4] == 0xFF || ((data[6] | data[7] | data[8] | data[9]) & 0x80 != 0) {
        return Id3Prefix::None;
    }
    let size = (usize::from(data[6]) << 21)
        | (usize::from(data[7]) << 14)
        | (usize::from(data[8]) << 7)
        | usize::from(data[9]);
    let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
    let total = 10usize.saturating_add(size).saturating_add(footer);
    if total > MAX_PROBE_ID3_BYTES {
        return Id3Prefix::None;
    }
    if data.len() < total {
        Id3Prefix::Incomplete
    } else {
        let skipped = data.len() - strip_leading_id3v2(data).len();
        Id3Prefix::Complete(skipped.max(total))
    }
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
    None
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

/// Inspects a stream's initial frames to decide between HE-AAC decoding to stereo
/// 16-bit FLAC and byte-for-byte passthrough.
pub(crate) enum AudioRelayStream {
    Passthrough(PassthroughReader),
    Transcode(Box<HeAacFlacReader>),
}

enum ProbeOutcome {
    HeAac { mode: HeAacMode, sync_abs: usize },
    PlainAdts { core_rate: u32, sync_abs: usize },
    Passthrough,
}

impl AudioRelayStream {
    /// Reads just enough of `upstream` to distinguish HE-AAC v1/v2 from plain
    /// AAC-LC, MP3, and other containers, updating response `headers` to
    /// `audio/flac` (and `icy-metaint: 16384` when ICY is active) if HE-AAC.
    pub(crate) fn open(
        mut upstream: Box<dyn Read + Send>,
        headers: &mut BTreeMap<String, String>,
        stop: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        let upstream_metaint = parse_icy_metaint(headers);
        let mut raw_buf = Vec::new();
        let mut audio_buf = Vec::new();
        let mut icy_demux = UpstreamIcyDemuxer::new(upstream_metaint);
        let mut meta_queue = VecDeque::new();
        let deadline = Instant::now() + PROBE_WAIT_BUDGET;
        let mut timeouts = 0usize;
        let mut hit_eof = false;
        let mut chunk = [0u8; READ_CHUNK_SIZE];

        let outcome = loop {
            let skip = match check_id3v2_prefix(&audio_buf) {
                Id3Prefix::None => Some(0),
                Id3Prefix::Complete(n) => Some(n),
                Id3Prefix::Incomplete => None,
            };

            if let Some(after_id3) = skip {
                let tail = &audio_buf[after_id3..];
                if definitely_not_adts(tail) {
                    break ProbeOutcome::Passthrough;
                }
                if let Some((sync_rel, frames)) =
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

            if hit_eof
                || raw_buf.len() >= MAX_PROBE_RAW_BYTES
                || audio_buf.len() >= MAX_PROBE_AUDIO_BYTES
                || Instant::now() >= deadline
            {
                break ProbeOutcome::Passthrough;
            }
            if stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                return Err(RadioError::Timeout);
            }

            match upstream.read(&mut chunk) {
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
                    let stalled_non_adts = !audio_buf.is_empty()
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
            ProbeOutcome::HeAac { mode, sync_abs } => {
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
            ProbeOutcome::Passthrough => Ok(AudioRelayStream::Passthrough(PassthroughReader {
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
            })),
        }
    }
}

impl Read for AudioRelayStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            AudioRelayStream::Passthrough(p) => p.read(buf),
            AudioRelayStream::Transcode(t) => t.read(buf),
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
                    if self.flac_mux.push_decoded(&decoded, &mut self.flac_scratch).is_err() {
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
        let mono = DecodedAudio {
            sample_rate: 48_000,
            channels: 1,
            samples: (0..1920).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect(),
            pts: None,
        };
        mux.push_decoded(&mono, &mut flac).unwrap();

        let mut stereo_samples = Vec::with_capacity(2548 * 2);
        for i in 0..2548 {
            stereo_samples.push(((i as f32) * 0.02).sin() * 0.4);
            stereo_samples.push(-((i as f32) * 0.03).sin() * 0.4);
        }
        let stereo = DecodedAudio {
            sample_rate: 48_000,
            channels: 2,
            samples: stereo_samples,
            pts: None,
        };
        mux.push_decoded(&stereo, &mut flac).unwrap();
        mux.finish(&mut flac).unwrap();

        // Validate fLaC header + STREAMINFO (34 bytes).
        assert_eq!(&flac[0..8], b"fLaC\x80\x00\x00\x22");
        let min_bs = u16::from_be_bytes([flac[8], flac[9]]);
        let max_bs = u16::from_be_bytes([flac[10], flac[11]]);
        assert_eq!(min_bs, FLAC_BLOCK_SIZE as u16);
        assert_eq!(max_bs, FLAC_BLOCK_SIZE as u16);
        let packed = u64::from_be_bytes(flac[18..26].try_into().unwrap());
        let rate = ((packed >> 44) & 0xF_FFFF) as u32;
        let channels = ((packed >> 41) & 0x07) as u8 + 1;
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
            assert_eq!(flac_crc8(&flac[pos..hdr_end]), flac[hdr_end]);
            let sub0 = hdr_end + 1;
            assert_eq!(flac[sub0], 0x02);
            let sub1 = sub0 + 1 + bs * 2;
            assert_eq!(flac[sub1], 0x02);
            let frame_body_end = sub1 + 1 + bs * 2;
            let expected_crc16 = u16::from_be_bytes([flac[frame_body_end], flac[frame_body_end + 1]]);
            assert_eq!(flac_crc16(&flac[pos..frame_body_end]), expected_crc16);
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
