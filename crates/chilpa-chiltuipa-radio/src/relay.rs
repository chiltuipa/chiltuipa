//! Loopback relay for a public radio stream.
//!
//! The shielded player follows HTTP redirects and does not apply the
//! private-host rule. Every station therefore plays through this relay on
//! `127.0.0.1`; the relay walks every hop itself, connects only to the
//! addresses it checked, and copies the final audio reply with its ICY headers.
//! Whether a hop may be private is decided on the addresses it connects to; a
//! station that was public once stays public for this relay, so a name that
//! changes its answer later cannot open the door.

use crate::he_aac::AudioRelayStream;
use crate::hls::{MAX_HLS_PLAYLIST_BYTES, PLAYLIST_TIMEOUT};
use crate::hls_stream::{fetch_media_playlist_with, fetch_playlist_http, HlsCursor, HlsStream};
use crate::net::{follow_redirects, read_bounded_body_stop, RequestOptions};
use crate::ts::AudioFormat;
use crate::{
    bare_host, check_station_url, classify_content_type, ip_blocked, is_hls, is_playlist_url,
    name_blocked, parse_ip, status_error, ContentKind, RadioError, Result,
};
use chilpa_chiltuipa_open::plain;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Longest header value of a station that is handed on (characters).
const MAX_HEADER_TEXT: usize = 1024;
const STREAM_READ_POLL: Duration = Duration::from_millis(500);
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
struct RelayShared {
    stop: Arc<AtomicBool>,
    active_client: Arc<Mutex<Option<TcpStream>>>,
    active_upstream: Arc<Mutex<Option<TcpStream>>>,
    hls_cursor: Arc<Mutex<HlsCursor>>,
    last_error: Arc<Mutex<Option<RadioError>>>,
}

/// A loopback listener that fetches one stream with hop checks.
pub struct PlayRelay {
    local_url: String,
    shared: RelayShared,
    _thread: JoinHandle<()>,
}

impl PlayRelay {
    /// Starts a relay for `upstream`. With `private` false (a public station) no hop may be private.
    pub fn start(origin: &str, upstream: &str, private: bool) -> Result<PlayRelay> {
        Self::start_with_cursor(origin, upstream, private, Arc::new(Mutex::new(HlsCursor::default())))
    }

    /// Starts a relay for `upstream`, sharing `hls_cursor` so reconnects do not replay segments.
    pub fn start_with_cursor(
        origin: &str,
        upstream: &str,
        private: bool,
        hls_cursor: Arc<Mutex<HlsCursor>>,
    ) -> Result<PlayRelay> {
        check_station_url(origin)?;
        let upstream = check_station_url(upstream)?;
        // What can be seen without asking a name server; names are checked when the relay connects.
        let host = url::Url::parse(&upstream).ok().and_then(|u| u.host_str().map(bare_host)).ok_or(RadioError::BadUrl)?;
        if !private && (name_blocked(&host) || parse_ip(&host).is_some_and(ip_blocked)) {
            return Err(RadioError::Refused);
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| RadioError::NoNetwork)?;
        listener.set_nonblocking(true).map_err(|_| RadioError::NoNetwork)?;
        let addr = listener.local_addr().map_err(|_| RadioError::NoNetwork)?;
        let token = relay_token()?;
        let local_url = format!("http://127.0.0.1:{}/{token}", addr.port());
        let shared = RelayShared {
            stop: Arc::new(AtomicBool::new(false)),
            active_client: Arc::new(Mutex::new(None)),
            active_upstream: Arc::new(Mutex::new(None)),
            hls_cursor,
            last_error: Arc::new(Mutex::new(None)),
        };
        let thread_shared = shared.clone();
        let thread = thread::Builder::new()
            .name("chilpa-radio-relay".into())
            .spawn(move || serve(listener, private, upstream, token, thread_shared))
            .map_err(|_| RadioError::NoNetwork)?;
        Ok(PlayRelay {
            local_url,
            shared,
            _thread: thread,
        })
    }

    /// Address the player should open.
    pub fn local_url(&self) -> &str {
        &self.local_url
    }

    /// Last upstream [`RadioError`] observed by the relay, when one ended the stream.
    pub fn last_error(&self) -> Option<RadioError> {
        self.shared.last_error.lock().ok().and_then(|g| *g)
    }
}

