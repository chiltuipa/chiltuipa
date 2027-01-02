//! Streaming output writers: 16-bit PCM WAV, 32-bit float WAV, and raw interleaved samples.
use crate::error::{Error, Result};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

/// Sample encoding for output streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleOut {
    /// 16-bit signed little-endian PCM (WAV or raw).
    I16,
    /// 24-bit signed little-endian PCM (WAV or raw).
    I24,
    /// 32-bit IEEE float little-endian (WAV or raw).
    F32,
}

fn clamp_i16(x: f64) -> i16 {
    if !x.is_finite() {
        return 0;
    }
    (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
}

fn clamp_i24(x: f64) -> [u8; 3] {
    if !x.is_finite() {
        return [0, 0, 0];
    }
    let v = (x * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
    let b = v.to_le_bytes();
    [b[0], b[1], b[2]]
}

/// Sink receiving interleaved `f64` samples in streaming chunks.
pub trait StreamSink {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

/// Raw little-endian PCM sink (stdout or file, no header).
pub struct RawSink<W: Write> {
    out: BufWriter<W>,
    format: SampleOut,
}

impl<W: Write> RawSink<W> {
    pub fn new(writer: W, format: SampleOut) -> Self {
        Self { out: BufWriter::new(writer), format }
    }
}

impl<W: Write> StreamSink for RawSink<W> {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()> {
        match self.format {
            SampleOut::I16 => {
                for &s in samples {
                    self.out.write_all(&clamp_i16(s).to_le_bytes()).map_err(|e| Error::Io(e.to_string()))?;
                }
            }
            SampleOut::I24 => {
                for &s in samples {
                    self.out.write_all(&clamp_i24(s)).map_err(|e| Error::Io(e.to_string()))?;
                }
            }
            SampleOut::F32 => {
                for &s in samples {
                    let v = if s.is_finite() { s as f32 } else { 0.0 };
                    self.out.write_all(&v.to_le_bytes()).map_err(|e| Error::Io(e.to_string()))?;
                }
            }
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.out.flush().map_err(|e| Error::Io(e.to_string()))
    }
}

/// Streaming WAV file writer that writes a placeholder header and patches sizes on finish.
pub struct WavSink {
    out: BufWriter<File>,
    rate: u32,
    channels: usize,
    format: SampleOut,
    data_bytes: u64,
}

impl WavSink {
    pub fn create(path: &Path, rate: u32, channels: usize, format: SampleOut) -> Result<Self> {
        Self::open(File::options().write(true).create(true).truncate(true), path, rate, channels, format)
    }

    /// Like [`create`](WavSink::create), but a file that is there already is an error and stays as it is.
    pub fn create_new(path: &Path, rate: u32, channels: usize, format: SampleOut) -> Result<Self> {
        Self::open(File::options().write(true).create_new(true), path, rate, channels, format)
    }

    fn open(how: &OpenOptions, path: &Path, rate: u32, channels: usize, format: SampleOut) -> Result<Self> {
        if !(8_000..=768_000).contains(&rate) {
            return Err(Error::BadRate(rate));
        }
        if !(1..=8).contains(&channels) {
            return Err(Error::BadChannels(channels));
        }
        let file = how.open(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        let mut out = BufWriter::new(file);
        write_wav_header(&mut out, rate, channels, format, 0)?;
        Ok(Self { out, rate, channels, format, data_bytes: 0 })
    }
}

fn write_wav_header<W: Write>(w: &mut W, rate: u32, channels: usize, format: SampleOut, data_bytes: u32) -> Result<()> {
    if !(8_000..=768_000).contains(&rate) {
        return Err(Error::BadRate(rate));
    }
    let ch = u16::try_from(channels).ok().filter(|&c| (1..=8).contains(&c)).ok_or(Error::BadChannels(channels))?;
    let (tag, bits): (u16, u16) = match format {
        SampleOut::I16 => (1, 16),
        SampleOut::I24 => (1, 24),
        SampleOut::F32 => (3, 32),
    };
    let bytes_per_sample = bits / 8;
    let block_align = ch.checked_mul(bytes_per_sample).ok_or(Error::BadChannels(channels))?;
    let byte_rate = rate.checked_mul(u32::from(block_align)).ok_or(Error::BadRate(rate))?;
    let err = |e: std::io::Error| Error::Io(e.to_string());
    w.write_all(b"RIFF").map_err(err)?;
    // The file also holds the padding byte behind samples of an odd length; the size of the chunk itself leaves it out.
    w.write_all(&(36u32.saturating_add(data_bytes).saturating_add(data_bytes % 2)).to_le_bytes()).map_err(err)?;
    w.write_all(b"WAVEfmt ").map_err(err)?;
    w.write_all(&16u32.to_le_bytes()).map_err(err)?;
    w.write_all(&tag.to_le_bytes()).map_err(err)?;
    w.write_all(&ch.to_le_bytes()).map_err(err)?;
    w.write_all(&rate.to_le_bytes()).map_err(err)?;
    w.write_all(&byte_rate.to_le_bytes()).map_err(err)?;
    w.write_all(&block_align.to_le_bytes()).map_err(err)?;
    w.write_all(&bits.to_le_bytes()).map_err(err)?;
    w.write_all(b"data").map_err(err)?;
    w.write_all(&data_bytes.to_le_bytes()).map_err(err)?;
    Ok(())
}

impl StreamSink for WavSink {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()> {
        match self.format {
            SampleOut::I16 => {
                for &s in samples {
                    self.out.write_all(&clamp_i16(s).to_le_bytes()).map_err(|e| Error::Io(e.to_string()))?;
                }
                self.data_bytes += (samples.len() * 2) as u64;
            }
            SampleOut::I24 => {
                for &s in samples {
                    self.out.write_all(&clamp_i24(s)).map_err(|e| Error::Io(e.to_string()))?;
                }
                self.data_bytes += (samples.len() * 3) as u64;
            }
            SampleOut::F32 => {
                for &s in samples {
                    let v = if s.is_finite() { s as f32 } else { 0.0 };
                    self.out.write_all(&v.to_le_bytes()).map_err(|e| Error::Io(e.to_string()))?;
                }
                self.data_bytes += (samples.len() * 4) as u64;
            }
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let clamped = u32::try_from(self.data_bytes).unwrap_or(u32::MAX - 36);
        // RIFF: a chunk of odd length is followed by one zero byte (24-bit mono with an odd number of frames).
        if self.data_bytes % 2 == 1 {
            self.out.write_all(&[0]).map_err(|e| Error::Io(e.to_string()))?;
        }
        self.out.flush().map_err(|e| Error::Io(e.to_string()))?;
        self.out.seek(SeekFrom::Start(0)).map_err(|e| Error::Io(e.to_string()))?;
        write_wav_header(&mut self.out, self.rate, self.channels, self.format, clamped)?;
        self.out.flush().map_err(|e| Error::Io(e.to_string()))
    }
}

/// In-memory sample sink for tests and `audioproof` inspection.
#[derive(Debug, Default)]
pub struct VecSink {
    pub samples: Vec<f64>,
}

impl StreamSink for VecSink {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()> {
        self.samples.extend_from_slice(samples);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> { Ok(()) }
}
