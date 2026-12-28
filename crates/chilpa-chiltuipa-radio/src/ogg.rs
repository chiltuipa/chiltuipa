//! Chained Ogg stream demuxer and decoder (Vorbis, Opus, FLAC) for the
//! loopback radio relay.
//!
//! Chilpa's underlying Ogg reader stops on `ResetRequired` at each new logical
//! stream in an Ogg chain (every song change on Icecast Ogg stations) and does
//! not surface Vorbis comments as `NowPlaying` titles. This module parses
//! Ogg pages (`ogg_pager`), decodes Vorbis (`rusty_vorbis`), Opus
//! (`oxideav-opus`), and FLAC (`rusty_flac`) across any number of chained
//! logical streams on a single HTTP connection, preserves lossless integer
//! samples for Ogg FLAC, and forwards `ARTIST` / `TITLE` comments as downstream
//! ICY `StreamTitle` updates inside one continuous `audio/flac` stream.

use crate::flac_mux::{
    format_stream_title, DownstreamIcyMuxer, FlacStreamMuxer, UpstreamIcyDemuxer,
};
use crate::{RadioError, Result};
use ogg_pager::{crc32, PageHeader, CONTAINS_FIRST_PAGE_OF_BITSTREAM, CONTAINS_LAST_PAGE_OF_BITSTREAM};
use oxideav_opus::{MultistreamDecoder, OpusHead, OpusTags};
use rusty_flac::{FrameDecoder as FlacFrameDecoder, StreamInfo as FlacStreamInfo};
use rusty_vorbis::decode::Decoder as VorbisDecoder;
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Cursor, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) const MAX_OGG_PROBE_BYTES: usize = 256 * 1024;
const MAX_OGG_BUFFER_BYTES: usize = 512 * 1024;
const MAX_OGG_PACKET_BYTES: usize = 512 * 1024;
const MAX_OGG_RESYNC_BYTES: usize = 16 * 1024;
const MAX_OGG_CONSECUTIVE_ERRORS: usize = 16;
const MAX_VORBIS_COMMENTS: usize = 256;
const MAX_IGNORED_SERIALS: usize = 8;
const READ_CHUNK_SIZE: usize = 8192;

pub(crate) enum OggProbe {
    Ready(Box<OggFlacReader>),
    NeedMore,
    NotOgg,
}

#[derive(Clone, Debug)]
struct ParsedPage {
    serial: u32,
    abgp: u64,
    continued: bool,
    bos: bool,
    eos: bool,
    segments: Vec<u8>,
    content: Vec<u8>,
}

fn try_parse_page(buf: &mut Vec<u8>, allow_resync: bool) -> std::result::Result<Option<ParsedPage>, bool> {
    loop {
        if buf.len() < 4 {
            return Ok(None);
        }
        if &buf[0..4] != b"OggS" {
            if !allow_resync {
                return Err(false);
            }
            let scan_limit = buf.len().min(MAX_OGG_RESYNC_BYTES);
            if let Some(pos) = buf[1..scan_limit].windows(4).position(|w| w == b"OggS") {
                buf.drain(..1 + pos);
            } else {
                let keep = buf.len().min(3);
                let drop_len = buf.len() - keep;
                if drop_len >= MAX_OGG_RESYNC_BYTES {
                    return Err(true);
                }
                buf.drain(..drop_len);
                return Ok(None);
            }
        }
        if buf.len() < 27 {
            return Ok(None);
        }
        let mut cur = Cursor::new(&buf[..]);
        let header = match PageHeader::read(&mut cur) {
            Ok(h) => h,
            Err(_) => {
                if !allow_resync {
                    return Err(false);
                }
                buf.drain(..1);
                continue;
            }
        };
        let hdr_len = cur.position() as usize;
        let content_len = header.content_size();
        let Some(total_len) = hdr_len.checked_add(content_len) else {
            return Err(allow_resync);
        };
        if buf.len() < total_len {
            return Ok(None);
        }

        let mut page_bytes = buf[..total_len].to_vec();
        let expected_crc = header.checksum();
        page_bytes[22..26].fill(0);
        if crc32(&page_bytes) != expected_crc {
            if !allow_resync {
                return Err(false);
            }
            buf.drain(..1);
            continue;
        }

        let flags = header.header_type_flag();
        let segments = page_bytes[27..hdr_len].to_vec();
        let content = buf[hdr_len..total_len].to_vec();
        buf.drain(..total_len);

        return Ok(Some(ParsedPage {
            serial: header.stream_serial,
            abgp: header.abgp,
            continued: (flags & 0x01) != 0,
            bos: (flags & CONTAINS_FIRST_PAGE_OF_BITSTREAM) != 0,
            eos: (flags & CONTAINS_LAST_PAGE_OF_BITSTREAM) != 0,
            segments,
            content,
        }));
    }
}

