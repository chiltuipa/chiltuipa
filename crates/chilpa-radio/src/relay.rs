//! Loopback relay for a public radio stream.
//!
//! The shielded player follows HTTP redirects and does not apply the
//! private-host rule. Playback of a public address therefore opens this
//! relay on `127.0.0.1`; the relay walks every hop itself and copies the
//! final audio reply, including ICY headers.

use crate::{
    check_station_url, classify_error, hop_allowed, is_local_or_private_host, is_loopback_http,
    user_agent, RadioError, Result, MAX_HOPS, PROBE_TIMEOUT,
};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use url::Url;

/// True when playback of `url` must go through [`PlayRelay`].
pub fn needs_play_relay(url: &str) -> bool {
    !is_local_or_private_host(url)
}

/// A loopback listener that fetches one public stream with hop checks.
pub struct PlayRelay {
    local_url: String,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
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
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("chilpa-radio-relay".into())
            .spawn(move || serve(listener, origin, upstream, thread_stop))
            .map_err(|_| RadioError::NoNetwork)?;
        Ok(PlayRelay { local_url, addr, stop, thread: Some(thread) })
    }

    /// Address the player should open.
    pub fn local_url(&self) -> &str {
        &self.local_url
    }
}

impl Drop for PlayRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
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

fn serve(listener: TcpListener, origin: String, upstream: String, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = handle_client(stream, &origin, &upstream, &stop);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

fn handle_client(mut client: TcpStream, origin: &str, upstream: &str, stop: &AtomicBool) -> Result<()> {
    let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(30)));
    read_request_head(&mut client)?;
    match open_checked_stream(origin, upstream) {
        Ok((headers, mut body)) => {
            write_stream_head(&mut client, &headers)?;
            let mut buf = [0u8; 16 * 1024];
            while !stop.load(Ordering::Acquire) {
                match body.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if client.write_all(&buf[..n]).is_err() {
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
            let reply = format!("HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            let _ = client.write_all(reply.as_bytes());
            Err(err)
        }
    }
}

fn read_request_head(client: &mut TcpStream) -> Result<()> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while buf.len() < 8192 {
        match client.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    return Ok(());
                }
            }
            Err(_) => return Err(RadioError::Timeout),
        }
    }
    Err(RadioError::BadUrl)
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

fn open_checked_stream(origin: &str, url: &str) -> Result<(std::collections::BTreeMap<String, String>, Box<dyn Read + Send>)> {
    let opened = follow_stream(origin, url)?;
    Ok((opened.headers, opened.body))
}

fn follow_stream(origin: &str, url: &str) -> Result<OpenStream> {
    let mut current = check_station_url(url)?;
    if !hop_allowed(origin, &current) {
        return Err(RadioError::Refused);
    }
    for _ in 0..=MAX_HOPS {
        let reply = get_stream_once(&current)?;
        if !(300..400).contains(&reply.status) {
            if !(200..300).contains(&reply.status) {
                return Err(crate::status_error(reply.status));
            }
            let Some(body) = reply.body else { return Err(RadioError::NotStation) };
            return Ok(OpenStream { headers: reply.headers, body });
        }
        let Some(location) = reply.location else { return Err(RadioError::NotStation) };
        let next = Url::parse(&current).ok().and_then(|base| base.join(&location).ok()).map(|u| u.to_string()).ok_or(RadioError::BadUrl)?;
        if current.starts_with("https://") && next.starts_with("http://") && !is_loopback_http(&next) {
            return Err(RadioError::BadScheme);
        }
        if !hop_allowed(origin, &next) {
            return Err(RadioError::Refused);
        }
        current = check_station_url(&next)?;
    }
    Err(RadioError::NotStation)
}

struct StreamOnce {
    status: u16,
    headers: std::collections::BTreeMap<String, String>,
    location: Option<String>,
    body: Option<Box<dyn Read + Send>>,
}

fn get_stream_once(url: &str) -> Result<StreamOnce> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let local = is_loopback_http(url) || url.starts_with("https://");
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(RadioError::BadScheme);
    }
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PROBE_TIMEOUT))
        .timeout_recv_response(Some(PROBE_TIMEOUT))
        .http_status_as_error(false)
        .https_only(!local && url.starts_with("https://"))
        .max_redirects(0)
        .build()
        .new_agent();
    let reply = agent
        .get(url)
        .header("User-Agent", &user_agent())
        .header("Accept", "*/*")
        .header("Icy-MetaData", "1")
        .call()
        .map_err(|e| classify_error(&e.to_string()))?;
    let status = reply.status().as_u16();
    let headers: std::collections::BTreeMap<String, String> = reply
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_string())))
        .collect();
    let location = headers.get("location").cloned();
    if (300..400).contains(&status) {
        let _ = reply.into_body().with_config().limit(1024).read_to_vec();
        return Ok(StreamOnce { status, headers, location, body: None });
    }
    let body: Box<dyn Read + Send> = Box::new(reply.into_body().into_reader());
    Ok(StreamOnce { status, headers, location, body: Some(body) })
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
        match follow_stream("https://radio.example/live", "http://[::ffff:127.0.0.1]/secret") {
            Err(err) => assert_eq!(err, RadioError::Refused),
            Ok(_) => panic!("mapped loopback must be refused"),
        }
        match follow_stream("https://radio.example/live", "http://127.0.0.1./secret") {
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
        let opened = match follow_stream(&url, &url) {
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
}
