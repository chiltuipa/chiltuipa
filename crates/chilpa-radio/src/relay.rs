//! Loopback relay for a public radio stream.
//!
//! The shielded player follows HTTP redirects and does not apply the
//! private-host rule. Playback of a public address therefore opens this
//! relay on `127.0.0.1`; the relay walks every hop itself and copies the
//! final audio reply, including ICY headers.

use crate::net::{follow_redirects, RequestOptions};
use crate::{
    check_station_url, hop_allowed, is_local_or_private_host, status_error, RadioError, Result,
};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const STREAM_READ_POLL: Duration = Duration::from_millis(500);
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// True when playback of `url` must go through [`PlayRelay`].
pub fn needs_play_relay(url: &str) -> bool {
    !is_local_or_private_host(url)
}

/// A loopback listener that fetches one public stream with hop checks.
pub struct PlayRelay {
    local_url: String,
    stop: Arc<AtomicBool>,
    active_client: Arc<Mutex<Option<TcpStream>>>,
    active_upstream: Arc<Mutex<Option<TcpStream>>>,
    _thread: JoinHandle<()>,
}

impl PlayRelay {
    /// Starts a relay for `upstream`, checking hops against `origin`.
    pub fn start(origin: &str, upstream: &str) -> Result<PlayRelay> {
        let origin = check_station_url(origin)?;
        let upstream = check_station_url(upstream)?;
        if !hop_allowed(&origin, &upstream) {
            return Err(RadioError::Refused);
        }
        if !needs_play_relay(&upstream) {
            return Err(RadioError::Refused);
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| RadioError::NoNetwork)?;
        listener.set_nonblocking(true).map_err(|_| RadioError::NoNetwork)?;
        let addr = listener.local_addr().map_err(|_| RadioError::NoNetwork)?;
        let token = relay_token();
        let local_url = format!("http://127.0.0.1:{}/{token}", addr.port());
        let stop = Arc::new(AtomicBool::new(false));
        let active_client = Arc::new(Mutex::new(None));
        let active_upstream = Arc::new(Mutex::new(None));
        let thread_stop = stop.clone();
        let thread_client = active_client.clone();
        let thread_upstream = active_upstream.clone();
        let thread = thread::Builder::new()
            .name("chilpa-radio-relay".into())
            .spawn(move || serve(listener, origin, upstream, token, thread_stop, thread_client, thread_upstream))
            .map_err(|_| RadioError::NoNetwork)?;
        Ok(PlayRelay {
            local_url,
            stop,
            active_client,
            active_upstream,
            _thread: thread,
        })
    }

    /// Address the player should open.
    pub fn local_url(&self) -> &str {
        &self.local_url
    }
}

impl Drop for PlayRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        shutdown_slot(&self.active_client);
        shutdown_slot(&self.active_upstream);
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

fn relay_token() -> String {
    let mut bytes = [0u8; 8];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let _ = file.read_exact(&mut bytes);
    } else {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1);
        bytes = nanos.to_le_bytes()[..8].try_into().unwrap_or([1; 8]);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn serve(
    listener: TcpListener,
    origin: String,
    upstream: String,
    token: String,
    stop: Arc<AtomicBool>,
    active_client: Arc<Mutex<Option<TcpStream>>>,
    active_upstream: Arc<Mutex<Option<TcpStream>>>,
) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                if let Ok(mut guard) = active_client.lock() {
                    *guard = stream.try_clone().ok();
                }
                let _ = handle_client(stream, &origin, &upstream, &token, &stop, &active_upstream);
                clear_slot(&active_client);
                clear_slot(&active_upstream);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

enum HeadResult {
    Valid,
    Forbidden,
    BadRequest,
    Timeout,
}

