//! A FLAC writer for test sources: no flac binary, no Python, no crate.
//!
//! It writes what the format calls FIXED subframes of order 2 with one Rice
//! partition, so a decoder has real prediction and real Rice codes to undo,
//! and every sample can be compared bit for bit with what went in. It is not
//! made to compress well.
#![allow(dead_code)] // each test file uses only part of this writer

struct Bits {
    bytes: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn new() -> Self {
        Self { bytes: Vec::new(), held: 0, count: 0 }
    }

    /// The low `n` bits of `value`, most significant first.
    fn put(&mut self, value: u64, n: u32) {
        for bit in (0..n).rev() {
            self.held = self.held << 1 | (value >> bit & 1);
            self.count += 1;
            if self.count == 8 {
                self.bytes.push(self.held as u8);
                self.held = 0;
                self.count = 0;
            }
        }
    }

    fn unary(&mut self, zeros: u64) {
        for _ in 0..zeros {
            self.put(0, 1);
        }
        self.put(1, 1);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            let pad = 8 - self.count;
            self.put(0, pad);
        }
        self.bytes
    }
}

fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |mut crc, byte| {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { crc << 1 ^ 0x07 } else { crc << 1 };
        }
        crc
    })
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |mut crc, byte| {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { crc << 1 ^ 0x8005 } else { crc << 1 };
        }
        crc
    })
}

/// A frame number in FLAC's UTF-8 style, up to 16 bits of number.
fn utf8_number(n: u32) -> Vec<u8> {
    match n {
        0..=0x7f => vec![n as u8],
        0x80..=0x7ff => vec![0xc0 | (n >> 6) as u8, 0x80 | (n & 0x3f) as u8],
        0x800..=0xffff => vec![0xe0 | (n >> 12) as u8, 0x80 | (n >> 6 & 0x3f) as u8, 0x80 | (n & 0x3f) as u8],
        _ => panic!("a test file is never this long"),
    }
}

fn rate_code(rate: u32) -> u8 {
    match rate {
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        192_000 => 0, // see below: written in the long form on purpose
        _ => panic!("rate {rate} is not one the tests use"),
    }
}

/// One channel as a FIXED order 2 subframe.
fn subframe(out: &mut Bits, samples: &[i32], bps: u32) {
    assert!(samples.len() > 2);
    out.put(0, 1);
    out.put(0b001010, 6);
    out.put(0, 1);
    for s in &samples[..2] {
        out.put(*s as u32 as u64, bps);
    }
    let residual: Vec<i64> = (2..samples.len())
        .map(|i| i64::from(samples[i]) - 2 * i64::from(samples[i - 1]) + i64::from(samples[i - 2]))
        .collect();
    let zigzag = |r: i64| ((r << 1) ^ (r >> 63)) as u64;
    let mean = residual.iter().map(|r| zigzag(*r)).sum::<u64>() / residual.len() as u64;
    let k = (64 - mean.leading_zeros()).saturating_sub(1).min(30);
    out.put(1, 2); // Rice coding with 5-bit parameters
    out.put(0, 4); // one partition
    out.put(u64::from(k), 5);
    for r in residual {
        let z = zigzag(r);
        out.unary(z >> k);
        out.put(z & ((1 << k) - 1), k);
    }
}

/// A stereo FLAC file: `channels[c][i]` is sample i of channel c, as signed
/// integers of `bps` bits (16 or 24).
pub fn encode(channels: &[Vec<i32>; 2], rate: u32, bps: u32) -> Vec<u8> {
    let total = channels[0].len();
    assert!(channels[1].len() == total);
    let block = 4096usize;
    let mut out = b"fLaC".to_vec();
    out.extend([0x80, 0, 0, 34]); // last metadata block: STREAMINFO
    let mut info = Bits::new();
    info.put(block as u64, 16);
    info.put(block as u64, 16);
    info.put(0, 24);
    info.put(0, 24);
    info.put(u64::from(rate), 20);
    info.put(1, 3);
    info.put(u64::from(bps - 1), 5);
    info.put(total as u64, 36);
    out.extend(info.finish());
    out.extend([0u8; 16]); // MD5 not set
    for (number, start) in (0..total).step_by(block).enumerate() {
        let end = (start + block).min(total);
        let mut frame = vec![0xff, 0xf8];
        // Block size is always given in 16 bits after the header (code 7).
        let sample_size = match bps { 16 => 4u8, 24 => 6, _ => panic!("16 or 24 bits") };
        frame.push(7 << 4 | rate_code(rate));
        frame.push(0b0001 << 4 | sample_size << 1);
        frame.extend(utf8_number(number as u32));
        frame.extend(((end - start - 1) as u16).to_be_bytes());
        if rate_code(rate) == 0 {
            // 192 kHz has a short code (0b0011); the long form, code 14 (16 bits, in
            // tens of Hz), is used on purpose so the decoder's long path is exercised.
            frame[2] = 7 << 4 | 14;
            frame.extend(((rate / 10) as u16).to_be_bytes());
        }
        frame.push(crc8(&frame));
        let mut body = Bits::new();
        for channel in channels {
            subframe(&mut body, &channel[start..end], bps);
        }
        frame.extend(body.finish());
        frame.extend(crc16(&frame).to_be_bytes());
        out.extend(frame);
    }
    out
}