/// Parses VorbisComment fields (used by Vorbis packet 1 and Ogg FLAC metadata block 4)
/// and extracts `ARTIST` and `TITLE` into an ICY `StreamTitle` payload.
fn parse_vorbis_comment_title(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 {
        return None;
    }
    let vendor_len = u32::from_le_bytes(data[0..4].try_into().ok()?) as usize;
    let after_vendor = 4usize.checked_add(vendor_len)?;
    if after_vendor + 4 > data.len() {
        return None;
    }
    let count = (u32::from_le_bytes(data[after_vendor..after_vendor + 4].try_into().ok()?) as usize)
        .min(MAX_VORBIS_COMMENTS);
    let mut off = after_vendor + 4;
    let mut artist: Option<String> = None;
    let mut title: Option<String> = None;
    for _ in 0..count {
        if off + 4 > data.len() {
            break;
        }
        let len = u32::from_le_bytes(data[off..off + 4].try_into().ok()?) as usize;
        off += 4;
        if len > data.len() - off {
            break;
        }
        if let Ok(entry) = std::str::from_utf8(&data[off..off + len]) {
            if let Some((k, v)) = entry.split_once('=') {
                if k.eq_ignore_ascii_case("artist") && artist.is_none() {
                    artist = Some(v.to_string());
                } else if k.eq_ignore_ascii_case("title") && title.is_none() {
                    title = Some(v.to_string());
                }
            }
        }
        off += len;
    }
    format_stream_title(artist.as_deref(), title.as_deref())
}

fn title_from_comments(comments: &[String]) -> Option<Vec<u8>> {
    let mut artist: Option<&str> = None;
    let mut title: Option<&str> = None;
    for entry in comments.iter().take(MAX_VORBIS_COMMENTS) {
        if let Some((k, v)) = entry.split_once('=') {
            if k.eq_ignore_ascii_case("artist") && artist.is_none() {
                artist = Some(v);
            } else if k.eq_ignore_ascii_case("title") && title.is_none() {
                title = Some(v);
            }
        }
    }
    format_stream_title(artist, title)
}

enum VorbisLogical {
    NeedComment { ident: Vec<u8> },
    NeedSetup { ident: Vec<u8>, comment: Vec<u8>, title: Option<Vec<u8>> },
    Ready { dec: Box<VorbisDecoder>, pcm: Vec<f32> },
}

enum OpusLogical {
    NeedTags { head: Box<OpusHead> },
    Ready {
        dec: Box<MultistreamDecoder>,
        pre_skip_left: usize,
        pre_skip_total: u64,
        decoded_total: u64,
        gain_scale: Option<f32>,
    },
}

enum FlacLogical {
    NeedMeta {
        info: FlacStreamInfo,
        title: Option<Vec<u8>>,
    },
    Ready {
        dec: Box<FlacFrameDecoder>,
        bps: u8,
        planar: Vec<Vec<i32>>,
    },
}

enum LogicalCodec {
    Vorbis(VorbisLogical),
    Opus(OpusLogical),
    Flac(FlacLogical),
}

