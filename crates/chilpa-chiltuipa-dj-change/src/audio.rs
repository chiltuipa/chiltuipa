//! Pure-Rust FLAC (`rusty_flac`) and WAV decoding, windowed streaming decode,
//! `f32` / `i16` storage, mono downmixing, and 16-bit PCM WAV output.

use crate::loudness::{LoudnessResult, Meter};
use rusty_flac::{FrameDecoder, StreamInfo};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

/// Decoded interleaved stereo song held in memory.
pub enum AudioData {
    F32(Vec<f32>),
    I16(Vec<i16>),
}

/// A decoded song or metadata-only streaming handle.
pub struct SongAudio {
    pub rate: u32,
    pub frames: usize,
    pub data: AudioData,
}

impl SongAudio {
    pub fn duration_s(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames as f64 / f64::from(self.rate)
        }
    }

    /// Extracts an interleaved stereo `f32` slice for `[start_frame, end_frame)`.
    pub fn slice_f32(&self, start_frame: usize, end_frame: usize) -> Vec<f32> {
        let s = start_frame.min(self.frames);
        let e = end_frame.min(self.frames).max(s);
        match &self.data {
            AudioData::F32(v) => v[s * 2..e * 2].to_vec(),
            AudioData::I16(v) => v[s * 2..e * 2].iter().map(|&x| f32::from(x) / 32_768.0).collect(),
        }
    }

    /// Extracts mono `f32` downmix for `[start_frame, end_frame)`.
    pub fn slice_mono_f32(&self, start_frame: usize, end_frame: usize) -> Vec<f32> {
        let s = start_frame.min(self.frames);
        let e = end_frame.min(self.frames).max(s);
        match &self.data {
            AudioData::F32(v) => v[s * 2..e * 2]
                .as_chunks::<2>().0.iter()
                .map(|p| 0.5 * (p[0] + p[1]))
                .collect(),
            AudioData::I16(v) => v[s * 2..e * 2]
                .as_chunks::<2>().0.iter()
                .map(|p| 0.5 * (f32::from(p[0]) + f32::from(p[1])) / 32_768.0)
                .collect(),
        }
    }

    /// Bytes occupied by the sample buffer.
    pub fn heap_bytes(&self) -> usize {
        match &self.data {
            AudioData::F32(v) => v.len() * 4,
            AudioData::I16(v) => v.len() * 2,
        }
    }
}

/// Basic metadata from a streaming pass over an audio file.
pub struct StreamInfoSummary {
    pub rate: u32,
    pub frames: usize,
    pub loudness: LoudnessResult,
}

impl StreamInfoSummary {
    pub fn duration_s(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames as f64 / f64::from(self.rate)
        }
    }
}

fn clamp_i16(x: f32) -> i16 {
    if !x.is_finite() {
        return 0;
    }
    (x.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

/// Decodes a FLAC or WAV file completely into interleaved stereo `f32` or `i16`.
pub fn decode_full(path: &Path, as_i16: bool) -> Result<SongAudio, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.starts_with(b"fLaC") {
        let (info, planar) = rusty_flac::decode(&bytes).map_err(|e| format!("flac {}: {e:?}", path.display()))?;
        let ch = info.channels as usize;
        if ch == 0 {
            return Err(format!("{}: 0 channels", path.display()));
        }
        let frames = planar[0].len();
        let bps = info.bits_per_sample as u8;
        let scale = 1.0 / ((1_u64 << bps.saturating_sub(1).max(1)) as f32);
        let l = &planar[0];
        let r = if ch >= 2 { &planar[1] } else { &planar[0] };
        let data = if as_i16 {
            let mut out = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                if bps == 16 {
                    out.push(l[i].clamp(-32_768, 32_767) as i16);
                    out.push(r[i].clamp(-32_768, 32_767) as i16);
                } else {
                    out.push(clamp_i16(l[i] as f32 * scale));
                    out.push(clamp_i16(r[i] as f32 * scale));
                }
            }
            AudioData::I16(out)
        } else {
            let mut out = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                out.push(l[i] as f32 * scale);
                out.push(r[i] as f32 * scale);
            }
            AudioData::F32(out)
        };
        return Ok(SongAudio { rate: info.sample_rate, frames, data });
    }
    decode_wav_bytes(&bytes, as_i16).ok_or_else(|| format!("{}: unsupported WAV/FLAC format", path.display()))
}

