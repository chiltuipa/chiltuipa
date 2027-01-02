//! Network speakers in `:outputs`, via `:output NAME`, through controls, in attached windows,
//! with screen readers, and in offline mode. Every test uses a pretend UPnP receiver and injectable
//! `Network` on `127.0.0.1`, never touching real LAN devices. A second window needs the player
//! process, which is there on Unix; the other tests run on Windows too.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_cast::discovery::Sighting;
use chilpa_cast::registry::Network;
#[cfg(unix)]
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
#[cfg(unix)]
use chilpa_chiltuipa_tui_player::{Config, EndReason, Host};
use chilpa_chiltuipa_tui_player::Engine;
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::engine::FacadeEngine;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

#[derive(Default)]
struct ReceiverState {
    uri: String,
    metadata: String,
    uris: Vec<String>,
    model_name: String,
    loads: usize,
    stops: usize,
    playing: bool,
    paused: bool,
    finish: bool,
    bytes: Vec<u8>,
    mime: String,
    seeks: usize,
    position: u32,
    duration: u32,
    volume: u8,
    muted: bool,
    playing_polls: usize,
    reject_set_uri: bool,
    reject_volume: bool,
    reject_transport: bool,
    /// How many stops it still refuses, and how many it refused.
    refuse_stops: usize,
    stops_refused: usize,
    no_volume_service: bool,
    drop_http: bool,
}

struct PretendReceiver {
    description_url: String,
    state: Arc<Mutex<ReceiverState>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PretendReceiver {
    fn new(id: &str, name: &str) -> Self {
        Self::with_options_and_model(id, name, "TestSpeaker", false)
    }

    fn new_sonos(id: &str, name: &str) -> Self {
        Self::with_options_and_model(id, name, "Sonos One", false)
    }

    fn without_volume_control(id: &str, name: &str) -> Self {
        Self::with_options_and_model(id, name, "TestSpeaker", true)
    }

    fn with_options_and_model(id: &str, name: &str, model_name: &str, no_volume_service: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let description_url = format!("http://{addr}/device.xml");
        let state = Arc::new(Mutex::new(ReceiverState {
            model_name: model_name.to_string(),
            duration: 30,
            volume: 68,
            no_volume_service,
            ..Default::default()
        }));
        let shared = Arc::clone(&state);
        let done = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&done);
        let dev_id = id.to_string();
        let dev_name = name.to_string();
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // macOS and Windows: an accepted connection inherits this from the listener.
                        stream.set_nonblocking(false).unwrap();
                        if shared.lock().unwrap().drop_http {
                            drop(stream);
                            continue;
                        }
                        let shared = Arc::clone(&shared);
                        let dev_id = dev_id.clone();
                        let dev_name = dev_name.clone();
                        std::thread::spawn(move || handle_soap_http(stream, &shared, &dev_id, &dev_name));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self { description_url, state, done, thread: Some(thread) }
    }

    fn shutdown(&self) {
        self.state.lock().unwrap().drop_http = true;
    }
}

impl Drop for PretendReceiver {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn handle_soap_http(mut stream: std::net::TcpStream, shared: &Arc<Mutex<ReceiverState>>, dev_id: &str, dev_name: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut len = 0usize;
    let mut soap_action = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("soapaction") {
                soap_action = v.trim().trim_matches('"').rsplit('#').next().unwrap_or("").to_string();
            }
        }
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body = String::from_utf8_lossy(&body).into_owned();
    let field = |name: &str| {
        body.split(&format!("<{name}>"))
            .nth(1)
            .and_then(|s| s.split(&format!("</{name}>")).next())
            .unwrap_or("")
            .to_string()
    };

    let (status, xml) = if first.starts_with("GET ") {
        let (has_volume, model_name) = {
            let st = shared.lock().unwrap();
            (!st.no_volume_service, st.model_name.clone())
        };
        let vol_service = if has_volume {
            "<service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><serviceId>urn:upnp-org:serviceId:RenderingControl</serviceId><SCPDURL>/volume.xml</SCPDURL><controlURL>/volume</controlURL><eventSubURL>/volume/events</eventSubURL></service>"
        } else {
            ""
        };
        (
            200u16,
            format!(
                "<root><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>{dev_name}</friendlyName><manufacturer>Lab</manufacturer><modelName>{model_name}</modelName><UDN>{dev_id}</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><serviceId>urn:upnp-org:serviceId:AVTransport</serviceId><SCPDURL>/transport.xml</SCPDURL><controlURL>/transport</controlURL><eventSubURL>/transport/events</eventSubURL></service>{vol_service}<service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId><SCPDURL>/connection.xml</SCPDURL><controlURL>/connection</controlURL><eventSubURL>/connection/events</eventSubURL></service></serviceList></device></root>"
            ),
        )
    } else {
        let mut st = shared.lock().unwrap();
        let uri_to_fetch = match soap_action.as_str() {
            "SetAVTransportURI" if st.reject_set_uri => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>714</errorCode>"));
            }
            "SetAVTransportURI" => {
                let raw_uri = field("CurrentURI");
                st.metadata = xml_unescape(&field("CurrentURIMetaData"));
                st.uris.push(raw_uri.clone());
                st.uri = raw_uri;
                st.loads += 1;
                st.finish = false;
                return write_http_xml(&mut stream, soap_envelope(&soap_action, ""));
            }
            "Play" => {
                st.playing = true;
                st.paused = false;
                Some(st.uri.clone())
            }
            "Pause" => {
                st.paused = true;
                None
            }
            "Stop" if st.refuse_stops > 0 => {
                st.refuse_stops -= 1;
                st.stops_refused += 1;
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>501</errorCode>"));
            }
            "Stop" => {
                st.playing = false;
                st.stops += 1;
                None
            }
            "Seek" => {
                st.seeks += 1;
                st.position = field("Target").rsplit(':').next().unwrap_or("0").parse().unwrap_or(0);
                None
            }
            "SetVolume" if st.reject_volume => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>501</errorCode>"));
            }
            "SetVolume" => {
                st.volume = field("DesiredVolume").parse().unwrap_or(st.volume);
                None
            }
            "SetMute" if st.reject_volume => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>501</errorCode>"));
            }
            "SetMute" => {
                st.muted = field("DesiredMute") == "1";
                None
            }
            "GetVolume" => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, &format!("<CurrentVolume>{}</CurrentVolume>", st.volume)));
            }
            "GetMute" => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, &format!("<CurrentMute>{}</CurrentMute>", u8::from(st.muted))));
            }
            "GetPositionInfo" => {
                if st.playing && !st.paused && !st.finish && st.position + 1 < st.duration {
                    st.position += 1;
                }
                let answer = format!("<RelTime>00:00:{:02}</RelTime><TrackDuration>00:00:{:02}</TrackDuration>", st.position, st.duration);
                return write_http_xml(&mut stream, soap_envelope(&soap_action, &answer));
            }
            "GetTransportInfo" if st.reject_transport => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>501</errorCode>"));
            }
            "GetTransportInfo" => {
                let word = if st.finish || !st.playing { "STOPPED" } else if st.paused { "PAUSED_PLAYBACK" } else { "PLAYING" };
                if word == "PLAYING" {
                    st.playing_polls += 1;
                }
                return write_http_xml(&mut stream, soap_envelope(&soap_action, &format!("<CurrentTransportState>{word}</CurrentTransportState>")));
            }
            "GetProtocolInfo" => return write_http_xml(&mut stream, soap_envelope(&soap_action, "<Source/><Sink>http-get:*:audio/*:*</Sink>")),
            _ => None,
        };
        drop(st);
        if let Some(url) = uri_to_fetch {
            if let Ok((mime, bytes)) = fetch_http_bytes(&url) {
                let mut st = shared.lock().unwrap();
                st.mime = mime;
                st.bytes = bytes;
            }
        }
        soap_envelope(&soap_action, "")
    };
    write_http_xml(&mut stream, (status, xml));
}

fn xml_unescape(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn fetch_http_bytes(url: &str) -> std::io::Result<(String, Vec<u8>)> {
    let normalized = url
        .strip_prefix("x-rincon-mp3radio://https://")
        .map(|rest| format!("http://{rest}"))
        .or_else(|| url.strip_prefix("x-rincon-mp3radio://").map(|rest| format!("http://{rest}")))
        .unwrap_or_else(|| url.to_string());
    let rest = normalized.strip_prefix("http://").ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not http"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream = std::net::TcpStream::connect(host)?;
    stream.set_read_timeout(Some(Duration::from_millis(300)))?;
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() >= 128 * 1024 {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
            Err(e) => return Err(e),
        }
    }
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no headers"))?;
    let headers = String::from_utf8_lossy(&buf[..split]);
    let status: u16 = headers.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).unwrap_or(500);
    if status != 200 {
        return Err(std::io::Error::other(format!("status {status}")));
    }
    let mime = headers
        .lines()
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.trim().to_string()))
        .unwrap_or_default();
    Ok((mime, buf[split + 4..].to_vec()))
}

fn soap_envelope(action: &str, answer: &str) -> (u16, String) {
    const OPEN: &str = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>";
    const CLOSE: &str = "</s:Body></s:Envelope>";
    let service = match action {
        "SetVolume" | "SetMute" | "GetMute" | "GetVolume" => "RenderingControl",
        "GetProtocolInfo" => "ConnectionManager",
        _ => "AVTransport",
    };
    match answer.strip_prefix("<errorCode>").and_then(|rest| rest.strip_suffix("</errorCode>")) {
        Some(code) => (
            500,
            format!("{OPEN}<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode><errorDescription>Refused</errorDescription></UPnPError></detail></s:Fault>{CLOSE}"),
        ),
        None => (200, format!("{OPEN}<u:{action}Response xmlns:u=\"urn:schemas-upnp-org:service:{service}:1\">{answer}</u:{action}Response>{CLOSE}")),
    }
}

