//! The one HTTP/1.1 exchange a speaker needs: a request, a status, a body. No redirects, no names (a speaker is an address), no keep-alive.
//! The whole call, connect to last byte, has one deadline, and the head and the body each have a limit, so a speaker that never
//! answers, answers forever or answers a gigabyte costs a bounded time and bounded memory.
use crate::{Error, Result};
use std::{io::{Read, Write}, net::{SocketAddr, TcpStream}, time::{Duration, Instant}};

/// What one call may take and may read.
#[derive(Clone, Copy, Debug)]
pub struct Limits { pub deadline: Duration, pub head: usize, pub body: usize }
impl Limits {
    /// A device description or a SOAP reply: 5 s and 512 KiB. A large house's zone group state fits.
    pub const REPLY: Limits = Limits { deadline: Duration::from_secs(5), head: 16 * 1024, body: 512 * 1024 };
}

#[derive(Debug, PartialEq, Eq)]
pub struct Response { pub status: u16, pub body: Vec<u8> }

/// The parts of a response head the body depends on.
#[derive(Debug, PartialEq, Eq)]
pub struct Head { pub status: u16, pub length: Option<usize>, pub chunked: bool }

/// Reads a status line and headers (without the final blank line). Only the status and what frames the body are kept.
pub fn parse_head(head: &[u8]) -> Result<Head> {
    let text = std::str::from_utf8(head).map_err(|_| Error::Protocol)?;
    let mut lines = text.split("\r\n");
    let status = lines.next().ok_or(Error::Protocol)?;
    let mut parts = status.splitn(3, ' ');
    if !parts.next().is_some_and(|v| v == "HTTP/1.1" || v == "HTTP/1.0") { return Err(Error::Protocol); }
    let code = parts.next().filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_digit())).ok_or(Error::Protocol)?;
    let (mut length, mut chunked) = (None, false);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(Error::Protocol)?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let n = if !value.is_empty() && value.len() <= 12 && value.bytes().all(|b| b.is_ascii_digit()) { value.parse::<usize>().map_err(|_| Error::Protocol)? } else { return Err(Error::Protocol) };
            // Two lengths that differ are a request-smuggling shape; refuse them.
            if length.is_some_and(|l| l != n) { return Err(Error::Protocol); }
            length = Some(n);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
            if !chunked { return Err(Error::Protocol); }
        }
    }
    Ok(Head { status: code.parse().map_err(|_| Error::Protocol)?, length, chunked })
}

/// The body of a chunked message once `raw` holds all of it: `Ok(None)` while the last chunk has not arrived, `Err` for a malformed or
/// too large one. Chunk extensions and trailers are skipped.
pub fn decode_chunked(raw: &[u8], limit: usize) -> Result<Option<Vec<u8>>> {
    let (mut at, mut body) = (0usize, Vec::new());
    loop {
        let Some(end) = raw[at..].windows(2).position(|w| w == b"\r\n") else {
            // A size line has no business being long.
            return if raw.len() - at > 1024 { Err(Error::Protocol) } else { Ok(None) };
        };
        let line = std::str::from_utf8(&raw[at..at + end]).map_err(|_| Error::Protocol)?;
        let digits = line.split(';').next().unwrap_or("").trim();
        if digits.is_empty() || digits.len() > 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(Error::Protocol); }
        let size = usize::from_str_radix(digits, 16).map_err(|_| Error::Protocol)?;
        at += end + 2;
        if size == 0 {
            // Trailers end with a blank line.
            let rest = &raw[at..];
            return Ok((rest.starts_with(b"\r\n") || rest.windows(4).any(|w| w == b"\r\n\r\n")).then_some(body));
        }
        if body.len() + size > limit { return Err(Error::TooLarge); }
        if raw.len() < at + size + 2 { return Ok(None); }
        body.extend_from_slice(&raw[at..at + size]);
        if &raw[at + size..at + size + 2] != b"\r\n" { return Err(Error::Protocol); }
        at += size + 2;
    }
}

fn token_ok(s: &str) -> bool { !s.is_empty() && s.bytes().all(|b| (0x21..0x7f).contains(&b)) }
fn value_ok(s: &str) -> bool { s.bytes().all(|b| b == b' ' || (0x21..0x7f).contains(&b)) }

