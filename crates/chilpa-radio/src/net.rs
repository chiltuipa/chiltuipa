//! Checked HTTP transport for internet radio: resolves once per hop, blocks
//! private/loopback/service addresses, pins the validated socket addresses,
//! caps bounded reads, and allows aborting stalled streams.

use crate::{
    bare_host, check_station_url, classify_error, ip_blocked, is_loopback_http, name_blocked,
    parse_ip, refused_service, status_error, user_agent, RadioError, Result, MAX_HOPS,
    PROBE_TIMEOUT,
};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, LazyBuffers, NextTimeout, RustlsConnector, Transport,
};
use ureq::Body;
use url::Url;

pub(crate) struct OpenResponse {
    pub(crate) final_url: String,
    pub(crate) status: u16,
    pub(crate) headers: BTreeMap<String, String>,
    pub(crate) body: Body,
}

pub(crate) struct RequestOptions<'a> {
    pub(crate) accept: &'a str,
    pub(crate) icy_metadata: bool,
    pub(crate) body_read_timeout: Option<Duration>,
    pub(crate) stop: Option<&'a Arc<AtomicBool>>,
    pub(crate) active_socket: Option<&'a Arc<Mutex<Option<TcpStream>>>>,
}

pub(crate) fn system_lookup(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok((host, port).to_socket_addrs()?.collect())
}