fn write_http_xml(stream: &mut std::net::TcpStream, (status, body): (u16, String)) {
    let reason = if status == 200 { "OK" } else { "Internal Server Error" };
    let resp = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: text/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(resp.as_bytes());
}

#[derive(Default)]
struct NetworkPlan {
    search_urls: Vec<String>,
    delayed_search_url: Option<(String, Duration)>,
    describe_delay: Duration,
    fail_describe: bool,
    sightings: Vec<Sighting>,
    describe_calls: usize,
    described_urls: Vec<String>,
    search_calls: usize,
    browse_calls: usize,
    player_calls: usize,
}

#[derive(Clone, Default)]
struct TestNetwork(Arc<Mutex<NetworkPlan>>);

impl TestNetwork {
    fn total_discovery_calls(&self) -> usize {
        let p = self.0.lock().unwrap();
        p.search_calls + p.browse_calls + p.player_calls
    }

    /// Whether a search has asked the network in each of its ways. They run side by side, and one that is late still counts
    /// when the speaker another one found, or one that was remembered, is on the page already.
    fn searched_every_way(&self) -> bool {
        let p = self.0.lock().unwrap();
        p.search_calls > 0 && p.browse_calls > 0 && p.player_calls > 0
    }

    fn total_network_calls(&self) -> usize {
        let p = self.0.lock().unwrap();
        p.describe_calls + p.search_calls + p.browse_calls + p.player_calls
    }
}

impl Network for TestNetwork {
    fn describe(&self, location: &str, limit: Duration) -> chilpa_cast::Result<chilpa_cast::Device> {
        if !location.starts_with("http://127.0.0.1:") {
            return Err(chilpa_cast::Error::Network);
        }
        let (delay, fail) = {
            let mut p = self.0.lock().unwrap();
            p.describe_calls += 1;
            p.described_urls.push(location.to_string());
            (p.describe_delay, p.fail_describe)
        };
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if fail {
            return Err(chilpa_cast::Error::Network);
        }
        chilpa_cast::dlna::describe_within(location, limit)
    }

    fn search(&self, _window: Duration, running: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        let (urls, delayed) = {
            let mut p = self.0.lock().unwrap();
            p.search_calls += 1;
            (p.search_urls.clone(), p.delayed_search_url.clone())
        };
        let mut out = urls;
        if let Some((url, wait)) = delayed {
            let step = Duration::from_millis(10);
            let mut left = wait;
            while !left.is_zero() && running.load(Ordering::Acquire) {
                std::thread::sleep(step.min(left));
                left = left.saturating_sub(step);
            }
            if running.load(Ordering::Acquire) {
                out.push(url);
            }
        }
        Ok(out)
    }

    fn players(&self, _window: Duration, _running: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        self.0.lock().unwrap().player_calls += 1;
        Ok(Vec::new())
    }

