//! Fragmented MP4 (ISO BMFF / CMAF) initialization and media segment demuxing
//! for HLS AAC (`mp4a`) and FLAC (`fLaC` + `dfLa`) streams.
//!
//! All input comes from untrusted stations: top-level box boundaries are
//! scanned and bounded to at most [`MAX_HLS_SEGMENT_BYTES`] and [`MAX_FMP4_BOXES`]
//! before passing any box slice to `mp4_atom`, encrypted tracks/boxes
//! (`enca`, `sinf`, `pssh`, `senc`) fail immediately with [`RadioError::HlsEncrypted`],
//! and sample offsets/counts are checked against the containing `mdat` box.

use crate::flac_mux::{write_adts_frame, FlacStreamMuxer};
use crate::hls::MAX_HLS_SEGMENT_BYTES;
use crate::ts::AudioFormat;
use crate::{RadioError, Result};
use mp4_atom::{Codec, Decode, FlacMetadataBlock, FourCC, Moof, Moov, TrunEntry};
use rusty_aac::{config, sf_index_for_rate, AacDecoder};

const MAX_FMP4_BOXES: usize = 256;
const MAX_MOOV_BOX_BYTES: usize = 256 * 1024;
const MAX_MOOF_BOX_BYTES: usize = 1024 * 1024;
const MAX_FMP4_TRAFS: usize = 64;
const MAX_FMP4_TRUNS: usize = 64;
const MAX_FMP4_SAMPLES_PER_TRUN: usize = 16_384;
const MAX_FMP4_SAMPLES_PER_SEGMENT: usize = 32_768;
pub(crate) const MAX_FMP4_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_AAC_CONSECUTIVE_ERRORS: usize = 16;

const FOURCC_FTYP: FourCC = FourCC::new(b"ftyp");
const FOURCC_STYP: FourCC = FourCC::new(b"styp");
const FOURCC_SIDX: FourCC = FourCC::new(b"sidx");
const FOURCC_MOOV: FourCC = FourCC::new(b"moov");
const FOURCC_MOOF: FourCC = FourCC::new(b"moof");
const FOURCC_MDAT: FourCC = FourCC::new(b"mdat");
const FOURCC_EMSG: FourCC = FourCC::new(b"emsg");
const FOURCC_PRFT: FourCC = FourCC::new(b"prft");
const FOURCC_FREE: FourCC = FourCC::new(b"free");
const FOURCC_SKIP: FourCC = FourCC::new(b"skip");
const FOURCC_PSSH: FourCC = FourCC::new(b"pssh");
const FOURCC_ENCA: FourCC = FourCC::new(b"enca");
const FOURCC_ENCV: FourCC = FourCC::new(b"encv");
const FOURCC_ENCU: FourCC = FourCC::new(b"encu");
const FOURCC_ENCS: FourCC = FourCC::new(b"encs");

/// True when `data` begins with a recognized ISO BMFF / CMAF top-level box.
pub(crate) fn is_fmp4_box(data: &[u8]) -> bool {
    let Some(hdr) = data.get(4..8) else {
        return false;
    };
    let kind = FourCC::new(&[hdr[0], hdr[1], hdr[2], hdr[3]]);
    matches!(
        kind,
        FOURCC_FTYP
            | FOURCC_STYP
            | FOURCC_SIDX
            | FOURCC_MOOV
            | FOURCC_MOOF
            | FOURCC_MDAT
            | FOURCC_EMSG
            | FOURCC_PRFT
            | FOURCC_PSSH
    )
}

#[derive(Clone, Copy, Debug)]
struct TopBox {
    kind: FourCC,
    start: usize,
    header_len: usize,
    end: usize,
}

