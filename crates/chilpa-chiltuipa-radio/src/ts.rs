//! Audio extraction from HLS segments: MPEG-TS demuxing (PAT, PMT, PES via
//! `mpeg2ts-reader`) for ADTS AAC and MP3, plus passthrough for packed AAC/MP3
//! segments (stripping leading ID3v2 timestamp tags). Video and unknown PIDs
//! are dropped; fragmented MP4 boxes are refused explicitly.

use crate::hls::MAX_HLS_SEGMENT_BYTES;
use crate::{RadioError, Result};
use mpeg2ts_reader::demultiplex::{
    Demultiplex, DemuxContext, FilterChangeset, FilterRequest, NullPacketFilter,
    PatPacketFilter, PmtPacketFilter,
};
use mpeg2ts_reader::packet::Pid;
use mpeg2ts_reader::pes::{ElementaryStreamConsumer, PesContents, PesHeader, PesPacketFilter};
use mpeg2ts_reader::psi::pat::PAT_PID;
use mpeg2ts_reader::StreamType;

const TS_PACKET_SIZE: usize = 188;
const TS_SYNC_BYTE: u8 = 0x47;
const MAX_ID3_TAGS: usize = 8;

/// Audio elementary format delivered to the player through the relay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioFormat {
    Aac,
    Mp3,
    Flac,
}

impl AudioFormat {
    pub(crate) fn content_type(self) -> &'static str {
        match self {
            AudioFormat::Aac => "audio/aac",
            AudioFormat::Mp3 => "audio/mpeg",
            AudioFormat::Flac => "audio/flac",
        }
    }
}

/// Stateful MPEG-TS audio demuxer that can be reset on `#EXT-X-DISCONTINUITY`.
pub(crate) struct TsAudioDemuxer {
    ctx: AudioDemuxContext,
    demux: Demultiplex<AudioDemuxContext>,
}

impl TsAudioDemuxer {
    pub(crate) fn new() -> Self {
        let mut ctx = AudioDemuxContext::new(MAX_HLS_SEGMENT_BYTES);
        let demux = Demultiplex::new(&mut ctx);
        TsAudioDemuxer { ctx, demux }
    }

    /// Clears learned PAT/PMT/PID state when the upstream stream resets.
    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    /// Extracts playable audio bytes from one HLS segment (MPEG-TS, packed ADTS AAC,
    /// or packed MP3). Refuses fMP4 boxes and unknown payloads.
    pub(crate) fn extract_segment(&mut self, data: &[u8]) -> Result<(AudioFormat, Vec<u8>)> {
        if data.len() > MAX_HLS_SEGMENT_BYTES {
            return Err(RadioError::NotStation);
        }
        if is_fmp4_box(data) {
            return Err(RadioError::HlsFmp4);
        }
        if data.first() == Some(&TS_SYNC_BYTE) {
            if let Some(ts_offset) = find_ts_sync(data) {
                return self.extract_mpeg_ts(&data[ts_offset..]);
            }
        }
        let stripped = strip_leading_id3v2(data);
        if is_fmp4_box(stripped) {
            return Err(RadioError::HlsFmp4);
        }
        if stripped.first() == Some(&TS_SYNC_BYTE) {
            if let Some(ts_offset) = find_ts_sync(stripped) {
                return self.extract_mpeg_ts(&stripped[ts_offset..]);
            }
        }
        if looks_like_adts(stripped) {
            return Ok((AudioFormat::Aac, normalize_adts_crc(strip_trailing_id3v1(stripped).to_vec())));
        }
        if looks_like_mp3(stripped) {
            return Ok((AudioFormat::Mp3, strip_trailing_id3v1(stripped).to_vec()));
        }
        if let Some(ts_offset) = find_ts_sync(data) {
            return self.extract_mpeg_ts(&data[ts_offset..]);
        }
        Err(RadioError::UnsupportedFormat)
    }

