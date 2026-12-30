//! Shared lossless VERBATIM FLAC stream muxer, upstream/downstream ICY
//! metadata framing, and ID3v2 prefix checks used by the loopback relay.

use crate::ts::strip_leading_id3v2;
use crate::{RadioError, Result, MAX_TEXT};
use chilpa_chiltuipa_open::plain;
use std::collections::{BTreeMap, VecDeque};

pub(crate) const MAX_PROBE_ID3_BYTES: usize = 256 * 1024;
pub(crate) const DOWNSTREAM_ICY_METAINT: usize = 16_384;
const MAX_UPSTREAM_ICY_METAINT: usize = 1024 * 1024;
const MAX_ICY_META_BYTES: usize = 255 * 16;
const MAX_META_QUEUE: usize = 32;

pub(crate) const FLAC_BLOCK_SIZE: usize = 2048;
const MAX_FLAC_FRAME_INDEX: u32 = 0x7FFF_FFFF;
const MAX_ADTS_FRAME_BYTES: usize = 8191;

/// Encodes one raw AAC access unit as a 7-byte (no-CRC) ADTS frame into `out`.
pub(crate) fn write_adts_frame(
    profile_bits: u8,
    sf_idx: u8,
    channel_cfg: u8,
    au: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    let frame_len = au.len().checked_add(7).ok_or(RadioError::UnsupportedFormat)?;
    if au.is_empty() || frame_len > MAX_ADTS_FRAME_BYTES {
        return Err(RadioError::UnsupportedFormat);
    }
    out.extend_from_slice(&[
        0xFF,
        0xF1, // MPEG-4 ADTS, protection_absent = 1 (no CRC)
        ((profile_bits & 0x03) << 6) | ((sf_idx & 0x0F) << 2) | ((channel_cfg >> 2) & 0x01),
        ((channel_cfg & 0x03) << 6) | (((frame_len >> 11) as u8) & 0x03),
        ((frame_len >> 3) & 0xFF) as u8,
        (((frame_len & 0x07) as u8) << 5) | 0x1F,
        0xFC,
    ]);
    out.extend_from_slice(au);
    Ok(())
}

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