impl Drop for PlayRelay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        shutdown_slot(&self.shared.active_client);
        shutdown_slot(&self.shared.active_upstream);
    }
}

fn shutdown_slot(slot: &Mutex<Option<TcpStream>>) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(stream) = guard.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn clear_slot(slot: &Mutex<Option<TcpStream>>) {
    if let Ok(mut guard) = slot.lock() {
        *guard = None;
    }
}

/// Whether `path` is the address of a relay, of this run or an earlier one: this machine, a port and a token.
pub fn is_relay_address(path: &str) -> bool {
    path.strip_prefix("http://127.0.0.1:").and_then(|rest| rest.split_once('/')).is_some_and(|(port, token)| {
        port.parse::<u16>().is_ok() && token.len() == 32 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The secret in the relay's address. No relay without one from the system's generator.
fn relay_token() -> Result<String> {
    token_from(system_random())
}

/// Bytes from the operating system's generator. Unix reads `/dev/urandom`; Windows asks `BCryptGenRandom`.
fn system_random() -> io::Result<SystemRandom> {
    Ok(SystemRandom)
}

struct SystemRandom;

impl Read for SystemRandom {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        fill_system(buf)?;
        Ok(buf.len())
    }
}

fn fill_system(buf: &mut [u8]) -> io::Result<()> {
    if buf.is_empty() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        std::fs::File::open("/dev/urandom")?.read_exact(buf)
    }
    #[cfg(windows)]
    {
        windows_random(buf)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buf;
        Err(io::Error::other("this system has no random generator for the radio relay"))
    }
}

/// Windows CNG: a null algorithm handle with `BCRYPT_USE_SYSTEM_PREFERRED_RNG` is the system generator.
#[cfg(windows)]
fn windows_random(buf: &mut [u8]) -> io::Result<()> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let length = u32::try_from(buf.len()).map_err(|_| io::Error::other("random request too large"))?;
    // SAFETY: `buf` is a writable slice of `length` bytes. A null algorithm handle with
    // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` asks Windows for bytes from the system generator.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), length, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other("the system random generator failed"))
    }
}