/// Parses the FLAC header offset right after all metadata blocks.
fn flac_header_and_audio_offset(bytes: &[u8]) -> Option<(StreamInfo, usize)> {
    if bytes.len() < 42 || !bytes.starts_with(b"fLaC") {
        return None;
    }
    let mut off = 4usize;
    let mut info = None;
    loop {
        if off + 4 > bytes.len() {
            return None;
        }
        let header = bytes[off];
        let is_last = (header & 0x80) != 0;
        let block_type = header & 0x7F;
        let len = u32::from_be_bytes([0, bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        off += 4;
        if off + len > bytes.len() {
            return None;
        }
        if block_type == 0 && len >= 34 {
            info = Some(StreamInfo::parse(&bytes[off..off + 34]).ok()?);
        }
        off += len;
        if is_last {
            break;
        }
    }
    Some((info?, off))
}

/// Streams a FLAC or WAV file to compute duration, sample rate, and BS.1770 loudness
/// without keeping the decoded waveform in memory.
pub fn scan_streaming(path: &Path) -> Result<StreamInfoSummary, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if let Some((info, mut off)) = flac_header_and_audio_offset(&bytes) {
        let mut dec = FrameDecoder::new(info.clone()).map_err(|e| format!("flac init: {e:?}"))?;
        let mut planar = vec![Vec::new(); info.channels as usize];
        let mut meter = Meter::new(info.sample_rate, info.channels as usize);
        let mut total_frames = 0usize;
        let bps = info.bits_per_sample as u8;
        while off < bytes.len() {
            for ch in &mut planar {
                ch.clear();
            }
            match dec.decode_frame(&bytes[off..], &mut planar) {
                Ok((frames, used)) if used > 0 => {
                    meter.push_planar_i32(&planar, frames, bps);
                    total_frames += frames;
                    off += used;
                }
                _ => break,
            }
        }
        return Ok(StreamInfoSummary {
            rate: info.sample_rate,
            frames: total_frames,
            loudness: meter.finish(),
        });
    }
    // WAV fallback: decode window-free to meter loudness directly.
    let (fmt, data) = parse_wav_chunks(&bytes).ok_or_else(|| format!("{}: unsupported format", path.display()))?;
    let mut meter = Meter::new(fmt.rate, 2);
    let frames = meter_wav_data(&fmt, data, &mut meter);
    Ok(StreamInfoSummary { rate: fmt.rate, frames, loudness: meter.finish() })
}

/// Decodes only `[start_frame, end_frame)` of a FLAC or WAV file into interleaved stereo `f32`.
pub fn decode_window_f32(path: &Path, start_frame: usize, end_frame: usize) -> Result<(Vec<f32>, u32), String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let end_frame = end_frame.max(start_frame);
    if let Some((info, mut off)) = flac_header_and_audio_offset(&bytes) {
        let mut dec = FrameDecoder::new(info.clone()).map_err(|e| format!("flac init: {e:?}"))?;
        let mut planar = vec![Vec::new(); info.channels as usize];
        let ch = info.channels as usize;
        let bps = info.bits_per_sample as u8;
        let scale = 1.0 / ((1_u64 << bps.saturating_sub(1).max(1)) as f32);
        let mut out = Vec::with_capacity((end_frame - start_frame) * 2);
        let mut cur = 0usize;
        while off < bytes.len() && cur < end_frame {
            for c in &mut planar {
                c.clear();
            }
            match dec.decode_frame(&bytes[off..], &mut planar) {
                Ok((frames, used)) if used > 0 => {
                    let f_end = cur + frames;
                    if f_end > start_frame {
                        let lo = start_frame.saturating_sub(cur);
                        let hi = end_frame.min(f_end) - cur;
                        let l = &planar[0];
                        let r = if ch >= 2 { &planar[1] } else { &planar[0] };
                        for i in lo..hi {
                            out.push(l[i] as f32 * scale);
                            out.push(r[i] as f32 * scale);
                        }
                    }
                    cur = f_end;
                    off += used;
                }
                _ => break,
            }
        }
        return Ok((out, info.sample_rate));
    }
    let (fmt, data) = parse_wav_chunks(&bytes).ok_or_else(|| format!("{}: unsupported format", path.display()))?;
    Ok((decode_wav_window(&fmt, data, start_frame, end_frame), fmt.rate))
}

struct WavFmt {
    kind: u16,
    channels: usize,
    rate: u32,
    bits: u16,
}

fn parse_wav_chunks(bytes: &[u8]) -> Option<(WavFmt, &[u8])> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    let mut fmt = None;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let end = (at + 8 + size).min(bytes.len());
        let body = &bytes[at + 8..end];
        match bytes.get(at..at + 4)? {
            b"fmt " => {
                let u16_at = |i: usize| Some(u16::from_le_bytes([*body.get(i)?, *body.get(i + 1)?]));
                let kind_raw = u16_at(0)?;
                let kind = if kind_raw == 0xFFFE {
                    // WAVE_FORMAT_EXTENSIBLE: inspect subformat GUID first 2 bytes at offset 24.
                    u16_at(24).unwrap_or(1)
                } else {
                    kind_raw
                };
                let channels = usize::from(u16_at(2)?);
                let rate = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
                let bits = u16_at(14)?;
                if channels == 0 {
                    return None;
                }
                fmt = Some(WavFmt { kind, channels, rate, bits });
            }
            b"data" => return Some((fmt?, body)),
            _ => {}
        }
        at += 8 + size + (size % 2);
    }
    None
}