pub(crate) fn flac_crc8(data: &[u8]) -> u8 {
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

pub(crate) fn flac_crc16(data: &[u8]) -> u16 {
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

pub(crate) fn sample_to_i16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Endless open-length VERBATIM FLAC stream muxer (supports 1..=8 channels and 8/16/24-bit).
pub(crate) struct FlacStreamMuxer {
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u8,
    frame_index: u32,
    chans: Vec<Vec<i32>>,
}

impl FlacStreamMuxer {
    pub(crate) fn new(sample_rate: u32) -> Self {
        Self::new_with_format(sample_rate, 2, 16).expect("stereo 16-bit FLAC format is always valid")
    }

    pub(crate) fn new_with_format(sample_rate: u32, channels: u16, bits_per_sample: u8) -> Result<Self> {
        if sample_rate == 0
            || sample_rate > 0xF_FFFF
            || !(1..=8).contains(&channels)
            || !matches!(bits_per_sample, 8 | 16 | 24)
        {
            return Err(RadioError::UnsupportedFormat);
        }
        let chans = (0..channels).map(|_| Vec::with_capacity(FLAC_BLOCK_SIZE * 2)).collect();
        Ok(Self {
            sample_rate,
            channels,
            bits_per_sample,
            frame_index: 0,
            chans,
        })
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub(crate) fn channels(&self) -> u16 {
        self.channels
    }

    pub(crate) fn bits_per_sample(&self) -> u8 {
        self.bits_per_sample
    }

    pub(crate) fn max_flush_bytes(&self, in_frames: usize) -> usize {
        let blocks = (self.chans[0].len().saturating_add(in_frames)) / FLAC_BLOCK_SIZE;
        let sample_bytes = usize::from(self.bits_per_sample / 8);
        let max_block_bytes = 16 + usize::from(self.channels) * (1 + FLAC_BLOCK_SIZE * sample_bytes);
        blocks.saturating_mul(max_block_bytes)
    }

    pub(crate) fn write_header(&self, out: &mut Vec<u8>) {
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
            | (u64::from((self.channels - 1) & 0x07) << 41)
            | (u64::from((self.bits_per_sample - 1) & 0x1F) << 36);
        out.extend_from_slice(&packed.to_be_bytes());
        out.extend_from_slice(&[0u8; 16]); // MD5 unset for streaming.
    }

    pub(crate) fn push_f32_interleaved(
        &mut self,
        in_channels: u16,
        samples: &[f32],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        if self.bits_per_sample != 16 {
            return Err(RadioError::UnsupportedFormat);
        }
        if in_channels == 1 && self.channels == 2 {
            for &s in samples {
                let pcm = i32::from(sample_to_i16(s));
                self.chans[0].push(pcm);
                self.chans[1].push(pcm);
            }
        } else if in_channels == self.channels {
            let ch = usize::from(in_channels);
            for frame in samples.chunks_exact(ch) {
                for (c, &s) in frame.iter().enumerate() {
                    self.chans[c].push(i32::from(sample_to_i16(s)));
                }
            }
        } else {
            return Err(RadioError::UnsupportedFormat);
        }
        self.flush_full_blocks(out)
    }

    pub(crate) fn push_i16_interleaved(
        &mut self,
        in_channels: u16,
        samples: &[i16],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        if self.bits_per_sample != 16 {
            return Err(RadioError::UnsupportedFormat);
        }
        if in_channels == 1 && self.channels == 2 {
            for &s in samples {
                let pcm = i32::from(s);
                self.chans[0].push(pcm);
                self.chans[1].push(pcm);
            }
        } else if in_channels == self.channels {
            let ch = usize::from(in_channels);
            for frame in samples.chunks_exact(ch) {
                for (c, &s) in frame.iter().enumerate() {
                    self.chans[c].push(i32::from(s));
                }
            }
        } else {
            return Err(RadioError::UnsupportedFormat);
        }
        self.flush_full_blocks(out)
    }

    pub(crate) fn push_i32_planar(
        &mut self,
        planar: &[Vec<i32>],
        frames: usize,
        in_bps: u8,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        if in_bps > self.bits_per_sample || !matches!(in_bps, 8 | 16 | 24) {
            return Err(RadioError::UnsupportedFormat);
        }
        let shift = self.bits_per_sample - in_bps;
        if planar.len() == 1 && self.channels == 2 {
            let src = planar[0].get(..frames).ok_or(RadioError::UnsupportedFormat)?;
            for &s in src {
                let v = s.wrapping_shl(u32::from(shift));
                self.chans[0].push(v);
                self.chans[1].push(v);
            }
        } else if planar.len() == usize::from(self.channels) {
            for (c, src) in planar.iter().enumerate() {
                let slice = src.get(..frames).ok_or(RadioError::UnsupportedFormat)?;
                for &s in slice {
                    self.chans[c].push(s.wrapping_shl(u32::from(shift)));
                }
            }
        } else {
            return Err(RadioError::UnsupportedFormat);
        }
        self.flush_full_blocks(out)
    }

    fn flush_full_blocks(&mut self, out: &mut Vec<u8>) -> Result<()> {
        while self.chans[0].len() >= FLAC_BLOCK_SIZE {
            self.emit_block(FLAC_BLOCK_SIZE, out)?;
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, out: &mut Vec<u8>) -> Result<()> {
        if !self.chans[0].is_empty() {
            let n = self.chans[0].len();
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
            // Uncommon sample rate: stored in STREAMINFO, frame header uses 0b0000.
            _ => 0b0000,
        };
        let bs_code: u8 = if count == FLAC_BLOCK_SIZE { 0b1011 } else { 0b0111 };
        let bps_code: u8 = match self.bits_per_sample {
            8 => 0b001,
            16 => 0b100,
            24 => 0b110,
            _ => return Err(RadioError::UnsupportedFormat),
        };
        let ch_assign = ((self.channels - 1) as u8) << 4;

        out.push(0xFF);
        out.push(0xF8); // Fixed blocksize strategy.
        out.push((bs_code << 4) | sr_code);
        out.push(ch_assign | (bps_code << 1));
        push_utf8_u32(out, self.frame_index);
        if bs_code == 0b0111 {
            out.extend_from_slice(&((count - 1) as u16).to_be_bytes());
        }
        let crc8 = flac_crc8(&out[frame_start..]);
        out.push(crc8);

        let sample_bytes = usize::from(self.bits_per_sample / 8);
        out.reserve(usize::from(self.channels) * (1 + count * sample_bytes) + 2);
        for chan in &mut self.chans {
            // VERBATIM subframe (header 0x02, no wasted bits).
            out.push(0x02);
            match self.bits_per_sample {
                8 => {
                    for &s in &chan[..count] {
                        out.push(s as i8 as u8);
                    }
                }
                16 => {
                    for &s in &chan[..count] {
                        out.extend_from_slice(&(s as i16).to_be_bytes());
                    }
                }
                24 => {
                    for &s in &chan[..count] {
                        let be = s.to_be_bytes();
                        out.extend_from_slice(&be[1..4]);
                    }
                }
                _ => return Err(RadioError::UnsupportedFormat),
            }
            chan.drain(..count);
        }

        let crc16 = flac_crc16(&out[frame_start..]);
        out.extend_from_slice(&crc16.to_be_bytes());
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
pub(crate) struct UpstreamIcyDemuxer {
    metaint: Option<usize>,
    state: IcyState,
    audio_bytes: u64,
}

impl UpstreamIcyDemuxer {
    pub(crate) fn new(metaint: Option<usize>) -> Self {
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

    pub(crate) fn feed(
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

pub(crate) struct DownstreamIcyMuxer {
    metaint: Option<usize>,
    until_meta: usize,
}

impl DownstreamIcyMuxer {
    pub(crate) fn new(enabled: bool) -> Self {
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

    pub(crate) fn emit(&mut self, mut bytes: &[u8], pending_meta: &mut Option<Vec<u8>>, out: &mut Vec<u8>) {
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

pub(crate) fn parse_icy_metaint(headers: &BTreeMap<String, String>) -> Option<usize> {
    let raw = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("icy-metaint"))
        .map(|(_, v)| v.trim())?;
    let n = raw.parse::<usize>().ok()?;
    (1..=MAX_UPSTREAM_ICY_METAINT).contains(&n).then_some(n)
}

/// Formats `Artist - Title` (or `Title` / `Artist` alone) as a sanitized
/// `StreamTitle='...';` ICY metadata payload.
pub(crate) fn format_stream_title(artist: Option<&str>, title: Option<&str>) -> Option<Vec<u8>> {
    let a = artist.map(|s| plain(s.trim(), MAX_TEXT)).unwrap_or_default();
    let t = title.map(|s| plain(s.trim(), MAX_TEXT)).unwrap_or_default();
    let combined = match (a.is_empty(), t.is_empty()) {
        (true, true) => return None,
        (false, true) => a,
        (true, false) => t,
        (false, false) => format!("{a} - {t}"),
    };
    let safe = combined.replace("';", ", ");
    let mut payload = format!("StreamTitle='{safe}';").into_bytes();
    if payload.len() > MAX_ICY_META_BYTES {
        let mut end = MAX_ICY_META_BYTES.saturating_sub(2);
        while end > 0 && std::str::from_utf8(&payload[..end]).is_err() {
            end -= 1;
        }
        payload.truncate(end);
        payload.extend_from_slice(b"';");
    }
    Some(payload)
}

pub(crate) enum Id3Prefix {
    None,
    Incomplete,
    Complete(usize),
}

pub(crate) fn check_id3v2_prefix(data: &[u8]) -> Id3Prefix {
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