fn token_from(source: io::Result<impl Read>) -> Result<String> {
    let mut bytes = [0u8; 16];
    source.and_then(|mut source| source.read_exact(&mut bytes)).map_err(|_| RadioError::NoNetwork)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn serve(
    listener: TcpListener,
    private: bool,
    upstream: String,
    token: String,
    shared: RelayShared,
) {
    let mut public = !private;
    while !shared.stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                if let Ok(mut guard) = shared.active_client.lock() {
                    if shared.stop.load(Ordering::Acquire) {
                        let _ = stream.shutdown(Shutdown::Both);
                        break;
                    }
                    *guard = stream.try_clone().ok();
                }
                let _ = handle_client(stream, &mut public, &upstream, &token, &shared);
                clear_slot(&shared.active_client);
                clear_slot(&shared.active_upstream);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

enum HeadResult {
    Valid { head_only: bool },
    Forbidden,
    BadRequest,
    Timeout,
}

fn handle_client(
    mut client: TcpStream,
    public: &mut bool,
    upstream: &str,
    token: &str,
    shared: &RelayShared,
) -> Result<()> {
    let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(30)));
    let head_only = match read_request_head(&mut client, token) {
        HeadResult::Valid { head_only } => head_only,
        HeadResult::Forbidden => {
            let reply = "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nForbidden";
            let _ = client.write_all(reply.as_bytes());
            let _ = client.shutdown(Shutdown::Both);
            return Err(RadioError::Refused);
        }
        HeadResult::BadRequest => {
            let reply = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: 11\r\nConnection: close\r\n\r\nBad Request";
            let _ = client.write_all(reply.as_bytes());
            let _ = client.shutdown(Shutdown::Both);
            return Err(RadioError::BadUrl);
        }
        HeadResult::Timeout => {
            let _ = client.shutdown(Shutdown::Both);
            return Err(RadioError::Timeout);
        }
    };
    if let Ok(mut guard) = shared.last_error.lock() {
        *guard = None;
    }
    match follow_stream(public, upstream, Some(shared)).map(|o| (o.headers, o.body)) {
        Ok((headers, mut body)) => {
            write_stream_head(&mut client, &headers)?;
            if head_only {
                let _ = client.flush();
                let _ = client.shutdown(Shutdown::Both);
                return Ok(());
            }
            let mut buf = [0u8; 16 * 1024];
            let mut last_data = Instant::now();
            while !shared.stop.load(Ordering::Acquire) {
                match body.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        last_data = Instant::now();
                        if client.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                        if shared.stop.load(Ordering::Acquire) || last_data.elapsed() >= STREAM_IDLE_TIMEOUT {
                            if !shared.stop.load(Ordering::Acquire) {
                                if let Ok(mut guard) = shared.last_error.lock() {
                                    guard.get_or_insert(RadioError::Timeout);
                                }
                            }
                            break;
                        }
                    }
                    Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe) => {
                        if !shared.stop.load(Ordering::Acquire) {
                            if let Ok(mut guard) = shared.last_error.lock() {
                                guard.get_or_insert(RadioError::NoNetwork);
                            }
                        }
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                        if !shared.stop.load(Ordering::Acquire) {
                            if let Ok(mut guard) = shared.last_error.lock() {
                                guard.get_or_insert(RadioError::UnsupportedFormat);
                            }
                        }
                        break;
                    }
                    Err(_) => break,
                }
            }
            let _ = client.flush();
            let _ = client.shutdown(Shutdown::Both);
            Ok(())
        }
        Err(err) => {
            if !shared.stop.load(Ordering::Acquire) {
                if let Ok(mut guard) = shared.last_error.lock() {
                    *guard = Some(err);
                }
            }
            let status = match err {
                RadioError::Refused
                | RadioError::MixedAddress
                | RadioError::BadScheme
                | RadioError::HasCredentials => "403 Forbidden",
                RadioError::NotFound => "404 Not Found",
                RadioError::UnsupportedFormat | RadioError::HlsEncrypted | RadioError::HlsFmp4 => {
                    "415 Unsupported Media Type"
                }
                RadioError::Timeout => "504 Gateway Timeout",
                _ => "502 Bad Gateway",
            };
            let text = err.to_string();
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = client.write_all(reply.as_bytes());
            let _ = client.shutdown(Shutdown::Both);
            Err(err)
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(5);

fn read_request_head(client: &mut TcpStream, token: &str) -> HeadResult {
    read_request_head_within(client, token, REQUEST_HEAD_TIMEOUT)
}

fn read_request_head_within(client: &mut TcpStream, token: &str, limit: Duration) -> HeadResult {
    let deadline = Instant::now() + limit;
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while buf.len() < 8192 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return HeadResult::Timeout;
        }
        let _ = client.set_read_timeout(Some(remaining));
        match client.read(&mut byte) {
            Ok(0) => return HeadResult::BadRequest,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    let Ok(head) = std::str::from_utf8(&buf) else {
                        return HeadResult::BadRequest;
                    };
                    let Some(line) = head.split("\r\n").next() else {
                        return HeadResult::BadRequest;
                    };
                    let mut parts = line.split_ascii_whitespace();
                    let (Some(method), Some(target), Some(version), None) =
                        (parts.next(), parts.next(), parts.next(), parts.next())
                    else {
                        return HeadResult::BadRequest;
                    };
                    if !matches!(method, "GET" | "HEAD") || !version.starts_with("HTTP/1.") {
                        return HeadResult::BadRequest;
                    }
                    let expected = format!("/{token}");
                    if constant_time_eq(target.as_bytes(), expected.as_bytes()) {
                        return HeadResult::Valid { head_only: method == "HEAD" };
                    }
                    return HeadResult::Forbidden;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return HeadResult::Timeout,
        }
    }
    HeadResult::BadRequest
}

fn write_stream_head(client: &mut TcpStream, headers: &std::collections::BTreeMap<String, String>) -> Result<()> {
    let mut head = String::from("HTTP/1.1 200 OK\r\n");
    for name in ["content-type", "icy-name", "icy-metaint", "icy-br", "icy-genre", "icy-url"] {
        if let Some(value) = headers.get(name) {
            // The server's words end up in the player and its log: no new lines, control or
            // direction characters, and no endless text.
            head.push_str(name);
            head.push_str(": ");
            head.push_str(&plain(value, MAX_HEADER_TEXT));
            head.push_str("\r\n");
        }
    }
    head.push_str("Connection: close\r\n\r\n");
    client.write_all(head.as_bytes()).map_err(|_| RadioError::NoNetwork)
}

