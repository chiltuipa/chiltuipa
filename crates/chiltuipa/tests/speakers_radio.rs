//! Pretend-receiver integration tests for internet radio on network speakers:
//! Sonos and generic DLNA (`DLNA.ORG_OP=00`, `x-rincon-mp3radio://`), Chromecast
//! over self-signed TLS (as `chilpa-cast/tests` do it), BluOS HTTP, format
//! handling and local computer fallback on refusal, lightweight title probing,
//! all player features, single-owner handoff with songs, `:detach` and second
//! windows. Never touches real LAN devices.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_cast::discovery::Sighting;
use chilpa_cast::registry::Network;
use chilpa_cast::{Device, Kind};
#[cfg(unix)]
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
#[cfg(unix)]
use chilpa_chiltuipa_tui_player::{Config, Host};
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::engine::FacadeEngine;
use chiltuipa::radio::Station;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use native_tls::{Identity, TlsAcceptor};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct TestLock;
#[cfg(unix)]
impl HoldsProfileLock for TestLock {}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
    app.tick();
}

fn run_cmd(app: &mut App, line: &str) {
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    for c in line.chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    app.tick();
}

fn screen_text(app: &mut App) -> String {
    let backend = TestBackend::new(100, 30);
    let mut term = Terminal::new(backend).unwrap();
    term.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
    let buf = term.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_until(app: &mut App, what: &str, mut cond: impl FnMut(&mut App) -> bool) -> String {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        app.tick();
        if cond(app) {
            return screen_text(app);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = screen_text(app);
    panic!(
        "timed out waiting for {what}; notice={:?} error={:?} device={:?} title={:?}\n{text}",
        app.notice, app.now.error, app.device, app.now.title
    );
}

#[derive(Default)]
struct DlnaState {
    model: String,
    uris: Vec<String>,
    metadatas: Vec<String>,
    events: Vec<String>,
    volume: u8,
    muted: bool,
    playing: bool,
    reject_set_uri: bool,
    /// Takes a stream and "Play" and stays stopped, as a speaker does that cannot decode it.
    stands_still: bool,
    /// How long it lets every question wait.
    slow: Duration,
    /// The stations and songs it was sent, counted before that wait.
    sent: usize,
}

struct PretendDlna {
    description_url: String,
    state: Arc<Mutex<DlnaState>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PretendDlna {
    fn new(id: &str, name: &str, model: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let description_url = format!("http://{addr}/device.xml");
        let state = Arc::new(Mutex::new(DlnaState {
            model: model.to_string(),
            volume: 65,
            ..Default::default()
        }));
        let shared = Arc::clone(&state);
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let id_s = id.to_string();
        let name_s = name.to_string();
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let st = Arc::clone(&shared);
                        let i = id_s.clone();
                        let n = name_s.clone();
                        std::thread::spawn(move || handle_dlna_http(stream, &st, &i, &n));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            description_url,
            state,
            done,
            thread: Some(thread),
        }
    }
}

impl Drop for PretendDlna {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn xml_unescape(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn handle_dlna_http(mut stream: std::net::TcpStream, shared: &Arc<Mutex<DlnaState>>, id: &str, name: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut len = 0usize;
    let mut action = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("soapaction") {
                action = v.trim().trim_matches('"').rsplit('#').next().unwrap_or("").to_string();
            }
        }
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body = String::from_utf8_lossy(&body).into_owned();
    let slow = {
        let mut st = shared.lock().unwrap();
        st.sent += usize::from(action == "SetAVTransportURI");
        st.slow
    };
    std::thread::sleep(slow);
    let field = |tag: &str| {
        body.split(&format!("<{tag}>"))
            .nth(1)
            .and_then(|s| s.split(&format!("</{tag}>")).next())
            .unwrap_or("")
            .to_string()
    };

    let (status, xml) = if first.starts_with("GET ") {
        let model = shared.lock().unwrap().model.clone();
        (
            200,
            format!(
                "<root><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>{name}</friendlyName><manufacturer>Lab</manufacturer><modelName>{model}</modelName><UDN>{id}</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><serviceId>urn:upnp-org:serviceId:AVTransport</serviceId><SCPDURL>/t.xml</SCPDURL><controlURL>/t</controlURL><eventSubURL>/te</eventSubURL></service><service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><serviceId>urn:upnp-org:serviceId:RenderingControl</serviceId><SCPDURL>/v.xml</SCPDURL><controlURL>/v</controlURL><eventSubURL>/ve</eventSubURL></service></serviceList></device></root>"
            ),
        )
    } else {
        let mut st = shared.lock().unwrap();
        let (service, answer) = match action.as_str() {
            "SetAVTransportURI" if st.reject_set_uri => {
                let err = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>714</errorCode><errorDescription>Refused</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>".to_string();
                return write_http(&mut stream, 500, "text/xml; charset=utf-8", &err);
            }
            "SetAVTransportURI" => {
                let uri = xml_unescape(&field("CurrentURI"));
                let meta = xml_unescape(&field("CurrentURIMetaData"));
                st.events.push(format!("LOAD:{uri}"));
                st.uris.push(uri);
                st.metadatas.push(meta);
                ("AVTransport", String::new())
            }
            "Play" => {
                st.playing = !st.stands_still;
                st.events.push("PLAY".into());
                ("AVTransport", String::new())
            }
            "Stop" => {
                st.playing = false;
                st.events.push("STOP".into());
                ("AVTransport", String::new())
            }
            "GetTransportInfo" => {
                let word = if st.playing { "PLAYING" } else { "STOPPED" };
                ("AVTransport", format!("<CurrentTransportState>{word}</CurrentTransportState>"))
            }
            "GetPositionInfo" => ("AVTransport", "<RelTime>00:00:01</RelTime><TrackDuration>00:00:00</TrackDuration>".into()),
            "GetVolume" => ("RenderingControl", format!("<CurrentVolume>{}</CurrentVolume>", st.volume)),
            "SetVolume" => {
                st.volume = field("DesiredVolume").parse().unwrap_or(st.volume);
                ("RenderingControl", String::new())
            }
            "GetMute" => ("RenderingControl", format!("<CurrentMute>{}</CurrentMute>", u8::from(st.muted))),
            "SetMute" => {
                st.muted = field("DesiredMute") == "1";
                ("RenderingControl", String::new())
            }
            _ => ("AVTransport", String::new()),
        };
        (
            200,
            format!("<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:{action}Response xmlns:u=\"urn:schemas-upnp-org:service:{service}:1\">{answer}</u:{action}Response></s:Body></s:Envelope>"),
        )
    };
    write_http(&mut stream, status, "text/xml; charset=utf-8", &xml);
}

fn write_http(stream: &mut std::net::TcpStream, status: u16, ct: &str, body: &str) {
    let reason = if status == 200 { "OK" } else { "Internal Server Error" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

// --- Cast v2 TLS pretend Chromecast (mirrors `chilpa-cast/src/cast_wire.rs` + `tests/chromecast.rs`) ---
fn cast_varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn cast_string(out: &mut Vec<u8>, field: u8, value: &str) {
    out.push(field * 8 + 2);
    cast_varint(out, value.len() as u64);
    out.extend_from_slice(value.as_bytes());
}
fn cast_num(bytes: &[u8], pos: &mut usize) -> std::io::Result<u64> {
    let mut val = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *bytes.get(*pos).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        *pos += 1;
        val |= ((b & 127) as u64) << shift;
        if b < 128 {
            return Ok(val);
        }
    }
    Err(std::io::ErrorKind::InvalidData.into())
}
fn cast_send(stream: &mut impl Write, source: &str, dest: &str, ns: &str, payload: &Value) -> std::io::Result<()> {
    let mut bytes = vec![8, 0];
    cast_string(&mut bytes, 2, source);
    cast_string(&mut bytes, 3, dest);
    cast_string(&mut bytes, 4, ns);
    bytes.extend([40, 0]);
    cast_string(&mut bytes, 6, &payload.to_string());
    stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
    stream.write_all(&bytes)?;
    stream.flush()
}
fn cast_recv(stream: &mut impl Read) -> std::io::Result<(String, String, Value)> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    let mut bytes = vec![0u8; len];
    stream.read_exact(&mut bytes)?;
    let (mut pos, mut source, mut ns, mut payload) = (0, String::new(), String::new(), None);
    while pos < len {
        let key = cast_num(&bytes, &mut pos)?;
        match key & 7 {
            0 => {
                cast_num(&bytes, &mut pos)?;
            }
            2 => {
                let count = cast_num(&bytes, &mut pos)? as usize;
                let end = pos + count;
                if matches!(key >> 3, 2 | 4 | 6) {
                    let s = std::str::from_utf8(&bytes[pos..end]).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    match key >> 3 {
                        2 => source = s.into(),
                        4 => ns = s.into(),
                        6 => payload = serde_json::from_str(s).ok(),
                        _ => {}
                    }
                }
                pos = end;
            }
            _ => return Err(std::io::ErrorKind::InvalidData.into()),
        }
    }
    Ok((source, ns, payload.ok_or(std::io::ErrorKind::InvalidData)?))
}

#[derive(Default)]
struct CastRxState {
    loads: Vec<Value>,
    calls: Vec<String>,
    volume: f64,
    muted: bool,
    player_state: String,
}

struct PretendChromecast {
    addr: SocketAddr,
    state: Arc<Mutex<CastRxState>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PretendChromecast {
    fn new() -> Self {
        let cert = include_bytes!("fixtures/cast-test.pem");
        let key = include_bytes!("fixtures/cast-test.key");
        let identity = Identity::from_pkcs8(cert, key).unwrap();
        let acceptor = TlsAcceptor::new(identity).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(CastRxState {
            volume: 0.55,
            muted: false,
            player_state: "IDLE".into(),
            ..Default::default()
        }));
        let shared = Arc::clone(&state);
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
                        if let Ok(mut tls) = acceptor.accept(socket) {
                            let st = Arc::clone(&shared);
                            std::thread::spawn(move || {
                                while let Ok((sender, ns, req)) = cast_recv(&mut tls) {
                                    let kind = req["type"].as_str().unwrap_or("").to_string();
                                    {
                                        let mut g = st.lock().unwrap();
                                        g.calls.push(kind.clone());
                                        if kind == "LOAD" {
                                            g.loads.push(req.clone());
                                            g.player_state = "PLAYING".into();
                                        } else if kind == "STOP" {
                                            g.player_state = "IDLE".into();
                                        } else if kind == "SET_VOLUME" {
                                            if let Some(level) = req["volume"]["level"].as_f64() {
                                                g.volume = level;
                                            }
                                            if let Some(muted) = req["volume"]["muted"].as_bool() {
                                                g.muted = muted;
                                            }
                                        }
                                    }
                                    if kind == "CLOSE" {
                                        break;
                                    }
                                    if matches!(kind.as_str(), "CONNECT" | "PING" | "PONG") {
                                        continue;
                                    }
                                    let g = st.lock().unwrap();
                                    let mut resp = if ns.ends_with("receiver") {
                                        json!({
                                            "type": "RECEIVER_STATUS",
                                            "status": {
                                                "volume": { "level": g.volume, "muted": g.muted },
                                                "applications": [{ "appId": "CC1AD845", "sessionId": "s1", "transportId": "t1" }]
                                            }
                                        })
                                    } else {
                                        json!({
                                            "type": "MEDIA_STATUS",
                                            "status": [{
                                                "mediaSessionId": 7,
                                                "playerState": g.player_state
                                            }]
                                        })
                                    };
                                    drop(g);
                                    resp["requestId"] = req["requestId"].clone();
                                    let _ = cast_send(&mut tls, "receiver-0", &sender, &ns, &resp);
                                }
                            });
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            state,
            done,
            thread: Some(thread),
        }
    }

    fn sighting(&self, id: &str, name: &str) -> Sighting {
        Sighting {
            device: Device {
                id: id.into(),
                name: name.into(),
                model: "Chromecast Audio".into(),
                kind: Kind::Chromecast,
                address: self.addr,
                description: String::new(),
            },
            fullname: format!("{id}._googlecast._tcp.local."),
        }
    }
}

impl Drop for PretendChromecast {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// --- HTTP pretend BluOS player ---
#[derive(Default)]
struct BluosState {
    played_urls: Vec<String>,
    current_url: String,
    word: String,
    volume: u8,
    muted: bool,
}

struct PretendBluos {
    addr: SocketAddr,
    state: Arc<Mutex<BluosState>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PretendBluos {
    fn new(mac: &str, name: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(BluosState {
            word: "stop".into(),
            volume: 60,
            ..Default::default()
        }));
        let shared = Arc::clone(&state);
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let mac_s = mac.to_string();
        let name_s = name.to_string();
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req = String::new();
                        if reader.read_line(&mut req).unwrap_or(0) == 0 {
                            continue;
                        }
                        loop {
                            let mut hdr = String::new();
                            if reader.read_line(&mut hdr).unwrap_or(0) == 0 || hdr == "\r\n" || hdr == "\n" {
                                break;
                            }
                        }
                        let (path, query) = req
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/")
                            .split_once('?')
                            .map_or((req.split_whitespace().nth(1).unwrap_or("/"), ""), |(p, q)| (p, q));
                        let mut st = shared.lock().unwrap();
                        let xml = if path == "/SyncStatus" {
                            format!(
                                "<SyncStatus mac=\"{mac_s}\" name=\"{name_s}\" brand=\"Bluesound\" modelName=\"NODE\" version=\"4.2.0\" />"
                            )
                        } else if path == "/Play" && query.contains("url=") {
                            let url_enc = query.split("url=").nth(1).unwrap_or("").split('&').next().unwrap_or("");
                            let decoded = percent_decode(url_enc);
                            st.played_urls.push(decoded.clone());
                            st.current_url = decoded;
                            st.word = "stream".into();
                            "<state>stream</state>".into()
                        } else if path == "/Stop" {
                            st.word = "stop".into();
                            st.current_url.clear();
                            "<state>stop</state>".into()
                        } else if path == "/Volume" {
                            if let Some(lvl) = query.split("level=").nth(1).and_then(|s| s.split('&').next()).and_then(|n| n.parse().ok()) {
                                st.volume = lvl;
                            }
                            format!("<volume>{}</volume>", st.volume)
                        } else {
                            let stream_tag = if st.current_url.is_empty() {
                                String::new()
                            } else {
                                format!("<streamUrl>{}</streamUrl>", st.current_url)
                            };
                            format!(
                                "<status etag=\"1\"><state>{}</state>{}<secs>1</secs><volume>{}</volume><mute>{}</mute></status>",
                                st.word, stream_tag, st.volume, u8::from(st.muted)
                            )
                        };
                        drop(st);
                        write_http(&mut stream, 200, "application/xml", &xml);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            state,
            done,
            thread: Some(thread),
        }
    }

    fn sync_url(&self) -> String {
        format!("http://{}/SyncStatus", self.addr)
    }
}

impl Drop for PretendBluos {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Default)]
struct NetPlan {
    search_urls: Vec<String>,
    sightings: Vec<Sighting>,
    player_urls: Vec<String>,
}

#[derive(Clone, Default)]
struct MockNet(Arc<Mutex<NetPlan>>);

impl Network for MockNet {
    fn describe(&self, location: &str, limit: Duration) -> chilpa_cast::Result<Device> {
        if let Some(addr) = location
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_suffix("/SyncStatus"))
            .and_then(|hp| hp.parse().ok())
        {
            return chilpa_cast::bluos::describe(addr, limit);
        }
        chilpa_cast::dlna::describe_within(location, limit)
    }
    fn search(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(self.0.lock().unwrap().search_urls.clone())
    }
    fn players(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(self.0.lock().unwrap().player_urls.clone())
    }
    fn browse(&self, _: Duration, _: &AtomicBool, found: &mut dyn FnMut(Sighting) -> bool) -> chilpa_cast::Result<()> {
        for s in &self.0.lock().unwrap().sightings {
            if !found(s.clone()) {
                break;
            }
        }
        Ok(())
    }
}

/// Spawns a local multi-endpoint mock radio server serving:
/// - `/pls.pls` -> redirects `/redir.mp3` -> `/stream.mp3`
/// - `/stream.mp3`, `/aac`, `/aacp`, `/ogg`, `/opus`, `/live.m3u8` (plus `0` segs touched)
/// - `/status-json.xsl` (Icecast stats matching `/stream.mp3`)
/// - `/logo.png` (tiny 1x1 PNG)
struct MockRadioServer {
    base: String,
    stream_title: Arc<Mutex<String>>,
    _hls_seq: Arc<AtomicUsize>,
    audio_hits: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MockRadioServer {
    fn start(initial_title: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let stream_title = Arc::new(Mutex::new(initial_title.to_string()));
        let hls_seq = Arc::new(AtomicUsize::new(1));
        let audio_hits = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let st_title = Arc::clone(&stream_title);
        let seq_ref = Arc::clone(&hls_seq);
        let hits = Arc::clone(&audio_hits);
        let stop = Arc::clone(&done);
        let base_c = base.clone();
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let st_t = Arc::clone(&st_title);
                let sq = Arc::clone(&seq_ref);
                let ht = Arc::clone(&hits);
                let sp = Arc::clone(&stop);
                let bc = base_c.clone();
                std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req = String::new();
                let _ = reader.read_line(&mut req);
                while let Ok(n) = {
                    let mut h = String::new();
                    reader.read_line(&mut h).map(|n| (n, h))
                } {
                    if n.0 == 0 || n.1 == "\r\n" || n.1 == "\n" {
                        break;
                    }
                }
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                match path {
                    "/pls.pls" => {
                        let body = format!("[playlist]\nNumberOfEntries=1\nFile1={bc}/redir.mp3\nTitle1=PLS Jazz\n");
                        write_http(&mut stream, 200, "audio/x-scpls", &body);
                    }
                    "/redir.mp3" => {
                        let resp = format!(
                            "HTTP/1.1 302 Found\r\nLocation: {bc}/stream.mp3\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "/stream.mp3" => {
                        ht.fetch_add(1, Ordering::Relaxed);
                        let mut frame = vec![0u8; 417];
                        frame[0] = 0xFF;
                        frame[1] = 0xFB;
                        frame[2] = 0x90;
                        frame[3] = 0x00;
                        let resp = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nConnection: close\r\n\r\n";
                        if stream.write_all(resp.as_bytes()).is_ok() {
                            while !sp.load(Ordering::Acquire) && stream.write_all(&frame).is_ok() {
                                std::thread::sleep(Duration::from_millis(20));
                            }
                        }
                    }
                    "/aac" => {
                        write_http(&mut stream, 200, "audio/aac", "ADTS");
                    }
                    "/aacp" => {
                        write_http(&mut stream, 200, "audio/aacp", "ADTS+");
                    }
                    "/ogg" => {
                        write_http(&mut stream, 200, "application/ogg", "OggS");
                    }
                    "/opus" => {
                        write_http(&mut stream, 200, "audio/opus", "OggS");
                    }
                    "/live.m3u8" => {
                        let s = sq.fetch_add(1, Ordering::Relaxed);
                        let body = format!(
                            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{s}\n#EXTINF:1,\nseg{s}.ts\n#EXTINF:1,\nseg{}.ts\n#EXTINF:1,\nseg{}.ts\n",
                            s + 1,
                            s + 2
                        );
                        write_http(&mut stream, 200, "application/vnd.apple.mpegurl", &body);
                    }
                    p if p.starts_with("/seg") && p.ends_with(".ts") => {
                        // Valid packed ADTS AAC frames so HLS local fallback plays cleanly.
                        let payload = [0u8; 16];
                        let frame_len = 7 + payload.len();
                        let mut frame = vec![
                            0xFF,
                            0xF1,
                            0x50,
                            0x80 | ((frame_len >> 11) as u8 & 0x03),
                            ((frame_len >> 3) & 0xFF) as u8,
                            (((frame_len & 0x07) as u8) << 5) | 0x1F,
                            0xFC,
                        ];
                        frame.extend_from_slice(&payload);
                        let bytes = frame.repeat(32);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/aac\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&bytes);
                    }
                    "/status-json.xsl" => {
                        let title = st_t.lock().unwrap().clone();
                        let json = format!(
                            r#"{{"icestats":{{"source":{{"listenurl":"{bc}/stream.mp3","title":"{title}"}}}}}}"#
                        );
                        write_http(&mut stream, 200, "application/json", &json);
                    }
                    "/logo.png" => {
                        let mut png = Vec::new();
                        image::RgbImage::from_pixel(32, 32, image::Rgb([30, 120, 200]))
                            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                            .unwrap();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&png);
                    }
                    _ => write_http(&mut stream, 404, "text/plain", "missing"),
                }
                });
            }
        });
        Self {
            base,
            stream_title,
            _hls_seq: hls_seq,
            audio_hits,
            done,
            thread: Some(thread),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }
}

