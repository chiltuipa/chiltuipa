//! Fragmented MP4 (ISO BMFF / CMAF) initialization and media segment demuxing
//! for HLS AAC (`mp4a`) and FLAC (`fLaC` + `dfLa`) streams.
//!
//! All input comes from untrusted stations: top-level box boundaries are
//! scanned and bounded to at most [`MAX_HLS_SEGMENT_BYTES`] and [`MAX_FMP4_BOXES`]
//! before passing any box slice to `mp4_atom`, encrypted tracks/boxes
//! (`enca`, `sinf`, `pssh`, `senc`) fail immediately with [`RadioError::HlsEncrypted`],
//! and sample offsets/counts are checked against the containing `mdat` box.

use crate::flac_mux::FlacStreamMuxer;
use crate::hls::MAX_HLS_SEGMENT_BYTES;
use crate::ts::AudioFormat;
use crate::{RadioError, Result};
use mp4_atom::{Codec, Decode, FlacMetadataBlock, FourCC, Moof, Moov, TrunEntry};
use rusty_aac::{config, sf_index_for_rate, AacDecoder};

const MAX_FMP4_BOXES: usize = 256;
const MAX_FMP4_TRAFS: usize = 64;
const MAX_FMP4_TRUNS: usize = 64;
const MAX_FMP4_SAMPLES_PER_TRUN: usize = 16_384;
const MAX_ADTS_FRAME_BYTES: usize = 8191;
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

fn write_adts_frame(
    profile_bits: u8,
    sf_idx: u8,
    channel_cfg: u8,
    au: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    let frame_len = au.len().checked_add(7).ok_or(RadioError::NotStation)?;
    if au.is_empty() || frame_len > MAX_ADTS_FRAME_BYTES {
        return Err(RadioError::NotStation);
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

/// Stateful fragmented MP4 audio demuxer for HLS playlists.
pub(crate) struct Fmp4AudioDemuxer {
    track: Option<TrackConfig>,
    emitted_flac_header: bool,
    emitted_flac_params: Option<FlacParams>,
    emitted_he_rate: Option<u32>,
}

impl Fmp4AudioDemuxer {
    pub(crate) fn new() -> Self {
        Self {
            track: None,
            emitted_flac_header: false,
            emitted_flac_params: None,
            emitted_he_rate: None,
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

        let out = std::mem::take(&mut self.track);
        self.track = out;
        let mut emit_header = !self.emitted_flac_header;
        let mut out_bytes = Vec::new();
        let mut out_fmt: Option<AudioFormat> = None;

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
                                if end > data.len()
                                    || !mdat_ranges.iter().any(|&(ms, me)| pos >= ms && end <= me)
                                {
                                    return Err(RadioError::HlsFmp4);
                                }
                                let sample = &data[pos..end];
                                emit_sample(track, sample, &mut emit_header, &mut out_bytes)?;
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
        } => write_adts_frame(*profile_bits, *sf_idx, *channel_cfg, sample, out),
        TrackCodec::Flac(params) => {
            if sample.len() < 6 || sample[0] != 0xFF || (sample[1] & 0xFE) != 0xF8 {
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
                state.flac_mux.write_header(out);
                *emit_flac_header = false;
            }
            match state.decoder.decode(sample, None) {
                Ok(decoded) => {
                    if decoded.sample_rate != state.out_rate || !(1..=2).contains(&decoded.channels)
                    {
                        return Err(RadioError::UnsupportedFormat);
                    }
                    state.consecutive_errors = 0;
                    state
                        .flac_mux
                        .push_f32_interleaved(decoded.channels, &decoded.samples, out)
                        .map_err(|_| RadioError::UnsupportedFormat)?;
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
    if data.first().copied().unwrap_or(0) & 1 == 1 && data.len() > 3 {
        let split_hi = usize::from(data[1]);
        let split_lo = usize::from(data[2]);
        let split = ((split_hi << 8) | split_lo).min(data.len() - 3);
        let (init, seg) = data[3..].split_at(split);
        if demux.load_init(init).is_ok() {
            if let Ok((_, out)) = demux.extract_segment(seg) {
                return out;
            }
        }
        return Vec::new();
    }
    demux.extract_segment(data).map(|(_, out)| out).unwrap_or_default()
}