    fn browse(&self, _window: Duration, running: &AtomicBool, found: &mut dyn FnMut(Sighting) -> bool) -> chilpa_cast::Result<()> {
        let sightings = {
            let mut p = self.0.lock().unwrap();
            p.browse_calls += 1;
            p.sightings.clone()
        };
        for s in sightings {
            if !running.load(Ordering::Acquire) || !found(s) {
                break;
            }
        }
        Ok(())
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn run_cmd(app: &mut App, cmd: &str) {
    app.run("commands.open", &serde_json::Value::Null);
    for c in cmd.chars() {
        press(app, KeyCode::Char(c));
    }
    press(app, KeyCode::Enter);
}

fn wait_until(app: &mut App, what: &str, mut cond: impl FnMut(&mut App) -> bool) -> String {
    let until = Instant::now() + Duration::from_secs(20);
    let mut screen = Terminal::new(TestBackend::new(100, 30)).unwrap();
    loop {
        app.tick();
        screen.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
        if cond(app) {
            return common::text(screen.backend());
        }
        assert!(Instant::now() < until, "timed out waiting for {what}; notice={:?} page={:?} error={:?} device={:?}", app.notice, app.outputs.as_ref().map(|p| &p.notice), app.now.error, app.device);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits for the end of the search that opening `:outputs` starts: only then does a count of what was asked stand still.
fn wait_for_search(app: &mut App, net: &TestNetwork) {
    assert!(app.outputs.is_some(), "the page that searches is not open");
    wait_until(app, "the search of the open page to end", |a| net.searched_every_way() && !a.busy());
}

#[cfg(unix)]
struct TestLock;
#[cfg(unix)]
impl HoldsProfileLock for TestLock {}

fn move_to_label(app: &mut App, want: &str) {
    let count = app.outputs.as_ref().unwrap().count();
    press(app, KeyCode::Home);
    for _ in 0..count {
        if app.outputs.as_ref().and_then(|p| p.current()).is_some_and(|i| i.label == want) {
            return;
        }
        press(app, KeyCode::Down);
    }
    panic!("output {want:?} not listed");
}

#[test]
fn found_incrementally_vanished_marked_and_search_runs_only_while_open() {
    let _turn = common::turn();
    let first = PretendReceiver::new("uuid:sonos-move", "Sonos Move");
    let second = PretendReceiver::new("uuid:kitchen", "Kitchen Speaker");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![first.description_url.clone()],
        delayed_search_url: Some((second.description_url.clone(), Duration::from_millis(180))),
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net.clone()));

    // Nothing searches the network before the listener opens :outputs or runs :output.
    for _ in 0..3 {
        app.tick();
    }
    assert_eq!(net.total_discovery_calls(), 0, "must not search network before :outputs or :output");

    let before_open = Instant::now();
    app.open_outputs();
    assert!(before_open.elapsed() < Duration::from_millis(150), "open_outputs must not wait on the network");

    let screen_first = wait_until(&mut app, "first speaker listed", |a| {
        a.outputs.as_ref().is_some_and(|p| p.count() > 0) && a.cast_status_text_contains("Sonos Move")
    });
    assert!(screen_first.contains("Sonos Move"), "{screen_first}");

    let screen_both = wait_until(&mut app, "delayed speaker arrives incrementally", |a| a.cast_status_text_contains("Kitchen Speaker"));
    assert!(screen_both.contains("Sonos Move") && screen_both.contains("Kitchen Speaker"), "{screen_both}");

    wait_for_search(&mut app, &net);
    press(&mut app, KeyCode::Esc);
    assert!(app.outputs.is_none());
    let calls_after_close = net.total_discovery_calls();
    std::thread::sleep(Duration::from_millis(100));
    app.tick();
    assert_eq!(net.total_discovery_calls(), calls_after_close, "search must not run once closed");

    // Vanished speaker: a fresh session with the saved list probes it on opening :outputs and marks it Unavailable.
    second.shutdown();
    {
        let mut plan = net.0.lock().unwrap();
        plan.delayed_search_url = None;
    }
    let mut api2 = chiltuipa::services::new_facade();
    api2.cast_inventory_over(Arc::new(net));
    let mut app2 = App::new(api2, common::terminal(true, false), true);
    app2.open_outputs();
    let vanished = wait_until(&mut app2, "vanished speaker marked Unavailable", |a| {
        a.outputs.as_ref().is_some() && a.cast_status_text_contains("Unavailable")
    });
    assert!(vanished.contains("Kitchen Speaker") && vanished.contains("Unavailable"), "{vanished}");
    press(&mut app2, KeyCode::Esc);
}

#[test]
fn chosen_plays_bytes_pause_next_prev_seek_volume_both_ways_and_back_to_computer() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:living-sonos", "Living Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));

    let tmp = common::base_temp().join(format!("ct47a-play-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let t1 = tmp.join("01 First.wav");
    let t2 = tmp.join("02 Second.wav");
    common::playable_wav(&t1, &[("TIT2", "First"), ("TPE1", "Artist")]);
    common::playable_wav(&t2, &[("TIT2", "Second"), ("TPE1", "Artist")]);
    let t1_bytes = std::fs::read(&t1).unwrap();
    let t2_bytes = std::fs::read(&t2).unwrap();

    run_cmd(&mut app, "outputs");
    wait_until(&mut app, "Living Sonos appears", |a| a.cast_status_text_contains("Living Sonos"));
    move_to_label(&mut app, "Living Sonos");
    press(&mut app, KeyCode::Enter);
    let _ = wait_until(&mut app, "speaker active", |a| a.casting_active());
    press(&mut app, KeyCode::Esc);

    app.play_from(&[t1.display().to_string(), t2.display().to_string()], 0);
    let bar = wait_until(&mut app, "speaker fetched track 1 bytes", |a| {
        a.now.playing && a.device.0 == "Living Sonos" && speaker.state.lock().unwrap().bytes == t1_bytes
    });
    assert!(bar.contains("Living Sonos"), "player bar must name the speaker:\n{bar}");

    // Pause & resume.
    app.set_paused(true);
    wait_until(&mut app, "paused on speaker", |a| a.now.paused && speaker.state.lock().unwrap().paused);
    app.set_paused(false);
    wait_until(&mut app, "resumed on speaker", |a| !a.now.paused && !speaker.state.lock().unwrap().paused);

    // Seek.
    app.seek(4.0);
    wait_until(&mut app, "seek reached speaker", |a| speaker.state.lock().unwrap().seeks > 0 && a.now.seconds >= 4.0);

    // Next & Previous.
    app.next();
    wait_until(&mut app, "next played track 2 on speaker", |a| {
        a.now.index == 1 && speaker.state.lock().unwrap().bytes == t2_bytes
    });
    app.previous();
    wait_until(&mut app, "previous returned to track 1", |a| {
        a.now.index == 0 && speaker.state.lock().unwrap().bytes == t1_bytes
    });

    // Volume both ways + mute: receiver's initial level (68) arrives first, then changes here go back to it.
    wait_until(&mut app, "speaker initial volume synced to chiltuipa", |a| !a.volume.locked && a.volume.percent == 68);
    app.set_volume_to(35);
    app.set_muted(true);
    wait_until(&mut app, "volume/mute sent to speaker", |_| {
        let s = speaker.state.lock().unwrap();
        s.volume == 35 && s.muted
    });
    assert_eq!(app.volume.percent, 35);
    assert!(app.volume.muted);

    // Switching back to a computer output brings music back to this computer.
    let capture = std::env::temp_dir().join("chilpa-capture.raw");
    let _ = std::fs::remove_file(&capture);
    app.open_outputs();
    move_to_label(&mut app, "Write to a file");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    wait_until(&mut app, "music returned to computer output", |a| {
        !a.casting_active() && a.now.playing && a.now.index == 0 && capture.exists()
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn refused_format_and_volume_say_one_sentence_and_queue_stays_put() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:picky", "Picky Receiver");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));

    let tmp = common::base_temp().join(format!("ct47a-refuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let t1 = tmp.join("01 First.wav");
    let t2 = tmp.join("02 Second.wav");
    common::playable_wav(&t1, &[("TIT2", "First"), ("TPE1", "Artist")]);
    common::playable_wav(&t2, &[("TIT2", "Second"), ("TPE1", "Artist")]);

    run_cmd(&mut app, "output \"Picky Receiver\"");
    wait_until(&mut app, "Picky Receiver active", |a| a.casting_active());

    // Refuse format: queue stays on index 0 and says why in one sentence.
    speaker.state.lock().unwrap().reject_set_uri = true;
    app.play_from(&[t1.display().to_string(), t2.display().to_string()], 0);
    wait_until(&mut app, "refused format error shown", |a| !a.now.error.is_empty());
    assert_eq!(app.now.index, 0, "queue must not advance on refused format");
    assert_eq!(speaker.state.lock().unwrap().loads, 0, "refused track must not cascade to track 2");

    // Allow format so track 1 plays, then refuse volume.
    speaker.state.lock().unwrap().reject_set_uri = false;
    app.play_from(&[t1.display().to_string(), t2.display().to_string()], 0);
    wait_until(&mut app, "track 1 playing", |a| a.now.playing);
    speaker.state.lock().unwrap().reject_volume = true;
    app.set_volume_to(50);
    wait_until(&mut app, "refused volume error shown", |a| !a.now.error.is_empty());
    assert!(app.now.error.contains("refused") || app.now.error.contains("command"), "{}", app.now.error);

    // Fixed/locked volume on a receiver without volume control gives a one-sentence notice.
    let fixed = PretendReceiver::without_volume_control("uuid:fixed", "Fixed Amp");
    let net2 = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![fixed.description_url.clone()],
        ..Default::default()
    })));
    app.api.cast_inventory_over(Arc::new(net2));
    run_cmd(&mut app, "output \"Fixed Amp\"");
    wait_until(&mut app, "Fixed Amp locked volume", |a| a.casting_active() && a.volume.locked);
    app.run("playback.volumeUp", &serde_json::Value::Null);
    assert_eq!(app.notice, "This speaker does not let chiltuipa change its volume.");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn receiver_gone_while_playing_reports_and_stops() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:dropper", "Dropper");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));

    let tmp = common::base_temp().join(format!("ct47a-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let t1 = tmp.join("01 First.wav");
    common::playable_wav(&t1, &[("TIT2", "First"), ("TPE1", "Artist")]);

    run_cmd(&mut app, "output \"Dropper\"");
    wait_until(&mut app, "Dropper connected", |a| a.casting_active());
    app.play_from(&[t1.display().to_string()], 0);
    wait_until(&mut app, "playing on Dropper", |a| a.now.playing);

    speaker.state.lock().unwrap().reject_transport = true;
    speaker.shutdown();
    wait_until(&mut app, "disconnect reported", |a| !a.now.playing && !a.now.error.is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A window that plays one song on this speaker, and the folder the song is in.
fn playing_on(speaker: &PretendReceiver, name: &str) -> (App, PathBuf) {
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    let tmp = common::base_temp().join(format!("ct352-{}-{}", name.replace(' ', "-"), std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let song = tmp.join("01 First.wav");
    common::long_wav(&song, &[("TIT2", "First"), ("TPE1", "Artist")]);
    run_cmd(&mut app, &format!("output \"{name}\""));
    wait_until(&mut app, "speaker active", |a| a.casting_active());
    app.play_from(&[song.display().to_string()], 0);
    wait_until(&mut app, "playing on the speaker", |a| a.now.playing && !a.now.loading && speaker.state.lock().unwrap().playing);
    (app, tmp)
}

#[test]
fn a_speaker_that_refuses_the_stop_of_the_sleep_timer_is_told_again() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:stubborn", "Stubborn");
    let (mut app, tmp) = playing_on(&speaker, "Stubborn");
    // Chilpa asks twice for each stop, so four refusals outlast the facade's stop and the window's first one.
    speaker.state.lock().unwrap().refuse_stops = 4;
    app.api.set_sleep_timer(Some(Duration::from_millis(200)));
    wait_until(&mut app, "the end of the timer is said", |a| a.notice.starts_with("Sleep timer ended"));
    assert_eq!(app.notice, "Sleep timer ended, \"Stubborn\" was told to stop");
    wait_until(&mut app, "the speaker stops after all", |_| !speaker.state.lock().unwrap().playing);
    assert_eq!(speaker.state.lock().unwrap().stops_refused, 4);
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        app.tick();
        assert!(!app.now.playing && app.now.error.is_empty(), "{}", app.now.error);
        assert!(!app.notice.contains("did not confirm"), "{}", app.notice);
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_speaker_that_never_takes_the_stop_of_the_sleep_timer_is_named() {
    const SAID: &str = "The speaker \"Deaf Amp\" did not confirm the stop. It may still play.";
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:deaf", "Deaf Amp");
    let (mut app, tmp) = playing_on(&speaker, "Deaf Amp");
    speaker.state.lock().unwrap().refuse_stops = usize::MAX;
    app.api.set_sleep_timer(Some(Duration::from_millis(200)));
    wait_until(&mut app, "the speaker is named", |a| a.notice == SAID);
    let screen = wait_until(&mut app, "the sentence is on the screen", |a| a.now.error.is_empty());
    assert!(screen.contains("The speaker \"Deaf Amp\" did not confirm"), "{screen}");
    let refused = speaker.state.lock().unwrap().stops_refused;
    assert!((6..=8).contains(&refused), "asked a few times and not for ever: {refused}");
    // Music that is started now is left alone.
    speaker.state.lock().unwrap().refuse_stops = 0;
    app.play_from(&[tmp.join("01 First.wav").display().to_string()], 0);
    wait_until(&mut app, "playing again", |a| a.now.playing && !a.now.loading);
    drop(app);

    // The background player says the same, through its windows.
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    api.cast_inventory_over(Arc::new(net));
    let mut engine = FacadeEngine::new(api);
    let look_until = |engine: &mut FacadeEngine, what: &str, done: &mut dyn FnMut(&mut FacadeEngine) -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            engine.tick();
            engine.observe();
            if done(engine) {
                return;
            }
            assert!(Instant::now() < until, "never: {what}; {:?}", engine.api().now_playing().error);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    engine.api().cast_picker(true);
    look_until(&mut engine, "the speaker is listed", &mut |e| e.api().cast_json().contains("uuid:deaf"));
    engine.api().cast_connect("upnp", "uuid:deaf");
    look_until(&mut engine, "the speaker is chosen", &mut |e| e.api().cast_destination().is_some());
    engine.api().play_from(&[tmp.join("01 First.wav").display().to_string()], 0);
    look_until(&mut engine, "it plays", &mut |e| e.api().now_playing().playing && !e.api().awaiting_audio() && speaker.state.lock().unwrap().playing);
    speaker.state.lock().unwrap().refuse_stops = usize::MAX;
    engine.api().set_sleep_timer(Some(Duration::from_millis(400)));
    look_until(&mut engine, "the player names the speaker", &mut |e| &*e.observe().sound.station_said == SAID);
    speaker.state.lock().unwrap().refuse_stops = 0;
    drop(engine);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_speaker_that_played_nothing_is_not_named_at_the_end_of_the_sleep_timer() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:idle", "Idle Amp");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));
    run_cmd(&mut app, "output \"Idle Amp\"");
    wait_until(&mut app, "speaker active", |a| a.casting_active());
    speaker.state.lock().unwrap().refuse_stops = usize::MAX;
    app.api.set_sleep_timer(Some(Duration::from_millis(200)));
    wait_until(&mut app, "the end of the timer is said", |a| a.notice.starts_with("Sleep timer ended"));
    assert_eq!(app.notice, "Sleep timer ended");
    wait_until(&mut app, "the speaker refused", |_| speaker.state.lock().unwrap().stops_refused >= 2);
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        app.tick();
        assert!(!app.notice.contains("Idle Amp"), "{}", app.notice);
        std::thread::sleep(Duration::from_millis(20));
    }
    let refused = speaker.state.lock().unwrap().stops_refused;
    // One when it was connected, and two for each of the two stops; to be told again would be two more.
    assert!(refused <= 5, "not told again: {refused}");
}

#[test]
fn output_by_name_explains_unknown_and_doubled_names() {
    let _turn = common::turn();
    let hall_a = PretendReceiver::new("uuid:hall-a", "Hall");
    let hall_b = PretendReceiver::new("uuid:hall-b", "Hall");
    let bedroom = PretendReceiver::new("uuid:bedroom", "Bedroom");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![hall_a.description_url.clone(), hall_b.description_url.clone(), bedroom.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net));

    // Unknown name lists available outputs and speakers.
    run_cmd(&mut app, "output \"Attic\"");
    wait_until(&mut app, "unknown name error", |a| a.notice.contains("No output named \"Attic\""));
    assert!(app.notice.contains("Bedroom") && app.notice.contains("Hall"), "{}", app.notice);

    // Doubled name names the ambiguity and lists what there is.
    run_cmd(&mut app, "output \"Hall\"");
    wait_until(&mut app, "doubled name error", |a| a.notice.contains("more than one output"));
    assert!(app.notice.contains("Hall") && app.notice.contains("Bedroom"), "{}", app.notice);

    // Unique name selects and connects.
    run_cmd(&mut app, "output \"Bedroom\"");
    wait_until(&mut app, "Bedroom connected", |a| a.casting_active() && a.device.0 == "Bedroom");
}

#[test]
fn radio_and_server_song_share_speaker_with_single_owner_handoff() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new_sonos("uuid:RINCON_RADIOCAST01", "Den Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let (station_url, stop_stream) = spawn_radio_stream();

    let mut app = common::app(true, false);
    app.api.start_servers();
    app.servers_rest = Duration::ZERO;
    app.api.cast_inventory_over(Arc::new(net));
    run_cmd(&mut app, "output \"Den Sonos\"");
    wait_until(&mut app, "Den Sonos active", |a| a.casting_active());

    // Starting radio while on a Sonos speaker sends Sonos's stream URI directly (never 127.0.0.1 relay).
    app.radio_play_address(&station_url, Some("Test Radio".into())).unwrap();
    wait_until(&mut app, "radio playing on Den Sonos", |a| {
        a.casting_active() && a.radio_active() && a.now.live && speaker.state.lock().unwrap().loads >= 1
    });
    let st = speaker.state.lock().unwrap();
    let expected_sonos = format!("x-rincon-mp3radio://{}", station_url.strip_prefix("http://").unwrap());
    assert_eq!(st.uri, expected_sonos, "expected Sonos radio URI, got {}", st.uri);
    assert!(st.metadata.contains("DLNA.ORG_OP=00"), "live flags missing: {}", st.metadata);
    drop(st);

    // Playing a Subsonic music server song (206 + Content-Range) stops radio on the speaker FIRST
    // and sends original bytes to the same speaker with zero gap in casting_active().
    let tmp = common::base_temp().join(format!("ct47a-srv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let wav_path = tmp.join("srv.wav");
    common::playable_wav(&wav_path, &[("TIT2", "Server Track"), ("TPE1", "Srv Band")]);
    let wav_bytes = std::fs::read(&wav_path).unwrap();
    let server_addr = start_ranged_subsonic(wav_bytes.clone());

    app.open_servers();
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Char('1'));
    wait_until(&mut app, "server address step", |a| a.servers_page.as_ref().is_some_and(|p| p.step.name == "address" && !p.step.busy));
    for c in server_addr.chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    wait_until(&mut app, "server signin step", |a| a.servers_page.as_ref().is_some_and(|p| p.step.name == "signin" && !p.step.busy));
    for c in "lab\tlab-password".chars() {
        press(&mut app, if c == '\t' { KeyCode::Tab } else { KeyCode::Char(c) });
    }
    press(&mut app, KeyCode::Enter);
    wait_until(&mut app, "server question after signin", |a| {
        a.servers_page.as_ref().is_some_and(|p| !p.step.busy && matches!(p.step.name.as_str(), "done" | "idle" | "libraries" | "password"))
    });
    if app.servers_page.as_ref().is_some_and(|p| p.step.name == "password") {
        press(&mut app, KeyCode::Char('y'));
    }
    wait_until(&mut app, "server libraries or done", |a| {
        !a.api.servers().is_empty()
            || a.servers_page.as_ref().is_some_and(|p| !p.step.busy && matches!(p.step.name.as_str(), "done" | "idle" | "libraries"))
    });
    if app.servers_page.as_ref().is_some_and(|p| p.step.name == "libraries") {
        press(&mut app, KeyCode::Enter);
    }
    wait_until(&mut app, "server track in search/albums", |a| {
        let id = a.api.albums(50, 0).iter().find(|al| al.title == "Srv Album").map_or(0, |al| al.id);
        id != 0 && !a.api.album_tracks(id).is_empty()
    });
    let al_id = app.api.albums(50, 0).into_iter().find(|al| al.title == "Srv Album").unwrap().id;
    let tracks = app.api.album_tracks(al_id);
    if app.servers_page.is_some() {
        press(&mut app, KeyCode::Esc);
    }
    app.play_from(&[tracks[0].path.clone()], 0);
    assert!(app.casting_active(), "speaker selection must stay active across station -> song handoff");
    wait_until(&mut app, "speaker received server song bytes", |a| {
        a.now.playing && speaker.state.lock().unwrap().bytes == wav_bytes
    });
    stop_stream.store(true, Ordering::Release);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(unix)]
#[test]
fn attached_window_controls_speaker_and_new_start_does_not_reconnect() {
    let turn = common::turn();
    let speaker = PretendReceiver::new("uuid:attach-sonos", "Attached Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let music = turn.join("music-attach");
    std::fs::create_dir_all(&music).unwrap();
    let t1 = music.join("01 Attach.wav");
    common::playable_wav(&t1, &[("TIT2", "Attach Track"), ("TPE1", "Player Band")]);
    let t1_bytes = std::fs::read(&t1).unwrap();

    let mut player_api = chiltuipa::services::new_facade();
    player_api.use_output_as_chosen("file:capture");
    player_api.cast_inventory_over(Arc::new(net.clone()));
    let runtime = turn.join("rt");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "spk-attach").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 91);
    cfg.poll_playing = Duration::from_millis(50);
    cfg.poll_idle = Duration::from_millis(100);
    let host = Host::start(listener, move || FacadeEngine::new(player_api), cfg).unwrap();

    let remote = RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
    let mut win_api = chiltuipa::services::new_facade();
    common::no_network(&mut win_api);
    let mut app = App::with_playback(win_api, common::terminal(true, false), true, Playback::remote(remote));

    let calls_before = net.total_discovery_calls();
    app.open_outputs();
    let screen = wait_until(&mut app, "attached window lists Attached Sonos", |a| a.cast_status_text_contains("Attached Sonos"));
    assert!(screen.contains("Attached Sonos"), "{screen}");
    assert!(net.total_discovery_calls() > calls_before, "attached window must trigger player search");
    wait_for_search(&mut app, &net);

    move_to_label(&mut app, "Attached Sonos");
    press(&mut app, KeyCode::Enter);
    let bar = wait_until(&mut app, "attached window shows Attached Sonos active", |a| a.casting_active() && a.device.0 == "Attached Sonos");
    assert!(bar.contains("Attached Sonos"), "{bar}");
    press(&mut app, KeyCode::Esc);

    let after_close = net.total_discovery_calls();
    app.play_from(&[t1.display().to_string()], 0);
    wait_until(&mut app, "attached playback sends bytes to speaker", |a| {
        a.now.playing && speaker.state.lock().unwrap().bytes == t1_bytes
    });
    assert_eq!(net.total_discovery_calls(), after_close, "no discovery while :outputs is closed");

    // Switching to radio on the speaker from attached window plays the station on the speaker.
    let (station_url, stop_stream) = spawn_radio_stream();
    app.radio_play_address(&station_url, Some("Attached Radio".into())).unwrap();
    wait_until(&mut app, "attached radio plays on speaker", |a| {
        a.now.playing && a.now.live && speaker.state.lock().unwrap().uri == station_url
    });

    // Pause, resume (starts live again), and volume through attached window during radio.
    wait_until(&mut app, "attached volume unlocked", |a| !a.volume.locked && a.volume.percent == 68);
    app.set_paused(true);
    wait_until(&mut app, "attached pause", |a| a.now.paused && !speaker.state.lock().unwrap().playing);
    let loads_before_resume = speaker.state.lock().unwrap().loads;
    app.set_paused(false);
    wait_until(&mut app, "attached resume", |a| {
        a.now.playing && !a.now.paused && speaker.state.lock().unwrap().loads > loads_before_resume
    });
    app.set_volume_to(45);
    wait_until(&mut app, "attached volume", |_| speaker.state.lock().unwrap().volume == 45);

    // Return to computer output via `:output` in attached window.
    let capture = std::env::temp_dir().join("chilpa-capture.raw");
    let _ = std::fs::remove_file(&capture);
    run_cmd(&mut app, "output \"Write to a file\"");
    wait_until(&mut app, "attached window back on computer output", |a| !a.casting_active() && a.now.playing && capture.exists());
    stop_stream.store(true, Ordering::Release);

    drop(app);
    host.handle().shutdown(true);
    assert_eq!(host.wait().reason, EndReason::Requested);

    // New start must NOT reconnect to a speaker by itself.
    let fresh_api = chiltuipa::services::new_facade();
    assert!(fresh_api.cast_destination().is_none(), "a new start must not reconnect to a speaker");
}

#[test]
fn screen_reader_and_offline_mode_behave_clearly() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:sr", "Screen Reader Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(false, false);
    app.api.cast_inventory_over(Arc::new(net.clone()));
    app.reader.on = true;

    app.open_outputs();
    let screen = wait_until(&mut app, "reader mode shows speaker", |a| a.cast_status_text_contains("Screen Reader Sonos"));
    assert!(screen.contains("Screen Reader Sonos"), "{screen}");
    let drawn: Vec<char> = screen.chars().filter(|c| matches!(c, '\u{2500}'..='\u{25ff}' | '\u{2800}'..='\u{28ff}' | '·' | '→')).collect();
    assert!(drawn.is_empty(), "screen reader page must have no drawing chars {drawn:?}:\n{screen}");
    // Stepping onto the speaker row with `j` speaks it in the reader's place, and Enter speaks the choice notice.
    press(&mut app, KeyCode::Home);
    // The speaker can be the first row already: then no `j` is pressed, and this is the screen that speaks it.
    let mut spoken_screen = common::settle(&mut app, 100, 30);
    let count = app.outputs.as_ref().unwrap().count();
    for _ in 0..count {
        if app.outputs.as_ref().and_then(|p| p.current()).is_some_and(|i| i.label == "Screen Reader Sonos") {
            break;
        }
        press(&mut app, KeyCode::Char('j'));
        spoken_screen = common::settle(&mut app, 100, 30);
    }
    assert_eq!(app.outputs.as_ref().and_then(|p| p.current()).map(|i| i.label.as_str()), Some("Screen Reader Sonos"));
    let place = app.reader.place;
    let spoken_row: String = spoken_screen
        .lines()
        .skip(usize::from(place.y))
        .take(usize::from(place.height))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(spoken_row.contains("Screen Reader Sonos"), "reader must speak speaker row: {spoken_row:?}");
    let before_enter = Instant::now();
    press(&mut app, KeyCode::Enter);
    assert!(before_enter.elapsed() < Duration::from_millis(150), "Enter on speaker must not wait on the window thread");
    let after_enter = common::settle(&mut app, 100, 30);
    assert!(after_enter.contains("Switching output to") || after_enter.contains("Now using"), "{after_enter}");
    wait_until(&mut app, "reader connected", |a| a.casting_active());
    press(&mut app, KeyCode::Esc);

    // Narrow windows (40x12 and 24x10): page and player bar fit without panicking or overflowing.
    app.open_outputs();
    for (w, h) in [(40u16, 12u16), (24u16, 10u16)] {
        let mut narrow = Terminal::new(TestBackend::new(w, h)).unwrap();
        narrow.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
        let out = common::text(narrow.backend());
        assert!(out.contains("Outputs"), "narrow {w}x{h} missing header:\n{out}");
        let cursor = narrow.backend().cursor_position();
        assert!(cursor.x < w && cursor.y < h, "narrow {w}x{h} cursor out of bounds: {cursor:?}");
    }
    press(&mut app, KeyCode::Esc);

    // Disconnect and switch to offline mode: discovery must not run.
    let net_off = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app2 = common::app(false, false);
    app2.api.cast_inventory_over(Arc::new(net_off.clone()));
    app2.api.adjust("integrations.offline", "true");
    assert!(app2.api.offline());

    app2.open_outputs();
    let offline_screen = common::settle(&mut app2, 100, 30);
    assert!(offline_screen.contains("offline mode"), "{offline_screen}");
    assert_eq!(net_off.total_discovery_calls(), 0, "discovery must stay off in offline mode");
    press(&mut app2, KeyCode::Esc);

    run_cmd(&mut app2, "output \"Screen Reader Sonos\"");
    assert_eq!(net_off.total_discovery_calls(), 0, ":output must not search in offline mode");
    assert!(app2.notice.contains("Offline mode"), "{}", app2.notice);
}

trait OutputTextExt {
    fn cast_status_text_contains(&mut self, needle: &str) -> bool;
}

impl OutputTextExt for App {
    fn cast_status_text_contains(&mut self, needle: &str) -> bool {
        let Some(page) = &mut self.outputs else { return false };
        let (lines, _) = page.lines(40);
        lines.iter().any(|l| match l {
            chilpa_chiltuipa_outputs::Line::Row { text, marks, .. } => text.contains(needle) || marks.contains(needle),
            chilpa_chiltuipa_outputs::Line::Note(n) | chilpa_chiltuipa_outputs::Line::Heading(n) => n.contains(needle),
        })
    }
}

fn start_ranged_subsonic(wav: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let wav = wav.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                let mut range = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
                        let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
                        range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
                if endpoint == "stream" || endpoint == "download" {
                    let (start, end) = match range {
                        Some((a, b)) => (a.min(wav.len()), b.unwrap_or(wav.len().saturating_sub(1)).min(wav.len().saturating_sub(1))),
                        None => {
                            let h = format!("HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wav.len());
                            let _ = stream.write_all(h.as_bytes());
                            if !first.starts_with("HEAD") {
                                let _ = stream.write_all(&wav);
                            }
                            return;
                        }
                    };
                    let slice = &wav[start..=end];
                    let h = format!("HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wav.len(), slice.len());
                    let _ = stream.write_all(h.as_bytes());
                    let _ = stream.write_all(slice);
                    return;
                }
                let ok = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let reply = match endpoint {
                    "ping" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#),
                    "getMusicFolders" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#),
                    "getAlbumList2" | "getAlbumList" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al1","name":"Srv Album","artist":"Srv Band","songCount":1,"duration":1}]}}}"#),
                    "getAlbum" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al1","name":"Srv Album","artist":"Srv Band","song":[{"id":"tr1","title":"Server Track","album":"Srv Album","artist":"Srv Band","albumId":"al1","duration":1,"track":1,"suffix":"wav"}]}}}"#),
                    "getArtists" | "getIndexes" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artists":{"index":[{"name":"S","artist":[{"id":"ar1","name":"Srv Band","albumCount":1}]}]},"indexes":{"index":[{"name":"S","artist":[{"id":"ar1","name":"Srv Band"}]}]}}}"#),
                    "getArtist" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artist":{"id":"ar1","name":"Srv Band","album":[{"id":"al1","name":"Srv Album","artist":"Srv Band","songCount":1}]}}}"#),
                    "getPlaylists" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[]}}}"#),
                    "getScanStatus" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":1}}}"#),
                    "getOpenSubsonicExtensions" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#),
                    "getLicense" => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#),
                    _ => ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#),
                };
                let _ = stream.write_all(reply.as_bytes());
            });
        }
    });
    addr
}

