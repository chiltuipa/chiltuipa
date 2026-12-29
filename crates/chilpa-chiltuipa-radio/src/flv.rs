//! FLV audio demuxer for internet radio streams carrying AAC (`sound_format = 10`)
//! or MP3 (`sound_format = 2` / `14`).
//!
//! Enforces bounded header offsets, tag sizes (`MAX_FLV_TAG_BYTES`), and read
//! buffers so untrusted FLV bytes cannot grow memory unboundedly or panic. Video
//! and script tags are discarded cleanly. Plain AAC-LC is framed as ADTS
//! `audio/aac`, HE-AAC v1/v2 decodes via `rusty_aac` into `audio/flac`, and MP3
//! payloads pass through verbatim as `audio/mpeg`, preserving any upstream ICY
//! `StreamTitle` updates.

use crate::flac_mux::{write_adts_frame, DownstreamIcyMuxer, FlacStreamMuxer, UpstreamIcyDemuxer};
use crate::{RadioError, Result};
use rusty_aac::{config, sf_index_for_rate, AacDecoder};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) const MAX_FLV_PROBE_BYTES: usize = 256 * 1024;
const MAX_FLV_HEADER_OFFSET: usize = 1024;
const MAX_FLV_TAG_BYTES: usize = 512 * 1024;
const MAX_FLV_BUFFER_BYTES: usize = MAX_FLV_TAG_BYTES + 64 * 1024;
const MAX_FLV_OUT_BYTES: usize = 64 * 1024;
const MAX_FLV_OUT_HARD_CAP: usize = 2 * 1024 * 1024;
const MAX_AAC_CONSECUTIVE_ERRORS: usize = 16;
const READ_CHUNK_SIZE: usize = 8192;

const SOUND_FORMAT_MP3: u8 = 2;
const SOUND_FORMAT_AAC: u8 = 10;
const SOUND_FORMAT_MP3_8K: u8 = 14;

/// Result of probing leading bytes for an FLV stream.
pub(crate) enum FlvProbe {
    NotFlv,
    NeedMore,
    Ready {
        reader: Box<FlvAudioReader>,
        content_type: &'static str,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlvTagKind {
    Audio,
    Video,
    ScriptData,
}

struct FlvTag {
    kind: FlvTagKind,
    data: Vec<u8>,
}

struct BoundedFlvDemux {
    staging: Vec<u8>,
    header_fed: bool,
}

impl BoundedFlvDemux {
    fn new(initial: &[u8]) -> Result<Self> {
        let mut d = Self {
            staging: Vec::with_capacity(initial.len().min(MAX_FLV_BUFFER_BYTES)),
            header_fed: false,
        };
        d.push(initial)?;
        Ok(d)
    }

    fn push(&mut self, bytes: &[u8]) -> Result<()> {
        let next_len = self
            .staging
            .len()
            .checked_add(bytes.len())
            .ok_or(RadioError::UnsupportedFormat)?;
        if next_len > MAX_FLV_BUFFER_BYTES {
            return Err(RadioError::UnsupportedFormat);
        }
        self.staging.extend_from_slice(bytes);
        Ok(())
    }