/// One request to `addr` and its response. `path` must be an absolute path without spaces or control characters; header values likewise,
/// so nothing a caller got from the network can add a header or a second request.
pub fn call(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8], limits: &Limits) -> Result<Response> {
    if !token_ok(method) || !path.starts_with('/') || !token_ok(path) || path.len() > 512 { return Err(Error::Protocol); }
    if headers.iter().any(|(k, v)| !token_ok(k) || k.contains(':') || !value_ok(v)) { return Err(Error::Protocol); }
    let until = Instant::now() + limits.deadline;
    let left = || until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(Error::Network);
    let mut stream = TcpStream::connect_timeout(&addr, left()?).map_err(|_| Error::Network)?;
    let _ = stream.set_nodelay(true);
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers { request.push_str(&format!("{k}: {v}\r\n")); }
    request.push_str("\r\n");
    stream.set_write_timeout(Some(left()?)).map_err(|_| Error::Network)?;
    stream.write_all(request.as_bytes()).and_then(|_| stream.write_all(body)).map_err(|_| Error::Network)?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut read = |buf: &mut Vec<u8>, stream: &mut TcpStream| -> Result<usize> {
        stream.set_read_timeout(Some(left()?)).map_err(|_| Error::Network)?;
        let n = stream.read(&mut chunk).map_err(|_| Error::Network)?;
        buf.extend_from_slice(&chunk[..n]);
        Ok(n)
    };
    let split = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break p; }
        if buf.len() > limits.head { return Err(Error::TooLarge); }
        if read(&mut buf, &mut stream)? == 0 { return Err(Error::Network); }
    };
    if split > limits.head { return Err(Error::TooLarge); }
    let head = parse_head(&buf[..split])?;
    // 1xx and 3xx carry no answer to a SOAP call or a description; redirects are never followed.
    if head.status < 200 { return Err(Error::Protocol); }
    let mut body_bytes = buf[split + 4..].to_vec();
    let mut more = |body: &mut Vec<u8>, stream: &mut TcpStream| -> Result<usize> {
        let mut scratch = Vec::new();
        let n = read(&mut scratch, stream)?;
        body.extend_from_slice(&scratch);
        Ok(n)
    };
    let body = if head.chunked {
        loop {
            if let Some(done) = decode_chunked(&body_bytes, limits.body)? { break done; }
            // Raw bytes include the size lines; this bound keeps them in check too.
            if body_bytes.len() > limits.body + limits.body / 8 + 1024 { return Err(Error::TooLarge); }
            if more(&mut body_bytes, &mut stream)? == 0 { return Err(Error::Network); }
        }
    } else if let Some(n) = head.length {
        if n > limits.body { return Err(Error::TooLarge); }
        while body_bytes.len() < n { if more(&mut body_bytes, &mut stream)? == 0 { return Err(Error::Network); } }
        body_bytes.truncate(n);
        body_bytes
    } else {
        // No framing: the body ends where the connection does.
        loop {
            if body_bytes.len() > limits.body { return Err(Error::TooLarge); }
            if more(&mut body_bytes, &mut stream)? == 0 { break; }
        }
        body_bytes
    };
    Ok(Response { status: head.status, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn head_is_read() {
        let h = parse_head(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nServer: Linux UPnP/1.0 Sonos/70.3").unwrap();
        assert_eq!(h, Head { status: 200, length: Some(12), chunked: false });
        assert!(parse_head(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked").unwrap().chunked);
    }
    #[test]
    fn bad_heads_are_refused() {
        for bad in [&b"HTTP/2 200 OK"[..], b"HTTP/1.1 2000 OK", b"HTTP/1.1 200 OK\r\nContent-Length: -1", b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2",
            b"HTTP/1.1 200 OK\r\nno colon", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip", b"\xff\xfe", b"", b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999"] {
            assert!(parse_head(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn chunks() {
        assert_eq!(decode_chunked(b"4\r\nWiki\r\n5;x=1\r\npedia\r\n0\r\n\r\n", 100).unwrap().unwrap(), b"Wikipedia");
        assert_eq!(decode_chunked(b"4\r\nWiki\r\n5\r\nped", 100).unwrap(), None);
        assert_eq!(decode_chunked(b"ffffffff\r\n", 100), Err(Error::TooLarge));
        assert_eq!(decode_chunked(b"64\r\n", 10), Err(Error::TooLarge));
        assert_eq!(decode_chunked(b"zz\r\n", 10), Err(Error::Protocol));
        assert_eq!(decode_chunked(b"2\r\nabXX", 10), Err(Error::Protocol));
    }
}