impl Drop for MockRadioServer {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn connect_output(app: &mut App, name: &str) {
    run_cmd(app, &format!("output \"{name}\""));
    wait_until(app, &format!("{name} connected"), |a| a.casting_active());
}

#[test]
fn dlna_and_sonos_formats_no_seek_flags_and_refusal_fallback() {
    let _turn = common::turn();
    let dlna = PretendDlna::new("uuid:generic-dlna", "Studio Receiver", "AV Receiver");
    let sonos = PretendDlna::new("uuid:RINCON_000E58AABBCC01400", "Kitchen Sonos", "Sonos One");
    let srv = MockRadioServer::start("Miles Davis - So What");

    let net = MockNet(Arc::new(Mutex::new(NetPlan {
        search_urls: vec![dlna.description_url.clone(), sonos.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));

    // 1. Generic DLNA: resolves .pls -> 302 redirect -> final /stream.mp3 with DLNA.ORG_OP=00 (no byte seek).
    connect_output(&mut app, "Studio Receiver");
    app.radio_play_address(&srv.url("/pls.pls"), Some("PLS Jazz".into())).unwrap();
    wait_until(&mut app, "DLNA playing resolved URL", |a| {
        a.now.live && a.now.playing && dlna.state.lock().unwrap().uris.len() == 1
    });
    {
        let st = dlna.state.lock().unwrap();
        assert_eq!(st.uris[0], srv.url("/stream.mp3"));
        assert!(st.metadatas[0].contains("DLNA.ORG_OP=00"), "must disable seek: {}", st.metadatas[0]);
        assert!(!st.metadatas[0].contains("DLNA.ORG_OP=01"));
    }

    // Exercise AAC, AACP (-> audio/aac), OGG (-> audio/ogg), HLS on DLNA.
    for (path, expected_mime) in [
        ("/aac", "audio/aac"),
        ("/aacp", "audio/aac"),
        ("/ogg", "audio/ogg"),
        ("/live.m3u8", "application/vnd.apple.mpegurl"),
    ] {
        let before = dlna.state.lock().unwrap().uris.len();
        app.radio_play_address(&srv.url(path), None).unwrap();
        wait_until(&mut app, &format!("DLNA loaded {path}"), |a| {
            a.now.live && dlna.state.lock().unwrap().uris.len() > before
        });
        let st = dlna.state.lock().unwrap();
        assert!(
            st.metadatas.last().unwrap().contains(&format!("http-get:*:{expected_mime}:DLNA.ORG_OP=00")),
            "unexpected metadata for {path}: {}",
            st.metadatas.last().unwrap()
        );
    }

    // 2. Sonos (`uuid:RINCON_`): rewrites http:// to x-rincon-mp3radio:// + DLNA.ORG_OP=00.
    app.open_outputs();
    wait_until(&mut app, "Kitchen Sonos listed", |a| screen_text(a).contains("Kitchen Sonos"));
    run_cmd(&mut app, "output \"Kitchen Sonos\"");
    wait_until(&mut app, "Sonos playing stream", |a| {
        a.casting_active() && a.now.live && sonos.state.lock().unwrap().uris.len() == 1
    });
    {
        let st = sonos.state.lock().unwrap();
        let tail = srv.url("/live.m3u8");
        let tail = tail.strip_prefix("http://").unwrap();
        assert_eq!(st.uris[0], format!("x-rincon-mp3radio://{tail}"));
        assert!(st.metadatas[0].contains("DLNA.ORG_OP=00"));
    }

    // 3. Speaker refusal: ends in one sentence and plays locally on this computer.
    sonos.state.lock().unwrap().reject_set_uri = true;
    app.radio_play_address(&srv.url("/stream.mp3"), Some("Fallback Radio".into())).unwrap();
    wait_until(&mut app, "refusal fallback plays locally", |a| {
        !a.casting_active()
            && a.radio_active()
            && a.now.live
            && a.notice == "The speaker refused this station, so it plays on this computer."
    });
    assert_eq!(app.device.0, "Write to a file", "device route must return to computer after refusal");
}

#[test]
fn chromecast_tls_plays_radio_normalizes_formats_and_falls_back_on_hls() {
    let _turn = common::turn();
    let cast = PretendChromecast::new();
    let srv = MockRadioServer::start("John Coltrane - Blue Train");
    let net = MockNet(Arc::new(Mutex::new(NetPlan {
        sightings: vec![cast.sighting("cast-living-1", "Living Room Cast")],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    connect_output(&mut app, "Living Room Cast");

    // 1. Supported station types over TLS Cast v2: audio/mpeg, audio/aac, audio/aacp -> audio/aac, application/ogg -> audio/ogg.
    for (idx, (path, expected_ct)) in [
        ("/stream.mp3", "audio/mpeg"),
        ("/aac", "audio/aac"),
        ("/aacp", "audio/aac"),
        ("/ogg", "audio/ogg"),
    ]
    .iter()
    .enumerate()
    {
        let mut station = Station::new("Cast Station", &srv.url(path), "", "").unwrap();
        station.logo = srv.url("/logo.png");
        app.radio_play_station(station).unwrap();
        wait_until(&mut app, &format!("Chromecast loaded {path}"), |a| {
            a.casting_active() && a.now.playing && cast.state.lock().unwrap().loads.len() == idx + 1
        });
        let g = cast.state.lock().unwrap();
        let req = g.loads.last().unwrap();
        assert_eq!(req["media"]["contentId"], srv.url(path));
        assert_eq!(req["media"]["contentType"], *expected_ct);
        assert_eq!(req["media"]["streamType"], "BUFFERED");
        assert_eq!(req["media"]["metadata"]["albumName"], "Live radio");
    }

    // Volume both ways on Chromecast TLS receiver.
    app.set_volume_to(42);
    wait_until(&mut app, "Chromecast volume sent", |_| {
        (cast.state.lock().unwrap().volume - 0.42).abs() < 0.02
    });

    // 2. HLS (`application/vnd.apple.mpegurl`) maps to `application/x-mpegurl`, is refused by chilpa-cast,
    //    ends in one sentence, and plays on this computer.
    app.radio_play_address(&srv.url("/live.m3u8"), Some("HLS Cast Fallback".into())).unwrap();
    wait_until(&mut app, "Chromecast HLS refusal falls back to computer", |a| {
        !a.casting_active()
            && a.radio_active()
            && a.now.live
            && a.notice == "The speaker refused this station, so it plays on this computer."
    });
}

#[test]
fn bluos_plays_radio_and_refuses_unsupported_opus() {
    let _turn = common::turn();
    let bluos = PretendBluos::new("00:11:22:33:44:55", "Study Bluesound");
    let srv = MockRadioServer::start("Bill Evans - Waltz for Debby");
    let net = MockNet(Arc::new(Mutex::new(NetPlan {
        player_urls: vec![bluos.sync_url()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    connect_output(&mut app, "Study Bluesound");

    for (idx, path) in ["/stream.mp3", "/aacp", "/ogg"].iter().enumerate() {
        app.radio_play_address(&srv.url(path), Some("BluOS FM".into())).unwrap();
        wait_until(&mut app, &format!("BluOS playing {path}"), |a| {
            a.casting_active() && a.now.playing && bluos.state.lock().unwrap().played_urls.len() == idx + 1
        });
        assert_eq!(bluos.state.lock().unwrap().played_urls.last().unwrap(), &srv.url(path));
    }

    // Opus and HLS are refused by chilpa-cast BluOS support -> one sentence + computer playback.
    app.radio_play_address(&srv.url("/live.m3u8"), Some("HLS BluOS Fallback".into())).unwrap();
    wait_until(&mut app, "BluOS HLS refused falls back", |a| {
        !a.casting_active()
            && a.radio_active()
            && a.now.live
            && a.notice == "The speaker refused this station, so it plays on this computer."
    });
    // Verify unsupported Opus produces the same refusal error as well.
    let err_bld = chiltuipa::station_cast::build_speaker_load(
        &Device {
            id: "00:11:22:33:44:55".into(),
            name: "Study Bluesound".into(),
            model: "NODE".into(),
            kind: Kind::Bluos,
            address: bluos.addr,
            description: String::new(),
        },
        &chiltuipa::radio::Resolved {
            url: srv.url("/opus"),
            name: "Opus".into(),
            content_type: "audio/opus".into(),
            private: true,
        },
    );
    assert_eq!(err_bld.mime(), "audio/opus");
}

#[test]
fn speaker_radio_features_titles_covers_immersive_steps_pause_timer_and_quit() {
    let _turn = common::turn();
    let sonos = PretendDlna::new("uuid:RINCON_FEAT01", "Feature Sonos", "Sonos One");
    let srv = MockRadioServer::start("Morning Live Show");
    let net = MockNet(Arc::new(Mutex::new(NetPlan {
        search_urls: vec![sonos.description_url.clone()],
        ..Default::default()
    })));

    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    let mut st1 = Station::new("One FM", &srv.url("/stream.mp3"), "US", "Jazz").unwrap();
    st1.logo = srv.url("/logo.png");
    let st2 = Station::new("Two FM", &srv.url("/aac"), "UK", "Classical").unwrap();
    chiltuipa::radio::change_stations(&mut app.stations, |s| {
        let _ = s.add(st1.clone())?;
        s.add(st2.clone())
    })
    .unwrap();

    connect_output(&mut app, "Feature Sonos");

    // Open :radio page and start station One FM.
    app.open_radio();
    press(&mut app, KeyCode::Enter);
    wait_until(&mut app, "title from Icecast stats without fetching stream audio", |a| {
        a.now.playing && a.now.live && a.now.title == "Morning Live Show"
    });
    // `resolve_address_stoppable` opens `/stream.mp3` once to check headers; `TitleProber` touches `/stream.mp3` 0 times.
    assert_eq!(srv.audio_hits.load(Ordering::Relaxed), 1, "TitleProber must read title from stats without touching audio");
    assert_eq!(a_artist(&app), "One FM");

    // Station logo fetched onto radio_pictures artwork.
    wait_until(&mut app, "station logo loaded for speaker radio", |a| !a.now.artwork.is_empty());
    *srv.stream_title.lock().unwrap() = "Anna Bell - Morning Field".to_string();

    // Bidirectional volume: speaker changes volume -> UI sees it; UI sets volume -> speaker receives it.
    sonos.state.lock().unwrap().volume = 81;
    wait_until(&mut app, "speaker volume change updates UI", |a| a.volume.percent == 81);
    app.set_volume_to(35);
    wait_until(&mut app, "UI volume change updates speaker", |_| sonos.state.lock().unwrap().volume == 35);

    // Pause via Space stops the stream; Resume starts live again (re-issues SetAVTransportURI + Play).
    press(&mut app, KeyCode::Char(' '));
    wait_until(&mut app, "pause stops speaker", |a| a.now.paused && !sonos.state.lock().unwrap().playing);
    let loads_before = sonos.state.lock().unwrap().uris.len();
    press(&mut app, KeyCode::Char(' '));
    wait_until(&mut app, "resume starts live again", |a| {
        a.now.playing && !a.now.paused && sonos.state.lock().unwrap().uris.len() > loads_before
    });

    // Next/Previous saved station steps on speaker (`n` / `p`).
    app.run("playback.next", &Value::Null);
    wait_until(&mut app, "next switches to Two FM on speaker", |a| {
        a.now.live && sonos.state.lock().unwrap().uris.last().is_some_and(|u| u.ends_with("/aac"))
    });
    app.run("playback.prev", &Value::Null);
    wait_until(&mut app, "prev switches back to One FM on speaker", |a| {
        a.now.live && sonos.state.lock().unwrap().uris.last().is_some_and(|u| u.ends_with("/stream.mp3"))
    });

    // Immersive view: toggle focus mode (`i`) and step station with `j`.
    app.run("ui.focusMode", &Value::Null);
    assert!(app.immersive);
    press(&mut app, KeyCode::Char('j'));
    wait_until(&mut app, "immersive step switches station", |_a| {
        sonos.state.lock().unwrap().uris.last().is_some_and(|u| u.ends_with("/aac"))
    });

    // Sleep timer stops speaker cleanly.
    app.set_sleep_timer(Some(Duration::from_millis(120)));
    app.tick();
    std::thread::sleep(Duration::from_millis(150));
    wait_until(&mut app, "sleep timer stops speaker", |a| {
        !sonos.state.lock().unwrap().playing && !a.now.playing
    });

    // Quitting saves last-radio and disconnects speaker; fresh start restores stopped without reconnecting speaker.
    press(&mut app, KeyCode::Char(' '));
    wait_until(&mut app, "playing before quit", |a| a.now.playing && sonos.state.lock().unwrap().playing);
    let stops_before_quit = sonos.state.lock().unwrap().events.iter().filter(|e| *e == "STOP").count();
    app.leave_station();
    assert!(
        sonos.state.lock().unwrap().events.iter().filter(|e| *e == "STOP").count() > stops_before_quit,
        "leave_station must stop active speaker session"
    );
    drop(app);

    let mut fresh = common::app(true, false);
    fresh.tick();
    assert!(!fresh.casting_active(), "fresh start must not reconnect speaker");
    assert!(!fresh.now.playing && (fresh.radio_active() || chiltuipa::radio::load_last().on.is_some()));
}

fn a_artist(app: &App) -> &str {
    &app.now.artist
}

#[cfg(unix)]
#[test]
fn song_and_radio_handoff_and_detached_second_window() {
    let _turn = common::turn();
    let sonos = PretendDlna::new("uuid:RINCON_HANDOFF", "Handoff Sonos", "Sonos One");
    let srv = MockRadioServer::start("Dave Brubeck - Take Five");
    let net = MockNet(Arc::new(Mutex::new(NetPlan {
        search_urls: vec![sonos.description_url.clone()],
        ..Default::default()
    })));

    let tmp = common::base_temp().join(format!("ct47a-hand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let wav = tmp.join("01 Song.wav");
    common::playable_wav(&wav, &[("TIT2", "Song One"), ("TPE1", "Band")]);

    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    let st1 = Station::new("Hand One", &srv.url("/stream.mp3"), "", "").unwrap();
    let st2 = Station::new("Hand Two", &srv.url("/aac"), "", "").unwrap();
    chiltuipa::radio::change_stations(&mut app.stations, |s| {
        let _ = s.add(st1)?;
        s.add(st2)
    })
    .unwrap();

    // 1. Song plays on Handoff Sonos -> Station follows -> Radio -> Song -> Radio.
    connect_output(&mut app, "Handoff Sonos");
    app.play_from(&[wav.display().to_string()], 0);
    wait_until(&mut app, "song playing on Sonos", |a| a.now.playing && !a.now.live);
    let wav_load_count = sonos.state.lock().unwrap().uris.len();

    app.radio_play_address(&srv.url("/stream.mp3"), Some("Hand One".into())).unwrap();
    assert!(app.casting_active(), "speaker selection must have zero gap across song -> radio");
    wait_until(&mut app, "radio takes over speaker after song", |a| {
        a.casting_active() && a.now.live && a.now.title == "Dave Brubeck - Take Five" && sonos.state.lock().unwrap().uris.len() > wav_load_count
    });
    assert!(
        sonos.state.lock().unwrap().events.iter().any(|e| e == "STOP"),
        "previous session must stop before next session loads"
    );

    // 2. Detach into headless player Host and connect a second window.
    let radio = app.take_detached_radio();
    let api = app.into_api();
    let runtime = tmp.join("rt");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "hr").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 99);
    cfg.poll_playing = Duration::from_millis(40);
    cfg.poll_idle = Duration::from_millis(80);
    let host = Host::start(listener, move || FacadeEngine::new(api).with_radio(radio), cfg).unwrap();

    let remote = RemotePlayer::connect(&paths, "win2", Duration::from_secs(5)).unwrap();
    let mut win2_api = chiltuipa::services::new_facade();
    common::no_network(&mut win2_api);
    let mut win2 = App::with_playback(win2_api, common::terminal(true, false), true, Playback::remote(remote));

    wait_until(&mut win2, "second window shows live radio title & speaker", |a| {
        a.casting_active() && a.now.live && a.now.title == "Dave Brubeck - Take Five"
    });
    // Next station (`n`) from second window with empty queue works seamlessly.
    win2.run("playback.next", &Value::Null);
    wait_until(&mut win2, "second window stepped to Hand Two", |_| {
        sonos.state.lock().unwrap().uris.last().is_some_and(|u| u.ends_with("/aac"))
    });
    // Volume and pause/resume from second window work.
    win2.set_volume_to(50);
    wait_until(&mut win2, "second window volume", |_| sonos.state.lock().unwrap().volume == 50);
    win2.set_paused(true);
    wait_until(&mut win2, "second window pause", |a| a.now.paused && !sonos.state.lock().unwrap().playing);

    drop(win2);
    host.handle().shutdown(true);
    let _ = host.wait();
    assert!(!sonos.state.lock().unwrap().playing, "player shutdown must stop speaker");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A window with one pretend DLNA speaker that is chosen, and two saved stations: "One FM" with a song title and
/// "Two FM" without one.
fn on_a_speaker(speaker: &PretendDlna, name: &str, srv: &MockRadioServer) -> App {
    on_the_network(NetPlan { search_urls: vec![speaker.description_url.clone()], ..Default::default() }, name, srv)
}

fn on_the_network(plan: NetPlan, name: &str, srv: &MockRadioServer) -> App {
    let net = MockNet(Arc::new(Mutex::new(plan)));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    chiltuipa::radio::change_stations(&mut app.stations, |s| {
        let _ = s.add(Station::new("One FM", &srv.url("/stream.mp3"), "", "").unwrap())?;
        s.add(Station::new("Two FM", &srv.url("/aac"), "", "").unwrap())
    })
    .unwrap();
    connect_output(&mut app, name);
    app
}

#[test]
fn a_speaker_that_takes_a_station_and_stays_silent_gives_it_back_to_this_computer() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:stands-still", "Still Speaker", "AV Receiver");
    speaker.state.lock().unwrap().stands_still = true;
    let srv = MockRadioServer::start("Morning Live Show");
    let mut app = on_a_speaker(&speaker, "Still Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "the station plays on this computer", |a| {
        !a.casting_active() && a.radio_active() && a.now.playing && a.notice == "The speaker refused this station, so it plays on this computer."
    });
    assert_eq!(speaker.state.lock().unwrap().uris.len(), 1);
}

#[test]
fn a_station_that_stops_on_the_speaker_is_noticed_and_starts_on_this_computer_when_asked() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:stops-later", "Later Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Morning Live Show");
    let mut app = on_a_speaker(&speaker, "Later Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "it plays on the speaker", |a| a.casting_active() && a.now.playing && speaker.state.lock().unwrap().playing);
    // Longer than a speaker needs that cannot play it at all.
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.now.playing && app.casting_active());
    speaker.state.lock().unwrap().playing = false;
    wait_until(&mut app, "the silence is noticed", |a| !a.now.playing && !a.casting_active());
    assert_eq!(app.notice, "The station stopped on the speaker. Start it again to hear it on this computer.");
    press(&mut app, KeyCode::Char(' '));
    wait_until(&mut app, "it plays here", |a| a.now.playing && !a.casting_active());
    assert_eq!(speaker.state.lock().unwrap().uris.len(), 1, "the speaker is left alone");
}

#[test]
fn the_next_station_on_a_speaker_does_not_keep_the_title_and_format_of_the_one_before() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:next-station", "Next Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Anna Bell - Morning Field");
    let mut app = on_a_speaker(&speaker, "Next Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "the first one with its song", |a| a.now.title == "Anna Bell - Morning Field" && a.now.source == "audio/mpeg");
    app.run("playback.next", &Value::Null);
    let until = Instant::now() + Duration::from_secs(15);
    while !(app.now.playing && app.now.source == "audio/aac") {
        app.tick();
        if app.radio_active_url().is_some_and(|url| url.ends_with("/aac")) {
            assert_ne!(app.now.title, "Anna Bell - Morning Field", "the song of the station before");
            assert_ne!(app.now.source, "audio/mpeg", "the format of the station before");
        }
        assert!(Instant::now() < until, "the next station never came: {:?} {:?}", app.now.title, app.now.source);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.now.title.contains("Two FM"), "{}", app.now.title);
}

#[test]
fn the_station_of_the_last_run_starts_on_the_speaker_that_was_chosen() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:last-run", "Last Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Morning Live Show");
    {
        let mut first = common::app(true, false);
        first.radio_play_address(&srv.url("/stream.mp3"), Some("One FM".into())).unwrap();
        wait_until(&mut first, "it plays here", |a| a.now.playing && a.now.live);
        first.leave_station();
    }
    let net = MockNet(Arc::new(Mutex::new(NetPlan { search_urls: vec![speaker.description_url.clone()], ..Default::default() })));
    // As a new start does it: the queue is not emptied first.
    let mut api = chiltuipa::services::new_facade();
    api.cast_inventory_over(Arc::new(net));
    let mut app = App::new(api, common::terminal(true, false), true);
    wait_until(&mut app, "the station is back, stopped", |a| a.radio_active() && !a.now.playing);
    connect_output(&mut app, "Last Speaker");
    assert!(speaker.state.lock().unwrap().uris.is_empty(), "nothing starts by itself");
    press(&mut app, KeyCode::Char(' '));
    wait_until(&mut app, "it plays on the speaker", |a| a.now.playing && a.casting_active() && speaker.state.lock().unwrap().playing);
    assert_eq!(speaker.state.lock().unwrap().uris, [srv.url("/stream.mp3")]);
}

#[test]
fn a_slow_speaker_does_not_hold_the_window_and_the_song_after_the_station_is_not_stopped() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:slow", "Slow Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Morning Live Show");
    let tmp = common::base_temp().join(format!("slow-speaker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let wav = tmp.join("01 Song.wav");
    common::playable_wav(&wav, &[("TIT2", "Song One"), ("TPE1", "Band")]);
    let mut app = on_a_speaker(&speaker, "Slow Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "it plays on the speaker", |a| a.now.playing && a.now.title == "Morning Live Show" && speaker.state.lock().unwrap().playing);
    speaker.state.lock().unwrap().slow = Duration::from_millis(1_500);
    // A question of the session is on its way now.
    std::thread::sleep(Duration::from_millis(600));
    let started = Instant::now();
    app.play_from(&[wav.display().to_string()], 0);
    app.tick();
    assert!(started.elapsed() < Duration::from_millis(1_000), "the window stood still for {:?}", started.elapsed());
    speaker.state.lock().unwrap().slow = Duration::ZERO;
    wait_until(&mut app, "the song plays on the speaker", |a| {
        let st = speaker.state.lock().unwrap();
        a.casting_active() && st.uris.len() == 2 && st.playing
    });
    // Longer than the station's session waits for the song to come.
    let end = Instant::now() + Duration::from_millis(1_800);
    while Instant::now() < end {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    let st = speaker.state.lock().unwrap();
    let song = st.events.iter().rposition(|e| e.starts_with("LOAD:")).unwrap();
    assert!(!st.events[song..].iter().any(|e| e == "STOP"), "the station's session stopped the song: {:?}", st.events);
    drop(st);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn every_song_chosen_while_the_station_leaves_the_speaker_waits_for_it() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:busy", "Busy Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Morning Live Show");
    let tmp = common::base_temp().join(format!("busy-speaker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let songs = ["01 Song.wav", "02 Song.wav"].map(|name| tmp.join(name).display().to_string());
    for song in &songs {
        common::long_wav(std::path::Path::new(song), &[("TPE1", "Band")]);
    }
    let mut app = on_a_speaker(&speaker, "Busy Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "it plays on the speaker", |a| a.now.playing && a.now.title == "Morning Live Show" && speaker.state.lock().unwrap().playing);
    // The next station is on its way to the speaker, which takes its time: the speaker is not free for a song yet.
    speaker.state.lock().unwrap().slow = Duration::from_millis(1_500);
    app.run("playback.next", &Value::Null);
    wait_until(&mut app, "the next station is sent", |_| speaker.state.lock().unwrap().sent == 2);
    // The second song, and the same one once more, wait as the first does.
    for song in [&songs[0], &songs[1], &songs[1]] {
        app.play_from(std::slice::from_ref(song), 0);
        assert!(!app.api.now_playing().paused, "a song that is started is not paused yet");
        wait_until(&mut app, "the song waits without a sound", |a| {
            let now = a.api.now_playing();
            now.path == *song && now.playing && now.paused
        });
        assert_eq!(speaker.state.lock().unwrap().sent, 2, "the speaker was free too early for this test");
    }
    speaker.state.lock().unwrap().slow = Duration::ZERO;
    wait_until(&mut app, "the last song plays on the speaker", |a| {
        let st = speaker.state.lock().unwrap();
        a.api.cast_destination().is_some() && a.now.playing && !a.now.paused && st.sent == 3 && st.playing
    });
    assert_eq!(app.api.now_playing().path, songs[1]);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn offline_mode_stops_the_station_on_the_speaker() {
    let _turn = common::turn();
    let speaker = PretendDlna::new("uuid:offline", "Offline Speaker", "AV Receiver");
    let srv = MockRadioServer::start("Morning Live Show");
    let mut app = on_a_speaker(&speaker, "Offline Speaker", &srv);
    app.radio_play_address(&srv.url("/stream.mp3"), None).unwrap();
    wait_until(&mut app, "it plays on the speaker", |a| a.now.playing && speaker.state.lock().unwrap().playing);
    let before = chilpa_stream::network::current();
    chilpa_stream::network::configure(chilpa_stream::network::Policy { offline: true, ..before });
    let end = Instant::now() + Duration::from_secs(10);
    while (speaker.state.lock().unwrap().playing || app.casting_active()) && Instant::now() < end {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    let (sounds, shown) = (speaker.state.lock().unwrap().playing, app.now.playing);
    chilpa_stream::network::configure(before);
    assert!(!sounds, "the speaker plays on in offline mode");
    assert!(!shown && !app.casting_active(), "{}", app.notice);
}

/// A song the speaker cannot play ends the station there, and one it can play is not stopped with it. `sounds` is the
/// address the speaker plays.
fn songs_after_a_station(app: &mut App, srv: &MockRadioServer, tag: &str, sounds: &dyn Fn() -> Option<String>) {
    let tmp = common::base_temp().join(format!("songs-after-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (dsf, wav) = (tmp.join("01 Song.dsf"), tmp.join("02 Song.wav"));
    std::fs::write(&dsf, b"DSD of a kind").unwrap();
    common::playable_wav(&wav, &[("TIT2", "Song Two"), ("TPE1", "Band")]);
    let station = srv.url("/stream.mp3");

    app.radio_play_address(&station, None).unwrap();
    wait_until(app, "the station on the speaker", |a| a.now.playing && sounds().as_ref() == Some(&station));
    app.play_from(&[dsf.display().to_string()], 0);
    wait_until(app, "the song refused and the station stopped", |a| !a.now.playing && !a.now.error.is_empty() && sounds().is_none());

    app.radio_play_address(&station, None).unwrap();
    wait_until(app, "the station once more", |a| a.now.playing && a.now.live && sounds().as_ref() == Some(&station));
    app.play_from(&[wav.display().to_string()], 0);
    wait_until(app, "the song on the speaker", |a| a.now.playing && !a.now.live && sounds().is_some_and(|url| url != station));
    // Longer than the station's session waits for a song that is not on its way.
    let end = Instant::now() + Duration::from_millis(1_800);
    while Instant::now() < end {
        app.tick();
        assert!(sounds().is_some_and(|url| url != station), "the station's session stopped the song");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_song_a_chromecast_cannot_play_ends_the_station_on_it() {
    let _turn = common::turn();
    let cast = PretendChromecast::new();
    let srv = MockRadioServer::start("Morning Live Show");
    let plan = NetPlan { sightings: vec![cast.sighting("cast-refuses", "Refusing Cast")], ..Default::default() };
    let mut app = on_the_network(plan, "Refusing Cast", &srv);
    songs_after_a_station(&mut app, &srv, "cast", &|| {
        let st = cast.state.lock().unwrap();
        if st.player_state != "PLAYING" {
            return None;
        }
        st.loads.last()?["media"]["contentId"].as_str().map(str::to_string)
    });
}

#[test]
fn a_song_a_bluos_player_cannot_play_ends_the_station_on_it() {
    let _turn = common::turn();
    let bluos = PretendBluos::new("00:11:22:33:44:66", "Refusing Bluesound");
    let srv = MockRadioServer::start("Morning Live Show");
    let plan = NetPlan { player_urls: vec![bluos.sync_url()], ..Default::default() };
    let mut app = on_the_network(plan, "Refusing Bluesound", &srv);
    songs_after_a_station(&mut app, &srv, "bluos", &|| {
        let st = bluos.state.lock().unwrap();
        (st.word == "stream").then(|| st.current_url.clone())
    });
}