impl LogicalCodec {
    fn from_bos(pkt: &[u8]) -> Option<Self> {
        if pkt.len() >= 30 && &pkt[..7] == b"\x01vorbis" {
            return Some(Self::Vorbis(VorbisLogical::NeedComment { ident: pkt.to_vec() }));
        }
        if pkt.len() >= 19 && &pkt[..8] == b"OpusHead" {
            let head = OpusHead::parse(pkt).ok()?;
            if !head.is_defined_mapping_family() || !(1..=2).contains(&head.channel_count) {
                return None;
            }
            return Some(Self::Opus(OpusLogical::NeedTags { head: Box::new(head) }));
        }
        if pkt.len() == 51
            && &pkt[..5] == b"\x7fFLAC"
            && pkt[5] == 1
            && &pkt[9..13] == b"fLaC"
            && (pkt[13] & 0x7F) == 0
            && u32::from_be_bytes([0, pkt[14], pkt[15], pkt[16]]) == 34
        {
            let info = FlacStreamInfo::parse(&pkt[17..51]).ok()?;
            if info.sample_rate == 0
                || !(1..=8).contains(&info.channels)
                || !matches!(info.bits_per_sample, 8 | 16 | 24)
            {
                return None;
            }
            return Some(Self::Flac(FlacLogical::NeedMeta { info, title: None }));
        }
        None
    }

    fn is_ready(&self) -> bool {
        matches!(
            self,
            Self::Vorbis(VorbisLogical::Ready { .. })
                | Self::Opus(OpusLogical::Ready { .. })
                | Self::Flac(FlacLogical::Ready { .. })
        )
    }
}

struct OggDecoderCore {
    audio_serial: Option<u32>,
    ignored_serials: VecDeque<u32>,
    packet_buf: Vec<u8>,
    codec: Option<LogicalCodec>,
    flac_mux: Option<FlacStreamMuxer>,
    consecutive_errors: usize,
}

impl OggDecoderCore {
    fn new() -> Self {
        Self {
            audio_serial: None,
            ignored_serials: VecDeque::new(),
            packet_buf: Vec::new(),
            codec: None,
            flac_mux: None,
            consecutive_errors: 0,
        }
    }

    fn is_ready(&self) -> bool {
        self.flac_mux.is_some() && self.codec.as_ref().is_some_and(LogicalCodec::is_ready)
    }

    fn note_ignored(&mut self, serial: u32) {
        if !self.ignored_serials.contains(&serial) {
            if self.ignored_serials.len() >= MAX_IGNORED_SERIALS {
                self.ignored_serials.pop_front();
            }
            self.ignored_serials.push_back(serial);
        }
    }

    fn ensure_muxer(
        &mut self,
        sample_rate: u32,
        channels: u16,
        bps: u8,
        flac_out: &mut Vec<u8>,
    ) -> Result<()> {
        if let Some(mux) = &self.flac_mux {
            if mux.sample_rate() != sample_rate || bps > mux.bits_per_sample() {
                return Err(RadioError::UnsupportedFormat);
            }
            if channels > mux.channels() {
                return Err(RadioError::UnsupportedFormat);
            }
            return Ok(());
        }
        let mux = FlacStreamMuxer::new_with_format(sample_rate, channels, bps)?;
        mux.write_header(flac_out);
        self.flac_mux = Some(mux);
        Ok(())
    }