fn handle_client(
    mut client: TcpStream,
    origin: &str,
    upstream: &str,
    token: &str,
    stop: &Arc<AtomicBool>,
    active_upstream: &Arc<Mutex<Option<TcpStream>>>,
) -> Result<()> {
    let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(30)));
    match read_request_head(&mut client, token) {
        HeadResult::Valid => {}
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
    }
    match open_checked_stream(origin, upstream, stop, active_upstream) {
        Ok((headers, mut body)) => {
            write_stream_head(&mut client, &headers)?;
            let mut buf = [0u8; 16 * 1024];
            let mut last_data = Instant::now();
            while !stop.load(Ordering::Acquire) {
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
                        if stop.load(Ordering::Acquire) || last_data.elapsed() >= STREAM_IDLE_TIMEOUT {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = client.flush();
            let _ = client.shutdown(Shutdown::Both);
            Ok(())
        }
        Err(err) => {
            let text = err.to_string();
            let reply = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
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

fn read_request_head(client: &mut TcpStream, token: &str) -> HeadResult {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while buf.len() < 8192 {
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
                        return HeadResult::Valid;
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
            if !value.bytes().any(|b| b == b'\r' || b == b'\n') {
                head.push_str(name);
                head.push_str(": ");
                head.push_str(value);
                head.push_str("\r\n");
            }
        }
    }
    head.push_str("Connection: close\r\n\r\n");
    client.write_all(head.as_bytes()).map_err(|_| RadioError::NoNetwork)
}

struct OpenStream {
    headers: std::collections::BTreeMap<String, String>,
    body: Box<dyn Read + Send>,
}

fn open_checked_stream(
    origin: &str,
    url: &str,
    stop: &Arc<AtomicBool>,
    active_upstream: &Arc<Mutex<Option<TcpStream>>>,
) -> Result<(std::collections::BTreeMap<String, String>, Box<dyn Read + Send>)> {
    let opened = follow_stream(origin, url, Some(stop), Some(active_upstream))?;
    Ok((opened.headers, opened.body))
}

fn follow_stream(
    origin: &str,
    url: &str,
    stop: Option<&Arc<AtomicBool>>,
    active_upstream: Option<&Arc<Mutex<Option<TcpStream>>>>,
) -> Result<OpenStream> {
    let opts = RequestOptions {
        accept: "*/*",
        icy_metadata: true,
        body_read_timeout: Some(STREAM_READ_POLL),
        stop,
        active_socket: active_upstream,
    };
    let reply = follow_redirects(origin, url, None, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    Ok(OpenStream {
        headers: reply.headers,
        body: Box::new(reply.body.into_reader()),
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
    fn a_public_origin_cannot_open_a_loopback_stream_through_the_relay() {
        match PlayRelay::start("https://radio.example/list.m3u", "http://127.0.0.1:9/secret") {
            Err(err) => assert_eq!(err, RadioError::Refused),
            Ok(_) => panic!("public origin must not open a loopback stream"),
        }
        assert!(needs_play_relay("https://stream.example/live.mp3"));
        assert!(!needs_play_relay("http://127.0.0.1:8000/live.mp3"));
    }

    #[test]
    fn the_relay_refuses_a_public_hop_that_points_at_loopback() {
        match follow_stream("https://radio.example/live", "http://[::ffff:127.0.0.1]/secret", None, None) {
            Err(err) => assert_eq!(err, RadioError::Refused),
            Ok(_) => panic!("mapped loopback must be refused"),
        }
        match follow_stream("https://radio.example/live", "http://127.0.0.1./secret", None, None) {
            Err(err) => assert_eq!(err, RadioError::Refused),
            Ok(_) => panic!("trailing-dot loopback must be refused"),
        }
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
        let opened = match follow_stream(&url, &url, None, None) {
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
        let stop = Arc::new(AtomicBool::new(false));
        let active_client = Arc::new(Mutex::new(None));
        let active_upstream = Arc::new(Mutex::new(None));
        let thread = thread::Builder::new()
            .spawn({
                let stop = stop.clone();
                let active_client = active_client.clone();
                let active_upstream = active_upstream.clone();
                let origin = upstream_url.clone();
                let upstream = upstream_url.clone();
                let token = token.clone();
                move || serve(relay_listener, origin, upstream, token, stop, active_client, active_upstream)
            })
            .unwrap();
        let relay = PlayRelay {
            local_url: format!("http://127.0.0.1:{}/{token}", relay_addr.port()),
            stop,
            active_client,
            active_upstream,
            _thread: thread,
        };

        let mut bad_client = TcpStream::connect(relay_addr).unwrap();
        bad_client.write_all(b"GET /wrong-token HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut bad_resp = String::new();
        bad_client.read_to_string(&mut bad_resp).unwrap();
        assert!(bad_resp.starts_with("HTTP/1.1 403 Forbidden"), "{bad_resp}");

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
        assert!(head_str.starts_with("HTTP/1.1 200 OK"), "{head_str}");
        assert!(head_str.contains("icy-name: Stall FM"), "{head_str}");
        let mut body_prefix = [0u8; 3];
        good_client.read_exact(&mut body_prefix).unwrap();
        assert_eq!(&body_prefix, b"ID3");

        let _held = rx_hold.recv_timeout(Duration::from_secs(2)).unwrap();
        let t0 = Instant::now();
        drop(relay);
        assert!(t0.elapsed() < Duration::from_millis(250), "drop blocked for {:?}", t0.elapsed());
        upstream_thread.join().unwrap();
    }
}