    fn extract_mpeg_ts(&mut self, data: &[u8]) -> Result<(AudioFormat, Vec<u8>)> {
        let aligned_len = (data.len() / TS_PACKET_SIZE) * TS_PACKET_SIZE;
        if aligned_len < TS_PACKET_SIZE {
            return Err(RadioError::UnsupportedFormat);
        }
        self.ctx.out.clear();
        self.ctx.overflowed = false;
        self.demux.push(&mut self.ctx, &data[..aligned_len]);
        if self.ctx.overflowed {
            self.ctx.out.clear();
            return Err(RadioError::NotStation);
        }
        let format = self.ctx.format.ok_or(RadioError::UnsupportedFormat)?;
        let out = std::mem::take(&mut self.ctx.out);
        let out = if format == AudioFormat::Aac { normalize_adts_crc(out) } else { out };
        Ok((format, out))
    }
}

/// Detects common ISO BMFF / fMP4 top-level box types.
pub(crate) fn is_fmp4_box(data: &[u8]) -> bool {
    data.len() >= 8
        && matches!(&data[4..8], b"ftyp" | b"styp" | b"moov" | b"moof" | b"sidx")
}

/// Finds the start of 188-byte MPEG-TS packets with sync byte `0x47`.
fn find_ts_sync(data: &[u8]) -> Option<usize> {
    if data.len() < TS_PACKET_SIZE {
        return None;
    }
    let search_end = data.len().saturating_sub(TS_PACKET_SIZE).min(TS_PACKET_SIZE);
    for off in 0..=search_end {
        if data[off] != TS_SYNC_BYTE {
            continue;
        }
        let remaining = data.len() - off;
        if remaining >= TS_PACKET_SIZE * 3 {
            if data[off + TS_PACKET_SIZE] == TS_SYNC_BYTE && data[off + TS_PACKET_SIZE * 2] == TS_SYNC_BYTE {
                return Some(off);
            }
        } else if remaining >= TS_PACKET_SIZE * 2 {
            if data[off + TS_PACKET_SIZE] == TS_SYNC_BYTE {
                return Some(off);
            }
        } else if off == 0 {
            return Some(0);
        }
    }
    None
}

/// Skips valid leading ID3v2 tags (common on packed AAC/MP3 HLS segments).
pub(crate) fn strip_leading_id3v2(mut data: &[u8]) -> &[u8] {
    for _ in 0..MAX_ID3_TAGS {
        if data.len() < 10 || &data[0..3] != b"ID3" {
            break;
        }
        if data[3] == 0xFF || data[4] == 0xFF {
            break;
        }
        let s0 = data[6];
        let s1 = data[7];
        let s2 = data[8];
        let s3 = data[9];
        if (s0 | s1 | s2 | s3) & 0x80 != 0 {
            break;
        }
        let size = (usize::from(s0) << 21)
            | (usize::from(s1) << 14)
            | (usize::from(s2) << 7)
            | usize::from(s3);
        let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
        let Some(total) = 10usize.checked_add(size).and_then(|n| n.checked_add(footer)) else {
            break;
        };
        if total > data.len() {
            break;
        }
        data = &data[total..];
    }
    data
}

fn strip_trailing_id3v1(data: &[u8]) -> &[u8] {
    if data.len() > 128 && &data[data.len() - 128..data.len() - 125] == b"TAG" {
        &data[..data.len() - 128]
    } else {
        data
    }
}

