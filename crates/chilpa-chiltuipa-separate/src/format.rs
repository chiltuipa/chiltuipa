//! Binary weight file parser (`CSPL` format) with SHA-256 verification and IEEE 754 f16 unpacking.
use crate::sound::MODEL_RATE;
use crate::fft::{FFT_SIZE, HOP_SIZE};
use crate::{Error, Result};
use sha2::{Digest, Sha256};

/// Magic bytes at the start of a CSPL weight file.
pub(crate) const MAGIC: &[u8; 4] = b"CSPL";
/// Format version read by this crate.
pub(crate) const VERSION: u32 = 1;
pub(crate) const DTYPE_F32: u32 = 1;
pub(crate) const DTYPE_F16: u32 = 2;

/// Number of frequency bins processed by the U-Net (0..~11.0 kHz at 44.1 kHz).
pub(crate) const FREQ_BINS: usize = 1024;
/// Number of STFT frames per U-Net chunk (~11.89 s at 44.1 kHz).
pub(crate) const CHUNK_FRAMES: usize = 512;

/// Encoder `(in_channels, out_channels)` for each of the 6 layers.
pub(crate) const ENC_CHANNELS: [(usize, usize); 6] = [
    (2, 16), (16, 32), (32, 64), (64, 128), (128, 256), (256, 512),
];
/// Decoder `(in_channels, out_channels)` for each of the 6 layers.
pub(crate) const DEC_CHANNELS: [(usize, usize); 6] = [
    (512, 256), (512, 128), (256, 64), (128, 32), (64, 16), (32, 1),
];

/// SHA-256 of Deezer's release archive `v1.4.0/2stems.tar.gz`.
pub const SOURCE_ARCHIVE_SHA256: &str = "f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692";
/// SHA-256 of the converted fp16 weight file (`spleeter-2stems-f16.bin`).
pub const MODEL_FP16_SHA256: &str = "6def0e6d81b9ac60dee3987112edad06cd5d7b39c338216478ffeee72b57c1f8";
/// Size in bytes of the converted fp16 weight file.
pub const MODEL_FP16_BYTES: u64 = 39_305_036;

/// Packed kernel weights stored as either IEEE 754 f16 or f32.
pub(crate) enum Weights {
    F32(Vec<f32>),
    F16(Vec<u16>),
}

impl Weights {
    pub(crate) fn len(&self) -> usize {
        match self {
            Weights::F32(v) => v.len(),
            Weights::F16(v) => v.len(),
        }
    }

    /// Unpacks the weights as `f32` into `scratch`, reusing its allocation across layers.
    pub(crate) fn unpack_into<'a>(&'a self, scratch: &'a mut Vec<f32>) -> &'a [f32] {
        match self {
            Weights::F32(v) => v.as_slice(),
            Weights::F16(v) => {
                scratch.clear();
                scratch.reserve(v.len());
                scratch.extend(v.iter().map(|&h| f16_to_f32(h)));
                scratch.as_slice()
            }
        }
    }
}

pub(crate) struct EncLayer {
    pub in_c: usize,
    pub out_c: usize,
    /// Layout `[25 * in_c, out_c]` row-major.
    pub kernel: Weights,
    pub bias: Vec<f32>,
    /// Present for layers 0..5 (layer 5 bottleneck feeds the decoder directly).
    pub bn: Option<(Vec<f32>, Vec<f32>)>,
}

pub(crate) struct DecLayer {
    pub in_c: usize,
    pub out_c: usize,
    /// Layout `[in_c, 25 * out_c]` row-major.
    pub kernel: Weights,
    pub bias: Vec<f32>,
    pub bn_scale: Vec<f32>,
    pub bn_shift: Vec<f32>,
}

pub(crate) struct StemWeights {
    pub enc: Vec<EncLayer>,
    pub dec: Vec<DecLayer>,
    /// Dilated 4x4 output kernel, layout `[4, 4, 2]`.
    pub out_kernel: Vec<f32>,
    pub out_bias: [f32; 2],
}

pub(crate) struct ModelWeights {
    pub vocals: StemWeights,
    pub accomp: StemWeights,
    /// Largest kernel element count across all encoder and decoder layers.
    pub max_kernel_elems: usize,
}

impl ModelWeights {
    /// Verifies SHA-256 against [`MODEL_FP16_SHA256`] and parses the weights.
    pub(crate) fn read(bytes: &[u8]) -> Result<Self> {
        let sum = Sha256::digest(bytes);
        let same = sum
            .iter()
            .zip(MODEL_FP16_SHA256.as_bytes().as_chunks::<2>().0)
            .all(|(b, hex)| format!("{b:02x}").as_bytes() == hex);
        if !same {
            return Err(Error::OtherModel);
        }
        Self::unchecked(bytes)
    }

