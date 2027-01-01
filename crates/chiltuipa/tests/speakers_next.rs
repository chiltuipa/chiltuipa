//! One song straight into the next on a network speaker: a pretend Sonos, another DLNA renderer and a
//! Chromecast write down when they are told of the next song and what they fetch, and go on to it by
//! themselves. Nothing here reaches the network of the house, and no gap is measured: what a real
//! speaker makes of it is heard on a real one.
//!
//! Telling a speaker ahead is a change to Chilpa that `scripts/patches/` carries. It is there when the
//! crates are built in Chilpa's tree, as the Linux packages and the drop-in job do it. The workspace of
//! this repository builds Chilpa as it is: there the same songs follow each other by a load each.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chilpa_api::Repeat;
use chilpa_cast::discovery::Sighting;
use chilpa_cast::registry::Network;
use chilpa_cast::{Device, Kind};
use chiltuipa::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use native_tls::{Identity, TlsAcceptor};
use serde_json::{json, Value};

/// Whether this build of Chilpa tells a speaker the next song ahead.
fn told_ahead() -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../chilpa-cast/src").is_dir()
}

// --- What every pretend speaker does ---

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Word {
    #[default]
    Stopped,
    Playing,
    Paused,
    Finished,
}

struct Item {
    id: i64,
    title: String,
    url: String,
    /// Where the speaker finds the cover; a Chromecast is sent none.
    cover: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Heard {
    /// "load X", "next X", "back" (nothing follows any more), "refused", "seek".
    log: Vec<String>,
    items: Vec<Item>,
    current: i64,
    ids: i64,
    word: Word,
    position: f64,
    polls: usize,
    /// Does not take a next song.
    refuses: bool,
    /// Does not listen when the next song is taken back.
    stubborn: bool,
    /// Does not say what it plays.
    nameless: bool,
}

impl Heard {
    fn at(&self) -> usize {
        self.items.iter().position(|i| i.id == self.current).unwrap_or(0)
    }
    fn playing(&self) -> Option<&Item> {
        self.items.iter().find(|i| i.id == self.current)
    }
    fn following(&self) -> Option<&Item> {
        self.items.get(self.at() + 1)
    }
    fn count(&self, what: &str) -> usize {
        self.log.iter().filter(|l| l.starts_with(what)).count()
    }
    fn last(&self) -> &str {
        self.log.last().map_or("", String::as_str)
    }
    fn add(&mut self, title: String, url: String, cover: String) -> i64 {
        self.ids += 1;
        let bytes = fetch(&url).unwrap_or_default();
        self.items.push(Item { id: self.ids, title, url, cover, bytes });
        self.ids
    }
    /// A new song in place of the one that plays. What follows is left alone: a renderer may keep it.
    fn load(&mut self, title: String, url: String, cover: String) {
        self.log.push(format!("load {title}"));
        let follows = self.at() + 1;
        let kept = if self.items.len() > follows { self.items.split_off(follows) } else { Vec::new() };
        self.items.clear();
        self.current = self.add(title, url, cover);
        self.items.extend(kept);
        (self.word, self.position) = (Word::Playing, 1.0);
    }
    fn next(&mut self, title: String, url: String, cover: String) -> bool {
        if self.refuses {
            self.log.push("refused".into());
            return false;
        }
        self.log.push(format!("next {title}"));
        self.add(title, url, cover);
        true
    }
    fn back(&mut self) {
        if self.following().is_some() {
            self.log.push("back".into());
            if !self.stubborn {
                self.items.truncate(self.at() + 1);
            }
        }
    }
    /// The song is over: on to the one that follows, or silence.
    fn over(&mut self) {
        match self.following().map(|i| i.id) {
            Some(id) => (self.current, self.word, self.position) = (id, Word::Playing, 1.0),
            None => self.word = Word::Finished,
        }
    }
}

struct Speaker {
    heard: Arc<Mutex<Heard>>,
    kind: Kind,
    address: SocketAddr,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Speaker {
    fn start(kind: Kind, model: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (heard, done) = (Arc::new(Mutex::new(Heard::default())), Arc::new(AtomicBool::new(false)));
        let (shared, stop) = (heard.clone(), done.clone());
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                // macOS and Windows: an accepted connection inherits this from the listener.
                stream.set_nonblocking(false).unwrap();
                let shared = shared.clone();
                std::thread::spawn(move || if kind == Kind::Chromecast { chromecast(stream, &shared) } else { renderer(stream, &shared, model) });
            }
        });
        Self { heard, kind, address, done, thread: Some(thread) }
    }
    fn sonos() -> Self {
        Self::start(Kind::Dlna, "Sonos One")
    }
    fn dlna() -> Self {
        Self::start(Kind::Dlna, "TestRenderer")
    }
    fn chromecast() -> Self {
        Self::start(Kind::Chromecast, "Chromecast Audio")
    }
    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The window with this speaker chosen.
    fn app(&self) -> App {
        let mut app = common::app(true, false);
        app.api.cast_inventory_over(Arc::new(OneSpeaker { kind: self.kind, address: self.address }));
        app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
        for c in format!("output \"{}\"", name(self.kind)).chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        self.wait(&mut app, "the speaker chosen", |a, _| a.casting_active());
        app
    }
    fn wait(&self, app: &mut App, what: &str, cond: impl Fn(&App, &Heard) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            app.tick();
            let heard = self.heard();
            if cond(app, &heard) {
                return;
            }
            assert!(
                Instant::now() < end,
                "never: {what}; {:?} at {} log={:?} now={:?} index={} playing={} error={:?}",
                heard.word, heard.position, heard.log, app.now.title, app.now.index, app.now.playing, app.now.error
            );
            drop(heard);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// The song has come to `seconds`, and was asked where it is twice since.
    fn play_to(&self, app: &mut App, seconds: f64) {
        let polls = {
            let mut heard = self.heard();
            heard.position = seconds;
            heard.polls
        };
        self.wait(app, "two more polls", |_, h| h.polls >= polls + 2);
    }
    /// The song ends by itself.
    fn over(&self, app: &mut App) {
        self.play_to(app, 44.0);
        self.heard().over();
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The name of the speaker: one for each kind, since a window remembers those it has seen.
fn name(kind: Kind) -> &'static str {
    if kind == Kind::Chromecast { "Next Cast" } else { "Next Room" }
}

/// A network with one speaker.
struct OneSpeaker {
    kind: Kind,
    address: SocketAddr,
}

impl Network for OneSpeaker {
    fn describe(&self, location: &str, limit: Duration) -> chilpa_cast::Result<Device> {
        chilpa_cast::dlna::describe_within(location, limit)
    }
    fn search(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(if self.kind == Kind::Dlna { vec![format!("http://{}/device.xml", self.address)] } else { Vec::new() })
    }
    fn players(&self, _: Duration, _: &AtomicBool) -> chilpa_cast::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn browse(&self, _: Duration, _: &AtomicBool, found: &mut dyn FnMut(Sighting) -> bool) -> chilpa_cast::Result<()> {
        if self.kind == Kind::Chromecast {
            let device = Device { id: "next-cast".into(), name: name(self.kind).into(), model: "Chromecast Audio".into(), kind: self.kind, address: self.address, description: String::new() };
            found(Sighting { device, fullname: "next-cast._googlecast._tcp.local.".into() });
        }
        Ok(())
    }
}

/// The whole body at `url`; None for an answer that is not 200.
fn fetch(url: &str) -> Option<Vec<u8>> {
    let (host, path) = url.strip_prefix("http://")?.split_once('/')?;
    let mut stream = TcpStream::connect(host).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    answer.starts_with(b"HTTP/1.1 200").then(|| answer.split_off(split))
}

// --- DLNA and Sonos ---

fn field(text: &str, name: &str) -> String {
    text.split(&format!("<{name}>")).nth(1).and_then(|s| s.split(&format!("</{name}>")).next()).unwrap_or_default().to_string()
}

fn unescape(raw: &str) -> String {
    raw.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn renderer(mut stream: TcpStream, shared: &Mutex<Heard>, model: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut length, mut action) = (0usize, None);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(0);
        } else if name.eq_ignore_ascii_case("soapaction") {
            action = value.trim().trim_matches('"').split_once('#').map(|(service, action)| (service.to_string(), action.to_string()));
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let body = String::from_utf8_lossy(&body).into_owned();
    let (status, answer) = match action {
        None => (200, description(model)),
        Some((service, action)) => {
            let answer = soap(&mut shared.lock().unwrap_or_else(|e| e.into_inner()), &action, &body);
            let inside = match &answer {
                Some(answer) => format!("<u:{action}Response xmlns:u=\"{service}\">{answer}</u:{action}Response>"),
                None => "<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>401</errorCode><errorDescription>Invalid Action</errorDescription></UPnPError></detail></s:Fault>".into(),
            };
            let envelope = format!("<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>{inside}</s:Body></s:Envelope>");
            (if answer.is_some() { 200 } else { 500 }, envelope)
        }
    };
    let _ = write!(stream, "HTTP/1.1 {status} Answer\r\nContent-Type: text/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
}

fn description(model: &str) -> String {
    let service = |name: &str| {
        format!("<service><serviceType>urn:schemas-upnp-org:service:{name}:1</serviceType><serviceId>urn:upnp-org:serviceId:{name}</serviceId><SCPDURL>/{name}.xml</SCPDURL><controlURL>/{name}</controlURL><eventSubURL>/{name}/events</eventSubURL></service>")
    };
    format!(
        "<root><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>Next Room</friendlyName><manufacturer>Lab</manufacturer><modelName>{model}</modelName><UDN>uuid:next-room</UDN><serviceList>{}{}</serviceList></device></root>",
        service("AVTransport"),
        service("RenderingControl")
    )
}

/// What the renderer answers, or None for a fault.
fn soap(heard: &mut Heard, action: &str, body: &str) -> Option<String> {
    let song = |uri: &str| {
        let didl = unescape(&field(body, &format!("{uri}MetaData")));
        (unescape(&field(&didl, "dc:title")), unescape(&field(body, uri)), unescape(&field(&didl, "upnp:albumArtURI")))
    };
    match action {
        "SetAVTransportURI" => {
            let (title, url, cover) = song("CurrentURI");
            heard.load(title, url, cover);
        }
        "SetNextAVTransportURI" => {
            let (title, url, cover) = song("NextURI");
            if url.is_empty() {
                heard.back();
            } else {
                let at = heard.at();
                heard.items.truncate(at + 1);
                if !heard.next(title, url, cover) {
                    return None;
                }
            }
        }
        "Play" => heard.word = Word::Playing,
        "Pause" => heard.word = Word::Paused,
        "Stop" => heard.word = Word::Stopped,
        "Seek" => {
            heard.log.push("seek".into());
            heard.position = field(body, "Target").rsplit(':').next()?.parse().ok()?;
        }
        "GetPositionInfo" => {
            let uri = heard.playing().filter(|_| !heard.nameless).map(|i| i.url.clone()).unwrap_or_default();
            return Some(format!("<TrackDuration>0:00:45</TrackDuration><TrackURI>{uri}</TrackURI><RelTime>0:00:{:02}</RelTime>", heard.position as u32));
        }
        "GetTransportInfo" => {
            heard.polls += 1;
            let word = match heard.word {
                Word::Playing => "PLAYING",
                Word::Paused => "PAUSED_PLAYBACK",
                Word::Stopped | Word::Finished => "STOPPED",
            };
            return Some(format!("<CurrentTransportState>{word}</CurrentTransportState>"));
        }
        "GetVolume" => return Some("<CurrentVolume>30</CurrentVolume>".into()),
        "GetMute" => return Some("<CurrentMute>0</CurrentMute>".into()),
        _ => {}
    }
    Some(String::new())
}

// --- Google Cast (the messages as `chilpa-cast/src/cast_wire.rs` writes them) ---

fn varint(out: &mut Vec<u8>, mut n: usize) {
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn number(bytes: &[u8], pos: &mut usize) -> Option<usize> {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        value |= usize::from(byte & 127) << shift;
        if byte < 128 {
            return Some(value);
        }
    }
    None
}

fn send(stream: &mut impl Write, to: &str, namespace: &str, payload: &Value) -> Option<()> {
    let mut bytes = vec![8, 0];
    for (field, text) in [(2, "receiver-0"), (3, to), (4, namespace)] {
        bytes.push(field * 8 + 2);
        varint(&mut bytes, text.len());
        bytes.extend(text.as_bytes());
    }
    let payload = payload.to_string();
    bytes.extend([40, 0, 50]);
    varint(&mut bytes, payload.len());
    bytes.extend(payload.as_bytes());
    stream.write_all(&(bytes.len() as u32).to_be_bytes()).ok()?;
    stream.write_all(&bytes).ok()?;
    stream.flush().ok()
}

/// The sender, the namespace and the message.
fn receive(stream: &mut impl Read) -> Option<(String, String, Value)> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut bytes = vec![0; u32::from_be_bytes(length) as usize];
    stream.read_exact(&mut bytes).ok()?;
    let (mut pos, mut texts) = (0, <[String; 7]>::default());
    while pos < bytes.len() {
        let key = number(&bytes, &mut pos)?;
        let count = number(&bytes, &mut pos)?;
        if key & 7 == 2 {
            *texts.get_mut(key >> 3)? = String::from_utf8(bytes.get(pos..pos + count)?.to_vec()).ok()?;
            pos += count;
        }
    }
    let [_, _, sender, _, namespace, _, payload] = texts;
    Some((sender, namespace, serde_json::from_str(&payload).ok()?))
}

fn chromecast(stream: TcpStream, shared: &Mutex<Heard>) {
    let identity = Identity::from_pkcs8(include_bytes!("fixtures/cast-test.pem"), include_bytes!("fixtures/cast-test.key")).unwrap();
    let Ok(mut tls) = TlsAcceptor::new(identity).unwrap().accept(stream) else { return };
    while let Some((sender, namespace, request)) = receive(&mut tls) {
        let kind = request["type"].as_str().unwrap_or_default();
        if kind == "CLOSE" {
            break;
        }
        if matches!(kind, "CONNECT" | "PING" | "PONG") {
            continue;
        }
        let mut heard = shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut answer = if namespace.ends_with("receiver") {
            if kind == "STOP" {
                heard.word = Word::Stopped;
            }
            json!({"type": "RECEIVER_STATUS", "status": {"volume": {"level": 0.3, "muted": false}, "applications": [{"appId": "CC1AD845", "sessionId": "s1", "transportId": "t1"}]}})
        } else {
            media(&mut heard, kind, &request)
        };
        drop(heard);
        answer["requestId"] = request["requestId"].clone();
        if send(&mut tls, &sender, &namespace, &answer).is_none() {
            break;
        }
    }
}

fn media(heard: &mut Heard, kind: &str, request: &Value) -> Value {
    let refusal = json!({"type": "INVALID_REQUEST"});
    // Each song has a session of its own here: the harder case for the sender.
    let session = |heard: &Heard| 100 + heard.current;
    if kind != "LOAD" && request["mediaSessionId"].as_i64().is_some_and(|id| id != session(heard)) {
        return refusal;
    }
    let song = |media: &Value| (media["metadata"]["title"].as_str().unwrap_or_default().to_string(), media["contentId"].as_str().unwrap_or_default().to_string(), String::new());
    match kind {
        "LOAD" => {
            heard.items.clear();
            let (title, url, cover) = song(&request["media"]);
            heard.load(title, url, cover);
        }
        "QUEUE_INSERT" => {
            assert!(request["items"][0]["preloadTime"].as_f64().is_some_and(|s| s > 0.0), "opened before the song is over: {request}");
            let (title, url, cover) = song(&request["items"][0]["media"]);
            if !heard.next(title, url, cover) {
                return refusal;
            }
        }
        "QUEUE_REMOVE" => {
            let ids: Vec<i64> = request["itemIds"].as_array().unwrap().iter().filter_map(Value::as_i64).collect();
            assert!(!ids.contains(&heard.current), "the song that plays was taken out of the queue");
            if heard.following().is_some_and(|i| ids.contains(&i.id)) {
                heard.back();
            } else {
                heard.items.retain(|i| !ids.contains(&i.id));
            }
        }
        "QUEUE_GET_ITEM_IDS" => return json!({"type": "QUEUE_ITEM_IDS", "itemIds": heard.items.iter().map(|i| i.id).collect::<Vec<_>>()}),
        "PLAY" => heard.word = Word::Playing,
        "PAUSE" => heard.word = Word::Paused,
        "STOP" => {
            heard.word = Word::Stopped;
            heard.items.clear();
        }
        "SEEK" => {
            heard.log.push("seek".into());
            heard.position = request["currentTime"].as_f64().unwrap_or(0.0);
        }
        _ => heard.polls += 1,
    }
    let word = match heard.word {
        Word::Playing => "PLAYING",
        Word::Paused => "PAUSED",
        Word::Stopped | Word::Finished => "IDLE",
    };
    let mut status = json!({"mediaSessionId": session(heard), "playerState": word, "currentTime": heard.position, "currentItemId": heard.current});
    if let Some(item) = heard.playing() {
        status["media"] = json!({"contentId": item.url, "duration": 45.0});
    }
    if heard.word == Word::Finished {
        status["idleReason"] = "FINISHED".into();
    }
    json!({"type": "MEDIA_STATUS", "status": [status]})
}

// --- The songs ---

const TITLES: [&str; 4] = ["First", "Second", "Third", "Fourth"];

/// Four songs of 45 seconds, each in a folder with a cover of its own. The third has another rate.
struct Songs {
    root: PathBuf,
    paths: Vec<String>,
}

impl Songs {
    fn new(name: &str) -> Self {
        let root = common::base_temp().join(format!("speakers-next-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = TITLES.iter().enumerate().map(|(n, title)| {
            let folder = root.join(title);
            std::fs::create_dir_all(&folder).unwrap();
            image::RgbImage::from_pixel(64, 64, image::Rgb([60 * n as u8, 90, 120])).save(folder.join("cover.png")).unwrap();
            let path = folder.join(format!("{title}.wav"));
            let tags = [("TIT2", *title), ("TPE1", "Band"), ("TALB", *title)];
            if n == 2 { common::level(&path, 450, 100, &tags) } else { common::long_wav(&path, &tags) }
            path.display().to_string()
        });
        let paths = paths.collect();
        Self { root, paths }
    }
    fn bytes(&self, n: usize) -> Vec<u8> {
        std::fs::read(&self.paths[n]).unwrap()
    }
}

impl Drop for Songs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The window with the four songs on the speaker, the first one playing.
fn start(speaker: &Speaker, songs: &Songs) -> App {
    let mut app = speaker.app();
    app.api.set_shuffle(false);
    app.api.set_repeat(Repeat::Off);
    app.play_from(&songs.paths, 0);
    speaker.wait(&mut app, "the first song on the speaker", |a, h| a.now.playing && a.now.title == "First" && h.last() == "load First");
    app
}

// --- The tests ---

fn songs_follow_each_other(speaker: &Speaker, name: &str) {
    let songs = Songs::new(name);
    let mut app = start(speaker, &songs);
    for (n, title) in TITLES.iter().enumerate().skip(1) {
        let next = format!("next {title}");
        // Early in a song the queue can still change: the speaker is told nothing yet.
        speaker.play_to(&mut app, 5.0);
        assert!(!speaker.heard().log.contains(&next), "told too early");
        speaker.play_to(&mut app, 20.0);
        if told_ahead() {
            speaker.wait(&mut app, "the next song told", |_, h| h.last() == next);
            assert!(speaker.heard().following().is_some_and(|i| i.bytes == songs.bytes(n)), "{title} is fetched before the song ends, as the file is");
        }
        speaker.over(&mut app);
        speaker.wait(&mut app, "the next song in the window", |a, h| a.now.title == *title && a.now.index == n && a.now.playing && h.playing().is_some_and(|i| i.title == *title));
        let heard = speaker.heard();
        assert_eq!(heard.count("load"), if told_ahead() { 1 } else { n + 1 }, "{:?}", heard.log);
        assert!(heard.playing().unwrap().bytes == songs.bytes(n), "{title} arrives as the file is, whatever its rate");
        if speaker.kind == Kind::Dlna {
            let cover = heard.playing().unwrap().cover.clone();
            assert!(fetch(&cover).is_some(), "the cover of {title} is still there: {cover:?}");
        }
        assert!(app.now.artwork.is_empty() || !app.now.artwork.contains(TITLES[n - 1]), "the cover of the song before: {}", app.now.artwork);
    }
    // After the last one the music ends, here and on the speaker.
    speaker.over(&mut app);
    speaker.wait(&mut app, "the end of the queue", |a, _| !a.now.playing);
    assert_eq!(speaker.heard().count("next"), if told_ahead() { 3 } else { 0 });
}

#[test]
fn a_sonos_goes_on_to_the_next_song_by_itself() {
    let _turn = common::turn();
    songs_follow_each_other(&Speaker::sonos(), "sonos");
}

#[test]
fn a_dlna_renderer_goes_on_to_the_next_song_by_itself() {
    let _turn = common::turn();
    songs_follow_each_other(&Speaker::dlna(), "dlna");
}

#[test]
fn a_chromecast_goes_on_to_the_next_song_by_itself() {
    let _turn = common::turn();
    songs_follow_each_other(&Speaker::chromecast(), "cast");
}

/// Skip, seek, repeat, shuffle, a song taken out and a stop mark each replace the song that was told.
fn a_change_replaces_the_song_told(speaker: &Speaker, name: &str) {
    if !told_ahead() {
        return;
    }
    let songs = Songs::new(name);
    let mut app = start(speaker, &songs);
    let told = |app: &mut App, title: &str| {
        let next = format!("next {title}");
        speaker.wait(app, &next, |_, h| h.last() == next && h.following().is_some_and(|i| i.title == title));
    };
    speaker.play_to(&mut app, 20.0);
    told(&mut app, "Second");

    assert!(app.api.remove_from_queue(1));
    told(&mut app, "Third");
    app.api.set_repeat(Repeat::One);
    told(&mut app, "First");
    app.api.set_repeat(Repeat::Off);
    told(&mut app, "Third");
    app.api.set_stop_after(Some(0));
    speaker.wait(&mut app, "nothing follows a stop mark", |_, h| h.last() == "back" && h.following().is_none());
    app.api.set_stop_after(None);
    told(&mut app, "Third");

    // A seek takes it back; it is told again once the end is near again.
    app.seek(3.0);
    speaker.wait(&mut app, "the seek", |_, h| h.last() == "seek" && h.following().is_none());
    speaker.play_to(&mut app, 4.0);
    assert_eq!(speaker.heard().last(), "seek");
    speaker.play_to(&mut app, 21.0);
    told(&mut app, "Third");

    // Shuffled, the speaker goes on to the song the window goes on to.
    app.api.set_shuffle(true);
    speaker.play_to(&mut app, 22.0);
    speaker.wait(&mut app, "a song told", |_, h| h.last().starts_with("next") && h.following().is_some());
    let follows = speaker.heard().following().map(|i| i.title.clone()).expect("a song follows");
    let loads = speaker.heard().count("load");
    speaker.over(&mut app);
    speaker.wait(&mut app, "the shuffled song", |a, h| a.now.title == follows && h.playing().is_some_and(|i| i.title == follows));
    assert_eq!(speaker.heard().count("load"), loads, "it went on by itself");

    // A skip loads its song, and what had been told does not come after it.
    app.api.set_shuffle(false);
    app.play_from(&songs.paths, 0);
    speaker.wait(&mut app, "the first song again", |a, h| a.now.title == "First" && h.last() == "load First");
    speaker.play_to(&mut app, 20.0);
    told(&mut app, "Second");
    app.next();
    speaker.wait(&mut app, "the skip", |a, h| a.now.title == "Second" && h.playing().is_some_and(|i| i.title == "Second") && h.following().is_none());
    speaker.play_to(&mut app, 20.0);
    told(&mut app, "Third");
}

#[test]
fn a_change_replaces_the_song_told_to_a_dlna_renderer() {
    let _turn = common::turn();
    a_change_replaces_the_song_told(&Speaker::dlna(), "dlna-change");
}

#[test]
fn a_change_replaces_the_song_told_to_a_chromecast() {
    let _turn = common::turn();
    a_change_replaces_the_song_told(&Speaker::chromecast(), "cast-change");
}

/// The next song comes by a load, as it did before speakers were told.
fn the_next_song_is_loaded(speaker: &Speaker, name: &str) {
    let songs = Songs::new(name);
    let mut app = start(speaker, &songs);
    speaker.play_to(&mut app, 20.0);
    speaker.over(&mut app);
    speaker.wait(&mut app, "the second song loaded", |a, h| a.now.title == "Second" && a.now.playing && h.count("load") == 2 && h.playing().is_some_and(|i| i.title == "Second"));
    assert_eq!(speaker.heard().count("next"), 0);
    assert!(app.now.error.is_empty(), "nothing to read about it: {}", app.now.error);
}

#[test]
fn a_speaker_that_refuses_gets_the_next_song_as_before() {
    let _turn = common::turn();
    for speaker in [Speaker::dlna(), Speaker::chromecast()] {
        speaker.heard().refuses = true;
        the_next_song_is_loaded(&speaker, "refuses");
        assert_eq!(speaker.heard().count("refused"), usize::from(told_ahead()), "asked once for the song");
    }
}

#[test]
fn a_speaker_that_does_not_say_what_it_plays_is_told_nothing() {
    let _turn = common::turn();
    let speaker = Speaker::dlna();
    speaker.heard().nameless = true;
    the_next_song_is_loaded(&speaker, "nameless");
}

#[test]
fn with_gapless_off_each_song_is_loaded() {
    let _turn = common::turn();
    let speaker = Speaker::dlna();
    let songs = Songs::new("gapless-off");
    let mut app = start(&speaker, &songs);
    app.api.set_gapless(false);
    speaker.play_to(&mut app, 20.0);
    speaker.over(&mut app);
    speaker.wait(&mut app, "the second song loaded", |a, h| a.now.title == "Second" && h.count("load") == 2);
    assert_eq!(speaker.heard().count("next"), 0);
    app.api.set_gapless(true);
}

/// A speaker that keeps a song it was told to forget is stopped when it plays it.
#[test]
fn a_song_taken_back_does_not_play_on() {
    let _turn = common::turn();
    if !told_ahead() {
        return;
    }
    for speaker in [Speaker::dlna(), Speaker::chromecast()] {
        speaker.heard().stubborn = true;
        let songs = Songs::new("stubborn");
        let mut app = start(&speaker, &songs);
        speaker.play_to(&mut app, 20.0);
        speaker.wait(&mut app, "the second song told", |_, h| h.last() == "next Second");
        app.api.set_stop_after(Some(0));
        speaker.wait(&mut app, "the second song taken back", |_, h| h.last() == "back");
        speaker.over(&mut app);
        speaker.wait(&mut app, "silence after the mark", |a, h| !a.now.playing && h.word == Word::Stopped);
        assert_eq!(speaker.heard().count("load"), 1);
    }
}

// --- A song of a music server ---

/// A small OpenSubsonic server with one song, which can keep whoever asks for the song waiting.
struct MusicServer {
    base: String,
    held: Arc<AtomicBool>,
    asked: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MusicServer {
    fn start(song: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (held, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let asked = Arc::new(AtomicUsize::new(0));
        let (hold, count, stop) = (held.clone(), asked.clone(), done.clone());
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let (hold, count, stop, song) = (hold.clone(), count.clone(), stop.clone(), song.clone());
                std::thread::spawn(move || {
                    serve(stream, &song, || {
                        count.fetch_add(1, Ordering::AcqRel);
                        while hold.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    })
                });
            }
        });
        Self { base, held, asked, done, thread: Some(thread) }
    }
    fn asked(&self) -> usize {
        self.asked.load(Ordering::Acquire)
    }
    /// Signs in to it in the window; the address of its song for the queue.
    fn song(&self, app: &mut App) -> String {
        app.api.start_servers();
        app.api.setup_server("subsonic");
        app.api.setup_address(&self.base);
        until(app, "the address", |a| a.api.server_setup().step == "signin");
        app.api.setup_sign_in("user", "pass", false);
        until(app, "the sign-in", |a| a.api.server_setup().step == "libraries");
        let all: Vec<String> = app.api.server_setup().choices.iter().map(|choice| choice.0.clone()).collect();
        app.api.setup_label("Shelf");
        assert!(app.api.setup_finish(&all), "{}", app.api.server_setup().error);
        let song = |a: &mut App| {
            let album = a.api.albums(50, 0).into_iter().find(|album| album.title == "Far Record")?;
            a.api.album_tracks(album.id).first().map(|track| track.path.clone())
        };
        until(app, "the song of the server", |a| song(a).is_some());
        song(app).unwrap()
    }
}

