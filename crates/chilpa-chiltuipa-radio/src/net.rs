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

#[derive(Clone, Default)]
pub struct ResolveCancel {
    stop: Arc<AtomicBool>,
    active_socket: Arc<Mutex<Option<TcpStream>>>,
}

impl ResolveCancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.active_socket.lock() {
            if let Some(stream) = guard.take() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    pub(crate) fn stop_flag(&self) -> &Arc<AtomicBool> {
        &self.stop
    }

    pub(crate) fn active_socket(&self) -> &Arc<Mutex<Option<TcpStream>>> {
        &self.active_socket
    }
}

pub(crate) struct OpenResponse {
    pub(crate) final_url: String,
    pub(crate) status: u16,
    pub(crate) headers: BTreeMap<String, String>,
    pub(crate) body: Body,
    /// Every hop up to this answer was inside the listener's own network.
    pub(crate) private: bool,
}

pub(crate) struct RequestOptions<'a> {
    pub(crate) accept: &'a str,
    pub(crate) icy_metadata: bool,
    pub(crate) body_read_timeout: Option<Duration>,
    pub(crate) stop: Option<&'a Arc<AtomicBool>>,
    pub(crate) active_socket: Option<&'a Arc<Mutex<Option<TcpStream>>>>,
}

pub(crate) fn system_lookup(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    #[cfg(test)]
    crate::note_dns_lookup();
    Ok((host, port).to_socket_addrs()?.collect())
}