fn spawn_radio_stream() -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let s = Arc::clone(&stop);
    // Valid 8 kHz 16-bit stereo WAV header with a long data size so Symphonia starts playing immediately.
    let mut wav_header = Vec::with_capacity(44);
    let data_bytes: u32 = 8000 * 4 * 60;
    wav_header.extend_from_slice(b"RIFF");
    wav_header.extend_from_slice(&(data_bytes + 36).to_le_bytes());
    wav_header.extend_from_slice(b"WAVEfmt ");
    wav_header.extend_from_slice(&16u32.to_le_bytes());
    wav_header.extend_from_slice(&1u16.to_le_bytes());
    wav_header.extend_from_slice(&2u16.to_le_bytes());
    wav_header.extend_from_slice(&8000u32.to_le_bytes());
    wav_header.extend_from_slice(&(8000u32 * 4).to_le_bytes());
    wav_header.extend_from_slice(&4u16.to_le_bytes());
    wav_header.extend_from_slice(&16u16.to_le_bytes());
    wav_header.extend_from_slice(b"data");
    wav_header.extend_from_slice(&data_bytes.to_le_bytes());
    std::thread::spawn(move || {
        while !s.load(Ordering::Acquire) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let s = Arc::clone(&s);
            let wav_header = wav_header.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nicy-name: Test Radio\r\n\r\n");
                let _ = stream.write_all(&wav_header);
                let chunk = vec![0u8; 1600];
                for _ in 0..200 {
                    if s.load(Ordering::Acquire) || stream.write_all(&chunk).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            });
        }
    });
    (format!("http://127.0.0.1:{port}/live.wav"), stop)
}