/// Strips the 2-byte CRC from CRC-protected ADTS frames (`protection_absent == 0`) so
/// Chilpa's `AdtsFrames` reader (which accepts only 7-byte headers) can sync on them.
fn normalize_adts_crc(data: Vec<u8>) -> Vec<u8> {
    if data.len() < 9 || data[0] != 0xFF || (data[1] & 0xF7) != 0xF0 {
        return data;
    }
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0;
    while pos + 7 <= data.len() && data[pos] == 0xFF && (data[pos + 1] & 0xF6) == 0xF0 {
        let has_crc = (data[pos + 1] & 0x01) == 0;
        let min_hdr = if has_crc { 9 } else { 7 };
        let frame_len = (usize::from(data[pos + 3] & 0x03) << 11)
            | (usize::from(data[pos + 4]) << 3)
            | usize::from(data[pos + 5] >> 5);
        let num_blocks = data[pos + 6] & 0x03;
        if frame_len < min_hdr || pos + frame_len > data.len() || (has_crc && num_blocks != 0) {
            break;
        }
        if has_crc {
            let new_len = frame_len - 2;
            let mut hdr = [0u8; 7];
            hdr.copy_from_slice(&data[pos..pos + 7]);
            hdr[1] |= 0x01;
            hdr[3] = (hdr[3] & 0xFC) | ((new_len >> 11) as u8 & 0x03);
            hdr[4] = ((new_len >> 3) & 0xFF) as u8;
            hdr[5] = (hdr[5] & 0x1F) | (((new_len & 0x07) as u8) << 5);
            out.extend_from_slice(&hdr);
            out.extend_from_slice(&data[pos + 9..pos + frame_len]);
        } else {
            out.extend_from_slice(&data[pos..pos + frame_len]);
        }
        pos += frame_len;
    }
    if pos < data.len() {
        out.extend_from_slice(&data[pos..]);
    }
    out
}

fn looks_like_adts(data: &[u8]) -> bool {
    data.len() >= 7 && data[0] == 0xFF && (data[1] & 0xF6) == 0xF0
}

fn looks_like_mp3(data: &[u8]) -> bool {
    data.len() >= 4
        && data[0] == 0xFF
        && (data[1] & 0xE0) == 0xE0
        && (data[1] & 0x06) != 0x00
        && (data[1] & 0x18) != 0x08
}

mpeg2ts_reader::packet_filter_switch! {
    AudioFilterSwitch<AudioDemuxContext> {
        Pes: PesPacketFilter<AudioDemuxContext, AudioConsumer>,
        Pat: PatPacketFilter<AudioDemuxContext>,
        Pmt: PmtPacketFilter<AudioDemuxContext>,
        Null: NullPacketFilter<AudioDemuxContext>,
    }
}

pub struct AudioDemuxContext {
    changeset: FilterChangeset<AudioFilterSwitch>,
    selected_pid: Option<Pid>,
    format: Option<AudioFormat>,
    out: Vec<u8>,
    max_out: usize,
    overflowed: bool,
}

impl AudioDemuxContext {
    fn new(max_out: usize) -> Self {
        AudioDemuxContext {
            changeset: FilterChangeset::default(),
            selected_pid: None,
            format: None,
            out: Vec::new(),
            max_out,
            overflowed: false,
        }
    }

    fn push_audio(&mut self, bytes: &[u8]) {
        if self.overflowed {
            return;
        }
        let Some(new_len) = self.out.len().checked_add(bytes.len()) else {
            self.overflowed = true;
            return;
        };
        if new_len > self.max_out {
            self.overflowed = true;
            return;
        }
        self.out.extend_from_slice(bytes);
    }
}

impl DemuxContext for AudioDemuxContext {
    type F = AudioFilterSwitch;

    fn filter_changeset(&mut self) -> &mut FilterChangeset<Self::F> {
        &mut self.changeset
    }

    fn construct(&mut self, req: FilterRequest<'_, '_>) -> AudioFilterSwitch {
        match req {
            FilterRequest::ByPid(PAT_PID) => AudioFilterSwitch::Pat(PatPacketFilter::default()),
            FilterRequest::ByPid(_) | FilterRequest::Nit { .. } => {
                AudioFilterSwitch::Null(NullPacketFilter::default())
            }
            FilterRequest::Pmt { pid, program_number } => {
                AudioFilterSwitch::Pmt(PmtPacketFilter::new(pid, program_number))
            }
            FilterRequest::ByStream { stream_type, stream_info, .. } => {
                let format = match stream_type {
                    StreamType::ADTS => Some(AudioFormat::Aac),
                    StreamType::ISO_11172_AUDIO | StreamType::ISO_138183_AUDIO => Some(AudioFormat::Mp3),
                    _ => None,
                };
                let pid = stream_info.elementary_pid();
                match format {
                    Some(fmt) if self.selected_pid.is_none() || self.selected_pid == Some(pid) => {
                        self.selected_pid = Some(pid);
                        self.format = Some(fmt);
                        AudioFilterSwitch::Pes(PesPacketFilter::new(AudioConsumer { in_audio_pes: false }))
                    }
                    _ => AudioFilterSwitch::Null(NullPacketFilter::default()),
                }
            }
        }
    }
}