fn scan_top_boxes(data: &[u8]) -> Result<Vec<TopBox>> {
    if data.len() > MAX_HLS_SEGMENT_BYTES {
        return Err(RadioError::NotStation);
    }
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        if out.len() >= MAX_FMP4_BOXES {
            return Err(RadioError::HlsFmp4);
        }
        if data.len() - pos < 8 {
            return Err(RadioError::HlsFmp4);
        }
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        let kind = FourCC::new(&[data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]);
        let (header_len, box_size) = if size32 == 0 {
            (8usize, data.len() - pos)
        } else if size32 == 1 {
            if data.len() - pos < 16 {
                return Err(RadioError::HlsFmp4);
            }
            let size64 = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            let s = usize::try_from(size64).map_err(|_| RadioError::HlsFmp4)?;
            (16usize, s)
        } else {
            (8usize, usize::try_from(size32).map_err(|_| RadioError::HlsFmp4)?)
        };
        if box_size < header_len {
            return Err(RadioError::HlsFmp4);
        }
        let end = pos.checked_add(box_size).ok_or(RadioError::HlsFmp4)?;
        if end > data.len() {
            return Err(RadioError::HlsFmp4);
        }
        if kind == FOURCC_PSSH {
            return Err(RadioError::HlsEncrypted);
        }
        out.push(TopBox {
            kind,
            start: pos,
            header_len,
            end,
        });
        pos = end;
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FlacParams {
    stream_info_34: [u8; 34],
    sample_rate: u32,
    channels: u8,
    bps: u8,
}

struct HeAacDecodeState {
    decoder: Box<AacDecoder>,
    flac_mux: FlacStreamMuxer,
    raw_asc: Vec<u8>,
    out_rate: u32,
    consecutive_errors: usize,
}

enum TrackCodec {
    AdtsAac {
        profile_bits: u8,
        sf_idx: u8,
        channel_cfg: u8,
    },
    HeAac(Box<HeAacDecodeState>),
    Flac(FlacParams),
}

struct TrackConfig {
    track_id: u32,
    default_sample_size: u32,
    codec: TrackCodec,
}

impl TrackConfig {
    fn output_format(&self) -> AudioFormat {
        match &self.codec {
            TrackCodec::AdtsAac { .. } => AudioFormat::Aac,
            TrackCodec::HeAac(_) | TrackCodec::Flac(_) => AudioFormat::Flac,
        }
    }
}

fn is_encrypted_codec(kind: FourCC) -> bool {
    matches!(kind, FOURCC_ENCA | FOURCC_ENCV | FOURCC_ENCU | FOURCC_ENCS)
}

fn build_flac_header_block(params: &FlacParams) -> [u8; 42] {
    let mut hdr = [0u8; 42];
    hdr[..4].copy_from_slice(b"fLaC");
    hdr[4] = 0x80; // Last metadata block, type 0 (STREAMINFO).
    hdr[5..8].copy_from_slice(&34u32.to_be_bytes()[1..4]);
    hdr[8..42].copy_from_slice(&params.stream_info_34);
    hdr
}

fn parse_flac_dfla(blocks: &[FlacMetadataBlock]) -> Result<FlacParams> {
    for block in blocks {
        if let FlacMetadataBlock::StreamInfo {
            minimum_block_size,
            maximum_block_size,
            minimum_frame_size,
            maximum_frame_size,
            sample_rate,
            num_channels_minus_one,
            bits_per_sample_minus_one,
            ..
        } = block
        {
            let channels = num_channels_minus_one.saturating_add(1);
            let bps = bits_per_sample_minus_one.saturating_add(1);
            if *sample_rate == 0
                || *sample_rate > 0xF_FFFF
                || !(1..=8).contains(&channels)
                || !matches!(bps, 8 | 16 | 24)
            {
                return Err(RadioError::UnsupportedFormat);
            }
            let min_fs = u32::from(*minimum_frame_size).to_be_bytes();
            let max_fs = u32::from(*maximum_frame_size).to_be_bytes();
            let packed = (u64::from(*sample_rate) << 44)
                | (u64::from(*num_channels_minus_one & 0x07) << 41)
                | (u64::from(*bits_per_sample_minus_one & 0x1F) << 36);

            // Live HLS stream: force total_samples and MD5 to zero so Chilpa plays continuously.
            let mut si = [0u8; 34];
            si[0..2].copy_from_slice(&minimum_block_size.to_be_bytes());
            si[2..4].copy_from_slice(&maximum_block_size.to_be_bytes());
            si[4..7].copy_from_slice(&min_fs[1..4]);
            si[7..10].copy_from_slice(&max_fs[1..4]);
            si[10..18].copy_from_slice(&packed.to_be_bytes());
            return Ok(FlacParams {
                stream_info_34: si,
                sample_rate: *sample_rate,
                channels,
                bps,
            });
        }
    }
    Err(RadioError::HlsFmp4)
}

fn build_track_from_mp4a(mp4a: &mp4_atom::Mp4a) -> Result<TrackCodec> {
    let raw_asc = mp4a
        .esds
        .es_desc
        .dec_config
        .dec_specific
        .as_ref()
        .map(|s| s.raw.clone())
        .unwrap_or_default();

    if !raw_asc.is_empty() {
        let cfg = config::parse(&raw_asc).map_err(|_| RadioError::UnsupportedFormat)?;
        if cfg.sbr || cfg.ps {
            let dec = AacDecoder::with_config_bytes(&raw_asc)
                .map_err(|_| RadioError::UnsupportedFormat)?;
            let out_rate = if cfg.ext_sample_rate > 0 {
                cfg.ext_sample_rate
            } else {
                cfg.sample_rate
            };
            if out_rate == 0 || out_rate > 0xF_FFFF {
                return Err(RadioError::UnsupportedFormat);
            }
            return Ok(TrackCodec::HeAac(Box::new(HeAacDecodeState {
                decoder: Box::new(dec),
                flac_mux: FlacStreamMuxer::new(out_rate),
                raw_asc,
                out_rate,
                consecutive_errors: 0,
            })));
        }
        let Some(sf_idx) = sf_index_for_rate(cfg.sample_rate) else {
            return Err(RadioError::UnsupportedFormat);
        };
        if !(1..=4).contains(&cfg.object_type) || !(1..=7).contains(&cfg.channel_config) {
            return Err(RadioError::UnsupportedFormat);
        }
        return Ok(TrackCodec::AdtsAac {
            profile_bits: cfg.object_type - 1,
            sf_idx,
            channel_cfg: cfg.channel_config,
        });
    }

    let sr = u32::from(mp4a.audio.sample_rate.integer());
    let ch = u8::try_from(mp4a.audio.channel_count).map_err(|_| RadioError::UnsupportedFormat)?;
    let Some(sf_idx) = sf_index_for_rate(sr) else {
        return Err(RadioError::UnsupportedFormat);
    };
    if !(1..=7).contains(&ch) {
        return Err(RadioError::UnsupportedFormat);
    }
    Ok(TrackCodec::AdtsAac {
        profile_bits: 1, // AAC-LC
        sf_idx,
        channel_cfg: ch,
    })
}

fn parse_moov_track(moov_bytes: &[u8]) -> Result<TrackConfig> {
    if moov_bytes.len() > MAX_MOOV_BOX_BYTES {
        return Err(RadioError::HlsFmp4);
    }
    let mut slice = moov_bytes;
    let moov = Moov::decode(&mut slice).map_err(|_| RadioError::HlsFmp4)?;

    let mut trex_sizes: Vec<(u32, u32)> = Vec::new();
    if let Some(mvex) = &moov.mvex {
        for trex in &mvex.trex {
            trex_sizes.push((trex.track_id, trex.default_sample_size));
        }
    }

    let mut saw_encrypted = false;
    let mut chosen: Option<TrackConfig> = None;
    for trak in &moov.trak {
        if trak.senc.is_some() {
            saw_encrypted = true;
            continue;
        }
        for codec in &trak.mdia.minf.stbl.stsd.codecs {
            if let Codec::Unknown(fourcc, _) = codec {
                if is_encrypted_codec(*fourcc) {
                    saw_encrypted = true;
                }
                continue;
            }
            if chosen.is_some() {
                continue;
            }
            let track_codec = match codec {
                Codec::Mp4a(mp4a) => build_track_from_mp4a(mp4a)?,
                Codec::Flac(flac) => TrackCodec::Flac(parse_flac_dfla(&flac.dfla.blocks)?),
                _ => continue,
            };
            let track_id = trak.tkhd.track_id;
            let default_sample_size = trex_sizes
                .iter()
                .find(|(id, _)| *id == track_id)
                .map_or(0, |(_, s)| *s);
            chosen = Some(TrackConfig {
                track_id,
                default_sample_size,
                codec: track_codec,
            });
        }
    }

    if saw_encrypted {
        return Err(RadioError::HlsEncrypted);
    }
    chosen.ok_or(RadioError::HlsFmp4)
}

/// Stateful fragmented MP4 audio demuxer for HLS playlists.
pub(crate) struct Fmp4AudioDemuxer {
    track: Option<TrackConfig>,
    emitted_flac_header: bool,
    emitted_flac_params: Option<FlacParams>,
    emitted_he_rate: Option<u32>,
    peak_output_bytes: usize,
}

impl Fmp4AudioDemuxer {
    pub(crate) fn new() -> Self {
        Self {
            track: None,
            emitted_flac_header: false,
            emitted_flac_params: None,
            emitted_he_rate: None,
            peak_output_bytes: 0,
        }
    }

    /// Resets learned init track table at a discontinuity while preserving any
    /// already-emitted FLAC header contract so the downstream FLAC byte stream
    /// stays continuous.
    pub(crate) fn reset(&mut self) {
        self.track = None;
    }

    /// Parses an initialization segment (`#EXT-X-MAP`) carrying `moov`.
    pub(crate) fn load_init(&mut self, data: &[u8]) -> Result<()> {
        let boxes = scan_top_boxes(data)?;
        let mut loaded = false;
        for b in boxes {
            if b.kind == FOURCC_MOOV {
                let next = parse_moov_track(&data[b.start..b.end])?;
                self.install_track(next)?;
                loaded = true;
            }
        }
        if loaded {
            Ok(())
        } else {
            Err(RadioError::HlsFmp4)
        }
    }

    fn install_track(&mut self, mut next: TrackConfig) -> Result<()> {
        if let TrackCodec::Flac(params) = &next.codec {
            if let Some(prev) = self.emitted_flac_params {
                if (prev.sample_rate, prev.channels, prev.bps)
                    != (params.sample_rate, params.channels, params.bps)
                {
                    return Err(RadioError::UnsupportedFormat);
                }
            }
        }
        if let TrackCodec::HeAac(he_next) = &mut next.codec {
            if let Some(prev_rate) = self.emitted_he_rate {
                if prev_rate != he_next.out_rate {
                    return Err(RadioError::UnsupportedFormat);
                }
            }
            // Carry across continuous FLAC framing state on init reloads if same rate.
            if let Some(prev_track) = self.track.as_mut() {
                if let TrackCodec::HeAac(he_prev) = &mut prev_track.codec {
                    if he_prev.raw_asc == he_next.raw_asc && he_prev.out_rate == he_next.out_rate {
                        std::mem::swap(&mut he_next.flac_mux, &mut he_prev.flac_mux);
                        std::mem::swap(&mut he_next.decoder, &mut he_prev.decoder);
                    }
                }
            }
        }
        self.track = Some(next);
        Ok(())
    }

    /// Extracts elementary audio frames (`AudioFormat::Aac` ADTS or continuous
    /// `AudioFormat::Flac`) from one fMP4 media segment (`styp` + `moof` + `mdat`).
    pub(crate) fn extract_segment(&mut self, data: &[u8]) -> Result<(AudioFormat, Vec<u8>)> {
        let boxes = scan_top_boxes(data)?;
        if boxes.is_empty() {
            return Err(RadioError::HlsFmp4);
        }

        let mdat_ranges: Vec<(usize, usize)> = boxes
            .iter()
            .filter(|b| b.kind == FOURCC_MDAT)
            .map(|b| (b.start + b.header_len, b.end))
            .collect();

        let mut emit_header = !self.emitted_flac_header;
        let mut out_bytes = Vec::new();
        let mut out_fmt: Option<AudioFormat> = None;
        let mut total_samples = 0usize;
        let mut max_used_end = 0usize;

        for b in boxes {
            match b.kind {
                FOURCC_MOOV => {
                    let next = parse_moov_track(&data[b.start..b.end])?;
                    self.install_track(next)?;
                }
                FOURCC_MOOF => {
                    let track = self.track.as_mut().ok_or(RadioError::HlsFmp4)?;
                    let fmt = track.output_format();
                    if let Some(prev) = out_fmt {
                        if prev != fmt {
                            return Err(RadioError::UnsupportedFormat);
                        }
                    } else {
                        out_fmt = Some(fmt);
                    }

                    if b.end.saturating_sub(b.start) > MAX_MOOF_BOX_BYTES {
                        return Err(RadioError::HlsFmp4);
                    }
                    let mut moof_slice = &data[b.start..b.end];
                    let moof = Moof::decode(&mut moof_slice).map_err(|_| RadioError::HlsFmp4)?;
                    if moof.traf.len() > MAX_FMP4_TRAFS {
                        return Err(RadioError::HlsFmp4);
                    }

                    for traf in &moof.traf {
                        if traf.senc.is_some() {
                            return Err(RadioError::HlsEncrypted);
                        }
                        if traf.tfhd.track_id != track.track_id {
                            continue;
                        }
                        if traf.trun.len() > MAX_FMP4_TRUNS {
                            return Err(RadioError::HlsFmp4);
                        }
                        let default_size = traf
                            .tfhd
                            .default_sample_size
                            .unwrap_or(track.default_sample_size);
                        let base_offset = match traf.tfhd.base_data_offset {
                            Some(off) => usize::try_from(off).map_err(|_| RadioError::HlsFmp4)?,
                            None => b.start,
                        };
                        let mut implicit_cursor = base_offset;

                        for trun in &traf.trun {
                            if trun.samples.len() > MAX_FMP4_SAMPLES_PER_TRUN {
                                return Err(RadioError::HlsFmp4);
                            }
                            total_samples = total_samples
                                .checked_add(trun.samples.len())
                                .ok_or(RadioError::HlsFmp4)?;
                            if total_samples > MAX_FMP4_SAMPLES_PER_SEGMENT {
                                return Err(RadioError::HlsFmp4);
                            }
                            let mut pos = match trun.data_offset {
                                Some(rel) => {
                                    let signed = i64::try_from(base_offset)
                                        .ok()
                                        .and_then(|v| v.checked_add(i64::from(rel)))
                                        .ok_or(RadioError::HlsFmp4)?;
                                    usize::try_from(signed).map_err(|_| RadioError::HlsFmp4)?
                                }
                                None => implicit_cursor,
                            };

                            for entry in trun.samples.iter() {
                                let size = sample_size(&entry, default_size)?;
                                let end = pos.checked_add(size).ok_or(RadioError::HlsFmp4)?;
                                if pos < max_used_end
                                    || end > data.len()
                                    || !mdat_ranges.iter().any(|&(ms, me)| pos >= ms && end <= me)
                                {
                                    return Err(RadioError::HlsFmp4);
                                }
                                max_used_end = end;
                                let sample = &data[pos..end];
                                let res = emit_sample(track, sample, &mut emit_header, &mut out_bytes);
                                self.peak_output_bytes = self.peak_output_bytes.max(out_bytes.len());
                                res?;
                                pos = end;
                            }
                            implicit_cursor = pos;
                        }
                    }
                }
                FOURCC_FTYP | FOURCC_STYP | FOURCC_SIDX | FOURCC_MDAT | FOURCC_EMSG | FOURCC_PRFT
                | FOURCC_FREE | FOURCC_SKIP => {}
                _ => {}
            }
        }

        let fmt = out_fmt.ok_or(RadioError::HlsFmp4)?;
        if fmt == AudioFormat::Flac && !self.emitted_flac_header && !emit_header {
            self.emitted_flac_header = true;
            if let Some(track) = &self.track {
                match &track.codec {
                    TrackCodec::Flac(params) => self.emitted_flac_params = Some(*params),
                    TrackCodec::HeAac(state) => self.emitted_he_rate = Some(state.out_rate),
                    TrackCodec::AdtsAac { .. } => {}
                }
            }
        }
        Ok((fmt, out_bytes))
    }
}

fn emit_sample(
    track: &mut TrackConfig,
    sample: &[u8],
    emit_flac_header: &mut bool,
    out: &mut Vec<u8>,
) -> Result<()> {
    match &mut track.codec {
        TrackCodec::AdtsAac {
            profile_bits,
            sf_idx,
            channel_cfg,
        } => {
            let need = sample.len().checked_add(7).ok_or(RadioError::NotStation)?;
            if out.len().checked_add(need).is_none_or(|n| n > MAX_FMP4_OUTPUT_BYTES) {
                return Err(RadioError::HlsFmp4);
            }
            write_adts_frame(*profile_bits, *sf_idx, *channel_cfg, sample, out)
                .map_err(|_| RadioError::NotStation)
        }
        TrackCodec::Flac(params) => {
            if sample.len() < 6 || sample[0] != 0xFF || (sample[1] & 0xFE) != 0xF8 {
                return Err(RadioError::HlsFmp4);
            }
            let header_need: usize = if *emit_flac_header { 42 } else { 0 };
            let need = header_need.checked_add(sample.len()).ok_or(RadioError::HlsFmp4)?;
            if out.len().checked_add(need).is_none_or(|n| n > MAX_FMP4_OUTPUT_BYTES) {
                return Err(RadioError::HlsFmp4);
            }
            if *emit_flac_header {
                out.extend_from_slice(&build_flac_header_block(params));
                *emit_flac_header = false;
            }
            out.extend_from_slice(sample);
            Ok(())
        }
        TrackCodec::HeAac(state) => {
            if *emit_flac_header {
                if out.len().checked_add(42).is_none_or(|n| n > MAX_FMP4_OUTPUT_BYTES) {
                    return Err(RadioError::HlsFmp4);
                }
                state.flac_mux.write_header(out);
                *emit_flac_header = false;
            }
            if out.len() >= MAX_FMP4_OUTPUT_BYTES {
                return Err(RadioError::HlsFmp4);
            }
            match state.decoder.decode(sample, None) {
                Ok(decoded) => {
                    if decoded.sample_rate != state.out_rate || !(1..=2).contains(&decoded.channels)
                    {
                        return Err(RadioError::UnsupportedFormat);
                    }
                    state.consecutive_errors = 0;
                    let max_add = state.flac_mux.max_flush_bytes(decoded.frames());
                    if out.len().checked_add(max_add).is_none_or(|n| n > MAX_FMP4_OUTPUT_BYTES) {
                        return Err(RadioError::HlsFmp4);
                    }
                    state
                        .flac_mux
                        .push_f32_interleaved(decoded.channels, &decoded.samples, out)
                        .map_err(|_| RadioError::UnsupportedFormat)?;
                    if out.len() > MAX_FMP4_OUTPUT_BYTES {
                        return Err(RadioError::HlsFmp4);
                    }
                }
                Err(_) => {
                    state.consecutive_errors += 1;
                    if state.consecutive_errors >= MAX_AAC_CONSECUTIVE_ERRORS {
                        return Err(RadioError::UnsupportedFormat);
                    }
                }
            }
            Ok(())
        }
    }
}

fn sample_size(entry: &TrunEntry, default_size: u32) -> Result<usize> {
    let sz = entry.size.unwrap_or(default_size);
    if sz == 0 {
        return Err(RadioError::HlsFmp4);
    }
    usize::try_from(sz).map_err(|_| RadioError::HlsFmp4)
}

/// Fuzz entry point: exercises initialization + media fragment parsing over
/// arbitrary untrusted byte slices without panicking or allocating unboundedly.
pub fn fuzz_relay_fmp4_segment(data: &[u8]) -> Vec<u8> {
    let mut demux = Fmp4AudioDemuxer::new();
    // Mode 0: whole slice as single self-contained segment; Mode 1: split into init + segment.
    let out = if data.first().copied().unwrap_or(0) & 1 == 1 && data.len() > 3 {
        let split_hi = usize::from(data[1]);
        let split_lo = usize::from(data[2]);
        let split = ((split_hi << 8) | split_lo).min(data.len() - 3);
        let (init, seg) = data[3..].split_at(split);
        if demux.load_init(init).is_ok() {
            demux.extract_segment(seg).map(|(_, out)| out).unwrap_or_default()
        } else {
            Vec::new()
        }
    } else {
        demux.extract_segment(data).map(|(_, out)| out).unwrap_or_default()
    };
    assert!(demux.peak_output_bytes <= MAX_FMP4_OUTPUT_BYTES);
    assert!(out.len() <= MAX_FMP4_OUTPUT_BYTES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mp4_atom::esds::{DecoderConfig, DecoderSpecific, EsDescriptor, SLConfig};
    use mp4_atom::{
        Audio, Encode, Esds, FixedPoint, Mdat, Mfhd, Mp4a, Mvex, Stsd, Tfhd, Tkhd, Traf, Trak,
        Trex, Trun, TrunSamples,
    };

    fn test_he_aac_moov() -> Vec<u8> {
        let bits: u32 = (5u32 << 27) | (6u32 << 23) | (2u32 << 19) | (3u32 << 15) | (2u32 << 10);
        let asc = bits.to_be_bytes().to_vec();
        let codec = Codec::Mp4a(Mp4a {
            audio: Audio {
                data_reference_index: 1,
                channel_count: 2,
                sample_size: 16,
                sample_rate: FixedPoint::from(24_000u16),
            },
            esds: Esds {
                es_desc: EsDescriptor {
                    es_id: 1,
                    depends_on_es_id: None,
                    url: None,
                    ocr_es_id: None,
                    stream_priority: 0,
                    dec_config: DecoderConfig {
                        object_type_indication: 0x40,
                        stream_type: 5,
                        up_stream: 0,
                        buffer_size_db: Default::default(),
                        max_bitrate: 64_000,
                        avg_bitrate: 64_000,
                        dec_specific: Some(DecoderSpecific {
                            raw: asc,
                            profile: 0,
                            freq_index: 0,
                            chan_conf: 0,
                        }),
                    },
                    sl_config: SLConfig::default(),
                },
            },
            btrt: None,
            taic: None,
        });
        let mut trak = Trak {
            tkhd: Tkhd { track_id: 1, ..Default::default() },
            ..Default::default()
        };
        trak.mdia.mdhd.timescale = 24_000;
        trak.mdia.minf.stbl.stsd = Stsd { codecs: vec![codec] };
        let mut moov = Moov {
            mvex: Some(Mvex {
                mehd: None,
                trex: vec![Trex {
                    track_id: 1,
                    default_sample_description_index: 1,
                    default_sample_duration: 1024,
                    default_sample_size: 0,
                    default_sample_flags: 0,
                }],
            }),
            ..Default::default()
        };
        moov.mvhd.timescale = 24_000;
        moov.trak.push(trak);
        let mut out = Vec::new();
        moov.encode(&mut out).unwrap();
        out
    }

    #[test]
    fn fmp4_rejects_overlapping_backward_sample_ranges() {
        let mut demux = Fmp4AudioDemuxer::new();
        let asc = vec![0x12u8, 0x10]; // AAC-LC 44.1kHz stereo
        let codec = Codec::Mp4a(Mp4a {
            audio: Audio {
                data_reference_index: 1,
                channel_count: 2,
                sample_size: 16,
                sample_rate: FixedPoint::from(44_100u16),
            },
            esds: Esds {
                es_desc: EsDescriptor {
                    es_id: 1,
                    depends_on_es_id: None,
                    url: None,
                    ocr_es_id: None,
                    stream_priority: 0,
                    dec_config: DecoderConfig {
                        object_type_indication: 0x40,
                        stream_type: 5,
                        up_stream: 0,
                        buffer_size_db: Default::default(),
                        max_bitrate: 128_000,
                        avg_bitrate: 128_000,
                        dec_specific: Some(DecoderSpecific {
                            raw: asc,
                            profile: 0,
                            freq_index: 0,
                            chan_conf: 0,
                        }),
                    },
                    sl_config: SLConfig::default(),
                },
            },
            btrt: None,
            taic: None,
        });
        let mut trak = Trak {
            tkhd: Tkhd { track_id: 1, ..Default::default() },
            ..Default::default()
        };
        trak.mdia.minf.stbl.stsd = Stsd { codecs: vec![codec] };
        let mut moov = Moov {
            mvex: Some(Mvex {
                mehd: None,
                trex: vec![Trex {
                    track_id: 1,
                    default_sample_description_index: 1,
                    default_sample_duration: 1024,
                    default_sample_size: 0,
                    default_sample_flags: 0,
                }],
            }),
            ..Default::default()
        };
        moov.trak.push(trak);
        let mut init = Vec::new();
        moov.encode(&mut init).unwrap();
        demux.load_init(&init).unwrap();

        let sample = vec![0x21u8, 0x10, 0x04, 0x60, 0x8C, 0x1C];
        let probe_moof = Moof {
            mfhd: Mfhd { sequence_number: 1 },
            traf: vec![Traf {
                tfhd: Tfhd { track_id: 1, default_base_is_moof: true, ..Default::default() },
                tfdt: None,
                trun: vec![
                    Trun {
                        data_offset: Some(0),
                        samples: TrunSamples::Explicit(vec![TrunEntry {
                            duration: Some(1024),
                            size: Some(sample.len() as u32),
                            flags: None,
                            cts: None,
                        }]),
                    },
                    Trun {
                        data_offset: Some(0),
                        samples: TrunSamples::Explicit(vec![TrunEntry {
                            duration: Some(1024),
                            size: Some(sample.len() as u32),
                            flags: None,
                            cts: None,
                        }]),
                    },
                ],
                ..Default::default()
            }],
        };
        let mut tmp = Vec::new();
        probe_moof.encode(&mut tmp).unwrap();
        let data_off = (tmp.len() + 8) as i32;
        let moof = Moof {
            mfhd: Mfhd { sequence_number: 1 },
            traf: vec![Traf {
                tfhd: Tfhd { track_id: 1, default_base_is_moof: true, ..Default::default() },
                tfdt: None,
                trun: vec![
                    Trun {
                        data_offset: Some(data_off),
                        samples: TrunSamples::Explicit(vec![TrunEntry {
                            duration: Some(1024),
                            size: Some(sample.len() as u32),
                            flags: None,
                            cts: None,
                        }]),
                    },
                    // Second trun rewinds back to the same first sample bytes in mdat.
                    Trun {
                        data_offset: Some(data_off),
                        samples: TrunSamples::Explicit(vec![TrunEntry {
                            duration: Some(1024),
                            size: Some(sample.len() as u32),
                            flags: None,
                            cts: None,
                        }]),
                    },
                ],
                ..Default::default()
            }],
        };
        let mut seg = Vec::new();
        moof.encode(&mut seg).unwrap();
        Mdat { data: sample }.encode(&mut seg).unwrap();
        assert_eq!(demux.extract_segment(&seg), Err(RadioError::HlsFmp4));
    }

    #[test]
    fn fmp4_caps_he_aac_output_bytes_and_records_peak() {
        let mut demux = Fmp4AudioDemuxer::new();
        demux.load_init(&test_he_aac_moov()).unwrap();

        let adts_bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/tones_hev1.aac"),
        )
        .unwrap();
        let hdr = rusty_aac::parse_adts(&adts_bytes).unwrap();
        let first_au = adts_bytes[hdr.header_len..hdr.frame_length].to_vec();

        // 2,200 tiny HE-AAC frames (~370 KB segment) would expand past MAX_FMP4_OUTPUT_BYTES (~18 MB FLAC).
        let n_samples = 2200usize;
        let entries = vec![
            TrunEntry {
                duration: Some(1024),
                size: Some(first_au.len() as u32),
                flags: None,
                cts: None,
            };
            n_samples
        ];
        let mut mdat_payload = Vec::with_capacity(first_au.len() * n_samples);
        for _ in 0..n_samples {
            mdat_payload.extend_from_slice(&first_au);
        }

        let make_moof = |data_off: i32| Moof {
            mfhd: Mfhd { sequence_number: 1 },
            traf: vec![Traf {
                tfhd: Tfhd { track_id: 1, default_base_is_moof: true, ..Default::default() },
                tfdt: None,
                trun: vec![Trun {
                    data_offset: Some(data_off),
                    samples: TrunSamples::Explicit(entries.clone()),
                }],
                ..Default::default()
            }],
        };
        let mut tmp = Vec::new();
        make_moof(0).encode(&mut tmp).unwrap();
        let mut seg = Vec::new();
        make_moof((tmp.len() + 8) as i32).encode(&mut seg).unwrap();
        Mdat { data: mdat_payload }.encode(&mut seg).unwrap();
        assert!(seg.len() < 1024 * 1024, "test segment must be small: {}", seg.len());

        assert_eq!(demux.extract_segment(&seg), Err(RadioError::HlsFmp4));
        assert!(demux.peak_output_bytes <= MAX_FMP4_OUTPUT_BYTES);
        assert!(demux.peak_output_bytes > MAX_FMP4_OUTPUT_BYTES - 32 * 1024);
    }
}
