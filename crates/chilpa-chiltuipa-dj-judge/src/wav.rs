//! WAV files: 16, 24 and 32 bit, and 32 bit float.
use crate::{Error, Result, Take};

const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
const CHANNELS_MOST: usize = 8;

struct Format {
    kind: u16,
    channels: usize,
    rate: u32,
    bits: u16,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)) }
fn u32_at(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) }

fn format(body: &[u8]) -> Option<Format> {
    let mut kind = u16_at(body, 0)?;
    // The real kind of an extensible file is the beginning of a longer name.
    if kind == EXTENSIBLE { kind = u16_at(body, 24)?; }
    Some(Format { kind, channels: usize::from(u16_at(body, 2)?), rate: u32_at(body, 4)?, bits: u16_at(body, 14)? })
}

/// Reads a WAV file. A file that is cut off gives the whole frames it has.
pub fn read(bytes: &[u8]) -> Result<Take> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") { return Err(Error::Wav("it does not begin like one")); }
    let (mut rest, mut found) = (&bytes[12..], None);
    while let (Some(name), Some(size)) = (rest.get(..4), u32_at(rest, 4)) {
        let after = &rest[8..];
        let body = &after[..after.len().min(size as usize)];
        match name {
            b"fmt " => found = Some(format(body).ok_or(Error::Wav("its format is cut off"))?),
            b"data" => return samples(body, &found.ok_or(Error::Wav("its sound comes before its format"))?),
            _ => {}
        }
        rest = after.get((size as usize).saturating_add(size as usize % 2)..).unwrap_or(&[]);
    }
    Err(Error::Wav("it holds no sound"))
}

fn samples(body: &[u8], format: &Format) -> Result<Take> {
    if format.channels == 0 || format.channels > CHANNELS_MOST { return Err(Error::Wav("it has no channel, or more than 8")); }
    let whole = |b: &[u8; 4]| i32::from_le_bytes(*b) as f32 / 2_147_483_648.0;
    let mut samples: Vec<f32> = match (format.kind, format.bits) {
        (1, 16) => body.as_chunks::<2>().0.iter().map(|b| whole(&[0, 0, b[0], b[1]])).collect(),
        (1, 24) => body.as_chunks::<3>().0.iter().map(|b| whole(&[0, b[0], b[1], b[2]])).collect(),
        (1, 32) => body.as_chunks::<4>().0.iter().map(whole).collect(),
        (FLOAT, 32) => body.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
        _ => return Err(Error::Wav("its samples are not 16, 24 or 32 bit, or 32 bit float")),
    };
    samples.truncate(samples.len() / format.channels * format.channels);
    Take::new(format.rate, format.channels, samples)
}

/// Writes 32 bit float: nothing is lost.
pub fn write(take: &Take) -> Vec<u8> { file(take, FLOAT, 4, |s, out| out.extend(s.to_le_bytes())) }

/// Writes 16 bit, which every player takes. What is above full scale is cut off there.
pub fn write_16(take: &Take) -> Vec<u8> {
    file(take, 1, 2, |s, out| out.extend(((s.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes()))
}

fn file(take: &Take, kind: u16, width: u16, put: impl Fn(f32, &mut Vec<u8>)) -> Vec<u8> {
    let size = take.samples().len() as u32 * u32::from(width);
    let (channels, rate) = (take.channels() as u16, take.rate());
    let mut out = Vec::with_capacity(size as usize + 44);
    out.extend(b"RIFF");
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(channels * width)).to_le_bytes());
    out.extend((channels * width).to_le_bytes());
    out.extend((width * 8).to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for s in take.samples() { put(*s, &mut out); }
    out
}