fn wav_sample_f32(kind: u16, bits: u16, raw: &[u8]) -> f32 {
    match (kind, bits) {
        (1, 16) if raw.len() >= 2 => f32::from(i16::from_le_bytes([raw[0], raw[1]])) / 32_768.0,
        (1, 24) if raw.len() >= 3 => {
            i32::from_le_bytes([0, raw[0], raw[1], raw[2]]) as f32 / 2_147_483_648.0
        }
        (1, 32) if raw.len() >= 4 => {
            i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f32 / 2_147_483_648.0
        }
        (3, 32) if raw.len() >= 4 => f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
        _ => 0.0,
    }
}

fn decode_wav_bytes(bytes: &[u8], as_i16: bool) -> Option<SongAudio> {
    let (fmt, body) = parse_wav_chunks(bytes)?;
    let bps = usize::from(fmt.bits / 8);
    if bps == 0 {
        return None;
    }
    let frame_bytes = bps * fmt.channels;
    let frames = body.len() / frame_bytes;
    let data = if as_i16 {
        let mut out = Vec::with_capacity(frames * 2);
        for frame in body.chunks_exact(frame_bytes) {
            let l = wav_sample_f32(fmt.kind, fmt.bits, &frame[..bps]);
            let r = if fmt.channels >= 2 {
                wav_sample_f32(fmt.kind, fmt.bits, &frame[bps..bps * 2])
            } else {
                l
            };
            out.push(clamp_i16(l));
            out.push(clamp_i16(r));
        }
        AudioData::I16(out)
    } else {
        let mut out = Vec::with_capacity(frames * 2);
        for frame in body.chunks_exact(frame_bytes) {
            let l = wav_sample_f32(fmt.kind, fmt.bits, &frame[..bps]);
            let r = if fmt.channels >= 2 {
                wav_sample_f32(fmt.kind, fmt.bits, &frame[bps..bps * 2])
            } else {
                l
            };
            out.push(l);
            out.push(r);
        }
        AudioData::F32(out)
    };
    Some(SongAudio { rate: fmt.rate, frames, data })
}

fn meter_wav_data(fmt: &WavFmt, body: &[u8], meter: &mut Meter) -> usize {
    let bps = usize::from(fmt.bits / 8);
    if bps == 0 {
        return 0;
    }
    let frame_bytes = bps * fmt.channels;
    let mut frames = 0usize;
    let mut buf = [0.0f32; 2048];
    let mut pos = 0usize;
    for frame in body.chunks_exact(frame_bytes) {
        let l = wav_sample_f32(fmt.kind, fmt.bits, &frame[..bps]);
        let r = if fmt.channels >= 2 {
            wav_sample_f32(fmt.kind, fmt.bits, &frame[bps..bps * 2])
        } else {
            l
        };
        buf[pos] = l;
        buf[pos + 1] = r;
        pos += 2;
        frames += 1;
        if pos == buf.len() {
            meter.push_stereo_f32(&buf);
            pos = 0;
        }
    }
    if pos > 0 {
        meter.push_stereo_f32(&buf[..pos]);
    }
    frames
}

fn decode_wav_window(fmt: &WavFmt, body: &[u8], start_frame: usize, end_frame: usize) -> Vec<f32> {
    let bps = usize::from(fmt.bits / 8);
    if bps == 0 {
        return Vec::new();
    }
    let frame_bytes = bps * fmt.channels;
    let total = body.len() / frame_bytes;
    let s = start_frame.min(total);
    let e = end_frame.min(total).max(s);
    let mut out = Vec::with_capacity((e - s) * 2);
    for frame in body[s * frame_bytes..e * frame_bytes].chunks_exact(frame_bytes) {
        let l = wav_sample_f32(fmt.kind, fmt.bits, &frame[..bps]);
        let r = if fmt.channels >= 2 {
            wav_sample_f32(fmt.kind, fmt.bits, &frame[bps..bps * 2])
        } else {
            l
        };
        out.push(l);
        out.push(r);
    }
    out
}

/// Writes interleaved stereo `f32` samples as a 16-bit PCM WAV file.
pub fn write_wav_i16(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    let frames = samples.len() / 2;
    let data_bytes = (frames * 4) as u32;
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    w.write_all(b"RIFF").map_err(|e| e.to_string())?;
    w.write_all(&(36 + data_bytes).to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(b"WAVEfmt ").map_err(|e| e.to_string())?;
    w.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // PCM
    w.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?; // stereo
    w.write_all(&rate.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&(rate * 4).to_le_bytes()).map_err(|e| e.to_string())?; // byte rate
    w.write_all(&4u16.to_le_bytes()).map_err(|e| e.to_string())?; // block align
    w.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?; // bits
    w.write_all(b"data").map_err(|e| e.to_string())?;
    w.write_all(&data_bytes.to_le_bytes()).map_err(|e| e.to_string())?;
    for &s in &samples[..frames * 2] {
        w.write_all(&clamp_i16(s).to_le_bytes()).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

/// Writes raw `f32` samples (little-endian) for `--helper` IPC.
pub fn write_f32_raw(path: &Path, data: &[f32]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    for &s in data {
        w.write_all(&s.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

/// Reads raw `f32` samples (little-endian) for `--helper` IPC.
pub fn read_f32_raw(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(bytes
        .as_chunks::<4>().0.iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}