#[cfg(unix)]
fn start_attached_player(
    runtime_name: &str,
    net: TestNetwork,
) -> (Host, App, PathBuf) {
    let runtime = common::base_temp().join(format!("ct47a-rt-{runtime_name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime);
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "spk").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut player_api = chiltuipa::services::new_facade();
    player_api.use_output_as_chosen("file:capture");
    player_api.cast_inventory_over(Arc::new(net));
    let mut cfg = Config::new("test", 99);
    cfg.poll_playing = Duration::from_millis(40);
    cfg.poll_idle = Duration::from_millis(80);
    let host = Host::start(listener, move || FacadeEngine::new(player_api), cfg).unwrap();
    let remote = RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
    let mut win_api = chiltuipa::services::new_facade();
    common::no_network(&mut win_api);
    let app = App::with_playback(win_api, common::terminal(true, false), true, Playback::remote(remote));
    (host, app, runtime)
}

fn remember_speaker(speaker: &PretendReceiver, name: &str) {
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app0 = common::app(true, false);
    app0.api.cast_inventory_over(Arc::new(net));
    app0.open_outputs();
    wait_until(&mut app0, "speaker remembered", |a| a.cast_status_text_contains(name));
    press(&mut app0, KeyCode::Esc);
    drop(app0);
    let stored = PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap())
        .join("chilpa")
        .join("network-endpoints.json");
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if std::fs::read_to_string(&stored).is_ok_and(|s| s.contains(name)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn attached_window_output_command_waits_for_discovery_and_older_player_ends_in_sentence() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:undiscovered", "Speaker");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        delayed_search_url: Some((speaker.description_url.clone(), Duration::from_millis(180))),
        ..Default::default()
    })));
    let (host, mut app, runtime) = start_attached_player("pt1", net);

    // `:outputs` was never opened; `:output "Speaker"` must wait for discovery and connect.
    run_cmd(&mut app, "output \"Speaker\"");
    app.tick();
    assert!(!app.notice.contains("No output named"), "must not fail before player answers CastWatch: {:?}", app.notice);
    wait_until(&mut app, "attached window connects to newly discovered speaker", |a| {
        a.casting_active() && a.device.0 == "Speaker"
    });

    drop(app);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);

    // An older player that replies Unsupported to CastWatch must still end in a sentence.
    let rt_old = common::base_temp().join(format!("ct47a-pt1-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rt_old);
    std::fs::create_dir_all(&rt_old).unwrap();
    std::fs::set_permissions(&rt_old, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths_old = SocketPaths::new(Some(&rt_old), "spk-old").unwrap();
    let listener_old = Listener::bind(&paths_old, Policy::current(), TestLock).unwrap();
    let stop_old = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop_old);
    let srv = std::thread::spawn(move || {
        let waker = chilpa_chiltuipa_remote::unix::Waker::new().unwrap();
        if let Ok(Some(mut stream)) = listener_old.accept_or_wake(&waker) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = chilpa_chiltuipa_remote::read_frame(&mut stream);
            let _ = chilpa_chiltuipa_remote::write_frame(
                &mut stream,
                &chilpa_chiltuipa_remote::Message::Welcome {
                    protocol: chilpa_chiltuipa_remote::CURRENT,
                    build: "old".into(),
                    player_run: 1,
                    library: None,
                },
            );
            while !stop_srv.load(Ordering::Acquire) {
                match chilpa_chiltuipa_remote::read_frame(&mut stream) {
                    Ok(Some(chilpa_chiltuipa_remote::Message::Subscribe { .. })) => {
                        let _ = chilpa_chiltuipa_remote::write_frame(
                            &mut stream,
                            &chilpa_chiltuipa_remote::Message::SnapshotBegin {
                                seq: 1,
                                now_playing: None,
                                transport: chilpa_chiltuipa_remote::Transport { playing: false, paused: false, position_ms: 0, rate_milli: 1000 },
                                volume: 1000,
                                outputs: vec![],
                                library_rev: 1,
                                queue_len: 0,
                                current: None,
                                shuffle: false,
                                stop_after: false,
                                repeat: chilpa_chiltuipa_remote::RepeatMode::Off,
                                sound: Default::default(),
                                server_setup: Default::default(),
                                servers: Default::default(),
                            },
                        );
                        let _ = chilpa_chiltuipa_remote::write_frame(&mut stream, &chilpa_chiltuipa_remote::Message::SnapshotEnd);
                    }
                    Ok(Some(chilpa_chiltuipa_remote::Message::Command { req, .. })) => {
                        let _ = chilpa_chiltuipa_remote::write_frame(
                            &mut stream,
                            &chilpa_chiltuipa_remote::Message::Done {
                                req,
                                result: chilpa_chiltuipa_remote::CmdResult::Err { code: chilpa_chiltuipa_remote::Code::Unsupported, args: vec![] },
                            },
                        );
                    }
                    Ok(Some(chilpa_chiltuipa_remote::Message::Ping { n })) => {
                        let _ = chilpa_chiltuipa_remote::write_frame(&mut stream, &chilpa_chiltuipa_remote::Message::Pong { n });
                    }
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
        }
    });
    let remote_old = RemotePlayer::connect(&paths_old, "test", Duration::from_secs(5)).unwrap();
    let mut win_api_old = chiltuipa::services::new_facade();
    common::no_network(&mut win_api_old);
    let mut app_old = App::with_playback(win_api_old, common::terminal(true, false), true, Playback::remote(remote_old));
    run_cmd(&mut app_old, "output \"Speaker\"");
    wait_until(&mut app_old, "older player ends lookup in a sentence", |a| !a.busy());
    assert!(!app_old.notice.is_empty() && !app_old.notice.contains("Looking for output"), "{:?}", app_old.notice);
    stop_old.store(true, Ordering::Release);
    drop(app_old);
    let _ = srv.join();
    let _ = std::fs::remove_dir_all(&rt_old);
}

#[cfg(unix)]
#[test]
fn late_speaker_description_withdrawn_when_local_output_chosen() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:late-sonos", "Late Sonos");
    remember_speaker(&speaker, "Late Sonos");

    let tmp = common::base_temp().join(format!("ct47a-pt2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let t1 = tmp.join("01 Local.wav");
    common::long_wav(&t1, &[("TIT2", "Local Track"), ("TPE1", "Local Band")]);

    // Own mode: speaker description answers late (450 ms).
    let net_own = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(450),
        ..Default::default()
    })));
    let mut app_own = common::app(true, false);
    app_own.api.cast_inventory_over(Arc::new(net_own));
    app_own.play_from(&[t1.display().to_string()], 0);
    wait_until(&mut app_own, "own local playback started", |a| a.now.playing);

    app_own.open_outputs();
    wait_until(&mut app_own, "Late Sonos listed", |a| a.cast_status_text_contains("Late Sonos"));
    move_to_label(&mut app_own, "Late Sonos");
    press(&mut app_own, KeyCode::Enter);
    move_to_label(&mut app_own, "Write to a file");
    press(&mut app_own, KeyCode::Enter);
    assert!(app_own.now.playing, "choosing local output must not interrupt local playback");
    press(&mut app_own, KeyCode::Esc);

    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        app_own.tick();
        assert!(!app_own.casting_active(), "speaker must not take over after local output was chosen");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app_own.now.playing && app_own.device.0 == "Write to a file");
    drop(app_own);
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let conf = std::fs::read_to_string(
        PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("chilpa/settings.conf"),
    )
    .unwrap_or_default();
    assert!(
        conf.lines().any(|l| l == "output = file:capture"),
        "withdrawing waiting speaker must store local output choice: {conf:?}"
    );

    // Remote mode: same scenario through player host.
    let net_rem = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(450),
        ..Default::default()
    })));
    let (host, mut app_rem, runtime) = start_attached_player("pt2", net_rem);
    app_rem.play_from(&[t1.display().to_string()], 0);
    wait_until(&mut app_rem, "remote local playback started", |a| a.now.playing);

    app_rem.open_outputs();
    wait_until(&mut app_rem, "Late Sonos listed in remote", |a| a.cast_status_text_contains("Late Sonos"));
    move_to_label(&mut app_rem, "Late Sonos");
    press(&mut app_rem, KeyCode::Enter);
    move_to_label(&mut app_rem, "Write to a file");
    press(&mut app_rem, KeyCode::Enter);
    press(&mut app_rem, KeyCode::Esc);

    let deadline = Instant::now() + Duration::from_millis(750);
    while Instant::now() < deadline {
        app_rem.tick();
        assert!(!app_rem.casting_active(), "speaker must not take over in player after local output was chosen");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app_rem.now.playing && app_rem.device.0 == "Write to a file");

    drop(app_rem);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(unix)]