/// Resolves `origin` once and returns `(origin_is_private, addrs)`.
pub(crate) fn resolve_origin_once_with<F>(origin: &str, lookup: F) -> Result<(bool, Vec<SocketAddr>)>
where
    F: FnOnce(&str, u16) -> io::Result<Vec<SocketAddr>>,
{
    let checked = check_station_url(origin)?;
    let parsed = Url::parse(&checked).map_err(|_| RadioError::BadUrl)?;
    let host = parsed.host_str().ok_or(RadioError::BadUrl)?;
    let bare = bare_host(host);
    if refused_service(&bare) {
        return Err(RadioError::Refused);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    if let Some(ip) = parse_ip(&bare) {
        return Ok((ip_blocked(ip), vec![SocketAddr::new(ip, port)]));
    }
    let addrs = lookup(&bare, port).map_err(|_| RadioError::NoNetwork)?;
    if addrs.is_empty() {
        return Err(RadioError::NoNetwork);
    }
    // Private only when every address is: a name with both kinds is treated as public, and its
    // private address is then refused.
    let is_private = name_blocked(&bare) || addrs.iter().all(|a| ip_blocked(a.ip()));
    Ok((is_private, addrs))
}

/// Resolves `url` once, rejecting any blocked name or private address when `!allow_private`.
pub(crate) fn resolve_hop_once_with<F>(
    url: &str,
    allow_private: bool,
    lookup: F,
) -> Result<Vec<SocketAddr>>
where
    F: FnOnce(&str, u16) -> io::Result<Vec<SocketAddr>>,
{
    let checked = check_station_url(url)?;
    let parsed = Url::parse(&checked).map_err(|_| RadioError::BadUrl)?;
    let host = parsed.host_str().ok_or(RadioError::BadUrl)?;
    let bare = bare_host(host);
    if refused_service(&bare) {
        return Err(RadioError::Refused);
    }
    if !allow_private && name_blocked(&bare) {
        return Err(RadioError::Refused);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    if let Some(ip) = parse_ip(&bare) {
        if !allow_private && ip_blocked(ip) {
            return Err(RadioError::Refused);
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let addrs = lookup(&bare, port).map_err(|_| RadioError::NoNetwork)?;
    if addrs.is_empty() {
        return Err(RadioError::NoNetwork);
    }
    if !allow_private && addrs.iter().any(|a| ip_blocked(a.ip())) {
        return Err(RadioError::Refused);
    }
    Ok(addrs)
}

#[derive(Debug)]
struct PinnedResolver {
    addrs: Vec<SocketAddr>,
}

impl Resolver for PinnedResolver {
    fn resolve(
        &self,
        _uri: &Uri,
        _config: &Config,
        _timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for addr in self.addrs.iter().copied().take(16) {
            out.push(addr);
        }
        if out.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(out)
        }
    }
}

#[derive(Debug)]
struct StreamTcpConnector {
    stop: Option<Arc<AtomicBool>>,
    active_socket: Option<Arc<Mutex<Option<TcpStream>>>>,
    body_read_timeout: Option<Duration>,
}

impl Connector<()> for StreamTcpConnector {
    type Out = StreamTcpTransport;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> std::result::Result<Option<Self::Out>, ureq::Error> {
        let _ = chained;
        if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
            return Err(ureq::Error::Timeout(ureq::Timeout::Connect));
        }
        let mut last_err: Option<ureq::Error> = None;
        let total = details.addrs.len().max(1);
        let budget = details.timeout.not_zero().map(|t| *t);
        for (idx, addr) in details.addrs.iter().enumerate() {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                return Err(ureq::Error::Timeout(ureq::Timeout::Connect));
            }
            let per_addr = budget.map(|t| {
                let left = (total - idx) as u32;
                (t / left).max(Duration::from_millis(50))
            });
            let connected = match per_addr {
                Some(wait) => TcpStream::connect_timeout(addr, wait),
                None => TcpStream::connect(addr),
            };
            match connected {
                Ok(stream) => {
                    if details.config.no_delay() {
                        let _ = stream.set_nodelay(true);
                    }
                    if let Some(slot) = &self.active_socket {
                        if let Ok(mut guard) = slot.lock() {
                            *guard = stream.try_clone().ok();
                        }
                    }
                    let buffers = LazyBuffers::new(
                        details.config.input_buffer_size(),
                        details.config.output_buffer_size(),
                    );
                    return Ok(Some(StreamTcpTransport {
                        stream,
                        buffers,
                        body_read_timeout: self.body_read_timeout,
                        timeout_read: None,
                        timeout_write: None,
                    }));
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => {
                    last_err = Some(ureq::Error::Timeout(ureq::Timeout::Connect));
                }
                Err(e) => {
                    last_err = Some(ureq::Error::Io(e));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| {
            ureq::Error::Io(io::Error::new(io::ErrorKind::ConnectionRefused, "connection refused"))
        }))
    }
}

struct StreamTcpTransport {
    stream: TcpStream,
    buffers: LazyBuffers,
    body_read_timeout: Option<Duration>,
    timeout_read: Option<Duration>,
    timeout_write: Option<Duration>,
}

impl std::fmt::Debug for StreamTcpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamTcpTransport").field("addr", &self.stream.peer_addr().ok()).finish()
    }
}

impl StreamTcpTransport {
    fn set_read(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout != self.timeout_read {
            self.stream.set_read_timeout(timeout)?;
            self.timeout_read = timeout;
        }
        Ok(())
    }

    fn set_write(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout != self.timeout_write {
            self.stream.set_write_timeout(timeout)?;
            self.timeout_write = timeout;
        }
        Ok(())
    }
}

impl Transport for StreamTcpTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> std::result::Result<(), ureq::Error> {
        self.set_write(timeout.not_zero().map(|t| *t))?;
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output).map_err(|e| {
            if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
                ureq::Error::Timeout(timeout.reason)
            } else {
                ureq::Error::Io(e)
            }
        })
    }

    fn await_input(&mut self, timeout: NextTimeout) -> std::result::Result<bool, ureq::Error> {
        let desired = if timeout.reason == ureq::Timeout::RecvBody {
            match (timeout.not_zero().map(|t| *t), self.body_read_timeout) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        } else {
            timeout.not_zero().map(|t| *t)
        };
        self.set_read(desired)?;
        let input = self.buffers.input_append_buf();
        match self.stream.read(input) {
            Ok(n) => {
                self.buffers.input_appended(n);
                Ok(n > 0)
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                if timeout.reason == ureq::Timeout::RecvBody && self.body_read_timeout.is_some() {
                    Err(ureq::Error::Io(io::Error::new(io::ErrorKind::TimedOut, "stream read timed out")))
                } else {
                    Err(ureq::Error::Timeout(timeout.reason))
                }
            }
            Err(e) => Err(ureq::Error::Io(e)),
        }
    }

    fn is_open(&mut self) -> bool {
        if self.stream.set_nonblocking(true).is_err() {
            return false;
        }
        let mut buf = [0u8; 1];
        let open = matches!(self.stream.read(&mut buf), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
        let _ = self.stream.set_nonblocking(false);
        open
    }
}

/// Walks redirects one hop at a time, resolving each hop once and pinning the
/// validated addresses, returning an unread response body.
pub(crate) fn follow_redirects(
    origin: &str,
    url: &str,
    allow_private_override: Option<bool>,
    opts: &RequestOptions<'_>,
) -> Result<OpenResponse> {
    follow_redirects_with(origin, url, allow_private_override, opts, system_lookup)
}