    fn process_page(
        &mut self,
        page: ParsedPage,
        flac_out: &mut Vec<u8>,
        titles_out: &mut VecDeque<Vec<u8>>,
    ) -> Result<()> {
        if page.bos {
            // Reassemble the first packet from the BOS page (ID packets always fit on one page).
            let mut first_pkt = Vec::new();
            let mut pos = 0usize;
            for &seg in &page.segments {
                let len = usize::from(seg);
                let slice = page.content.get(pos..pos + len).ok_or(RadioError::NotStation)?;
                first_pkt.extend_from_slice(slice);
                pos += len;
                if len < 255 {
                    break;
                }
            }
            if let Some(codec) = LogicalCodec::from_bos(&first_pkt) {
                self.audio_serial = Some(page.serial);
                self.packet_buf.clear();
                self.codec = Some(codec);
                self.consecutive_errors = 0;
                // Process any extra packets on the same BOS page after the first.
                let mut seg_idx = 0usize;
                for (i, &seg) in page.segments.iter().enumerate() {
                    seg_idx = i + 1;
                    if seg < 255 {
                        break;
                    }
                }
                if seg_idx < page.segments.len() && pos < page.content.len() {
                    let mut p = pos;
                    for (i, &seg) in page.segments[seg_idx..].iter().enumerate() {
                        let len = usize::from(seg);
                        let slice = page.content.get(p..p + len).ok_or(RadioError::NotStation)?;
                        if self.packet_buf.len() + slice.len() > MAX_OGG_PACKET_BYTES {
                            return Err(RadioError::UnsupportedFormat);
                        }
                        self.packet_buf.extend_from_slice(slice);
                        p += len;
                        if len < 255 {
                            let pkt = std::mem::take(&mut self.packet_buf);
                            let is_last_on_page = seg_idx + i + 1 == page.segments.len();
                            self.handle_packet(
                                &pkt,
                                page.eos && is_last_on_page,
                                page.abgp,
                                flac_out,
                                titles_out,
                            )?;
                        }
                    }
                }
            } else {
                self.note_ignored(page.serial);
            }
            return Ok(());
        }

        if self.audio_serial != Some(page.serial) {
            if self.ignored_serials.contains(&page.serial) {
                return Ok(());
            }
            return Ok(());
        }

        if !page.continued && !self.packet_buf.is_empty() {
            self.packet_buf.clear();
        }

        let mut pos = 0usize;
        let total_segs = page.segments.len();
        for (idx, &seg) in page.segments.iter().enumerate() {
            let len = usize::from(seg);
            let slice = page.content.get(pos..pos + len).ok_or(RadioError::NotStation)?;
            if self.packet_buf.len() + slice.len() > MAX_OGG_PACKET_BYTES {
                self.packet_buf.clear();
                return Err(RadioError::UnsupportedFormat);
            }
            self.packet_buf.extend_from_slice(slice);
            pos += len;
            if len < 255 {
                let pkt = std::mem::take(&mut self.packet_buf);
                let is_eos_last = page.eos && idx + 1 == total_segs;
                self.handle_packet(&pkt, is_eos_last, page.abgp, flac_out, titles_out)?;
            }
        }
        Ok(())
    }

    fn handle_packet(
        &mut self,
        pkt: &[u8],
        is_eos_last: bool,
        abgp: u64,
        flac_out: &mut Vec<u8>,
        titles_out: &mut VecDeque<Vec<u8>>,
    ) -> Result<()> {
        let Some(mut codec) = self.codec.take() else {
            return Err(RadioError::UnsupportedFormat);
        };
        let res = match &mut codec {
            LogicalCodec::Vorbis(state) => {
                self.handle_vorbis(state, pkt, flac_out, titles_out)
            }
            LogicalCodec::Opus(state) => {
                self.handle_opus(state, pkt, is_eos_last, abgp, flac_out, titles_out)
            }
            LogicalCodec::Flac(state) => {
                self.handle_flac(state, pkt, flac_out, titles_out)
            }
        };
        self.codec = Some(codec);
        res
    }