pub struct AudioConsumer {
    in_audio_pes: bool,
}

impl ElementaryStreamConsumer<AudioDemuxContext> for AudioConsumer {
    fn start_stream(&mut self, _ctx: &mut AudioDemuxContext) {}

    fn begin_packet(&mut self, ctx: &mut AudioDemuxContext, header: PesHeader<'_>) {
        match header.contents() {
            PesContents::Parsed(Some(parsed)) => {
                self.in_audio_pes = true;
                ctx.push_audio(parsed.payload());
            }
            PesContents::Payload(_) | PesContents::Parsed(None) => {
                self.in_audio_pes = false;
            }
        }
    }

    fn continue_packet(&mut self, ctx: &mut AudioDemuxContext, data: &[u8]) {
        if self.in_audio_pes {
            ctx.push_audio(data);
        }
    }

    fn end_packet(&mut self, _ctx: &mut AudioDemuxContext) {
        self.in_audio_pes = false;
    }

    fn continuity_error(&mut self, _ctx: &mut AudioDemuxContext) {
        self.in_audio_pes = false;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn mpeg_crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &byte in data {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                if crc & 0x8000_0000 != 0 {
                    crc = (crc << 1) ^ 0x04C1_1DB7;
                } else {
                    crc <<= 1;
                }
            }
        }
        crc
    }

    fn make_ts_packet(pid: u16, pusi: bool, cc: u8, payload: &[u8]) -> [u8; TS_PACKET_SIZE] {
        let mut pkt = [0xFFu8; TS_PACKET_SIZE];
        pkt[0] = TS_SYNC_BYTE;
        pkt[1] = (if pusi { 0x40 } else { 0x00 }) | ((pid >> 8) as u8 & 0x1F);
        pkt[2] = (pid & 0xFF) as u8;
        pkt[3] = 0x10 | (cc & 0x0F); // payload only
        let copy = payload.len().min(TS_PACKET_SIZE - 4);
        pkt[4..4 + copy].copy_from_slice(&payload[..copy]);
        pkt
    }

    fn make_pat(program_number: u16, pmt_pid: u16) -> [u8; TS_PACKET_SIZE] {
        let mut section = Vec::new();
        section.push(0x00); // table_id = PAT
        let section_len: u16 = 5 + 4 + 4; // header after length + 1 program + CRC
        section.push(0xB0 | ((section_len >> 8) as u8 & 0x0F));
        section.push((section_len & 0xFF) as u8);
        section.extend_from_slice(&1u16.to_be_bytes()); // transport_stream_id
        section.push(0xC1); // version 0, current_next = 1
        section.push(0x00); // section_number
        section.push(0x00); // last_section_number
        section.extend_from_slice(&program_number.to_be_bytes());
        section.push(0xE0 | ((pmt_pid >> 8) as u8 & 0x1F));
        section.push((pmt_pid & 0xFF) as u8);
        let crc = mpeg_crc32(&section);
        section.extend_from_slice(&crc.to_be_bytes());
        let mut payload = vec![0x00]; // pointer_field
        payload.extend_from_slice(&section);
        make_ts_packet(0x0000, true, 0, &payload)
    }

    fn make_pmt(pmt_pid: u16, program_number: u16, streams: &[(u8, u16)]) -> [u8; TS_PACKET_SIZE] {
        let mut section = Vec::new();
        section.push(0x02); // table_id = PMT
        let section_len: u16 = 9 + (streams.len() as u16) * 5 + 4;
        section.push(0xB0 | ((section_len >> 8) as u8 & 0x0F));
        section.push((section_len & 0xFF) as u8);
        section.extend_from_slice(&program_number.to_be_bytes());
        section.push(0xC1); // version 0, current_next = 1
        section.push(0x00); // section_number
        section.push(0x00); // last_section_number
        let pcr_pid = streams.first().map_or(0x1FFF, |&(_, pid)| pid);
        section.push(0xE0 | ((pcr_pid >> 8) as u8 & 0x1F));
        section.push((pcr_pid & 0xFF) as u8);
        section.extend_from_slice(&0xF000u16.to_be_bytes()); // program_info_length = 0
        for &(stream_type, es_pid) in streams {
            section.push(stream_type);
            section.push(0xE0 | ((es_pid >> 8) as u8 & 0x1F));
            section.push((es_pid & 0xFF) as u8);
            section.extend_from_slice(&0xF000u16.to_be_bytes()); // ES_info_length = 0
        }
        let crc = mpeg_crc32(&section);
        section.extend_from_slice(&crc.to_be_bytes());
        let mut payload = vec![0x00]; // pointer_field
        payload.extend_from_slice(&section);
        make_ts_packet(pmt_pid, true, 0, &payload)
    }

    fn make_pes_packets(pid: u16, stream_id: u8, data: &[u8], cc_start: u8) -> Vec<u8> {
        let mut pes = Vec::new();
        pes.extend_from_slice(&[0x00, 0x00, 0x01, stream_id]);
        let pes_len = u16::try_from(data.len() + 3).unwrap_or(0);
        pes.extend_from_slice(&pes_len.to_be_bytes());
        pes.extend_from_slice(&[0x80, 0x00, 0x00]); // no optional PTS/DTS
        pes.extend_from_slice(data);

        let mut out = Vec::new();
        let mut offset = 0;
        let mut cc = cc_start;
        while offset < pes.len() {
            let chunk_len = (pes.len() - offset).min(TS_PACKET_SIZE - 4);
            let mut pkt = [0xFFu8; TS_PACKET_SIZE];
            pkt[0] = TS_SYNC_BYTE;
            let pusi = offset == 0;
            pkt[1] = (if pusi { 0x40 } else { 0x00 }) | ((pid >> 8) as u8 & 0x1F);
            pkt[2] = (pid & 0xFF) as u8;
            if chunk_len < TS_PACKET_SIZE - 4 {
                // Adaptation field stuffing for exact PES length when needed.
                let pad_total = (TS_PACKET_SIZE - 4) - chunk_len;
                pkt[3] = 0x30 | (cc & 0x0F); // adaptation + payload
                pkt[4] = (pad_total - 1) as u8;
                if pad_total > 1 {
                    pkt[5] = 0x00; // flags
                    for b in &mut pkt[6..4 + pad_total] {
                        *b = 0xFF;
                    }
                }
                pkt[4 + pad_total..4 + pad_total + chunk_len]
                    .copy_from_slice(&pes[offset..offset + chunk_len]);
            } else {
                pkt[3] = 0x10 | (cc & 0x0F);
                pkt[4..4 + chunk_len].copy_from_slice(&pes[offset..offset + chunk_len]);
            }
            out.extend_from_slice(&pkt);
            offset += chunk_len;
            cc = (cc + 1) & 0x0F;
        }
        out
    }

    /// Builds a valid single-segment MPEG-TS containing optional H.264 video plus one audio stream.
    pub(crate) fn build_ts_segment(stream_type: u8, audio_bytes: &[u8], with_video: bool) -> Vec<u8> {
        let pmt_pid = 0x1000;
        let video_pid = 0x0100;
        let audio_pid = 0x0101;
        let mut streams = Vec::new();
        if with_video {
            streams.push((0x1B, video_pid)); // H.264 video
        }
        streams.push((stream_type, audio_pid));

        let mut ts = Vec::new();
        ts.extend_from_slice(&make_pat(1, pmt_pid));
        ts.extend_from_slice(&make_pmt(pmt_pid, 1, &streams));
        if with_video {
            ts.extend_from_slice(&make_pes_packets(video_pid, 0xE0, b"VIDEO_GARBAGE_BYTES", 0));
        }
        ts.extend_from_slice(&make_pes_packets(audio_pid, 0xC0, audio_bytes, 0));
        ts
    }

    /// A small valid ADTS AAC frame header followed by caller payload bytes.
    pub(crate) fn sample_adts_frame(tag: u8) -> Vec<u8> {
        let payload = [tag; 16];
        let frame_len = 7 + payload.len();
        let mut frame = vec![
            0xFF,
            0xF1, // MPEG-4 ADTS, no CRC
            0x50, // AAC-LC, 44.1 kHz
            0x80 | ((frame_len >> 11) as u8 & 0x03),
            ((frame_len >> 3) & 0xFF) as u8,
            (((frame_len & 0x07) as u8) << 5) | 0x1F,
            0xFC,
        ];
        frame.extend_from_slice(&payload);
        frame
    }

    #[test]
    fn extracts_adts_aac_and_mp3_from_ts_and_drops_video_and_unknown_pids() {
        let aac = [sample_adts_frame(1), sample_adts_frame(2)].concat();
        let mut ts = build_ts_segment(0x0F, &aac, true);
        ts.extend_from_slice(&make_ts_packet(0x0222, true, 0, b"UNKNOWN_PID"));
        let mut demux = TsAudioDemuxer::new();
        let (fmt, out) = demux.extract_segment(&ts).unwrap();
        assert_eq!(fmt, AudioFormat::Aac);
        assert_eq!(out, aac);

        let mp3 = [0xFFu8, 0xFB, 0x90, 0x64, 1, 2, 3, 4, 5, 6, 7, 8];
        let ts_mp3 = build_ts_segment(0x03, &mp3, true);
        let mut demux2 = TsAudioDemuxer::new();
        let (fmt2, out2) = demux2.extract_segment(&ts_mp3).unwrap();
        assert_eq!(fmt2, AudioFormat::Mp3);
        assert_eq!(out2, mp3);
    }

    #[test]
    fn passes_packed_aac_and_mp3_through_and_strips_leading_id3v2() {
        let adts = sample_adts_frame(7);
        let mut packed_aac = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 4, b'T', b'E', b'S', b'T'];
        packed_aac.extend_from_slice(&adts);
        let mut demux = TsAudioDemuxer::new();
        let (fmt, out) = demux.extract_segment(&packed_aac).unwrap();
        assert_eq!(fmt, AudioFormat::Aac);
        assert_eq!(out, adts);

        let mp3 = vec![0xFFu8, 0xFB, 0x90, 0x00, 0x11, 0x22, 0x33, 0x44];
        let (fmt2, out2) = demux.extract_segment(&mp3).unwrap();
        assert_eq!(fmt2, AudioFormat::Mp3);
        assert_eq!(out2, mp3);
    }

    #[test]
    fn refuses_fmp4_video_only_ts_and_garbage_without_panicking() {
        let mut demux = TsAudioDemuxer::new();
        let fmp4 = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom";
        assert_eq!(demux.extract_segment(fmp4), Err(RadioError::HlsFmp4));

        let mut video_only = Vec::new();
        video_only.extend_from_slice(&make_pat(1, 0x1000));
        video_only.extend_from_slice(&make_pmt(0x1000, 1, &[(0x1B, 0x0100)]));
        video_only.extend_from_slice(&make_pes_packets(0x0100, 0xE0, b"VIDEO_ONLY", 0));
        assert_eq!(demux.extract_segment(&video_only), Err(RadioError::UnsupportedFormat));

        assert_eq!(demux.extract_segment(b"not audio at all"), Err(RadioError::UnsupportedFormat));
        assert_eq!(demux.extract_segment(&[0x47u8; 10]), Err(RadioError::UnsupportedFormat));
        // Hostile ID3v2 header with non-synchsafe size does not panic or slice out of bounds.
        let bad_id3 = [b'I', b'D', b'3', 4, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(demux.extract_segment(&bad_id3), Err(RadioError::UnsupportedFormat));
    }

    #[test]
    fn demuxer_reset_switches_audio_format_and_pid_on_discontinuity() {
        let aac = sample_adts_frame(3);
        let ts1 = build_ts_segment(0x0F, &aac, false);
        let mut demux = TsAudioDemuxer::new();
        assert_eq!(demux.extract_segment(&ts1).unwrap(), (AudioFormat::Aac, aac));

        demux.reset();
        let mp3 = vec![0xFFu8, 0xFB, 0x90, 0x64, 9, 8, 7, 6];
        let mut ts2 = Vec::new();
        ts2.extend_from_slice(&make_pat(1, 0x1100));
        ts2.extend_from_slice(&make_pmt(0x1100, 1, &[(0x03, 0x0202)]));
        ts2.extend_from_slice(&make_pes_packets(0x0202, 0xC0, &mp3, 0));
        assert_eq!(demux.extract_segment(&ts2).unwrap(), (AudioFormat::Mp3, mp3));
    }

    #[test]
    fn drops_pes_padding_stream_and_continuations_at_segment_boundary() {
        let aac = sample_adts_frame(5);
        let mut ts = build_ts_segment(0x0F, &aac, false);
        // Append a 2-packet PES PADDING_STREAM (0xBE) on the selected audio PID (0x0101, CC=1,2).
        let mut pad_pes = vec![0x00, 0x00, 0x01, 0xBE, 0x01, 0x00];
        pad_pes.resize(262, 0xFF);
        ts.extend_from_slice(&make_ts_packet(0x0101, true, 1, &pad_pes[..184]));
        ts.extend_from_slice(&make_ts_packet(0x0101, false, 2, &pad_pes[184..]));

        let mut demux = TsAudioDemuxer::new();
        let (fmt, out) = demux.extract_segment(&ts).unwrap();
        assert_eq!(fmt, AudioFormat::Aac);
        assert_eq!(out, aac, "PES padding stream bytes leaked into audio");
    }

    #[test]
    fn packed_audio_with_sync_bytes_in_id3_trailing_id3v1_and_crc_adts_extract_cleanly() {
        // 1. Packed AAC segment whose ID3v2 header + body happens to contain 0x47 at 0, 188, 376.
        let mut id3_payload = vec![b'A'; 400];
        // Header is 10 bytes, so offset 10 + 178 = 188, 10 + 366 = 376; put 0x47 at offset 0 of payload (10), 198, 386.
        id3_payload[0] = TS_SYNC_BYTE;
        id3_payload[188] = TS_SYNC_BYTE;
        id3_payload[376] = TS_SYNC_BYTE;
        let len = id3_payload.len();
        let mut seg = vec![
            b'I',
            b'D',
            b'3',
            4,
            0,
            0,
            ((len >> 21) & 0x7F) as u8,
            ((len >> 14) & 0x7F) as u8,
            ((len >> 7) & 0x7F) as u8,
            (len & 0x7F) as u8,
        ];
        seg.extend_from_slice(&id3_payload);
        // CRC-protected ADTS frame (0xFF 0xF0 + 2-byte CRC 0xBE 0xEF).
        let clean_adts = sample_adts_frame(9);
        let crc_len = clean_adts.len() + 2;
        let mut crc_adts = vec![
            0xFF,
            0xF0,
            clean_adts[2],
            (clean_adts[3] & 0xFC) | ((crc_len >> 11) as u8 & 0x03),
            ((crc_len >> 3) & 0xFF) as u8,
            (((crc_len & 0x07) as u8) << 5) | 0x1F,
            0xFC,
            0xBE,
            0xEF,
        ];
        crc_adts.extend_from_slice(&clean_adts[7..]);
        seg.extend_from_slice(&crc_adts);
        // Append trailing 128-byte ID3v1 tag.
        let mut id3v1 = vec![0u8; 128];
        id3v1[..3].copy_from_slice(b"TAG");
        seg.extend_from_slice(&id3v1);

        let mut demux = TsAudioDemuxer::new();
        let (fmt, out) = demux.extract_segment(&seg).unwrap();
        assert_eq!(fmt, AudioFormat::Aac);
        assert_eq!(out, clean_adts);
    }
}
