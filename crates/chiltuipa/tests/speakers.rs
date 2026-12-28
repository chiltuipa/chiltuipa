//! Network speakers in `:outputs`, via `:output NAME`, through controls, in attached windows,
//! with screen readers, and in offline mode. Every test uses a pretend UPnP receiver and injectable
//! `Network` on `127.0.0.1`, never touching real LAN devices.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_cast::discovery::Sighting;
use chilpa_cast::registry::Network;
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_tui_player::{Config, EndReason, Host};
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::engine::FacadeEngine;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

#[derive(Default)]
struct ReceiverState {
    uri: String,
    loads: usize,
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
        Self::with_options(id, name, false)
    }

    fn without_volume_control(id: &str, name: &str) -> Self {
        Self::with_options(id, name, true)
    }

    fn with_options(id: &str, name: &str, no_volume_service: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let description_url = format!("http://{addr}/device.xml");
        let state = Arc::new(Mutex::new(ReceiverState { duration: 30, volume: 68, no_volume_service, ..Default::default() }));
        let shared = Arc::clone(&state);
        let done = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&done);
        let dev_id = id.to_string();
        let dev_name = name.to_string();
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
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
        let has_volume = !shared.lock().unwrap().no_volume_service;
        let vol_service = if has_volume {
            "<service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><serviceId>urn:upnp-org:serviceId:RenderingControl</serviceId><SCPDURL>/volume.xml</SCPDURL><controlURL>/volume</controlURL><eventSubURL>/volume/events</eventSubURL></service>"
        } else {
            ""
        };
        (
            200u16,
            format!(
                "<root><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>{dev_name}</friendlyName><manufacturer>Lab</manufacturer><modelName>TestSpeaker</modelName><UDN>{dev_id}</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><serviceId>urn:upnp-org:serviceId:AVTransport</serviceId><SCPDURL>/transport.xml</SCPDURL><controlURL>/transport</controlURL><eventSubURL>/transport/events</eventSubURL></service>{vol_service}<service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId><SCPDURL>/connection.xml</SCPDURL><controlURL>/connection</controlURL><eventSubURL>/connection/events</eventSubURL></service></serviceList></device></root>"
            ),
        )
    } else {
        let mut st = shared.lock().unwrap();
        let uri_to_fetch = match soap_action.as_str() {
            "SetAVTransportURI" if st.reject_set_uri => {
                return write_http_xml(&mut stream, soap_envelope(&soap_action, "<errorCode>714</errorCode>"));
            }
            "SetAVTransportURI" => {
                st.uri = field("CurrentURI");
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
            "Stop" => {
                st.playing = false;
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

fn fetch_http_bytes(url: &str) -> std::io::Result<(String, Vec<u8>)> {
    let rest = url.strip_prefix("http://").ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not http"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream = std::net::TcpStream::connect(host)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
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
    sightings: Vec<Sighting>,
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
}

impl Network for TestNetwork {
    fn describe(&self, location: &str, limit: Duration) -> chilpa_cast::Result<chilpa_cast::Device> {
        if !location.starts_with("http://127.0.0.1:") {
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
        assert!(Instant::now() < until, "timed out waiting for {what}; notice={:?} error={:?} device={:?}", app.notice, app.now.error, app.device);
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct TestLock;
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

fn start_fake_station(hits: Arc<AtomicUsize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            hits.fetch_add(1, Ordering::SeqCst);
            let mut s = stream;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n");
        }
    });
    format!("http://{addr}/radio.mp3")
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
    assert_eq!(app.notice, "This speaker does not let Chilpa change its volume.");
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
fn radio_refuses_on_speaker_before_trying_and_server_song_plays_to_speaker() {
    let _turn = common::turn();
    let speaker = PretendReceiver::new("uuid:radio-cast", "Den Sonos");
    let net = TestNetwork(Arc::new(Mutex::new(NetworkPlan {
        search_urls: vec![speaker.description_url.clone()],
        ..Default::default()
    })));
    let hits = Arc::new(AtomicUsize::new(0));
    let station_url = start_fake_station(Arc::clone(&hits));

    let mut app = common::app(true, false);
    app.api.start_servers();
    app.servers_rest = Duration::ZERO;
    app.api.cast_inventory_over(Arc::new(net));
    run_cmd(&mut app, "output \"Den Sonos\"");
    wait_until(&mut app, "Den Sonos active", |a| a.casting_active());

    // Starting radio while on a speaker must refuse before contacting the station.
    let err = app.radio_play_address(&station_url, Some("Test Radio".into())).unwrap_err();
    assert_eq!(err, "Radio plays on this computer only.");
    assert_eq!(app.notice, "Radio plays on this computer only.");
    assert_eq!(hits.load(Ordering::SeqCst), 0, "radio station must not be contacted while on a speaker");

    // Playing a Subsonic music server song (206 + Content-Range) sends original bytes to the speaker.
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
    wait_until(&mut app, "speaker received server song bytes", |a| {
        a.now.playing && speaker.state.lock().unwrap().bytes == wav_bytes
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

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

    // Radio refusal in attached window.
    let radio_err = app.radio_play_address("http://127.0.0.1:9/live.mp3", None).unwrap_err();
    assert_eq!(radio_err, "Radio plays on this computer only.");

    // Pause, resume, and volume through attached window.
    wait_until(&mut app, "attached volume unlocked", |a| !a.volume.locked && a.volume.percent == 68);
    app.set_paused(true);
    wait_until(&mut app, "attached pause", |a| a.now.paused && speaker.state.lock().unwrap().paused);
    app.set_paused(false);
    wait_until(&mut app, "attached resume", |a| !a.now.paused && !speaker.state.lock().unwrap().paused);
    app.set_volume_to(45);
    wait_until(&mut app, "attached volume", |_| speaker.state.lock().unwrap().volume == 45);

    // Return to computer output via `:output` in attached window.
    let capture = std::env::temp_dir().join("chilpa-capture.raw");
    let _ = std::fs::remove_file(&capture);
    run_cmd(&mut app, "output \"Write to a file\"");
    wait_until(&mut app, "attached window back on computer output", |a| !a.casting_active() && a.now.playing && capture.exists());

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
    let _ = common::settle(&mut app, 100, 30);
    let count = app.outputs.as_ref().unwrap().count();
    let mut spoken_screen = String::new();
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
    assert!(after_enter.contains("Asked Chilpa to use") || after_enter.contains("Now using"), "{after_enter}");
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