pub(crate) fn follow_redirects_with<F>(
    origin: &str,
    url: &str,
    allow_private_override: Option<bool>,
    opts: &RequestOptions<'_>,
    mut lookup: F,
) -> Result<OpenResponse>
where
    F: FnMut(&str, u16) -> io::Result<Vec<SocketAddr>>,
{
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let mut current = check_station_url(url)?;
    let (allow_private, mut first_addrs) = match allow_private_override {
        Some(allow) => (allow, None),
        None if current == check_station_url(origin)? => {
            let (is_priv, addrs) = resolve_origin_once_with(origin, &mut lookup)?;
            (is_priv, Some(addrs))
        }
        None => {
            let is_priv = match resolve_origin_once_with(origin, &mut lookup) {
                Ok((is_priv, _)) => is_priv,
                Err(RadioError::NoNetwork) => crate::is_local_or_private_host(origin),
                Err(err) => return Err(err),
            };
            (is_priv, None)
        }
    };

    for _ in 0..=MAX_HOPS {
        if opts.stop.is_some_and(|s| s.load(Ordering::Acquire)) {
            return Err(RadioError::Timeout);
        }
        if chilpa_stream::network::current().offline {
            return Err(RadioError::Offline);
        }
        let addrs = match first_addrs.take() {
            Some(addrs) => addrs,
            None => resolve_hop_once_with(&current, allow_private, &mut lookup)?,
        };
        let reply = open_once_pinned(&current, addrs, opts)?;
        if !(300..400).contains(&reply.status) {
            return Ok(reply);
        }
        let Some(location) = reply.headers.get("location").cloned() else {
            return Err(RadioError::NotStation);
        };
        drop(reply);
        let next = Url::parse(&current)
            .ok()
            .and_then(|base| base.join(&location).ok())
            .map(|u| u.to_string())
            .ok_or(RadioError::BadUrl)?;
        if current.starts_with("https://") && next.starts_with("http://") && !is_loopback_http(&next) {
            return Err(RadioError::BadScheme);
        }
        current = check_station_url(&next)?;
    }
    Err(RadioError::NotStation)
}

fn open_once_pinned(url: &str, addrs: Vec<SocketAddr>, opts: &RequestOptions<'_>) -> Result<OpenResponse> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(RadioError::BadScheme);
    }
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let config = Config::builder()
        .timeout_connect(Some(PROBE_TIMEOUT))
        .timeout_recv_response(Some(PROBE_TIMEOUT))
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .tls_config(tls)
        .build();
    let connector = ().chain(StreamTcpConnector {
        stop: opts.stop.cloned(),
        active_socket: opts.active_socket.cloned(),
        body_read_timeout: opts.body_read_timeout,
    }).chain(RustlsConnector::default());
    let agent = ureq::Agent::with_parts(config, connector, PinnedResolver { addrs });
    let mut req = agent
        .get(url)
        .header("User-Agent", &user_agent())
        .header("Accept", opts.accept);
    if opts.icy_metadata {
        req = req.header("Icy-MetaData", "1");
    }
    let reply = req.call().map_err(|e| classify_error(&e.to_string()))?;
    let status = reply.status().as_u16();
    let headers: BTreeMap<String, String> = reply
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_string())))
        .collect();
    let body = reply.into_body();
    Ok(OpenResponse { final_url: url.to_string(), status, headers, body })
}

/// Reads up to `max_bytes` decompressed bytes from `body` within `timeout`,
/// refusing replies that exceed `max_bytes`.
pub(crate) fn read_bounded_body(
    body: Body,
    max_bytes: usize,
    timeout: Duration,
    too_large: RadioError,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut reader = body.into_reader().take((max_bytes + 1) as u64);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        if Instant::now() >= deadline {
            return Err(RadioError::Timeout);
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > max_bytes {
                    return Err(too_large);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                return Err(RadioError::Timeout);
            }
            Err(_) => return Err(RadioError::NoNetwork),
        }
    }
    Ok(out)
}

/// Follows redirects of `url` and validates a 2xx response without reading the body.
pub(crate) fn check_final_url(origin: &str, url: &str) -> Result<String> {
    let opts = RequestOptions {
        accept: "*/*",
        icy_metadata: false,
        body_read_timeout: Some(PROBE_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let reply = follow_redirects(origin, url, None, &opts)?;
    if (200..300).contains(&reply.status) {
        Ok(reply.final_url)
    } else {
        Err(status_error(reply.status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_public_and_a_private_address_is_not_a_private_station() {
        let answer = |ips: &'static [[u8; 4]]| move |_: &str, port: u16| Ok(ips.iter().map(|ip| SocketAddr::from((*ip, port))).collect());
        let url = "http://rebind.example/live";
        let (private, _) = resolve_origin_once_with(url, answer(&[[93, 184, 216, 34], [127, 0, 0, 1]])).unwrap();
        assert!(!private);
        let (private, _) = resolve_origin_once_with(url, answer(&[[192, 168, 1, 5]])).unwrap();
        assert!(private);
        assert_eq!(resolve_hop_once_with(url, false, answer(&[[93, 184, 216, 34], [127, 0, 0, 1]])), Err(RadioError::Refused));
    }
}