    fn handle_vorbis(
        &mut self,
        state: &mut VorbisLogical,
        pkt: &[u8],
        flac_out: &mut Vec<u8>,
        titles_out: &mut VecDeque<Vec<u8>>,
    ) -> Result<()> {
        match state {
            VorbisLogical::NeedComment { ident } => {
                if pkt.len() < 7 || &pkt[..7] != b"\x03vorbis" {
                    return Err(RadioError::UnsupportedFormat);
                }
                let title = parse_vorbis_comment_title(&pkt[7..]);
                *state = VorbisLogical::NeedSetup {
                    ident: std::mem::take(ident),
                    comment: pkt.to_vec(),
                    title,
                };
                Ok(())
            }
            VorbisLogical::NeedSetup { ident, comment, title } => {
                if pkt.len() < 7 || &pkt[..7] != b"\x05vorbis" {
                    return Err(RadioError::UnsupportedFormat);
                }
                let dec = VorbisDecoder::new(ident, comment, pkt)
                    .map_err(|_| RadioError::UnsupportedFormat)?;
                let ch = dec.channels();
                if !(1..=2).contains(&ch) {
                    return Err(RadioError::UnsupportedFormat);
                }
                let sr = dec.sample_rate();
                self.ensure_muxer(sr, 2, 16, flac_out)?;
                let parsed_title = title.take().or_else(|| title_from_comments(&dec.comment().comments));
                if let Some(t) = parsed_title {
                    titles_out.push_back(t);
                }
                let pcm = vec![0.0f32; dec.max_frames_per_packet() * ch];
                *state = VorbisLogical::Ready { dec: Box::new(dec), pcm };
                Ok(())
            }
            VorbisLogical::Ready { dec, pcm } => {
                match dec.decode_interleaved(pkt, pcm) {
                    Ok(frames) => {
                        self.consecutive_errors = 0;
                        if frames > 0 {
                            let ch = dec.channels() as u16;
                            if let Some(mux) = &mut self.flac_mux {
                                mux.push_f32_interleaved(
                                    ch,
                                    &pcm[..frames * usize::from(ch)],
                                    flac_out,
                                )?;
                            }
                        }
                        Ok(())
                    }
                    Err(_) => {
                        self.consecutive_errors += 1;
                        if self.consecutive_errors >= MAX_OGG_CONSECUTIVE_ERRORS {
                            Err(RadioError::UnsupportedFormat)
                        } else {
                            Ok(())
                        }
                    }
                }
            }
        }
    }

    fn handle_opus(
        &mut self,
        state: &mut OpusLogical,
        pkt: &[u8],
        is_eos_last: bool,
        abgp: u64,
        flac_out: &mut Vec<u8>,
        titles_out: &mut VecDeque<Vec<u8>>,
    ) -> Result<()> {
        match state {
            OpusLogical::NeedTags { head } => {
                let tags = OpusTags::parse(pkt).map_err(|_| RadioError::UnsupportedFormat)?;
                self.ensure_muxer(48_000, 2, 16, flac_out)?;
                if let Some(t) = title_from_comments(&tags.comments) {
                    titles_out.push_back(t);
                }
                let dec = MultistreamDecoder::from_head(head);
                let gain_scale = if head.output_gain_q7_8 != 0 {
                    Some(10f32.powf(f32::from(head.output_gain_q7_8) / (20.0 * 256.0)))
                } else {
                    None
                };
                *state = OpusLogical::Ready {
                    dec: Box::new(dec),
                    pre_skip_left: usize::from(head.pre_skip),
                    pre_skip_total: u64::from(head.pre_skip),
                    decoded_total: 0,
                    gain_scale,
                };
                Ok(())
            }
            OpusLogical::Ready {
                dec,
                pre_skip_left,
                pre_skip_total,
                decoded_total,
                gain_scale,
            } => {
                if let Some(scale) = *gain_scale {
                    match dec.decode_packet_f32(pkt) {
                        Ok(mut audio) => {
                            self.consecutive_errors = 0;
                            let ch = usize::from(audio.channels);
                            let total = audio.samples_per_channel;
                            let skip = (*pre_skip_left).min(total);
                            *pre_skip_left -= skip;
                            let mut keep = total - skip;
                            if is_eos_last && abgp != u64::MAX {
                                let valid_total = abgp.saturating_sub(*pre_skip_total);
                                let max_keep = valid_total.saturating_sub(*decoded_total) as usize;
                                keep = keep.min(max_keep);
                            }
                            *decoded_total = decoded_total.saturating_add(keep as u64);
                            if keep > 0 {
                                let slice = &mut audio.pcm[skip * ch..(skip + keep) * ch];
                                for s in slice.iter_mut() {
                                    *s *= scale;
                                }
                                if let Some(mux) = &mut self.flac_mux {
                                    mux.push_f32_interleaved(u16::from(audio.channels), slice, flac_out)?;
                                }
                            }
                            Ok(())
                        }
                        Err(_) => {
                            self.consecutive_errors += 1;
                            if self.consecutive_errors >= MAX_OGG_CONSECUTIVE_ERRORS {
                                Err(RadioError::UnsupportedFormat)
                            } else {
                                Ok(())
                            }
                        }
                    }
                } else {
                    match dec.decode_packet(pkt) {
                        Ok(audio) => {
                            self.consecutive_errors = 0;
                            let ch = usize::from(audio.channels);
                            let total = audio.samples_per_channel;
                            let skip = (*pre_skip_left).min(total);
                            *pre_skip_left -= skip;
                            let mut keep = total - skip;
                            if is_eos_last && abgp != u64::MAX {
                                let valid_total = abgp.saturating_sub(*pre_skip_total);
                                let max_keep = valid_total.saturating_sub(*decoded_total) as usize;
                                keep = keep.min(max_keep);
                            }
                            *decoded_total = decoded_total.saturating_add(keep as u64);
                            if keep > 0 {
                                let slice = &audio.pcm[skip * ch..(skip + keep) * ch];
                                if let Some(mux) = &mut self.flac_mux {
                                    mux.push_i16_interleaved(u16::from(audio.channels), slice, flac_out)?;
                                }
                            }
                            Ok(())
                        }
                        Err(_) => {
                            self.consecutive_errors += 1;
                            if self.consecutive_errors >= MAX_OGG_CONSECUTIVE_ERRORS {
                                Err(RadioError::UnsupportedFormat)
                            } else {
                                Ok(())
                            }
                        }
                    }
                }
            }
        }
    }

