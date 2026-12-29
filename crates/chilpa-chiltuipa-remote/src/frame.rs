//! Frames: a 4-byte little-endian length, then one UTF-8 JSON message. The limits are checked
//! before anything of the size is allocated, and the same on the way out as on the way in.

use std::io::{Read, Write};

use serde_json::Value;

use crate::error::{Error, Result};
use crate::message::Message;

/// Largest frame (the JSON, not the prefix): 1 MiB.
pub const MAX_FRAME: usize = 1024 * 1024;
/// Longest string, in bytes.
pub const MAX_STRING: usize = 4096;
/// Longest base64 text of a cover piece (256 KiB of bytes).
pub const MAX_COVER_B64: usize = 256 * 1024 / 3 * 4 + 8;
/// Most entries in one list.
pub const MAX_LIST: usize = 5000;
/// Deepest nesting of arrays and objects.
pub const MAX_DEPTH: usize = 8;

/// Overwrites a string's bytes with zeroes before dropping them.
fn wipe_string(s: &mut String) {
    let mut bytes = std::mem::take(s).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

/// Recursively overwrites all string buffers inside a `serde_json::Value`.
fn wipe_value(v: &mut Value) {
    match v {
        Value::String(s) => wipe_string(s),
        Value::Array(a) => a.iter_mut().for_each(wipe_value),
        Value::Object(o) => o.values_mut().for_each(wipe_value),
        _ => {}
    }
}

/// Bytes of JSON for a message, checked against every limit.
pub fn encode_message(msg: &Message) -> Result<Vec<u8>> {
    msg.validate()?;
    let mut value = serde_json::to_value(msg).map_err(|_| Error::Malformed)?;
    let res = check_value(&value, 1, None).and_then(|()| serde_json::to_vec(&value).map_err(|_| Error::Malformed));
    wipe_value(&mut value);
    let mut bytes = res?;
    if bytes.len() > MAX_FRAME {
        let len = bytes.len() as u64;
        bytes.fill(0);
        std::hint::black_box(&bytes);
        return Err(Error::FrameTooLarge(len));
    }
    Ok(bytes)
}

/// A whole frame (prefix and JSON) of a message.
pub fn encode_frame(msg: &Message) -> Result<Vec<u8>> {
    let mut body = encode_message(msg)?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    body.fill(0);
    std::hint::black_box(&body);
    Ok(out)
}

/// Decodes the JSON of one frame. Never panics; an unknown `type` is `Message::Unknown`.
pub fn decode_message(bytes: &[u8]) -> Result<Message> {
    if bytes.is_empty() {
        return Err(Error::EmptyFrame);
    }
    if bytes.len() > MAX_FRAME {
        return Err(Error::FrameTooLarge(bytes.len() as u64));
    }
    // Depth first, on the bytes, so no parser ever recurses deeper than the limit.
    check_depth(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Malformed)?;
    let mut value: Value = serde_json::from_str(text).map_err(|_| Error::Malformed)?;
    let decoded = match check_value(&value, 1, None) {
        Ok(()) => serde::Deserialize::deserialize(&value).map_err(|_| Error::Malformed),
        Err(e) => Err(e),
    };
    wipe_value(&mut value);
    let msg: Message = decoded?;
    msg.validate()?;
    Ok(msg)
}

/// Writes one frame.
pub fn write_frame<W: Write>(w: &mut W, msg: &Message) -> Result<()> {
    let mut frame = encode_frame(msg)?;
    let res = w.write_all(&frame);
    frame.fill(0);
    std::hint::black_box(&frame);
    res?;
    Ok(())
}

/// Reads one frame; `Ok(None)` is a clean end of stream between frames.
pub fn read_frame<R: Read>(r: &mut R) -> Result<Option<Message>> {
    let mut prefix = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut prefix[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(Error::Truncated),
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_le_bytes(prefix) as usize;
    if len == 0 {
        return Err(Error::EmptyFrame);
    }
    if len > MAX_FRAME {
        return Err(Error::FrameTooLarge(len as u64));
    }
    let mut body = vec![0u8; len];
    if let Err(e) = r.read_exact(&mut body) {
        body.fill(0);
        return Err(if e.kind() == std::io::ErrorKind::UnexpectedEof { Error::Truncated } else { e.into() });
    }
    let res = decode_message(&body);
    body.fill(0);
    std::hint::black_box(&body);
    res.map(Some)
}

/// Builds frames from bytes that arrive in any pieces (a non-blocking socket). After an error
/// the caller closes the connection; the decoder stays failed.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    failed: bool,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds bytes. `push` has no cap of its own: the buffer grows with what is pushed. Push in
    /// small pieces (a socket read) and drain with `next_message` after each; the length prefix
    /// is checked as soon as 4 bytes are there, so what is held is under one frame plus one push.
    pub fn push(&mut self, bytes: &[u8]) {
        if !self.failed {
            self.buf.extend_from_slice(bytes);
        }
    }

    /// The next whole message, `Ok(None)` when more bytes are needed.
    pub fn next_message(&mut self) -> Result<Option<Message>> {
        if self.failed {
            return Err(Error::Malformed);
        }
        let r = self.take();
        if r.is_err() {
            self.failed = true;
            self.buf.fill(0);
            self.buf = Vec::new();
        }
        r
    }

    fn take(&mut self) -> Result<Option<Message>> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
        if len == 0 {
            return Err(Error::EmptyFrame);
        }
        if len > MAX_FRAME {
            return Err(Error::FrameTooLarge(len as u64));
        }
        if self.buf.len() < 4 + len {
            return Ok(None);
        }
        let msg = decode_message(&self.buf[4..4 + len]);
        self.buf[..4 + len].fill(0);
        std::hint::black_box(&self.buf[..4 + len]);
        self.buf.drain(..4 + len);
        msg.map(Some)
    }

    /// Bytes held for an incomplete frame.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

/// Nesting depth of the JSON text, without parsing it: brackets outside strings.
fn check_depth(bytes: &[u8]) -> Result<()> {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for &b in bytes {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Error::TooDeep);
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

fn check_value(v: &Value, depth: usize, key: Option<&str>) -> Result<()> {
    match v {
        Value::String(s) => {
            let cap = if key == Some("data_b64") { MAX_COVER_B64 } else { MAX_STRING };
            if s.len() > cap {
                return Err(Error::StringTooLong);
            }
        }
        Value::Array(a) => {
            if depth > MAX_DEPTH {
                return Err(Error::TooDeep);
            }
            if a.len() > MAX_LIST {
                return Err(Error::ListTooLong);
            }
            for x in a {
                check_value(x, depth + 1, None)?;
            }
        }
        Value::Object(o) => {
            if depth > MAX_DEPTH {
                return Err(Error::TooDeep);
            }
            if o.len() > MAX_LIST {
                return Err(Error::ListTooLong);
            }
            for (k, x) in o {
                if k.len() > MAX_STRING {
                    return Err(Error::StringTooLong);
                }
                check_value(x, depth + 1, Some(k))?;
            }
        }
        _ => {}
    }
    Ok(())
}