/// Looks `url` up once and gives `(private, addrs)`: whether the addresses to connect to are inside the listener's
/// own network, and the addresses. A name with both kinds is refused: neither side can be trusted with the other.
/// With `inside` false (a public station) a private address or name is refused.
pub(crate) fn resolve_hop_once_with<F>(url: &str, inside: bool, lookup: F) -> Result<(bool, Vec<SocketAddr>)>
where
    F: FnOnce(&str, u16) -> io::Result<Vec<SocketAddr>>,
{
    let checked = check_station_url(url)?;
    let parsed = Url::parse(&checked).map_err(|_| RadioError::BadUrl)?;
    let bare = bare_host(parsed.host_str().ok_or(RadioError::BadUrl)?);
    if refused_service(&bare) || !inside && name_blocked(&bare) {
        return Err(RadioError::Refused);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = match parse_ip(&bare) {
        Some(ip) => vec![SocketAddr::new(ip, port)],
        None => lookup(&bare, port).map_err(|_| RadioError::NoNetwork)?,
    };
    if addrs.is_empty() {
        return Err(RadioError::NoNetwork);
    }
    let blocked = addrs.iter().filter(|a| ip_blocked(a.ip())).count();
    // A `.local` name is the listener's own, also when the machine has a public IPv6 address beside its private one.
    let private = blocked == addrs.len() || blocked > 0 && name_blocked(&bare);
    if blocked > 0 && !private {
        return Err(RadioError::MixedAddress);
    }
    if private && !inside {
        return Err(RadioError::Refused);
    }
    Ok((private, addrs))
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
                            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                                let _ = stream.shutdown(std::net::Shutdown::Both);
                                return Err(ureq::Error::Timeout(ureq::Timeout::Connect));
                            }
                            *guard = stream.try_clone().ok();
                        }
                    } else if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        return Err(ureq::Error::Timeout(ureq::Timeout::Connect));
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
        let in_body_read = timeout.reason == ureq::Timeout::RecvBody
            || (timeout.reason == ureq::Timeout::Global && timeout.not_zero().is_none());
        let desired = if in_body_read {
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
                if in_body_read && self.body_read_timeout.is_some() {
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
///
/// Whether a hop may be private is decided on the addresses it connects to, and only ever from private to
/// public: after one public hop no later one may be private. `public` true allows none at all; it is set when the
/// first hop is public, also when a later one fails, so that the caller can hold on to it.
pub(crate) fn follow_redirects(url: &str, public: &mut bool, opts: &RequestOptions<'_>) -> Result<OpenResponse> {
    follow_redirects_with(url, public, opts, system_lookup, open_once_pinned)
}

pub(crate) fn follow_redirects_with<F, O>(
    url: &str,
    public: &mut bool,
    opts: &RequestOptions<'_>,
    mut lookup: F,
    mut open: O,
) -> Result<OpenResponse>
where
    F: FnMut(&str, u16) -> io::Result<Vec<SocketAddr>>,
    O: FnMut(&str, Vec<SocketAddr>, &RequestOptions<'_>) -> Result<OpenResponse>,
{
    let mut current = check_station_url(url)?;
    let mut inside = !*public;
    for hop in 0..=MAX_HOPS {
        if opts.stop.is_some_and(|s| s.load(Ordering::Acquire)) {
            return Err(RadioError::Timeout);
        }
        if chilpa_stream::network::current().offline {
            return Err(RadioError::Offline);
        }
        let (private, addrs) = resolve_hop_once_with(&current, inside, &mut lookup)?;
        inside &= private;
        if hop == 0 {
            *public |= !private;
        }
        let reply = open(&current, addrs, opts)?;
        if !(300..400).contains(&reply.status) {
            return Ok(OpenResponse { private: inside, ..reply });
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

pub(crate) fn open_once_pinned(url: &str, addrs: Vec<SocketAddr>, opts: &RequestOptions<'_>) -> Result<OpenResponse> {
    open_once_pinned_with(url, addrs, opts, None, PROBE_TIMEOUT)
}

pub(crate) fn open_once_pinned_with(
    url: &str,
    addrs: Vec<SocketAddr>,
    opts: &RequestOptions<'_>,
    custom_agent: Option<&str>,
    timeout: Duration,
) -> Result<OpenResponse> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(RadioError::BadScheme);
    }
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let config = Config::builder()
        .timeout_connect(Some(timeout))
        .timeout_recv_response(Some(timeout))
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
    let ua = custom_agent.map(str::to_owned).unwrap_or_else(user_agent);
    let mut req = agent
        .get(url)
        .header("User-Agent", &ua)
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
    Ok(OpenResponse { final_url: url.to_string(), status, headers, body, private: false })
}

/// Reads up to `max_bytes` decompressed bytes from `body` within `timeout`,
/// refusing replies that exceed `max_bytes`.
pub(crate) fn read_bounded_body(
    body: Body,
    max_bytes: usize,
    timeout: Duration,
    too_large: RadioError,
) -> Result<Vec<u8>> {
    read_bounded_body_stop(body, max_bytes, timeout, None, too_large)
}

/// Reads up to `max_bytes` decompressed bytes from `body` within `timeout`,
/// stopping promptly when `stop` becomes true.
pub(crate) fn read_bounded_body_stop(
    body: Body,
    max_bytes: usize,
    timeout: Duration,
    stop: Option<&Arc<AtomicBool>>,
    too_large: RadioError,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut reader = body.into_reader().take((max_bytes + 1) as u64);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        if stop.is_some_and(|s| s.load(Ordering::Acquire)) || Instant::now() >= deadline {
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
                if stop.is_some_and(|s| s.load(Ordering::Acquire)) || Instant::now() >= deadline {
                    return Err(RadioError::Timeout);
                }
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
    let mut public = origin != url && !resolve_hop_once_with(origin, true, system_lookup).is_ok_and(|(private, _)| private);
    let reply = follow_redirects(url, &mut public, &opts)?;
    if (200..300).contains(&reply.status) {
        Ok(reply.final_url)
    } else {
        Err(status_error(reply.status))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const OUTSIDE: [u8; 4] = [93, 184, 216, 34];
    const HOME: [u8; 4] = [192, 168, 1, 5];

    #[test]
    fn a_name_with_a_public_and_a_private_address_is_refused_and_says_why() {
        let answer = |ips: &'static [[u8; 4]]| move |_: &str, port: u16| Ok(ips.iter().map(|ip| SocketAddr::from((*ip, port))).collect());
        let url = "http://rebind.example/live";
        for inside in [true, false] {
            assert_eq!(resolve_hop_once_with(url, inside, answer(&[OUTSIDE, [127, 0, 0, 1]])), Err(RadioError::MixedAddress));
        }
        assert!(resolve_hop_once_with(url, true, answer(&[HOME])).unwrap().0);
        assert_eq!(resolve_hop_once_with(url, false, answer(&[HOME])), Err(RadioError::Refused));
        // The listener's own machine often has a public IPv6 address too.
        assert!(resolve_hop_once_with("http://nas.local/live", true, answer(&[HOME, OUTSIDE])).unwrap().0);
        assert!(!resolve_hop_once_with("http://nas.local/live", true, answer(&[OUTSIDE])).unwrap().0);
        let said = RadioError::MixedAddress.to_string();
        assert!(said.contains("own network") && said != RadioError::Refused.to_string(), "{said}");
    }

    /// A reply that never was on a network: `location` makes it a redirect.
    pub(crate) fn made_up(url: &str, location: Option<&str>, kind: &str, body: &str) -> OpenResponse {
        let mut headers = BTreeMap::from([("content-type".to_string(), kind.to_string())]);
        headers.extend(location.map(|l| ("location".to_string(), l.to_string())));
        let status = if location.is_some() { 302 } else { 200 };
        OpenResponse { final_url: url.into(), status, headers, body: Body::builder().data(body), private: false }
    }

    /// Follows `url` where each lookup gives the next of `answers` and each request the next of `replies`; also
    /// gives the addresses that were asked.
    pub(crate) fn walk(url: &str, public: &mut bool, answers: &mut Vec<[u8; 4]>, replies: &[(&str, Option<&str>)]) -> (Result<OpenResponse>, Vec<String>) {
        let opts = RequestOptions { accept: "*/*", icy_metadata: false, body_read_timeout: None, stop: None, active_socket: None };
        let mut asked = Vec::new();
        let result = follow_redirects_with(url, public, &opts, |_, port| Ok(vec![SocketAddr::from((answers.remove(0), port))]), |at, _, _| {
            asked.push(at.to_string());
            let (_, location) = replies.iter().find(|(from, _)| *from == at).unwrap_or_else(|| panic!("asked {at}"));
            Ok(made_up(at, *location, "audio/mpeg", ""))
        });
        (result, asked)
    }

    #[test]
    fn a_name_that_was_private_and_is_public_now_cannot_open_a_private_hop() {
        let url = "http://rebind.example/live";
        for inner in ["http://127.0.0.1:9/secret", "http://192.168.1.1/admin", "http://other.example/x"] {
            // The first look finds it at home, the next one outside, and that server points inside.
            let mut public = false;
            let (first, _) = walk(url, &mut public, &mut vec![HOME], &[(url, None)]);
            assert!(first.unwrap().private && !public);
            let (second, asked) = walk(url, &mut public, &mut vec![OUTSIDE, HOME], &[(url, Some(inner))]);
            assert_eq!(second.err(), Some(RadioError::Refused), "{inner}");
            assert_eq!(asked, [url], "{inner} was asked");
            assert!(public, "it is known as public from now on");
            // Known as public, its own private answer is refused as well.
            let (third, asked) = walk(url, &mut public, &mut vec![HOME], &[(url, None)]);
            assert_eq!((third.err(), asked.len()), (Some(RadioError::Refused), 0));
        }
    }

    #[test]
    fn a_station_at_home_may_redirect_inside_and_out_but_not_back_in() {
        let (home, inner, outer) = ("http://nas.example/live", "http://192.168.1.9/a", "http://cdn.example/b");
        let (reply, _) = walk(home, &mut false, &mut vec![HOME], &[(home, Some(inner)), (inner, None)]);
        assert!(reply.unwrap().private);
        let mut public = false;
        let (reply, _) = walk(home, &mut public, &mut vec![HOME, OUTSIDE], &[(home, Some(outer)), (outer, None)]);
        assert!(!reply.unwrap().private && !public, "the stream is public, the station is not");
        let (reply, asked) = walk(home, &mut false, &mut vec![HOME, OUTSIDE], &[(home, Some(outer)), (outer, Some(inner))]);
        assert_eq!(reply.err(), Some(RadioError::Refused));
        assert_eq!(asked, [home, outer]);
    }

    #[test]
    fn endless_redirects_stop_at_max_hops() {
        let (a, b) = ("https://a.example/live", "https://b.example/live");
        let mut answers = vec![OUTSIDE; MAX_HOPS + 2];
        let (reply, asked) = walk(a, &mut true, &mut answers, &[(a, Some(b)), (b, Some(a))]);
        assert_eq!(reply.err(), Some(RadioError::NotStation));
        assert_eq!(asked.len(), MAX_HOPS + 1);
    }

    #[test]
    fn stop_set_during_connect_aborts_and_leaves_no_live_socket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = ResolveCancel::new();
        cancel.cancel();
        let opts = RequestOptions {
            accept: "*/*",
            icy_metadata: false,
            body_read_timeout: Some(Duration::from_millis(100)),
            stop: Some(cancel.stop_flag()),
            active_socket: Some(cancel.active_socket()),
        };
        let err = open_once_pinned(&format!("http://127.0.0.1:{}/live", addr.port()), vec![addr], &opts)
            .err()
            .unwrap();
        assert_eq!(err, RadioError::Timeout);
        assert!(cancel.active_socket().lock().unwrap().is_none());
    }
}