#[test]
fn attached_unreachable_speaker_clears_error_when_playing_locally_and_shows_later_notice() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:dead-sonos", "Dead Sonos");
    remember_speaker(&speaker, "Dead Sonos");
    speaker.shutdown();

    let tmp = common::base_temp().join(format!("ct47a-pt3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let t1 = tmp.join("01 Local.wav");
    common::playable_wav(&t1, &[("TIT2", "Local Track"), ("TPE1", "Local Band")]);

    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        fail_describe: true,
        ..Default::default()
    })));
    let (host, mut app, runtime) = start_attached_player("pt3", net);

    app.open_outputs();
    wait_until(&mut app, "Dead Sonos listed", |a| a.cast_status_text_contains("Dead Sonos"));
    move_to_label(&mut app, "Dead Sonos");
    press(&mut app, KeyCode::Enter);
    wait_until(&mut app, "unreachable speaker notice shown", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    press(&mut app, KeyCode::Esc);

    app.play_from(&[t1.display().to_string()], 0);
    wait_until(&mut app, "playing locally after unreachable speaker", |a| a.now.playing);
    assert!(app.now.error.is_empty(), "cast error leaked into now.error: {:?}", app.now.error);

    app.run("playback.loop", &serde_json::Value::Null);
    let mut screen = Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let drawn = common::text(screen.backend());
    assert!(drawn.contains("The loop is not in the background player yet"), "later notice hidden:\n{drawn}");

    drop(app);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(unix)]