    /// Parses a `CSPL` buffer without checking the SHA-256 (for tests and measurements).
    pub(crate) fn unchecked(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader { buf: bytes, pos: 0 };
        let magic = r.bytes(4)?;
        if magic != MAGIC {
            return Err(Error::BrokenModel);
        }
        let version = r.u32()?;
        let dtype = r.u32()?;
        let _flags = r.u32()?;
        let rate = r.u32()?;
        let fft = r.u32()?;
        let hop = r.u32()?;
        let bins = r.u32()?;
        let frames = r.u32()?;
        if version != VERSION
            || (dtype != DTYPE_F32 && dtype != DTYPE_F16)
            || rate != MODEL_RATE
            || fft != FFT_SIZE as u32
            || hop != HOP_SIZE as u32
            || bins != FREQ_BINS as u32
            || frames != CHUNK_FRAMES as u32
        {
            return Err(Error::BrokenModel);
        }

        let vocals = read_stem(&mut r, dtype)?;
        let accomp = read_stem(&mut r, dtype)?;
        if r.pos != r.buf.len() {
            return Err(Error::BrokenModel);
        }
        let mut max_kernel_elems = 0usize;
        for stem in [&vocals, &accomp] {
            for l in &stem.enc {
                max_kernel_elems = max_kernel_elems.max(l.kernel.len());
            }
            for l in &stem.dec {
                max_kernel_elems = max_kernel_elems.max(l.kernel.len());
            }
        }
        Ok(Self { vocals, accomp, max_kernel_elems })
    }
}

fn read_stem(r: &mut Reader<'_>, dtype: u32) -> Result<StemWeights> {
    let mut enc = Vec::with_capacity(ENC_CHANNELS.len());
    for (i, &(in_c, out_c)) in ENC_CHANNELS.iter().enumerate() {
        let kernel = r.weights(25 * in_c * out_c, dtype)?;
        let bias = r.f32s(out_c)?;
        let bn = if i < 5 {
            Some((r.f32s(out_c)?, r.f32s(out_c)?))
        } else {
            None
        };
        enc.push(EncLayer { in_c, out_c, kernel, bias, bn });
    }
    let mut dec = Vec::with_capacity(DEC_CHANNELS.len());
    for &(in_c, out_c) in &DEC_CHANNELS {
        let kernel = r.weights(25 * out_c * in_c, dtype)?;
        let bias = r.f32s(out_c)?;
        let bn_scale = r.f32s(out_c)?;
        let bn_shift = r.f32s(out_c)?;
        dec.push(DecLayer { in_c, out_c, kernel, bias, bn_scale, bn_shift });
    }
    let out_kernel = r.f32s(4 * 4 * 2)?;
    let b = r.f32s(2)?;
    Ok(StemWeights { enc, dec, out_kernel, out_bias: [b[0], b[1]] })
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(Error::BrokenModel)?;
        let slice = self.buf.get(self.pos..end).ok_or(Error::BrokenModel)?;
        self.pos = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32s(&mut self, count: usize) -> Result<Vec<f32>> {
        let nbytes = count.checked_mul(4).ok_or(Error::BrokenModel)?;
        let b = self.bytes(nbytes)?;
        Ok(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
    }

    fn weights(&mut self, count: usize, dtype: u32) -> Result<Weights> {
        if dtype == DTYPE_F32 {
            Ok(Weights::F32(self.f32s(count)?))
        } else {
            let nbytes = count.checked_mul(2).ok_or(Error::BrokenModel)?;
            let b = self.bytes(nbytes)?;
            Ok(Weights::F16(b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect()))
        }
    }
}

/// Converts an IEEE 754 binary16 bit pattern to `f32`.
#[inline]
pub(crate) fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1F);
    let mant = u32::from(h & 0x03FF);
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e: i32 = -14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

#[cfg(test)]
mod tests {
    use super::f16_to_f32;

    #[test]
    fn f16_known_bit_patterns() {
        assert_eq!(f16_to_f32(0x0000).to_bits(), 0.0f32.to_bits());
        assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(f16_to_f32(0x3C00), 1.0);
        assert_eq!(f16_to_f32(0xBC00), -1.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0x3E00), 1.5);
        assert_eq!(f16_to_f32(0x7BFF), 65_504.0);
        assert_eq!(f16_to_f32(0x0400), 2.0f32.powi(-14));
        assert_eq!(f16_to_f32(0x03FF), (1023.0 / 1024.0) * 2.0f32.powi(-14));
        assert_eq!(f16_to_f32(0x0001), 2.0f32.powi(-24));
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert_eq!(f16_to_f32(0xFC00), f32::NEG_INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
    }
}