impl Drop for MusicServer {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn until(app: &mut App, what: &str, cond: impl Fn(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !cond(app) {
        app.tick();
        assert!(Instant::now() < end, "never: {what}; {:?}", app.api.server_setup().error);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// One answer; `wait` is called before the song goes out.
fn serve(mut stream: TcpStream, song: &[u8], wait: impl Fn()) {
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let (mut first, mut range) = (String::new(), None);
    let _ = lines.read_line(&mut first);
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((from, to)) = line.to_ascii_lowercase().strip_prefix("range: bytes=").and_then(|r| r.trim().split_once('-')) {
            let last = song.len() - 1;
            range = Some((from.parse().unwrap_or(0).min(last), to.parse().unwrap_or(last).min(last)));
        }
    }
    let call = first.split("/rest/").nth(1).unwrap_or_default().split(['.', '?', ' ']).next().unwrap_or_default();
    let (status, kind, more, body) = if matches!(call, "stream" | "download") {
        wait();
        match range {
            Some((from, to)) => ("206 Partial Content", "audio/wav", format!("Content-Range: bytes {from}-{to}/{}\r\n", song.len()), song[from..=to].to_vec()),
            None => ("200 OK", "audio/wav", String::new(), song.to_vec()),
        }
    } else {
        let album = json!({"id": "far", "name": "Far Record", "artist": "Band", "songCount": 1, "duration": 45});
        let mut answer = json!({"status": "ok", "version": "1.16.1", "type": "navidrome", "serverVersion": "0.66.0"});
        match call {
            "getOpenSubsonicExtensions" => answer["openSubsonicExtensions"] = json!([]),
            "getMusicFolders" => answer["musicFolders"] = json!({"musicFolder": [{"id": 1, "name": "Music"}]}),
            "getScanStatus" => answer["scanStatus"] = json!({"scanning": false, "count": 1}),
            "getAlbumList2" => answer["albumList2"] = json!({"album": [album]}),
            "getAlbum" => {
                answer["album"] = album;
                answer["album"]["song"] = json!([{"id": "far-song", "title": "Far", "album": "Far Record", "artist": "Band", "albumId": "far", "duration": 45, "track": 1, "suffix": "wav"}]);
            }
            "getPlaylists" => answer["playlists"] = json!({"playlist": []}),
            _ => {}
        }
        ("200 OK", "application/json", String::new(), json!({"subsonic-response": answer}).to_string().into_bytes())
    };
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(&body);
}

/// While the server of the next song takes its time, the speaker is still paused at once.
fn a_slow_music_server_holds_up_no_pause(speaker: &Speaker, name: &str) {
    if !told_ahead() {
        return;
    }
    let songs = Songs::new(name);
    let server = MusicServer::start(songs.bytes(1));
    let mut app = speaker.app();
    let far = server.song(&mut app);
    app.api.set_shuffle(false);
    app.api.set_repeat(Repeat::Off);
    server.held.store(true, Ordering::Release);
    app.play_from(&[songs.paths[0].clone(), far], 0);
    speaker.wait(&mut app, "the first song on the speaker", |a, h| a.now.playing && h.last() == "load First");
    speaker.play_to(&mut app, 20.0);
    speaker.wait(&mut app, "the server asked for the next song", |_, _| server.asked() > 0);

    let began = Instant::now();
    app.toggle();
    speaker.wait(&mut app, "the pause", |_, h| h.word == Word::Paused);
    // Chilpa gives up on a server after 20 seconds: whoever waits for it waits that long.
    assert!(began.elapsed() < Duration::from_secs(8), "the pause waited for the server: {:?}", began.elapsed());
    assert_eq!(speaker.heard().count("next"), 0);

    server.held.store(false, Ordering::Release);
    app.toggle();
    speaker.wait(&mut app, "the song of the server told", |_, h| h.word == Word::Playing && h.last() == "next Far");
    assert!(speaker.heard().following().is_some_and(|i| i.bytes == songs.bytes(1)), "it arrives as the file is");
    speaker.over(&mut app);
    speaker.wait(&mut app, "the song of the server", |a, h| a.now.index == 1 && a.now.playing && h.playing().is_some_and(|i| i.title == "Far"));
    assert_eq!(speaker.heard().count("load"), 1);
}

#[test]
fn a_slow_music_server_holds_up_no_pause_of_a_dlna_renderer() {
    let _turn = common::turn();
    a_slow_music_server_holds_up_no_pause(&Speaker::dlna(), "dlna-slow-server");
}

#[test]
fn a_slow_music_server_holds_up_no_pause_of_a_chromecast() {
    let _turn = common::turn();
    a_slow_music_server_holds_up_no_pause(&Speaker::chromecast(), "cast-slow-server");
}

/// A speaker that takes no next song: its server is not asked for one before it is loaded.
#[test]
fn a_song_that_cannot_be_told_is_not_looked_up_ahead() {
    let _turn = common::turn();
    let speaker = Speaker::dlna();
    speaker.heard().nameless = true;
    let songs = Songs::new("not-looked-up");
    let server = MusicServer::start(songs.bytes(1));
    let mut app = speaker.app();
    let far = server.song(&mut app);
    app.api.set_shuffle(false);
    app.api.set_repeat(Repeat::Off);
    app.play_from(&[songs.paths[0].clone(), far], 0);
    speaker.wait(&mut app, "the first song on the speaker", |a, h| a.now.playing && h.last() == "load First");
    speaker.play_to(&mut app, 20.0);
    speaker.play_to(&mut app, 30.0);
    assert_eq!(server.asked(), 0, "asked for nothing");
    speaker.over(&mut app);
    speaker.wait(&mut app, "the second song loaded", |a, h| a.now.index == 1 && h.last() == "load Far");
}