    fn handle_flac(
        &mut self,
        state: &mut FlacLogical,
        pkt: &[u8],
        flac_out: &mut Vec<u8>,
        titles_out: &mut VecDeque<Vec<u8>>,
    ) -> Result<()> {
        let mut first_audio: Option<&[u8]> = None;
        if let FlacLogical::NeedMeta { info, title } = state {
            if pkt.len() >= 2 && pkt[0] == 0xFF && (pkt[1] & 0xFC) == 0xF8 {
                first_audio = Some(pkt);
            } else if pkt.len() >= 4 {
                let block_type = pkt[0] & 0x7F;
                let is_last = (pkt[0] & 0x80) != 0;
                if block_type == 4 {
                    if let Some(t) = parse_vorbis_comment_title(&pkt[4..]) {
                        *title = Some(t);
                    }
                }
                if !is_last {
                    return Ok(());
                }
            } else {
                return Err(RadioError::UnsupportedFormat);
            }

            let info_copy = info.clone();
            let parsed_title = title.take();
            let target_ch = if self.flac_mux.is_some() {
                self.flac_mux.as_ref().map_or(info_copy.channels as u16, |m| m.channels())
            } else {
                info_copy.channels as u16
            };
            self.ensure_muxer(info_copy.sample_rate, target_ch, info_copy.bits_per_sample as u8, flac_out)?;
            if let Some(t) = parsed_title {
                titles_out.push_back(t);
            }
            let bps = info_copy.bits_per_sample as u8;
            let planar = vec![Vec::new(); info_copy.channels as usize];
            let dec = FlacFrameDecoder::new(info_copy).map_err(|_| RadioError::UnsupportedFormat)?;
            *state = FlacLogical::Ready {
                dec: Box::new(dec),
                bps,
                planar,
            };
            if first_audio.is_none() {
                return Ok(());
            }
        }

        if let FlacLogical::Ready { dec, bps, planar } = state {
            for ch in planar.iter_mut() {
                ch.clear();
            }
            match dec.decode_frame(pkt, planar) {
                Ok((frames, _used)) => {
                    self.consecutive_errors = 0;
                    if frames > 0 {
                        if let Some(mux) = &mut self.flac_mux {
                            mux.push_i32_planar(planar, frames, *bps, flac_out)?;
                        }
                    }
                    Ok(())
                }
                Err(_) => {
                    self.consecutive_errors += 1;
                    if self.consecutive_errors >= MAX_OGG_CONSECUTIVE_ERRORS {
                        Err(RadioError::UnsupportedFormat)
                    } else {
                        Ok(())
                    }
                }
            }
        } else {
            Ok(())
        }
    }
}

    /// Probes `tail` for a valid Ogg Vorbis, Opus, or FLAC stream (requiring