#[test]
fn output_command_switches_known_output_without_searching() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:known-sonos", "Known Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app = common::app(true, false);
    app.api.cast_inventory_over(Arc::new(net.clone()));
    // Chilpa lists the outputs in the background: one that is not known yet is looked for, and rightly so.
    wait_until(&mut app, "the outputs are listed", |a| a.api.outputs_listed());

    // Local output with :outputs closed must switch immediately without searching.
    run_cmd(&mut app, "output \"Write to a file\"");
    assert_eq!(net.total_discovery_calls(), 0, "local :output must not trigger speaker search");
    assert!(!app.notice.contains("Looking for output"), "{:?}", app.notice);
    assert!(!app.busy(), "local :output must resolve immediately");

    // Discover speaker once, close :outputs, then switch to it by name without searching.
    app.open_outputs();
    wait_until(&mut app, "Known Sonos discovered", |a| a.cast_status_text_contains("Known Sonos"));
    wait_for_search(&mut app, &net);
    press(&mut app, KeyCode::Esc);
    let calls_before = net.total_discovery_calls();

    run_cmd(&mut app, "output \"Known Sonos\"");
    assert_eq!(net.total_discovery_calls(), calls_before, "already-seen speaker must switch without searching");
    assert!(!app.notice.contains("Looking for output"), "{:?}", app.notice);
    wait_until(&mut app, "Known Sonos active", |a| a.casting_active() && a.device.0 == "Known Sonos");
    drop(app);

    // Remote mode: known local output and already-seen speaker also switch without triggering discovery.
    let net_rem = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let (host, mut app_rem, runtime) = start_attached_player("note1-rem", net_rem.clone());
    common::settle(&mut app_rem, 80, 24);
    run_cmd(&mut app_rem, "output \"Write to a file\"");
    assert_eq!(net_rem.total_discovery_calls(), 0, "remote local :output must not trigger discovery");
    assert!(!app_rem.notice.contains("Looking for output"), "{:?}", app_rem.notice);
    assert!(!app_rem.busy(), "remote local :output must resolve immediately");

    app_rem.open_outputs();
    wait_until(&mut app_rem, "Known Sonos discovered in remote", |a| a.cast_status_text_contains("Known Sonos"));
    wait_for_search(&mut app_rem, &net_rem);
    press(&mut app_rem, KeyCode::Esc);
    let rem_calls_before = net_rem.total_discovery_calls();
    run_cmd(&mut app_rem, "output \"Known Sonos\"");
    assert_eq!(net_rem.total_discovery_calls(), rem_calls_before, "remote already-seen speaker must switch without searching");
    assert!(!app_rem.notice.contains("Looking for output"), "{:?}", app_rem.notice);
    wait_until(&mut app_rem, "Known Sonos active in remote", |a| a.casting_active() && a.device.0 == "Known Sonos");

    drop(app_rem);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
}

#[cfg(unix)]
#[test]
fn restarted_player_resumes_discovery_when_outputs_open() {
    let _turn = common::turn();
    let s1 = PretendReceiver::new("uuid:first-sonos", "First Sonos");
    let s2 = PretendReceiver::new("uuid:restarted-sonos", "Restarted Sonos");
    let net1 = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![s1.description_url.clone()],
        ..Default::default()
    })));
    let net2 = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![s2.description_url.clone()],
        ..Default::default()
    })));

    let (host1, mut app, rt1) = start_attached_player("note2-1", net1);
    app.open_outputs();
    wait_until(&mut app, "first speaker listed", |a| a.cast_status_text_contains("First Sonos"));

    // Start replacement player host and connect a fresh RemotePlayer for it.
    let rt2 = common::base_temp().join(format!("ct47a-note2-2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rt2);
    std::fs::create_dir_all(&rt2).unwrap();
    std::fs::set_permissions(&rt2, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths2 = SocketPaths::new(Some(&rt2), "spk2").unwrap();
    let listener2 = Listener::bind(&paths2, Policy::current(), TestLock).unwrap();
    let mut player_api2 = chiltuipa::services::new_facade();
    player_api2.use_output_as_chosen("file:capture");
    player_api2.cast_inventory_over(Arc::new(net2.clone()));
    let mut cfg2 = Config::new("test", 100);
    cfg2.poll_playing = Duration::from_millis(40);
    cfg2.poll_idle = Duration::from_millis(80);
    let host2 = Host::start(listener2, move || FacadeEngine::new(player_api2), cfg2).unwrap();
    let remote2 = RemotePlayer::connect(&paths2, "test", Duration::from_secs(5)).unwrap();

    app.inject_restart_for_test(remote2);
    wait_until(&mut app, "open :outputs searches again after restart", |a| {
        a.cast_status_text_contains("Restarted Sonos")
    });
    assert!(net2.total_discovery_calls() > 0, "new player must receive CastWatch after restart");

    drop(app);
    host1.handle().shutdown(false);
    let _ = host1.wait();
    host2.handle().shutdown(false);
    let _ = host2.wait();
    let _ = std::fs::remove_dir_all(&rt1);
    let _ = std::fs::remove_dir_all(&rt2);
}

#[cfg(unix)]
#[test]
fn radio_keeps_playing_until_speaker_takes_over_and_survives_unreachable_speaker() {
    let _turn = common::turn();
    let (station_url, stop_stream) = spawn_radio_stream();
    let unreachable = PretendReceiver::new("uuid:radio-dead", "Dead Radio Sonos");
    remember_speaker(&unreachable, "Dead Radio Sonos");
    unreachable.shutdown();

    let speaker = PretendReceiver::new("uuid:radio-late", "Radio Late Sonos");
    remember_speaker(&speaker, "Radio Late Sonos");

    // 1. Own mode: unreachable speaker leaves radio playing on computer and reports one sentence.
    let net_fail = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(200),
        fail_describe: true,
        ..Default::default()
    })));
    let mut app_own = common::app(true, false);
    app_own.api.cast_inventory_over(Arc::new(net_fail));
    app_own.radio_play_address(&station_url, Some("Test Radio".into())).unwrap();
    wait_until(&mut app_own, "own radio playing", |a| a.now.playing && a.now.live);

    app_own.open_outputs();
    wait_until(&mut app_own, "Dead Radio Sonos listed", |a| a.cast_status_text_contains("Dead Radio Sonos"));
    move_to_label(&mut app_own, "Dead Radio Sonos");
    press(&mut app_own, KeyCode::Enter);
    assert!(app_own.now.playing && app_own.now.live, "radio must keep playing while waiting for speaker");
    wait_until(&mut app_own, "unreachable sentence shown", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    assert!(app_own.now.playing && app_own.now.live, "radio must keep playing when speaker is unreachable");
    press(&mut app_own, KeyCode::Esc);

    // 2. Own mode: reachable speaker takes over directly with the resolved station URL and clears relay.
    let net_ok = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(200),
        ..Default::default()
    })));
    app_own.api.cast_inventory_over(Arc::new(net_ok));
    app_own.open_outputs();
    wait_until(&mut app_own, "Radio Late Sonos listed again", |a| a.cast_status_text_contains("Radio Late Sonos"));
    move_to_label(&mut app_own, "Radio Late Sonos");
    press(&mut app_own, KeyCode::Enter);
    wait_until(&mut app_own, "speaker took over radio", |a| {
        a.casting_active()
            && a.radio_active()
            && a.now.live
            && speaker.state.lock().unwrap().loads == 1
            && !a.api.queue_paths().iter().any(|p| chiltuipa::radio::is_relay_address(p))
    });
    assert!(!app_own.api.queue_paths().iter().any(|p| chiltuipa::radio::is_relay_address(p)), "relay must be removed from queue");
    assert_eq!(speaker.state.lock().unwrap().uri, station_url);
    assert!(speaker.state.lock().unwrap().metadata.contains("DLNA.ORG_OP=00"));
    drop(app_own);

    // 3. Remote mode: unreachable leaves radio playing with one sentence; reachable takes over directly.
    let net_rem_fail = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(200),
        fail_describe: true,
        ..Default::default()
    })));
    let (host_f, mut app_f, rt_f) = start_attached_player("note3-fail", net_rem_fail);
    app_f.radio_play_address(&station_url, Some("Test Radio".into())).unwrap();
    wait_until(&mut app_f, "remote radio playing", |a| a.now.playing && a.now.live);
    app_f.open_outputs();
    wait_until(&mut app_f, "Dead Radio Sonos listed remote fail", |a| a.cast_status_text_contains("Dead Radio Sonos"));
    move_to_label(&mut app_f, "Dead Radio Sonos");
    press(&mut app_f, KeyCode::Enter);
    wait_until(&mut app_f, "remote unreachable sentence", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    assert!(app_f.now.playing && app_f.now.live, "remote radio must keep playing on unreachable speaker");
    assert!(app_f.now.error.is_empty(), "now.error must stay clear on unreachable speaker: {:?}", app_f.now.error);
    drop(app_f);
    host_f.handle().shutdown(false);
    let _ = host_f.wait();
    let _ = std::fs::remove_dir_all(&rt_f);

    let net_rem_ok = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(200),
        ..Default::default()
    })));
    let (host_ok, mut app_ok, rt_ok) = start_attached_player("note3-ok", net_rem_ok);
    app_ok.radio_play_address(&station_url, Some("Test Radio".into())).unwrap();
    wait_until(&mut app_ok, "remote radio playing before takeover", |a| a.now.playing && a.now.live);
    app_ok.open_outputs();
    wait_until(&mut app_ok, "Radio Late Sonos listed remote ok", |a| a.cast_status_text_contains("Radio Late Sonos"));
    move_to_label(&mut app_ok, "Radio Late Sonos");
    press(&mut app_ok, KeyCode::Enter);
    wait_until(&mut app_ok, "remote speaker took over radio", |a| {
        a.casting_active() && a.now.live && speaker.state.lock().unwrap().loads == 2
    });
    assert_eq!(speaker.state.lock().unwrap().uri, station_url);
    drop(app_ok);
    host_ok.handle().shutdown(false);
    let _ = host_ok.wait();
    let _ = std::fs::remove_dir_all(&rt_ok);

    stop_stream.store(true, Ordering::Release);
}