struct OpenStream {
    headers: std::collections::BTreeMap<String, String>,
    body: Box<dyn Read + Send>,
}

fn follow_stream(
    public: &mut bool,
    url: &str,
    shared: Option<&RelayShared>,
) -> Result<OpenStream> {
    let stop = shared.map(|s| &s.stop);
    let active_upstream = shared.map(|s| &s.active_upstream);
    let opts = RequestOptions {
        accept: "*/*",
        icy_metadata: true,
        body_read_timeout: Some(STREAM_READ_POLL),
        stop,
        active_socket: active_upstream,
    };
    let reply = follow_redirects(url, public, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    let ct = reply.headers.get("content-type").map(String::as_str).unwrap_or_default();
    if is_playlist_url(&reply.final_url) || classify_content_type(ct) == ContentKind::Playlist {
        let initial_private = reply.private;
        let orig_headers = reply.headers;
        let final_url = reply.final_url;
        let bytes = read_bounded_body_stop(
            reply.body,
            MAX_HLS_PLAYLIST_BYTES,
            PLAYLIST_TIMEOUT,
            stop,
            RadioError::NotStation,
        )?;
        let body = String::from_utf8_lossy(&bytes);
        if !is_hls(&body) {
            return Err(RadioError::NotStation);
        }
        let (media_url, media, media_private) = fetch_media_playlist_with(
            &final_url,
            &body,
            initial_private,
            public,
            |u, p| fetch_playlist_http(u, p, stop, active_upstream),
        )?;
        let stream_public = *public || !media_private;
        let (hls, format) = HlsStream::start_with_state(
            media_url,
            media,
            stream_public,
            stop.cloned(),
            active_upstream.cloned(),
            shared.map(|s| s.hls_cursor.clone()),
            shared.map(|s| s.last_error.clone()),
        )?;
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("content-type".to_string(), format.content_type().to_string());
        if let Some(name) = orig_headers.get("icy-name") {
            headers.insert("icy-name".to_string(), name.clone());
        }
        let body: Box<dyn Read + Send> = if format == AudioFormat::Aac {
            Box::new(AudioRelayStream::open(Box::new(hls), &mut headers, stop.cloned())?)
        } else {
            Box::new(hls)
        };
        return Ok(OpenStream { headers, body });
    }
    let mut headers = reply.headers;
    let body = AudioRelayStream::open(Box::new(reply.body.into_reader()), &mut headers, stop.cloned())?;
    Ok(OpenStream {
        headers,
        body: Box::new(body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(reply: Vec<u8>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(&reply);
            }
        });
        (format!("http://127.0.0.1:{port}/live"), handle)
    }

    #[test]
    fn a_public_station_cannot_open_a_private_stream_through_the_relay() {
        for stream in ["http://127.0.0.1:9/secret", "http://100.64.0.1/x", "http://localhost/x"] {
            match PlayRelay::start("https://radio.example/list.m3u", stream, false) {
                Err(err) => assert_eq!(err, RadioError::Refused, "{stream}"),
                Ok(_) => panic!("a public station must not open {stream}"),
            }
        }
    }

    #[test]
    fn a_public_station_on_loopback_is_refused_on_every_hop() {
        for hop in ["http://[::ffff:127.0.0.1]/secret", "http://127.0.0.1./secret"] {
            match follow_stream(&mut true, hop, None) {
                Err(err) => assert_eq!(err, RadioError::Refused),
                Ok(_) => panic!("{hop} must be refused"),
            }
        }
    }

    #[test]
    fn no_relay_token_without_the_system_generator() {
        struct Dead;
        impl Read for Dead {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::Other.into())
            }
        }
        assert!(token_from(Ok(Dead)).is_err());
        assert!(token_from(Err::<Dead, _>(io::ErrorKind::NotFound.into())).is_err());
        assert!(token_from(Ok(&[7u8; 4][..])).is_err(), "a short read is no token");
        assert_eq!(relay_token().unwrap().len(), 32);
        let relay = PlayRelay::start("http://127.0.0.1:9/live", "http://127.0.0.1:9/live", true).unwrap();
        assert!(is_relay_address(relay.local_url()));
        for other in ["http://127.0.0.1:9/live", "http://127.0.0.1:9/live/0123456789abcdef0123456789abcdef", "http://192.168.1.5:9/0123456789abcdef0123456789abcdef", "/music/a.flac"] {
            assert!(!is_relay_address(other), "{other}");
        }
    }

    #[test]
    fn a_stations_header_cannot_write_lines_or_control_characters() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut reader = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut client, _) = listener.accept().unwrap();
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("icy-name".to_string(), "Evil\r\nX-Log: forged\u{1b}[2J\u{202e}FM".to_string());
        headers.insert("icy-genre".to_string(), "g".repeat(MAX_HEADER_TEXT * 2));
        write_stream_head(&mut client, &headers).unwrap();
        drop(client);
        let mut head = String::new();
        reader.read_to_string(&mut head).unwrap();
        assert!(head.contains("icy-name: EvilX-Log: forged[2JFM\r\n"), "{}", plain(&head, 200));
        assert!(!head.contains('\u{1b}') && !head.contains('\u{202e}'));
        assert!(head.lines().all(|line| line.chars().count() <= MAX_HEADER_TEXT + "icy-genre: ".len()));
    }

    #[test]
    fn a_local_station_is_copied_through_when_the_origin_is_local() {
        let body = b"ID3audio";
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Relay FM\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes()
        .into_iter()
        .chain(body.iter().copied())
        .collect::<Vec<_>>();
        let (url, handle) = serve_once(reply);
        let opened = match follow_stream(&mut false, &url, None) {
            Ok(opened) => opened,
            Err(err) => panic!("local stream should open: {err}"),
        };
        assert_eq!(opened.headers.get("icy-name").map(String::as_str), Some("Relay FM"));
        let mut got = Vec::new();
        let mut body_reader = opened.body;
        body_reader.read_to_end(&mut got).unwrap();
        assert_eq!(got, body);
        handle.join().unwrap();
    }

    #[test]
    fn relay_verifies_token_and_drops_promptly_while_upstream_stalls() {
        let upstream_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_url = format!("http://127.0.0.1:{upstream_port}/live.mp3");
        let (tx_hold, rx_hold) = std::sync::mpsc::channel::<TcpStream>();
        let upstream_thread = thread::spawn(move || {
            if let Ok((mut stream, _)) = upstream_listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Stall FM\r\n\r\nID3");
                let _ = stream.flush();
                let _ = tx_hold.send(stream);
            }
        });

        let relay_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        relay_listener.set_nonblocking(true).unwrap();
        let relay_addr = relay_listener.local_addr().unwrap();
        let token = "deadbeefcafebabe".to_string();
        let shared = RelayShared {
            stop: Arc::new(AtomicBool::new(false)),
            active_client: Arc::new(Mutex::new(None)),
            active_upstream: Arc::new(Mutex::new(None)),
            hls_cursor: Arc::new(Mutex::new(HlsCursor::default())),
            last_error: Arc::new(Mutex::new(None)),
        };
        let thread = thread::Builder::new()
            .spawn({
                let shared = shared.clone();
                let upstream = upstream_url.clone();
                let token = token.clone();
                move || serve(relay_listener, true, upstream, token, shared)
            })
            .unwrap();
        let relay = PlayRelay {
            local_url: format!("http://127.0.0.1:{}/{token}", relay_addr.port()),
            shared,
            _thread: thread,
        };

        let mut bad_client = TcpStream::connect(relay_addr).unwrap();
        bad_client.write_all(b"GET /wrong-token HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut bad_resp = String::new();
        bad_client.read_to_string(&mut bad_resp).unwrap();
        assert!(bad_resp.starts_with("HTTP/1.1 403 Forbidden"), "{}", plain(&bad_resp, 200));

        let mut good_client = TcpStream::connect(relay_addr).unwrap();
        good_client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        good_client
            .write_all(format!("GET /{token} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            good_client.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        let head_str = String::from_utf8(head).unwrap();
        assert!(head_str.starts_with("HTTP/1.1 200 OK"), "{}", plain(&head_str, 200));
        assert!(head_str.contains("icy-name: Stall FM"), "{}", plain(&head_str, 200));
        let mut body_prefix = [0u8; 3];
        good_client.read_exact(&mut body_prefix).unwrap();
        assert_eq!(&body_prefix, b"ID3");

        let _held = rx_hold.recv_timeout(Duration::from_secs(2)).unwrap();
        let t0 = Instant::now();
        drop(relay);
        assert!(t0.elapsed() < Duration::from_millis(250), "drop blocked for {:?}", t0.elapsed());
        upstream_thread.join().unwrap();
    }

    #[test]
    fn relay_streams_master_hls_ts_as_plain_adts_aac_without_icy_metaint() {
        use crate::ts::tests::{build_ts_segment, sample_adts_frame};

        let seg0 = build_ts_segment(0x0F, &sample_adts_frame(21), true);
        let seg1 = build_ts_segment(0x0F, &sample_adts_frame(22), true);
        let expected = [sample_adts_frame(21), sample_adts_frame(22)].concat();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_bg = stop_srv.clone();
        let srv = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(10);
            while !stop_bg.load(Ordering::Acquire) && Instant::now() < until {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                // On macOS an accepted connection takes over the listener's non-blocking mode.
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                let (ct, body): (&str, Vec<u8>) = match path {
                    "/master.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.5\"\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=192000,CODECS=\"mp4a.40.2\"\nhi.m3u8\n".to_vec(),
                    ),
                    "/hi.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nseg0.ts\n#EXTINF:1,\nseg1.ts\n#EXT-X-ENDLIST\n".to_vec(),
                    ),
                    "/seg0.ts" => ("video/mp2t", seg0.clone()),
                    "/seg1.ts" => ("video/mp2t", seg1.clone()),
                    _ => ("text/plain", Vec::new()),
                };
                let status = if body.is_empty() { "404 Not Found" } else { "200 OK" };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(reply.as_bytes());
                let _ = s.write_all(&body);
            }
        });

        let master_url = format!("http://127.0.0.1:{port}/master.m3u8");
        let relay = PlayRelay::start(&master_url, &master_url, true).unwrap();
        let parsed = url::Url::parse(relay.local_url()).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", parsed.port().unwrap())).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        client
            .write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", parsed.path()).as_bytes())
            .unwrap();
        let mut raw = Vec::new();
        client.read_to_end(&mut raw).unwrap();
        stop_srv.store(true, Ordering::Release);
        srv.join().unwrap();

        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..split]);
        let body = &raw[split + 4..];
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(head.to_ascii_lowercase().contains("content-type: audio/aac"), "{head}");
        assert!(!head.to_ascii_lowercase().contains("icy-metaint"), "{head}");
        assert_eq!(body, expected.as_slice());
    }

    #[test]
    fn relay_refuses_encrypted_and_fmp4_hls_with_clear_message() {
        let enc = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:6,\ns0.ts\n";
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            enc.len()
        )
        .into_bytes()
        .into_iter()
        .chain(enc.iter().copied())
        .collect::<Vec<_>>();
        let (url, h) = serve_once(reply);
        assert_eq!(follow_stream(&mut false, &url, None).err(), Some(RadioError::HlsEncrypted));
        h.join().unwrap();

        // Uninitialized fMP4 segment (no #EXT-X-MAP and no moov box) returns HlsFmp4 clearly.
        let bare_fmp4_m3u8 = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\ns0.m4s\n";
        let bare_seg = b"\x00\x00\x00\x14ftypisom\0\0\x02\0isom";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let h2 = thread::spawn(move || {
            for (ct, body) in [
                ("application/vnd.apple.mpegurl", &bare_fmp4_m3u8[..]),
                ("video/iso.segment", &bare_seg[..]),
            ] {
                if let Ok((mut s, _)) = listener.accept() {
                    let mut req = [0u8; 1024];
                    let _ = s.read(&mut req);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(body);
                }
            }
        });
        assert_eq!(
            follow_stream(&mut false, &format!("http://127.0.0.1:{port}/list.m3u8"), None).err(),
            Some(RadioError::HlsFmp4)
        );
        h2.join().unwrap();
    }

    #[test]
    fn relay_reconnect_with_shared_cursor_resumes_at_next_segment_without_repeating_sound() {
        use crate::ts::tests::{build_ts_segment, sample_adts_frame};
        use std::sync::atomic::AtomicUsize;

        let segs: Vec<Vec<u8>> = (10..=14).map(|t| build_ts_segment(0x0F, &sample_adts_frame(t), false)).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let fail_s13_once = Arc::new(AtomicUsize::new(0));
        let fail_bg = fail_s13_once.clone();
        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_bg = stop_srv.clone();
        let srv = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(10);
            while !stop_bg.load(Ordering::Acquire) && Instant::now() < until {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                // On macOS an accepted connection takes over the listener's non-blocking mode.
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 1024];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                match path {
                    "/live.m3u8" => {
                        let list = if fail_bg.load(Ordering::SeqCst) == 0 {
                            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:10\n#EXTINF:1,\ns10.ts\n#EXTINF:1,\ns11.ts\n#EXTINF:1,\ns12.ts\n#EXTINF:1,\ns13.ts\n"
                        } else {
                            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:11\n#EXTINF:1,\ns11.ts\n#EXTINF:1,\ns12.ts\n#EXTINF:1,\ns13.ts\n#EXTINF:1,\ns14.ts\n#EXT-X-ENDLIST\n"
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list}",
                            list.len()
                        );
                        let _ = s.write_all(reply.as_bytes());
                    }
                    "/s13.ts" if fail_bg.fetch_add(1, Ordering::SeqCst) == 0 => {
                        let _ = s.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    p => {
                        let body = match p {
                            "/s10.ts" => &segs[0],
                            "/s11.ts" => &segs[1],
                            "/s12.ts" => &segs[2],
                            "/s13.ts" => &segs[3],
                            "/s14.ts" => &segs[4],
                            _ => {
                                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                                continue;
                            }
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = s.write_all(reply.as_bytes());
                        let _ = s.write_all(body);
                    }
                }
            }
        });

        let media_url = format!("http://127.0.0.1:{port}/live.m3u8");
        let cursor = Arc::new(Mutex::new(HlsCursor::default()));
        let read_relay = |relay: &PlayRelay| -> Vec<u8> {
            let parsed = url::Url::parse(relay.local_url()).unwrap();
            let mut client = TcpStream::connect(("127.0.0.1", parsed.port().unwrap())).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            client
                .write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", parsed.path()).as_bytes())
                .unwrap();
            let mut raw = Vec::new();
            client.read_to_end(&mut raw).unwrap();
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            raw[split + 4..].to_vec()
        };

        // Connection 1 plays s11 and s12, then drops on s13 (503).
        let relay1 = PlayRelay::start_with_cursor(&media_url, &media_url, true, cursor.clone()).unwrap();
        let heard1 = read_relay(&relay1);
        drop(relay1);
        assert_eq!(heard1, [sample_adts_frame(11), sample_adts_frame(12)].concat());

        // Reconnect with the shared cursor plays s13 and s14 without repeating s11 or s12!
        let relay2 = PlayRelay::start_with_cursor(&media_url, &media_url, true, cursor).unwrap();
        let heard2 = read_relay(&relay2);
        drop(relay2);
        stop_srv.store(true, Ordering::Release);
        srv.join().unwrap();

        assert_eq!(heard2, [sample_adts_frame(13), sample_adts_frame(14)].concat());
    }

    #[test]
    fn request_head_timeout_applies_to_whole_head_not_per_byte() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client_thread = thread::spawn(move || {
            let mut client = TcpStream::connect(addr).unwrap();
            for _ in 0..8 {
                if client.write_all(b"G").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(60));
            }
        });
        let (mut server, _) = listener.accept().unwrap();
        let started = Instant::now();
        let res = read_request_head_within(&mut server, "0123456789abcdef0123456789abcdef", Duration::from_millis(200));
        let elapsed = started.elapsed();
        drop(server);
        client_thread.join().unwrap();
        assert!(matches!(res, HeadResult::Timeout));
        assert!(elapsed < Duration::from_millis(450), "head read took {elapsed:?}");
    }
}