/// valid CRC on the initial page and complete stream-0 headers).
pub(crate) fn probe_ogg_stream(
    upstream: &mut Option<Box<dyn Read + Send>>,
    hit_eof: bool,
    tail: &[u8],
    icy_demux: &UpstreamIcyDemuxer,
    meta_queue: &mut VecDeque<(u64, Vec<u8>)>,
    stop: Option<Arc<AtomicBool>>,
) -> Result<OggProbe> {
    if !tail.starts_with(b"OggS") {
        return Ok(OggProbe::NotOgg);
    }

    let mut test_buf = tail.to_vec();
    let mut core = OggDecoderCore::new();
    let mut flac_scratch = Vec::with_capacity(4096);
    let mut titles = VecDeque::new();

    loop {
        match try_parse_page(&mut test_buf, false) {
            Ok(Some(page)) => {
                if core.process_page(page, &mut flac_scratch, &mut titles).is_err() {
                    return Ok(OggProbe::NotOgg);
                }
                if core.is_ready() {
                    let Some(up) = upstream.take() else {
                        return Ok(OggProbe::NotOgg);
                    };
                    let mut icy_mux = DownstreamIcyMuxer::new(true);
                    let mut pending_meta = titles.pop_front();
                    if let Some((_, meta)) = meta_queue.pop_back() {
                        if pending_meta.is_none() {
                            pending_meta = Some(meta);
                        }
                    }
                    let mut out_buf = Vec::with_capacity(32 * 1024);
                    icy_mux.emit(&flac_scratch, &mut pending_meta, &mut out_buf);
                    let mut reader = OggFlacReader {
                        upstream: up,
                        upstream_eof: hit_eof,
                        stop,
                        in_audio: test_buf,
                        icy_demux: icy_demux.clone(),
                        icy_meta_queue: std::mem::take(meta_queue),
                        titles,
                        pending_meta,
                        core,
                        icy_mux,
                        flac_scratch: Vec::with_capacity(4096),
                        out_buf,
                        out_pos: 0,
                        finished: false,
                        pending_err: None,
                    };
                    reader.process_available_pages(hit_eof);
                    return Ok(OggProbe::Ready(Box::new(reader)));
                }
            }
            Ok(None) => {
                return Ok(if hit_eof || tail.len() >= MAX_OGG_PROBE_BYTES {
                    OggProbe::NotOgg
                } else {
                    OggProbe::NeedMore
                });
            }
            Err(_) => return Ok(OggProbe::NotOgg),
        }
    }
}

pub(crate) struct OggFlacReader {
    upstream: Box<dyn Read + Send>,
    upstream_eof: bool,
    stop: Option<Arc<AtomicBool>>,
    in_audio: Vec<u8>,
    icy_demux: UpstreamIcyDemuxer,
    icy_meta_queue: VecDeque<(u64, Vec<u8>)>,
    titles: VecDeque<Vec<u8>>,
    pending_meta: Option<Vec<u8>>,
    core: OggDecoderCore,
    icy_mux: DownstreamIcyMuxer,
    flac_scratch: Vec<u8>,
    out_buf: Vec<u8>,
    out_pos: usize,
    finished: bool,
    pending_err: Option<io::Error>,
}