#[cfg(unix)]
#[test]
fn attached_window_local_output_switch_waits_for_player_confirmation() {
    let _turn = common::turn();
    let net = TestNetwork::default();
    let (host, mut app, runtime) = start_attached_player("nb", net);
    let until = Instant::now() + Duration::from_secs(20);
    while !app.api.outputs_listed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let other = app
        .api
        .stacks()
        .into_iter()
        .flat_map(|s| app.api.stack_outputs(&s.key))
        .find(|o| o.id != "file:capture")
        .expect("at least one non-capture output");

    // Switching to another local output in remote mode must wait for player confirmation,
    // not flip win_api immediately, and then report "Now using" once confirmed.
    app.open_outputs();
    move_to_label(&mut app, &other.label);
    press(&mut app, KeyCode::Enter);
    assert_ne!(app.api.chosen_output().0, other.id, "must not overwrite window chosen output before player answers");
    wait_until(&mut app, "attached window confirmed local output", |a| {
        a.api.chosen_output().0 == other.id && a.outputs.as_ref().is_some_and(|p| p.notice.contains("Now using"))
    });
    press(&mut app, KeyCode::Esc);

    drop(app);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
}

#[cfg(unix)]
#[test]
fn unreachable_speaker_twice_reports_sentence_both_times() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:dead-twice", "Dead Twice");
    remember_speaker(&speaker, "Dead Twice");
    speaker.shutdown();

    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        fail_describe: true,
        ..Default::default()
    })));

    // 1. Window of its own: twice from :outputs and twice from :output NAME.
    let mut app_own = common::app(true, false);
    app_own.api.cast_inventory_over(Arc::new(net.clone()));
    app_own.open_outputs();
    wait_until(&mut app_own, "Dead Twice listed in own", |a| a.cast_status_text_contains("Dead Twice"));
    move_to_label(&mut app_own, "Dead Twice");
    press(&mut app_own, KeyCode::Enter);
    wait_until(&mut app_own, "own 1st unreachable sentence", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    press(&mut app_own, KeyCode::Enter);
    assert!(app_own.outputs.as_ref().unwrap().notice.starts_with("Switching output to"));
    wait_until(&mut app_own, "own 2nd unreachable sentence", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    press(&mut app_own, KeyCode::Esc);

    run_cmd(&mut app_own, "output \"Dead Twice\"");
    wait_until(&mut app_own, "own :output 1st unreachable sentence", |a| a.notice.contains("did not answer"));
    run_cmd(&mut app_own, "output \"Dead Twice\"");
    wait_until(&mut app_own, "own :output 2nd unreachable sentence", |a| a.notice.contains("did not answer"));
    drop(app_own);

    // 2. Attached window: twice from :outputs and twice from :output NAME.
    let (host, mut app_rem, runtime) = start_attached_player("twice", net);
    app_rem.open_outputs();
    wait_until(&mut app_rem, "Dead Twice listed in remote", |a| a.cast_status_text_contains("Dead Twice"));
    move_to_label(&mut app_rem, "Dead Twice");
    press(&mut app_rem, KeyCode::Enter);
    wait_until(&mut app_rem, "remote 1st unreachable sentence", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    press(&mut app_rem, KeyCode::Enter);
    assert!(app_rem.outputs.as_ref().unwrap().notice.starts_with("Switching output to"));
    wait_until(&mut app_rem, "remote 2nd unreachable sentence", |a| {
        a.outputs.as_ref().is_some_and(|p| p.notice.contains("did not answer"))
    });
    press(&mut app_rem, KeyCode::Esc);

    run_cmd(&mut app_rem, "output \"Dead Twice\"");
    wait_until(&mut app_rem, "remote :output 1st unreachable sentence", |a| a.notice.contains("did not answer"));
    run_cmd(&mut app_rem, "output \"Dead Twice\"");
    wait_until(&mut app_rem, "remote :output 2nd unreachable sentence", |a| a.notice.contains("did not answer"));

    drop(app_rem);
    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
}

#[test]
fn handover_to_player_closes_picker_without_dropping_session_or_pending_choice() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:handover-sonos", "Handover Sonos");
    remember_speaker(&speaker, "Handover Sonos");

    // 1. Window of its own opens `:outputs`, initial check finishes, then facade is handed to FacadeEngine.
    let net_outputs = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app_outputs = common::app(true, false);
    app_outputs.api.cast_inventory_over(Arc::new(net_outputs.clone()));
    app_outputs.open_outputs();
    wait_until(&mut app_outputs, "Handover Sonos checked in :outputs", |a| {
        let load = a.api.cast_inventory_load();
        a.cast_status_text_contains("Handover Sonos") && !a.busy() && load.probes == 0 && load.scans == 0 && load.queued == 0
    });
    let calls_outputs = net_outputs.total_network_calls();
    let mut engine_outputs = FacadeEngine::new(app_outputs.into_api());

    // 2. Window of its own starts `:output NAME` lookup, then hands facade to FacadeEngine while still pending.
    let delayed_speaker = PretendReceiver::new("uuid:delayed-only", "Delayed Only");
    let net_lookup = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        delayed_search_url: Some((delayed_speaker.description_url.clone(), Duration::from_millis(300))),
        ..Default::default()
    })));
    let mut app_lookup = common::app(true, false);
    app_lookup.api.cast_inventory_over(Arc::new(net_lookup.clone()));
    run_cmd(&mut app_lookup, "output \"Missing Speaker\"");
    let wait_start = Instant::now() + Duration::from_secs(5);
    while net_lookup.total_discovery_calls() == 0 && Instant::now() < wait_start {
        app_lookup.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(net_lookup.total_discovery_calls() > 0 && app_lookup.busy());
    let mut engine_lookup = FacadeEngine::new(app_lookup.into_api());
    assert!(
        !chilpa_chiltuipa_outputs::read_cast_json(&engine_lookup.api().cast_json(), false).searching,
        "pending :output search must stop on handover"
    );
    let settle_scans = Instant::now() + Duration::from_secs(3);
    while Instant::now() < settle_scans {
        engine_lookup.tick();
        let load = engine_lookup.api().cast_inventory_load();
        if load.scans == 0 && load.probes == 0 && load.queued == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !net_lookup.0.lock().unwrap().described_urls.contains(&delayed_speaker.description_url),
        "cancelled lookup must not describe delayed result"
    );
    let calls_lookup = net_lookup.total_network_calls();

    // Tick both engines past Chilpa's 30 s freshness window + 5 s recheck period.
    let until = Instant::now() + Duration::from_secs(36);
    while Instant::now() < until {
        engine_outputs.tick();
        engine_lookup.tick();
        assert_eq!(
            net_outputs.total_network_calls(),
            calls_outputs,
            "remembered speaker must not be re-checked after :outputs handover"
        );
        assert_eq!(
            net_lookup.total_network_calls(),
            calls_lookup,
            "no further search or check may start after :output handover"
        );
        std::thread::sleep(Duration::from_millis(110));
    }

    // 3. Handover keeps a running speaker session and a waiting speaker choice.
    let net_active = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let mut app_active = common::app(true, false);
    app_active.api.cast_inventory_over(Arc::new(net_active));
    run_cmd(&mut app_active, "output \"Handover Sonos\"");
    wait_until(&mut app_active, "Handover Sonos active before handover", |a| a.casting_active());
    app_active.open_outputs();
    let mut engine_active = FacadeEngine::new(app_active.into_api());
    assert_eq!(engine_active.api().cast_destination().as_deref(), Some("Handover Sonos"));
    assert!(engine_active.observe().sound.cast.active);

    let net_pending = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        describe_delay: Duration::from_millis(1500),
        ..Default::default()
    })));
    let mut app_pending = common::app(true, false);
    app_pending.api.cast_inventory_over(Arc::new(net_pending));
    app_pending.open_outputs();
    wait_until(&mut app_pending, "Handover Sonos listed in pending test", |a| a.cast_status_text_contains("Handover Sonos"));
    move_to_label(&mut app_pending, "Handover Sonos");
    press(&mut app_pending, KeyCode::Enter);
    let mut engine_pending = FacadeEngine::new(app_pending.into_api());
    assert!(engine_pending.api().cast_destination().is_none(), "speaker choice must still be pending at handover");
    let connect_until = Instant::now() + Duration::from_secs(8);
    while engine_pending.api().cast_destination().is_none() && Instant::now() < connect_until {
        engine_pending.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(engine_pending.api().cast_destination().as_deref(), Some("Handover Sonos"));
}

#[test]
fn explain_cast_load_error_checks_real_queue_row() {
    let _turn = common::turn();
    let mut app = common::app(true, false);
    let tmp = common::base_temp().join(format!("ct-opus-row-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let wav = tmp.join("01 First.wav");
    common::playable_wav(&wav, &[("TIT2", "First"), ("TPE1", "Artist")]);
    app.api.enqueue_here(&[wav.to_string_lossy().into_owned()]);
    let rows = app.api.queue_rows();
    assert!(!rows.is_empty(), "queue should contain the enqueued track");
    let row = &rows[0];
    let refusal = "The renderer refused the command.";
    let explained_non_opus = chiltuipa::app::explain_cast_load_error(
        &mut app.api,
        "DLNA / UPnP",
        "",
        &row.path,
        true,
        refusal,
    );
    assert_eq!(explained_non_opus, refusal);
    let explained_opus_path = chiltuipa::app::explain_cast_load_error(
        &mut app.api,
        "DLNA / UPnP",
        "",
        "/music/track.opus",
        true,
        refusal,
    );
    assert_eq!(
        explained_opus_path,
        "This speaker does not accept Opus directly. Choose FLAC or another format, or another output."
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