    fn poll_tag(&mut self) -> Result<Option<FlvTag>> {
        if !self.header_fed {
            if self.staging.len() < 9 {
                return Ok(None);
            }
            if &self.staging[..3] != b"FLV" || self.staging[3] != 1 {
                return Err(RadioError::UnsupportedFormat);
            }
            let data_offset = u32::from_be_bytes([
                self.staging[5],
                self.staging[6],
                self.staging[7],
                self.staging[8],
            ]) as usize;
            if !(9..=MAX_FLV_HEADER_OFFSET).contains(&data_offset) {
                return Err(RadioError::UnsupportedFormat);
            }
            let total = data_offset + 4;
            if self.staging.len() < total {
                return Ok(None);
            }
            self.staging.drain(..total);
            self.header_fed = true;
        }

        if self.staging.len() < 11 {
            return Ok(None);
        }
        let kind = match self.staging[0] {
            8 => FlvTagKind::Audio,
            9 => FlvTagKind::Video,
            18 => FlvTagKind::ScriptData,
            _ => return Err(RadioError::UnsupportedFormat),
        };
        let data_size = (usize::from(self.staging[1]) << 16)
            | (usize::from(self.staging[2]) << 8)
            | usize::from(self.staging[3]);
        if data_size > MAX_FLV_TAG_BYTES {
            return Err(RadioError::UnsupportedFormat);
        }
        let total = 11 + data_size + 4;
        if self.staging.len() < total {
            return Ok(None);
        }
        let data = self.staging[11..11 + data_size].to_vec();
        self.staging.drain(..total);
        Ok(Some(FlvTag { kind, data }))
    }
}

#[derive(Clone, Copy)]
struct AdtsParams {
    profile_bits: u8,
    sf_idx: u8,
    channel_cfg: u8,
    core_rate: u32,
}

enum FlvOutput {
    Mp3,
    Adts(AdtsParams),
    HeAac {
        decoder: Box<AacDecoder>,
        flac_mux: FlacStreamMuxer,
        out_rate: u32,
        core_rate: u32,
        sbr: bool,
        ps_on_mono: bool,
        raw_asc: Vec<u8>,
        consecutive_errors: usize,
    },
}

fn build_aac_output_mode(asc: &[u8], first_raw_au: &[u8]) -> Result<FlvOutput> {
    let cfg = config::parse(asc).map_err(|_| RadioError::UnsupportedFormat)?;
    if cfg.sbr || cfg.ps {
        let dec = AacDecoder::with_config_bytes(asc).map_err(|_| RadioError::UnsupportedFormat)?;
        let out_rate = if cfg.ext_sample_rate > 0 {
            cfg.ext_sample_rate
        } else {
            cfg.sample_rate
        };
        if out_rate == 0 || out_rate > 0xF_FFFF {
            return Err(RadioError::UnsupportedFormat);
        }
        return Ok(FlvOutput::HeAac {
            decoder: Box::new(dec),
            flac_mux: FlacStreamMuxer::new(out_rate),
            out_rate,
            core_rate: cfg.sample_rate,
            sbr: cfg.sbr,
            ps_on_mono: cfg.ps,
            raw_asc: asc.to_vec(),
            consecutive_errors: 0,
        });
    }

    let Some(sf_idx) = sf_index_for_rate(cfg.sample_rate) else {
        return Err(RadioError::UnsupportedFormat);
    };
    if !(1..=4).contains(&cfg.object_type) || !(1..=7).contains(&cfg.channel_config) {
        return Err(RadioError::UnsupportedFormat);
    }
    let adts_params = AdtsParams {
        profile_bits: cfg.object_type - 1,
        sf_idx,
        channel_cfg: cfg.channel_config,
        core_rate: cfg.sample_rate,
    };

    // Detect implicit SBR/PS inside raw AAC frame before selecting passthrough vs FLAC.
    let mut adts_frame = Vec::with_capacity(7 + first_raw_au.len());
    if write_adts_frame(
        adts_params.profile_bits,
        adts_params.sf_idx,
        adts_params.channel_cfg,
        first_raw_au,
        &mut adts_frame,
    )
    .is_ok()
    {
        let mut probe_dec = AacDecoder::new();
        if let Ok(decoded) = probe_dec.decode(&adts_frame, None) {
            let sbr = decoded.sample_rate > cfg.sample_rate;
            let ps = cfg.channel_config == 1 && decoded.channels > 1;
            if sbr || ps {
                let mut sc = config::StreamConfig::lc(
                    cfg.object_type,
                    cfg.sample_rate,
                    cfg.channel_config,
                );
                sc.sbr = sbr;
                sc.ps = ps;
                sc.ext_sample_rate = decoded.sample_rate;
                if decoded.sample_rate == 0 || decoded.sample_rate > 0xF_FFFF {
                    return Err(RadioError::UnsupportedFormat);
                }
                return Ok(FlvOutput::HeAac {
                    decoder: Box::new(AacDecoder::with_stream_config(sc)),
                    flac_mux: FlacStreamMuxer::new(decoded.sample_rate),
                    out_rate: decoded.sample_rate,
                    core_rate: cfg.sample_rate,
                    sbr,
                    ps_on_mono: ps,
                    raw_asc: asc.to_vec(),
                    consecutive_errors: 0,
                });
            }
        }
    }

    Ok(FlvOutput::Adts(adts_params))
}

/// Probes buffered bytes from `tail` and constructs an `FlvAudioReader` once
/// the first playable AAC or MP3 payload has been identified.
pub(crate) fn probe_flv_stream(
    upstream_opt: &mut Option<Box<dyn Read + Send>>,
    hit_eof: bool,
    tail: &[u8],
    icy_demux: &UpstreamIcyDemuxer,
    meta_queue: &mut VecDeque<(u64, Vec<u8>)>,
    with_icy: bool,
    stop: Option<Arc<AtomicBool>>,
) -> Result<FlvProbe> {
    if tail.len() < 4 || &tail[..3] != b"FLV" || tail[3] != 1 {
        return Ok(FlvProbe::NotFlv);
    }
    if tail.len() < 13 {
        return if hit_eof {
            Err(RadioError::UnsupportedFormat)
        } else {
            Ok(FlvProbe::NeedMore)
        };
    }

    let mut bounded = BoundedFlvDemux::new(tail)?;
    let mut asc: Option<Vec<u8>> = None;
    let mut first_raw_aac: Option<Vec<u8>> = None;
    let mut queued_mp3: Vec<Vec<u8>> = Vec::new();
    let mut mode: Option<FlvOutput> = None;

    while let Some(tag) = bounded.poll_tag()? {
        if tag.kind != FlvTagKind::Audio || tag.data.is_empty() {
            continue;
        }
        let sound_fmt = tag.data[0] >> 4;
        match sound_fmt {
            SOUND_FORMAT_MP3 | SOUND_FORMAT_MP3_8K => {
                if tag.data.len() > 1 {
                    queued_mp3.push(tag.data[1..].to_vec());
                    if mode.is_none() {
                        mode = Some(FlvOutput::Mp3);
                    }
                    break;
                }
            }
            SOUND_FORMAT_AAC => {
                if tag.data.len() < 2 {
                    continue;
                }
                match tag.data[1] {
                    0 => {
                        let raw_cfg = &tag.data[2..];
                        if !raw_cfg.is_empty() {
                            asc = Some(raw_cfg.to_vec());
                            if let Some(first_au) = first_raw_aac.take() {
                                mode = Some(build_aac_output_mode(raw_cfg, &first_au)?);
                                first_raw_aac = Some(first_au);
                                break;
                            }
                        }
                    }
                    1 => {
                        let au = &tag.data[2..];
                        if !au.is_empty() {
                            if let Some(cfg) = asc.as_deref() {
                                first_raw_aac = Some(au.to_vec());
                                mode = Some(build_aac_output_mode(cfg, au)?);
                                break;
                            }
                            if first_raw_aac.is_none() {
                                first_raw_aac = Some(au.to_vec());
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => return Err(RadioError::UnsupportedFormat),
        }
    }

    let Some(mut mode) = mode else {
        return if hit_eof || tail.len() >= MAX_FLV_PROBE_BYTES {
            Err(RadioError::UnsupportedFormat)
        } else {
            Ok(FlvProbe::NeedMore)
        };
    };

    let upstream = upstream_opt.take().ok_or(RadioError::NoNetwork)?;
    let mut audio_scratch = Vec::with_capacity(16 * 1024);
    let content_type = match &mut mode {
        FlvOutput::Mp3 => {
            for chunk in queued_mp3 {
                audio_scratch.extend_from_slice(&chunk);
            }
            "audio/mpeg"
        }
        FlvOutput::Adts(params) => {
            if let Some(au) = first_raw_aac {
                write_adts_frame(
                    params.profile_bits,
                    params.sf_idx,
                    params.channel_cfg,
                    &au,
                    &mut audio_scratch,
                )?;
            }
            "audio/aac"
        }
        FlvOutput::HeAac {
            decoder,
            flac_mux,
            out_rate,
            consecutive_errors,
            ..
        } => {
            flac_mux.write_header(&mut audio_scratch);
            if let Some(au) = first_raw_aac {
                match decoder.decode(&au, None) {
                    Ok(decoded) => {
                        if decoded.sample_rate != *out_rate
                            || !(1..=2).contains(&decoded.channels)
                        {
                            return Err(RadioError::UnsupportedFormat);
                        }
                        *consecutive_errors = 0;
                        flac_mux
                            .push_f32_interleaved(
                                decoded.channels,
                                &decoded.samples,
                                &mut audio_scratch,
                            )
                            .map_err(|_| RadioError::UnsupportedFormat)?;
                    }
                    Err(_) => *consecutive_errors += 1,
                }
            }
            "audio/flac"
        }
    };

    let mut icy_mux = DownstreamIcyMuxer::new(with_icy);
    let mut local_meta_queue = std::mem::take(meta_queue);
    let mut pending_meta = local_meta_queue.pop_front().map(|(_, m)| m);
    let mut out_buf = Vec::with_capacity(16 * 1024);
    icy_mux.emit(&audio_scratch, &mut pending_meta, &mut out_buf);
    audio_scratch.clear();
    let peak_out_buf = out_buf.len();
    assert!(peak_out_buf <= MAX_FLV_OUT_HARD_CAP);

    let mut reader = FlvAudioReader {
        upstream,
        upstream_eof: hit_eof,
        stop,
        icy_demux: icy_demux.clone(),
        icy_scratch: Vec::new(),
        meta_queue: local_meta_queue,
        pending_meta,
        icy_mux,
        audio_scratch,
        bounded,
        mode,
        out_buf,
        out_pos: 0,
        peak_out_buf,
        finished: false,
        pending_err: None,
    };
    reader.drain_buffered_tags();
    Ok(FlvProbe::Ready {
        reader: Box::new(reader),
        content_type,
    })
}

/// Streaming FLV audio reader for the relay.
pub(crate) struct FlvAudioReader {
    upstream: Box<dyn Read + Send>,
    upstream_eof: bool,
    stop: Option<Arc<AtomicBool>>,
    icy_demux: UpstreamIcyDemuxer,
    icy_scratch: Vec<u8>,
    meta_queue: VecDeque<(u64, Vec<u8>)>,
    pending_meta: Option<Vec<u8>>,
    icy_mux: DownstreamIcyMuxer,
    audio_scratch: Vec<u8>,
    bounded: BoundedFlvDemux,
    mode: FlvOutput,
    out_buf: Vec<u8>,
    out_pos: usize,
    peak_out_buf: usize,
    finished: bool,
    pending_err: Option<io::Error>,
}

impl FlvAudioReader {
    fn emit_audio_into_out(&mut self) {
        while let Some((_, meta)) = self.meta_queue.pop_front() {
            if self.pending_meta.is_none() {
                self.pending_meta = Some(meta);
            }
        }
        if !self.audio_scratch.is_empty() {
            self.icy_mux
                .emit(&self.audio_scratch, &mut self.pending_meta, &mut self.out_buf);
            self.audio_scratch.clear();
            self.peak_out_buf = self.peak_out_buf.max(self.out_buf.len());
            assert!(self.out_buf.len() <= MAX_FLV_OUT_HARD_CAP);
        }
    }

    fn fail(&mut self, msg: &'static str) {
        if let FlvOutput::HeAac { flac_mux, .. } = &mut self.mode {
            let _ = flac_mux.finish(&mut self.audio_scratch);
        }
        self.emit_audio_into_out();
        self.finished = true;
        self.pending_err = Some(io::Error::new(io::ErrorKind::InvalidData, msg));
    }

    fn drain_buffered_tags(&mut self) {
        if self.out_pos >= self.out_buf.len() {
            self.out_buf.clear();
            self.out_pos = 0;
        }
        loop {
            if self.out_buf.len() >= MAX_FLV_OUT_BYTES {
                return;
            }
            let tag = match self.bounded.poll_tag() {
                Ok(Some(t)) => t,
                Ok(None) => break,
                Err(_) => {
                    self.fail("invalid FLV tag framing");
                    return;
                }
            };
            if tag.kind != FlvTagKind::Audio || tag.data.is_empty() {
                continue;
            }
            let sound_fmt = tag.data[0] >> 4;
            match (&mut self.mode, sound_fmt) {
                (FlvOutput::Mp3, SOUND_FORMAT_MP3 | SOUND_FORMAT_MP3_8K) => {
                    if tag.data.len() > 1 {
                        self.audio_scratch.extend_from_slice(&tag.data[1..]);
                    }
                }
                (FlvOutput::Adts(params), SOUND_FORMAT_AAC) if tag.data.len() >= 2 => {
                    match tag.data[1] {
                        0 => {
                            let Ok(cfg) = config::parse(&tag.data[2..]) else {
                                self.fail("invalid FLV AAC sequence header");
                                return;
                            };
                            if cfg.sample_rate != params.core_rate
                                || cfg.sbr
                                || cfg.ps
                                || !(1..=4).contains(&cfg.object_type)
                                || !(1..=7).contains(&cfg.channel_config)
                            {
                                self.fail("FLV audio stream format changed");
                                return;
                            }
                            if let Some(sf_idx) = sf_index_for_rate(cfg.sample_rate) {
                                params.profile_bits = cfg.object_type - 1;
                                params.sf_idx = sf_idx;
                                params.channel_cfg = cfg.channel_config;
                            }
                        }
                        1 if write_adts_frame(
                            params.profile_bits,
                            params.sf_idx,
                            params.channel_cfg,
                            &tag.data[2..],
                            &mut self.audio_scratch,
                        )
                        .is_err() =>
                        {
                            self.fail("oversized FLV AAC frame");
                            return;
                        }
                        _ => {}
                    }
                }
                (
                    FlvOutput::HeAac {
                        decoder,
                        flac_mux,
                        out_rate,
                        core_rate,
                        sbr,
                        ps_on_mono,
                        raw_asc,
                        consecutive_errors,
                    },
                    SOUND_FORMAT_AAC,
                ) if tag.data.len() >= 2 => match tag.data[1] {
                    0 => {
                        let new_asc = &tag.data[2..];
                        let Ok(cfg) = config::parse(new_asc) else {
                            self.fail("invalid FLV AAC sequence header");
                            return;
                        };
                        if cfg.sample_rate != *core_rate
                            || !(1..=4).contains(&cfg.object_type)
                            || !(1..=7).contains(&cfg.channel_config)
                        {
                            self.fail("FLV audio stream format changed");
                            return;
                        }
                        if new_asc != raw_asc.as_slice() {
                            if cfg.sbr || cfg.ps {
                                let ext_rate = if cfg.ext_sample_rate > 0 {
                                    cfg.ext_sample_rate
                                } else {
                                    cfg.sample_rate
                                };
                                if ext_rate != *out_rate {
                                    self.fail("FLV HE-AAC output sample rate changed");
                                    return;
                                }
                                let Ok(new_dec) = AacDecoder::with_config_bytes(new_asc) else {
                                    self.fail("invalid FLV HE-AAC sequence header");
                                    return;
                                };
                                **decoder = new_dec;
                                *sbr = cfg.sbr;
                                if cfg.ps {
                                    *ps_on_mono = true;
                                }
                                *raw_asc = new_asc.to_vec();
                            } else {
                                let mut sc = config::StreamConfig::lc(
                                    cfg.object_type,
                                    cfg.sample_rate,
                                    cfg.channel_config,
                                );
                                sc.sbr = *sbr;
                                sc.ps = cfg.channel_config == 1 && (*ps_on_mono || *sbr);
                                sc.ext_sample_rate = *out_rate;
                                **decoder = AacDecoder::with_stream_config(sc);
                                *raw_asc = new_asc.to_vec();
                            }
                        }
                    }
                    1 => match decoder.decode(&tag.data[2..], None) {
                        Ok(decoded) => {
                            if decoded.sample_rate != *out_rate
                                || !(1..=2).contains(&decoded.channels)
                            {
                                self.fail("FLV AAC decoded format changed");
                                return;
                            }
                            *consecutive_errors = 0;
                            if flac_mux
                                .push_f32_interleaved(
                                    decoded.channels,
                                    &decoded.samples,
                                    &mut self.audio_scratch,
                                )
                                .is_err()
                            {
                                self.fail("FLAC frame mux error");
                                return;
                            }
                        }
                        Err(_) => {
                            *consecutive_errors += 1;
                            if *consecutive_errors >= MAX_AAC_CONSECUTIVE_ERRORS {
                                self.fail("too many corrupted FLV AAC frames");
                                return;
                            }
                        }
                    },
                    _ => {}
                },
                _ => {
                    self.fail("unsupported or mixed FLV audio codec");
                    return;
                }
            }
            self.emit_audio_into_out();
        }
    }
}

impl Read for FlvAudioReader {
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
            self.drain_buffered_tags();
            if self.out_pos < self.out_buf.len() || self.pending_err.is_some() || self.finished {
                continue;
            }
            if self.upstream_eof {
                if let FlvOutput::HeAac { flac_mux, .. } = &mut self.mode {
                    let _ = flac_mux.finish(&mut self.audio_scratch);
                }
                self.emit_audio_into_out();
                self.finished = true;
                if !self.out_buf.is_empty() {
                    continue;
                }
                return Ok(0);
            }

            let mut raw = [0u8; READ_CHUNK_SIZE];
            match self.upstream.read(&mut raw) {
                Ok(0) => {
                    self.upstream_eof = true;
                }
                Ok(n) => {
                    self.icy_scratch.clear();
                    self.icy_demux
                        .feed(&raw[..n], &mut self.icy_scratch, &mut self.meta_queue);
                    if self.bounded.push(&self.icy_scratch).is_err() {
                        self.fail("FLV tag exceeded buffer bounds");
                        continue;
                    }
                    self.drain_buffered_tags();
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Fuzz entry point: exercises FLV header/tag parsing and AAC/MP3 extraction
/// over arbitrary untrusted byte slices without panicking or leaking bounds.
pub fn fuzz_relay_flv_stream(raw: &[u8]) -> Vec<u8> {
    let mut reader: Option<Box<dyn Read + Send>> = Some(Box::new(io::Cursor::new(raw.to_vec())));
    let demux = UpstreamIcyDemuxer::new(None);
    let mut meta_queue = VecDeque::new();
    let Ok(FlvProbe::Ready { mut reader, .. }) =
        probe_flv_stream(&mut reader, true, raw, &demux, &mut meta_queue, false, None)
    else {
        return Vec::new();
    };
    assert!(reader.peak_out_buf <= MAX_FLV_OUT_HARD_CAP);
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = reader.read(&mut buf) {
        if n == 0 {
            break;
        }
        assert!(reader.peak_out_buf <= MAX_FLV_OUT_HARD_CAP);
        out.extend_from_slice(&buf[..n]);
        if out.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    out
}