impl OggFlacReader {
    fn emit_flac_into_out(&mut self) {
        if let Some(title) = self.titles.pop_front() {
            self.pending_meta = Some(title);
        }
        while let Some((_, meta)) = self.icy_meta_queue.pop_front() {
            if self.pending_meta.is_none() {
                self.pending_meta = Some(meta);
            }
        }
        if !self.flac_scratch.is_empty() {
            self.icy_mux
                .emit(&self.flac_scratch, &mut self.pending_meta, &mut self.out_buf);
            self.flac_scratch.clear();
        }
    }

    fn fail_stream(&mut self, msg: &'static str) {
        if let Some(mux) = &mut self.core.flac_mux {
            let _ = mux.finish(&mut self.flac_scratch);
        }
        self.emit_flac_into_out();
        self.finished = true;
        self.pending_err = Some(io::Error::new(io::ErrorKind::InvalidData, msg));
    }

    fn process_available_pages(&mut self, at_eof: bool) {
        if self.out_pos >= self.out_buf.len() {
            self.out_buf.clear();
            self.out_pos = 0;
        }
        loop {
            if self.in_audio.len() > MAX_OGG_BUFFER_BYTES {
                self.fail_stream("Ogg buffer exceeded limit");
                return;
            }
            match try_parse_page(&mut self.in_audio, true) {
                Ok(Some(page)) => {
                    self.flac_scratch.clear();
                    if let Err(_) = self.core.process_page(
                        page,
                        &mut self.flac_scratch,
                        &mut self.titles,
                    ) {
                        self.fail_stream("Ogg logical stream format changed or failed");
                        return;
                    }
                    self.emit_flac_into_out();
                }
                Ok(None) => break,
                Err(_) => {
                    self.fail_stream("lost Ogg page sync");
                    return;
                }
            }
        }
        if at_eof && !self.finished {
            if let Some(mux) = &mut self.core.flac_mux {
                let _ = mux.finish(&mut self.flac_scratch);
            }
            self.emit_flac_into_out();
            self.finished = true;
        }
    }
}

impl Read for OggFlacReader {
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

            let mut raw = [0u8; READ_CHUNK_SIZE];
            match self.upstream.read(&mut raw) {
                Ok(0) => {
                    self.upstream_eof = true;
                    self.process_available_pages(true);
                }
                Ok(n) => {
                    self.icy_demux.feed(&raw[..n], &mut self.in_audio, &mut self.icy_meta_queue);
                    self.process_available_pages(false);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Fuzz entry point for chained Ogg (Vorbis, Opus, FLAC) relay parsing and decoding.
pub fn fuzz_relay_ogg_stream(raw: &[u8]) -> Vec<u8> {
    let mut headers = BTreeMap::new();
    headers.insert("content-type".to_string(), "application/ogg".to_string());
    let reader: Box<dyn Read + Send> = Box::new(io::Cursor::new(raw.to_vec()));
    let Ok(mut stream) = crate::he_aac::AudioRelayStream::open(reader, &mut headers, None) else {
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
    fn parses_vorbis_comment_artist_and_title_case_insensitively() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&4u32.to_le_bytes());
        raw.extend_from_slice(b"test");
        raw.extend_from_slice(&3u32.to_le_bytes());
        for c in ["ALBUM=Ignore", "title=Blue Train", "Artist=John Coltrane"] {
            raw.extend_from_slice(&(c.len() as u32).to_le_bytes());
            raw.extend_from_slice(c.as_bytes());
        }
        let got = parse_vorbis_comment_title(&raw).unwrap();
        assert_eq!(String::from_utf8(got).unwrap(), "StreamTitle='John Coltrane - Blue Train';");
    }

    #[test]
    fn rejects_invalid_crc_ogg_page_during_probe() {
        let mut page = vec![0u8; 29];
        page[0..4].copy_from_slice(b"OggS");
        page[5] = CONTAINS_FIRST_PAGE_OF_BITSTREAM;
        page[26] = 1;
        page[27] = 1;
        assert!(try_parse_page(&mut page, false).is_err());
    }
}
