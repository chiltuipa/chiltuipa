//! Live radio song cover, artist photo, station logo and picture cycling (#375).
//!
//! Uses only local HTTP servers on 127.0.0.1 with blocking accepted sockets and
//! generous timeouts; never touches the internet.

mod common;

use chiltuipa::app::radio_cover::{
    fetch_and_cache_cover_at, fetch_and_cache_logo, lookup_library, Answer, LibraryExtras,
    LibraryMatch, PictureSlot, RadioPictures, SongKey,
};
use chiltuipa::app::App;
use chiltuipa::radio::{self, DirectoryQuery, OnlineCoverOutcome, SongTitle, Station};
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn png_bytes(color: [u8; 3]) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbImage::from_pixel(32, 32, image::Rgb(color))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

fn draw(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn serve_logo_and_directory() -> (String, String, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let logo_url = format!("{base}/logo.png");
    let dir_url = format!("{base}/search");
    let logo_hits = Arc::new(AtomicUsize::new(0));
    let hits = logo_hits.clone();
    let png = png_bytes([40, 180, 90]);
    let body_dir = serde_json::json!([
        {
            "name": "Local Jazz FM",
            "url_resolved": format!("{base}/live.mp3"),
            "country": "US",
            "tags": "jazz",
            "codec": "MP3",
            "favicon": logo_url
        }
    ])
    .to_string();

    let handle = std::thread::spawn(move || {
        // Expect at most 3 requests (directory, valid logo, invalid svg).
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            if path.starts_with("/search") {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_dir.len(),
                    body_dir
                );
                let _ = stream.write_all(resp.as_bytes());
            } else if path == "/logo.png" {
                hits.fetch_add(1, Ordering::SeqCst);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&png);
            } else if path == "/bad.svg" {
                let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    svg.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(svg);
            } else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        }
    });
    (dir_url, logo_url, logo_hits, handle)
}

#[test]
fn directory_logo_fetches_once_caches_rejects_svg_and_blocks_offline() {
    let _turn = turn();
    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-rcover-logo-{}", std::process::id())));
    let cache_dir = tmp.join("cache/chiltuipa/radio-logos");
    let (dir_url, logo_url, logo_hits, handle) = serve_logo_and_directory();
    let origin = dir_url.replace("/search", "/live.mp3");

    // Directory search keeps the validated favicon URL.
    let found = radio::search_directory_at(&dir_url, &DirectoryQuery { name: "jazz".into(), ..Default::default() }).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].logo, logo_url);

    // Offline mode refuses to fetch anything from the server.
    let prev = chilpa_stream::network::current();
    chilpa_stream::network::configure(chilpa_stream::network::Policy { offline: true, ..prev });
    let offline_result = radio::fetch_logo(&origin, &logo_url, false);
    assert_eq!(offline_result.err(), Some(radio::RadioError::Offline));
    assert_eq!(logo_hits.load(Ordering::SeqCst), 0);
    chilpa_stream::network::configure(chilpa_stream::network::Policy { offline: false, ..prev });

    // Valid PNG logo is downloaded and cached on disk.
    let first = fetch_and_cache_logo(&cache_dir, &origin, &logo_url, false).expect("logo cached");
    assert!(Path::new(&first).is_file());
    assert_eq!(logo_hits.load(Ordering::SeqCst), 1);

    // Second lookup reads the cached file without contacting the server again.
    let second = fetch_and_cache_logo(&cache_dir, &origin, &logo_url, false).expect("logo reused");
    assert_eq!(second, first);
    assert_eq!(logo_hits.load(Ordering::SeqCst), 1);

    // SVG is rejected cleanly.
    let svg_url = logo_url.replace("/logo.png", "/bad.svg");
    assert!(fetch_and_cache_logo(&cache_dir, &origin, &svg_url, false).is_none());

    // Public station cannot fetch a loopback logo.
    assert_eq!(radio::fetch_logo("https://public.example/live.mp3", &logo_url, false).err(), Some(radio::RadioError::Refused));
    // Chilpa's own services are always refused.
    assert_eq!(radio::fetch_logo(&origin, "https://api.chilpa.app/logo.png", false).err(), Some(radio::RadioError::Refused));

    let _ = handle.join();
}

#[test]
fn immersive_view_cycles_cover_artist_logo_and_radio_and_shows_certain_album_year() {
    let _turn = turn();
    let mut app = app(true, true);
    let tmp = common::base_temp().join(format!("chiltuipa-rcover-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let cover = tmp.join("cover.png");
    let artist = tmp.join("artist.png");
    let logo = tmp.join("logo.png");
    std::fs::write(&cover, png_bytes([200, 50, 50])).unwrap();
    std::fs::write(&artist, png_bytes([50, 200, 50])).unwrap();
    std::fs::write(&logo, png_bytes([50, 50, 200])).unwrap();

    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";
    app.stations.add(Station::with_logo("Jazz FM", url, "US", "jazz", url, logo_url).unwrap()).unwrap();
    app.now.live = true;
    app.now.playing = true;
    app.now.path = url.into();
    app.now.title = "Miles Davis - So What".into();
    app.now.artist = "Jazz FM".into();
    app.immersive = true;

    let work = app.radio_pictures.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
    let (k, g, song) = work.library.unwrap();
    let sk = SongKey::of(&song);
    app.radio_pictures.sender().send(Answer::Library {
        key: k.clone(),
        gen: g,
        song_key: sk.clone(),
        found: LibraryMatch {
            cover: Some(cover.to_string_lossy().into()),
            album_id: 0,
            album: "Kind of Blue".into(),
            album_certain: true,
            artist_exact_name: None,
            ..Default::default()
        },
    }).unwrap();
    app.radio_pictures.sender().send(Answer::Portrait {
        key: k,
        gen: g,
        song_key: sk,
        path: Some(artist.to_string_lossy().into()),
    }).unwrap();
    app.radio_pictures.sender().send(Answer::Logo {
        logo_url: logo_url.into(),
        path: Some(logo.to_string_lossy().into()),
    }).unwrap();

    // Directly test Library lookup via real QueryWorker against the test library.
    let worker = app.api.query_worker().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let query_miss = SongTitle { artist: "Anna Bell".into(), title: "No Such Song".into() };
    let query_hit = SongTitle { artist: "Anna Bell".into(), title: "Dew".into() };
    worker.submit(move |reader| {
        let miss = lookup_library(reader, &query_miss);
        let hit = lookup_library(reader, &query_hit);
        let _ = tx.send((miss, hit));
    });
    let (miss, hit): (LibraryMatch, LibraryMatch) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(miss.cover.is_none(), "wrong title must not match a cover");
    assert!(!miss.album_certain, "wrong title must not claim an album");
    // Exact artist name from common test library matches uniquely (no homonym).
    assert_eq!(miss.artist_exact_name.as_deref(), Some("Anna Bell"));
    // Exact artist AND title hit returns the cover and unambiguous album.
    assert!(hit.cover.is_some(), "exact artist+title must match library cover: {hit:?}");
    assert!(hit.album_certain, "exact artist+title must match one album: {hit:?}");
    assert_eq!(hit.album, "Morning Field");
    assert_eq!(app.api.album(hit.album_id).and_then(|a| a.year), Some(2020));

    // Cycle with Left/Right and h/l in immersive view; Radio slot draws big radio.
    let _ = app.radio_pictures.collect(|_| LibraryExtras {
        album_certain: true,
        year: Some(1959),
        ..Default::default()
    });
    assert_eq!(
        app.radio_pictures.available_slots(),
        [PictureSlot::Cover, PictureSlot::Artist, PictureSlot::Logo, PictureSlot::Radio]
    );
    let art = app.radio_pictures.shown();
    assert_eq!(art.slot, PictureSlot::Cover);
    assert_eq!(art.path, cover.to_string_lossy());
    app.now.artwork = art.path;
    app.now.album = "Kind of Blue · 1959".into();

    let with_album = draw(&mut app, 129, 29);
    assert!(with_album.contains("Kind of Blue · 1959"), "immersive view must show certain album and year:\n{with_album}");

    // Press 'l' / Right through Cover -> Artist -> Logo -> Radio -> Cover.
    app.key(key(KeyCode::Char('l')));
    assert!(app.immersive, "l must not close immersive view");
    assert_eq!(app.now.artwork, artist.to_string_lossy());

    app.key(key(KeyCode::Right));
    assert_eq!(app.now.artwork, logo.to_string_lossy());

    app.key(key(KeyCode::Char('l')));
    assert_eq!(app.now.artwork, "");
    let radio_screen = draw(&mut app, 129, 29);
    assert!(radio_screen.contains('╭') && radio_screen.chars().any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)),
        "Radio slot must draw big radio:\n{radio_screen}");

    // Press 'h' / Left back through Radio -> Logo -> Artist -> Cover.
    app.key(key(KeyCode::Char('h')));
    assert_eq!(app.now.artwork, logo.to_string_lossy());
    app.key(key(KeyCode::Left));
    assert_eq!(app.now.artwork, artist.to_string_lossy());
    app.key(key(KeyCode::Char('h')));
    assert_eq!(app.now.artwork, cover.to_string_lossy());

    // Ads/news/jingles force Radio slot and clear album text.
    let _ = app.radio_pictures.observe(url, "Jazz FM", logo_url, "Advertisement - Buy Now", false, true);
    assert_eq!(app.radio_pictures.available_slots(), [PictureSlot::Radio]);
    assert_eq!(app.radio_pictures.shown().path, "");
    assert_eq!(app.radio_pictures.shown().album, "");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn screen_reader_hears_nothing_new_when_picture_arrives() {
    let _turn = turn();
    let mut app = app(true, true);
    app.reader.on = true;
    app.now.live = true;
    app.now.playing = true;
    app.now.path = "https://jazz.example/live".into();
    app.now.title = "Miles Davis - So What".into();
    app.now.artist = "Jazz FM".into();
    app.now.artwork.clear();

    let before = draw(&mut app, 100, 30);
    // Simulate a cover arriving in the background for the same song.
    app.now.artwork = "/tmp/some-cover.png".into();
    let after = draw(&mut app, 100, 30);
    assert_eq!(before, after, "screen reader output must not change when a cover arrives");
}

#[cfg(unix)]
#[test]
fn attached_window_resolves_station_cover_artist_logo_and_cycles() {
    use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
    use chilpa_chiltuipa_remote::state::{Mode, Repeat, Sound, State, INTERNED_FROM};
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
    use std::sync::Mutex;

    let _turn = turn();
    let (dir_url, logo_url, _hits, srv) = serve_logo_and_directory();
    let station_url = dir_url.replace("/search", "/live.mp3");

    let current_title = Arc::new(Mutex::new("Anna Bell - Dew".to_string()));
    let title_eng = current_title.clone();
    let station_eng = station_url.clone();

    struct MockStationEngine {
        station_url: String,
        title: Arc<Mutex<String>>,
    }
    impl Engine for MockStationEngine {
        fn observe(&mut self) -> Observed {
            let song = self.title.lock().unwrap().clone();
            let mut texts = std::collections::HashMap::new();
            texts.insert(INTERNED_FROM, ObservedText {
                title: song.clone(),
                artist: "Local Jazz FM".into(),
                album: String::new(),
                duration_ms: 0,
            });
            Observed {
                queue: vec![ObservedItem { track: INTERNED_FROM, key: Some(1) }],
                current: Some(0),
                mode: Mode::Playing,
                position_ms: 5000,
                rate_milli: 1000,
                volume: 80,
                shuffle: false,
                stop_after: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText {
                    title: song,
                    artist: "Local Jazz FM".into(),
                    album: String::new(),
                    duration_ms: 0,
                }),
                texts,
                sound: Sound {
                    live: true,
                    station: self.station_url.clone().into(),
                    station_name: "Local Jazz FM".into(),
                    source: "MP3 128".into(),
                    ..Default::default()
                },
                server_setup: Default::default(),
                servers: Default::default(),
            }
        }
        fn player(&mut self, _cmd: PlayerCmd) -> Result<(), EngineError> { Ok(()) }
        fn queue(&mut self, _cmd: QueueCmd) -> Result<(), EngineError> { Ok(()) }
        fn found(&mut self, _act: &str, _rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> { Ok(()) }
        fn save(&mut self) -> Result<(), EngineError> { Ok(()) }
        fn library_rev(&mut self) -> u64 { 1 }
        fn intern(&mut self, _path: &str) -> Option<u64> { None }
        fn text(&mut self, _track: u64) -> Option<ObservedText> { None }
        fn tick(&mut self) {}
    }
    struct TestLock;
    impl chilpa_chiltuipa_remote::unix::HoldsProfileLock for TestLock {}
    let _ = State::new(1);
    use std::os::unix::fs::PermissionsExt;
    let runtime = common::base_temp().join(format!("chiltuipa-rcover-attach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime);
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "rcover-attach").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 1);
    cfg.quiet = Duration::from_secs(60);
    let host = Host::start(listener, move || MockStationEngine {
        station_url: station_eng.clone(),
        title: title_eng.clone(),
    }, cfg).unwrap();

    let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
    let api = chiltuipa::services::new_facade();
    let mut app = App::with_playback(api, common::terminal(true, true), true, chiltuipa::app::Playback::remote(player));
    app.stations.add(Station::with_logo("Local Jazz FM", &station_url, "US", "jazz", &station_url, &logo_url).unwrap()).unwrap();
    app.immersive = true;

    common::wait(&mut app, "attached window resolves library cover and logo", |a| {
        !a.now.artwork.is_empty() && a.now.album == "Morning Field · 2020" && a.radio_pictures.available_slots().contains(&PictureSlot::Logo)
    });

    // Step through Cover -> Logo -> Radio in the attached window.
    let cover_path = app.now.artwork.clone();
    assert!(Path::new(&cover_path).is_file());
    app.key(key(KeyCode::Char('l')));
    assert_ne!(app.now.artwork, cover_path);
    assert!(!app.now.artwork.is_empty(), "must cycle to station logo, not stop at one picture");
    app.key(key(KeyCode::Char('l')));
    assert_eq!(app.now.artwork, "");
    app.key(key(KeyCode::Char('h')));
    assert!(!app.now.artwork.is_empty());

    // Clear title to non-song / no announcement -> falls back to station logo.
    *current_title.lock().unwrap() = "Local Jazz FM".into();
    common::wait(&mut app, "attached window falls back to logo", |a| {
        !a.now.artwork.is_empty() && a.now.artwork != cover_path
    });

    host.handle().shutdown(false);
    let _ = host.wait();
    drop(srv);
    let _ = std::fs::remove_dir_all(&runtime);
}

struct PolicyGuard(chilpa_stream::network::Policy);
impl PolicyGuard {
    fn allow_online() -> Self {
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            musicbrainz: true,
            ..prev
        });
        Self(prev)
    }
    fn set(policy: chilpa_stream::network::Policy) -> Self {
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(policy);
        Self(prev)
    }
}
impl Drop for PolicyGuard {
    fn drop(&mut self) {
        chilpa_stream::network::configure(self.0);
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    path: String,
    user_agent: String,
    at: Instant,
}

enum MockReply {
    Json(u16, Vec<(String, String)>, String),
    Bytes(u16, Vec<(String, String)>, Vec<u8>),
    Redirect(u16, String),
}

struct MockServices {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockServices {
    fn start(
        handler: impl Fn(&str, usize) -> (Duration, MockReply) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_bg = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let handler = Arc::new(handler);

        let handle = std::thread::spawn(move || {
            let mut seq = 0usize;
            while !stop_bg.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else { break };
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let path = raw
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let user_agent = raw
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim().eq_ignore_ascii_case("user-agent").then(|| v.trim().to_string())
                    })
                    .unwrap_or_default();
                let idx = seq;
                seq += 1;
                reqs_bg.lock().unwrap().push(RecordedRequest {
                    path: path.clone(),
                    user_agent,
                    at: Instant::now(),
                });
                let handler = handler.clone();
                std::thread::spawn(move || {
                    let (delay, reply) = handler(&path, idx);
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                    match reply {
                        MockReply::Json(status, headers, body) => {
                            let mut hdr = format!(
                                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                                body.len()
                            );
                            for (k, v) in headers {
                                hdr.push_str(&format!("{k}: {v}\r\n"));
                            }
                            hdr.push_str("\r\n");
                            let _ = stream.write_all(hdr.as_bytes());
                            let _ = stream.write_all(body.as_bytes());
                        }
                        MockReply::Bytes(status, headers, bytes) => {
                            let mut hdr = format!(
                                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                                bytes.len()
                            );
                            for (k, v) in headers {
                                hdr.push_str(&format!("{k}: {v}\r\n"));
                            }
                            hdr.push_str("\r\n");
                            let _ = stream.write_all(hdr.as_bytes());
                            let _ = stream.write_all(&bytes);
                        }
                        MockReply::Redirect(status, location) => {
                            let hdr = format!(
                                "HTTP/1.1 {status} Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(hdr.as_bytes());
                        }
                    }
                });
            }
        });

        Self { addr, requests, stop, handle: Some(handle) }
    }

    fn base(&self) -> String {
        format!("http://{}", self.addr)
    }
    fn mb_api(&self) -> String {
        format!("{}/ws/2", self.base())
    }
    fn caa_url(&self) -> String {
        format!("{}/caa", self.base())
    }
    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
    fn mb_requests(&self) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|r| r.path.starts_with("/ws/2/recording"))
            .collect()
    }
    fn caa_requests(&self) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|r| r.path.starts_with("/caa/") || r.path.starts_with("/archive/"))
            .collect()
    }
}

impl Drop for MockServices {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn mb_recording_json(title: &str, artist: &str, releases: serde_json::Value) -> String {
    serde_json::json!({
        "recordings": [{
            "id": "rec-1",
            "score": 100,
            "title": title,
            "artist-credit": [{"name": artist, "joinphrase": "", "artist": {"id": "art-1", "name": artist}}],
            "releases": releases
        }]
    })
    .to_string()
}

fn wait_rp(rp: &mut RadioPictures, what: &str, done: impl Fn(&RadioPictures) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !done(rp) {
        let res = rp.collect(|_| LibraryExtras::default());
        if let Some((k, g, s)) = res.online_cover {
            rp.spawn_online_cover(k, g, s);
        }
        assert!(Instant::now() < until, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn temp_room(name: &str) -> common::TempDir {
    common::TempDir::new(common::base_temp().join(format!("chiltuipa-rcover-{}-{name}", std::process::id())))
}

#[test]
fn online_cover_exact_hit_ranks_album_follows_redirect_and_uses_cache() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("online-hit");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([220, 80, 40]);

    let rel_comp = "11111111-1111-4111-8111-111111111111";
    let rel_single = "22222222-2222-4222-8222-222222222222";
    let rel_album = "33333333-3333-4333-8333-333333333333";

    let mb_body = mb_recording_json(
        "So What",
        "Miles Davis",
        serde_json::json!([
            {
                "id": rel_comp,
                "title": "Jazz Classics",
                "status": "Official",
                "date": "2002",
                "artist-credit": [{"name": "Various Artists", "joinphrase": "", "artist": {"id": "89ad4ac3-39f7-470e-963a-56509c546377", "name": "Various Artists"}}],
                "release-group": {"id": "g1", "primary-type": "Album", "secondary-types": ["Compilation"]}
            },
            {
                "id": rel_single,
                "title": "So What (Single)",
                "status": "Official",
                "date": "1960",
                "release-group": {"id": "g2", "primary-type": "Single", "secondary-types": []}
            },
            {
                "id": rel_album,
                "title": "Kind of Blue",
                "status": "Official",
                "date": "1959-08-17",
                "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": [], "first-release-date": "1959-08-17"}
            }
        ]),
    );
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else if path == format!("/caa/release/{rel_album}/front-500") {
            (Duration::ZERO, MockReply::Redirect(307, "/archive/kind-of-blue.png".into()))
        } else if path == "/archive/kind-of-blue.png" {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut app = app(true, true);
    app.radio_pictures.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    app.radio_pictures.set_cover_cache_dir(&cache_dir);
    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";
    let logo_file = room.join("logo.png");
    std::fs::write(&logo_file, png_bytes([40, 120, 220])).unwrap();
    app.stations.add(Station::with_logo("Jazz FM", url, "US", "jazz", url, logo_url).unwrap()).unwrap();
    app.now.live = true;
    app.now.playing = true;
    app.now.path = url.into();
    app.now.title = "Miles Davis - So What".into();
    app.now.artist = "Jazz FM".into();
    app.immersive = true;

    app.radio_pictures.sender().send(Answer::Logo {
        logo_url: logo_url.into(),
        path: Some(logo_file.to_string_lossy().into()),
    }).unwrap();

    let work = app.radio_pictures.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
    let (k, g, s) = work.library.unwrap();
    app.radio_pictures.sender().send(Answer::Library {
        key: k,
        gen: g,
        song_key: SongKey::of(&s),
        found: LibraryMatch::default(),
    }).unwrap();

    let until = Instant::now() + Duration::from_secs(15);
    while app.radio_pictures.shown().slot != PictureSlot::Cover {
        let res = app.radio_pictures.collect(|_| LibraryExtras::default());
        if let Some((ck, cg, cs)) = res.online_cover {
            app.radio_pictures.spawn_online_cover(ck, cg, cs);
        }
        assert!(Instant::now() < until, "online cover should resolve");
        std::thread::sleep(Duration::from_millis(20));
    }

    let art = app.radio_pictures.shown();
    assert_eq!(art.slot, PictureSlot::Cover);
    assert_eq!(art.album, "Kind of Blue · 1959");
    assert!(Path::new(&art.path).is_file());
    let stem = Path::new(&art.path).file_stem().unwrap().to_str().unwrap();
    assert_eq!(stem.len(), 64, "disk cache filename must be SHA-256 hex");

    // Verify MusicBrainz User-Agent has program name, version, and repository address.
    let mb_reqs = srv.mb_requests();
    assert_eq!(mb_reqs.len(), 1);
    assert!(mb_reqs[0].user_agent.starts_with("chiltuipa/"));
    assert!(mb_reqs[0].user_agent.contains(radio::REPOSITORY_URL));
    assert_eq!(srv.caa_requests().len(), 2, "CAA front-500 + archive redirect");

    // Left/Right cycling includes the online cover.
    app.now.artwork = art.path.clone();
    assert_eq!(
        app.radio_pictures.available_slots(),
        [PictureSlot::Cover, PictureSlot::Logo, PictureSlot::Radio]
    );
    app.key(key(KeyCode::Char('l')));
    assert_eq!(app.now.artwork, logo_file.to_string_lossy());
    app.key(key(KeyCode::Char('h')));
    assert_eq!(app.now.artwork, art.path);

    // Second time in the same session: in-memory cache returns cover with zero new HTTP requests.
    let _ = app.radio_pictures.observe(url, "Jazz FM", logo_url, "", false, true);
    let back = app.radio_pictures.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
    assert!(back.library.is_none());
    assert!(back.online_cover.is_none());
    assert_eq!(app.radio_pictures.shown().path, art.path);
    assert_eq!(srv.mb_requests().len(), 1);
    assert_eq!(srv.caa_requests().len(), 2);

    // Second time on disk cache directly: asks MB once, reuses cached cover without calling CAA.
    let hit2 = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "Miles Davis".into(), title: "So What".into() },
        "0.5.0",
        None,
    );
    assert!(matches!(hit2, OnlineCoverOutcome::Found(ref h) if h.path == art.path));
    assert_eq!(srv.caa_requests().len(), 2, "CAA must not be fetched again when file is on disk");
}

#[test]
fn online_cover_refuses_same_title_by_another_artist() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("wrong-artist");
    let cache_dir = room.join("radio-covers");

    let mb_body = mb_recording_json(
        "Hurt",
        "Nine Inch Nails",
        serde_json::json!([{
            "id": "44444444-4444-4444-8444-444444444444",
            "title": "The Downward Spiral",
            "status": "Official",
            "date": "1994",
            "release-group": {"id": "g4", "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let out = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "Johnny Cash".into(), title: "Hurt".into() },
        "0.5.0",
        None,
    );
    assert_eq!(out, OnlineCoverOutcome::Miss);
    assert_eq!(srv.mb_requests().len(), 1);
    assert_eq!(srv.caa_requests().len(), 0, "wrong artist must never request CAA");
}

#[test]
fn online_cover_accepts_remastered_radio_edit_live_and_feat() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("remastered");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([90, 190, 90]);
    let rel_queen = "55555555-5555-4555-8555-555555555555";
    let rel_daft = "55555555-5555-4555-8555-555555555556";
    let rel_nirvana = "55555555-5555-4555-8555-555555555557";

    let mb_queen = mb_recording_json(
        "Bohemian Rhapsody",
        "Queen",
        serde_json::json!([{
            "id": rel_queen,
            "title": "A Night at the Opera",
            "status": "Official",
            "date": "1975",
            "release-group": {"id": "g5", "primary-type": "Album", "secondary-types": [], "first-release-date": "1975"}
        }]),
    );
    let mb_daft = mb_recording_json(
        "Get Lucky",
        "Daft Punk",
        serde_json::json!([{
            "id": rel_daft,
            "title": "Random Access Memories",
            "status": "Official",
            "date": "2013",
            "release-group": {"id": "g6", "primary-type": "Album", "secondary-types": [], "first-release-date": "2013"}
        }]),
    );
    let mb_nirvana = mb_recording_json(
        "Smells Like Teen Spirit",
        "Nirvana",
        serde_json::json!([{
            "id": rel_nirvana,
            "title": "Nevermind",
            "status": "Official",
            "date": "1991",
            "release-group": {"id": "g7", "primary-type": "Album", "secondary-types": [], "first-release-date": "1991"}
        }]),
    );

    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            let body = if path.contains("Queen") {
                mb_queen.clone()
            } else if path.contains("Daft") {
                mb_daft.clone()
            } else {
                mb_nirvana.clone()
            };
            (Duration::ZERO, MockReply::Json(200, vec![], body))
        } else if path.starts_with("/caa/release/") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    for (artist, title, expected_album, expected_year) in [
        ("Queen", "Bohemian Rhapsody (Remastered 2011)", "A Night at the Opera", Some(1975)),
        ("Daft Punk feat. Pharrell Williams", "Get Lucky (Radio Edit)", "Random Access Memories", Some(2013)),
        ("Nirvana", "Smells Like Teen Spirit - Live", "Nevermind", Some(1991)),
    ] {
        let out = fetch_and_cache_cover_at(
            &cache_dir,
            &srv.mb_api(),
            &srv.caa_url(),
            &SongTitle { artist: artist.into(), title: title.into() },
            "0.5.0",
            None,
        );
        match out {
            OnlineCoverOutcome::Found(hit) => {
                assert_eq!(hit.album, expected_album);
                assert_eq!(hit.year, expected_year);
                assert!(Path::new(&hit.path).is_file());
            }
            other => panic!("expected hit for {artist} - {title}, got {other:?}"),
        }
    }
    let reqs = srv.mb_requests();
    assert!(!reqs[0].path.contains("Remastered"), "query should strip trailing edition suffix: {}", reqs[0].path);
    assert!(!reqs[1].path.contains("Pharrell") && !reqs[1].path.contains("Edit"), "query should strip feat. and (Radio Edit): {}", reqs[1].path);
    assert!(!reqs[2].path.contains("Live"), "query should strip - Live: {}", reqs[2].path);
}

#[test]
fn online_cover_tries_next_release_up_to_three_when_first_has_no_front_picture() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("next-rel");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([180, 60, 180]);

    let r1 = "66666666-6666-4666-8666-666666666661";
    let r2 = "66666666-6666-4666-8666-666666666662";
    let r3 = "66666666-6666-4666-8666-666666666663";
    let r4 = "66666666-6666-4666-8666-666666666664";

    let mb_body = mb_recording_json(
        "Blue Train",
        "John Coltrane",
        serde_json::json!([
            {"id": r1, "title": "First", "status": "Official", "date": "1957", "release-group": {"id": "g1", "primary-type": "Album", "secondary-types": []}},
            {"id": r2, "title": "Second", "status": "Official", "date": "1958", "release-group": {"id": "g2", "primary-type": "Album", "secondary-types": []}},
            {"id": r3, "title": "Third", "status": "Official", "date": "1959", "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": []}},
            {"id": r4, "title": "Fourth", "status": "Official", "date": "1960", "release-group": {"id": "g4", "primary-type": "Album", "secondary-types": []}}
        ]),
    );
    let mb_body2 = mb_body.clone();
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body2.clone()))
        } else if path == format!("/caa/release/{r2}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    // First release returns 404, second succeeds.
    let out = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "John Coltrane".into(), title: "Blue Train".into() },
        "0.5.0",
        None,
    );
    match out {
        OnlineCoverOutcome::Found(hit) => assert_eq!(hit.album, "Second"),
        other => panic!("expected fallback to second release, got {other:?}"),
    }
    assert_eq!(srv.caa_requests().len(), 2);

    // When all releases lack a cover, at most 3 releases are tried (r4 is never asked).
    let srv_all_404 = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });
    let miss = fetch_and_cache_cover_at(
        &cache_dir,
        &srv_all_404.mb_api(),
        &srv_all_404.caa_url(),
        &SongTitle { artist: "John Coltrane".into(), title: "Blue Train".into() },
        "0.5.0",
        None,
    );
    assert_eq!(miss, OnlineCoverOutcome::Miss);
    let caa = srv_all_404.caa_requests();
    assert_eq!(caa.len(), 3, "must try at most 3 releases");
    assert!(!caa.iter().any(|r| r.path.contains(r4)), "4th release must not be asked");
}

#[test]
fn online_cover_503_then_success_and_persistent_503_not_marked_miss() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("503");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([30, 140, 210]);
    let rel_id = "77777777-7777-4777-8777-777777777777";

    let mb_body = mb_recording_json(
        "Time Out",
        "Dave Brubeck",
        serde_json::json!([{
            "id": rel_id,
            "title": "Time Out",
            "status": "Official",
            "date": "1959",
            "release-group": {"id": "g7", "primary-type": "Album", "secondary-types": []}
        }]),
    );

    // Part A: 503 on first attempt, 200 on retry -> succeeds.
    let mb_count = Arc::new(AtomicUsize::new(0));
    let mb_count_srv = mb_count.clone();
    let mb_body_a = mb_body.clone();
    let png_a = png.clone();
    let srv_a = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            let n = mb_count_srv.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                (
                    Duration::ZERO,
                    MockReply::Json(503, vec![("Retry-After".into(), "1".into())], "{}".into()),
                )
            } else {
                (Duration::ZERO, MockReply::Json(200, vec![], mb_body_a.clone()))
            }
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png_a.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let out_a = fetch_and_cache_cover_at(
        &cache_dir,
        &srv_a.mb_api(),
        &srv_a.caa_url(),
        &SongTitle { artist: "Dave Brubeck".into(), title: "Time Out".into() },
        "0.5.0",
        None,
    );
    assert!(matches!(out_a, OnlineCoverOutcome::Found(_)), "503 then 200 must succeed: {out_a:?}");
    assert_eq!(mb_count.load(Ordering::SeqCst), 2);

    // Part B: repeated 503 returns Transient and is NOT cached as a miss in RadioPictures.
    let phase_ok = Arc::new(AtomicBool::new(false));
    let phase_ok_srv = phase_ok.clone();
    let srv_b = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            if !phase_ok_srv.load(Ordering::Acquire) {
                (
                    Duration::ZERO,
                    MockReply::Json(503, vec![("Retry-After".into(), "1".into())], "{}".into()),
                )
            } else {
                (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
            }
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv_b.mb_api(), srv_b.caa_url());
    rp.set_cover_cache_dir(cache_dir.join("rp"));
    let url = "https://jazz.example/live";

    let w1 = rp.observe(url, "Jazz FM", "", "Dave Brubeck - Time Out", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k1,
        gen: g1,
        song_key: SongKey::of(&s1),
        found: LibraryMatch::default(),
    }).unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    let (ck1, cg1, cs1) = res1.online_cover.unwrap();
    rp.spawn_online_cover(ck1, cg1, cs1);

    // Wait until all 3 503 attempts have landed and Transient was processed.
    let until = Instant::now() + Duration::from_secs(15);
    while srv_b.mb_requests().len() < 3 {
        let _ = rp.collect(|_| LibraryExtras::default());
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    let _ = rp.collect(|_| LibraryExtras::default());
    assert_eq!(rp.shown().slot, PictureSlot::Radio);

    // Same announcement must not keep retrying immediately.
    let same = rp.observe(url, "Jazz FM", "", "Dave Brubeck - Time Out", false, true);
    assert!(same.online_cover.is_none());

    // Service recovers; next announcement of the song tries again and succeeds.
    phase_ok.store(true, Ordering::Release);
    let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);
    let w2 = rp.observe(url, "Jazz FM", "", "Dave Brubeck - Time Out", false, true);
    let (ck2, cg2, cs2) = w2.online_cover.expect("503 failure must not be remembered as a miss");
    rp.spawn_online_cover(ck2, cg2, cs2);
    wait_rp(&mut rp, "recovered cover after 503", |r| r.shown().slot == PictureSlot::Cover);
}

#[test]
fn online_cover_offline_and_disabled_send_zero_requests() {
    let _turn = turn();
    let prev = chilpa_stream::network::current();
    let _policy = PolicyGuard::set(chilpa_stream::network::Policy {
        offline: true,
        musicbrainz: true,
        ..prev
    });
    let room = temp_room("offline");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([10, 90, 200]);
    let rel_id = "88888888-8888-4888-8888-888888888888";

    let mb_body = mb_recording_json(
        "My Favorite Things",
        "John Coltrane",
        serde_json::json!([{
            "id": rel_id,
            "title": "My Favorite Things",
            "status": "Official",
            "date": "1961",
            "release-group": {"id": "g8", "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    // Offline = true sends zero requests.
    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    rp.set_cover_cache_dir(&cache_dir);
    let url = "https://jazz.example/live";
    let w = rp.observe(url, "Jazz FM", "", "John Coltrane - My Favorite Things", false, false);
    let (k, g, s) = w.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k,
        gen: g,
        song_key: SongKey::of(&s),
        found: LibraryMatch::default(),
    }).unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(res.online_cover.is_none());
    rp.spawn_online_cover(
        chiltuipa::app::radio_cover::LookupKey { station_url: url.into(), stream_title: "John Coltrane - My Favorite Things".into() },
        g,
        s.clone(),
    );
    assert_eq!(srv.requests().len(), 0, "offline mode must send zero HTTP requests");

    // Offline = false, musicbrainz = false also sends zero requests.
    chilpa_stream::network::configure(chilpa_stream::network::Policy {
        offline: false,
        musicbrainz: false,
        ..prev
    });
    let out_off = fetch_and_cache_cover_at(&cache_dir, &srv.mb_api(), &srv.caa_url(), &s, "0.5.0", None);
    assert!(matches!(out_off, OnlineCoverOutcome::Transient(radio::RadioError::Offline)));
    assert_eq!(srv.requests().len(), 0, "musicbrainz disabled must send zero HTTP requests");

    // Turning online lookups on later resolves the cover.
    chilpa_stream::network::configure(chilpa_stream::network::Policy {
        offline: false,
        musicbrainz: true,
        ..prev
    });
    let w_on = rp.observe(url, "Jazz FM", "", "John Coltrane - My Favorite Things", false, true);
    let (ck, cg, cs) = w_on.online_cover.expect("online toggle must ask cover");
    rp.spawn_online_cover(ck, cg, cs);
    wait_rp(&mut rp, "cover after online enabled", |r| r.shown().slot == PictureSlot::Cover);
    assert_eq!(srv.mb_requests().len(), 1);
}

#[test]
fn online_cover_late_answer_never_lands_on_next_song() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("late");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([210, 150, 30]);
    let rel_id = "99999999-9999-4999-8999-999999999999";

    let mb_body = mb_recording_json(
        "So What",
        "Miles Davis",
        serde_json::json!([{
            "id": rel_id,
            "title": "Kind of Blue",
            "status": "Official",
            "date": "1959",
            "release-group": {"id": "g9", "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let got_a = Arc::new(AtomicBool::new(false));
    let got_a_srv = got_a.clone();
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            got_a_srv.store(true, Ordering::Release);
            // Delay MusicBrainz response so Song B starts while Song A is in flight.
            (Duration::from_millis(350), MockReply::Json(200, vec![], mb_body.clone()))
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    rp.set_cover_cache_dir(&cache_dir);
    let url = "https://jazz.example/live";

    let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k1,
        gen: g1,
        song_key: SongKey::of(&s1),
        found: LibraryMatch::default(),
    }).unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    let (ck1, cg1, cs1) = res1.online_cover.unwrap();
    rp.spawn_online_cover(ck1, cg1, cs1);

    // Wait until the server actually received Song A's MusicBrainz request.
    let until = Instant::now() + Duration::from_secs(5);
    while !got_a.load(Ordering::Acquire) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }

    // Station switches to Song B before Song A's answer returns.
    let w2 = rp.observe(url, "Jazz FM", "", "Chet Baker - My Funny Valentine", false, true);
    let (k2, g2, s2) = w2.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k2,
        gen: g2,
        song_key: SongKey::of(&s2),
        found: LibraryMatch::default(),
    }).unwrap();
    let _ = rp.collect(|_| LibraryExtras::default());

    // Wait long enough for Song A's delayed HTTP answer to arrive on the channel.
    std::thread::sleep(Duration::from_millis(600));
    let late = rp.collect(|_| LibraryExtras::default());
    assert!(!late.changed, "late online cover for song A must not update song B");
    assert_eq!(rp.shown().slot, PictureSlot::Radio);
    assert_eq!(rp.shown().path, "");
    assert_eq!(rp.shown().album, "");
}

#[test]
fn online_cover_two_songs_in_a_row_keep_one_question_a_second() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("pace");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([120, 120, 120]);
    let rel_id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

    let mb_a = mb_recording_json(
        "Song One",
        "Artist One",
        serde_json::json!([{
            "id": rel_id,
            "title": "Album One",
            "status": "Official",
            "date": "2001",
            "release-group": {"id": "ga", "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let mb_b = mb_recording_json(
        "Song Two",
        "Artist Two",
        serde_json::json!([{
            "id": rel_id,
            "title": "Album Two",
            "status": "Official",
            "date": "2002",
            "release-group": {"id": "gb", "primary-type": "Album", "secondary-types": []}
        }]),
    );

    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            let body = if path.contains("Artist%20One") { mb_a.clone() } else { mb_b.clone() };
            (Duration::ZERO, MockReply::Json(200, vec![], body))
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let out1 = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "Artist One".into(), title: "Song One".into() },
        "0.5.0",
        None,
    );
    let out2 = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "Artist Two".into(), title: "Song Two".into() },
        "0.5.0",
        None,
    );
    assert!(matches!(out1, OnlineCoverOutcome::Found(_)));
    assert!(matches!(out2, OnlineCoverOutcome::Found(_)));

    let mb_reqs = srv.mb_requests();
    assert_eq!(mb_reqs.len(), 2);
    let gap = mb_reqs[1].at.duration_since(mb_reqs[0].at);
    assert!(
        gap >= Duration::from_secs(1),
        "MusicBrainz requests must stay at least 1s apart, got {gap:?}"
    );
}

#[cfg(unix)]
#[test]
fn attached_window_keeps_new_station_logo_while_old_station_ticks_and_saves_it() {
    use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
    use chilpa_chiltuipa_remote::state::{Mode, Repeat, Sound, State, INTERNED_FROM};
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
    use std::sync::Mutex;

    let _turn = turn();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let a_url = format!("{base}/a.mp3");
    let b_url = format!("{base}/b.mp3");
    let b_logo_url = format!("{base}/b-logo.png");
    let png = png_bytes([20, 120, 220]);
    let srv = std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
            if path == "/b-logo.png" {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&png);
            } else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        }
    });

    let active_station = Arc::new(Mutex::new((a_url.clone(), "Unsaved A".to_string())));
    let eng_station = active_station.clone();

    struct SwitchEngine {
        station: Arc<Mutex<(String, String)>>,
    }
    impl Engine for SwitchEngine {
        fn observe(&mut self) -> Observed {
            let (url, name) = self.station.lock().unwrap().clone();
            let mut texts = std::collections::HashMap::new();
            texts.insert(INTERNED_FROM, ObservedText {
                title: name.clone(),
                artist: name.clone(),
                album: String::new(),
                duration_ms: 0,
            });
            Observed {
                queue: vec![ObservedItem { track: INTERNED_FROM, key: Some(1) }],
                current: Some(0),
                mode: Mode::Playing,
                position_ms: 1000,
                rate_milli: 1000,
                volume: 80,
                shuffle: false,
                stop_after: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText {
                    title: name.clone(),
                    artist: name.clone(),
                    album: String::new(),
                    duration_ms: 0,
                }),
                texts,
                sound: Sound {
                    live: true,
                    station: url.into(),
                    station_name: name.into(),
                    source: "MP3 128".into(),
                    ..Default::default()
                },
                server_setup: Default::default(),
                servers: Default::default(),
            }
        }
        fn player(&mut self, _cmd: PlayerCmd) -> Result<(), EngineError> { Ok(()) }
        fn queue(&mut self, _cmd: QueueCmd) -> Result<(), EngineError> { Ok(()) }
        fn found(&mut self, _act: &str, _rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> { Ok(()) }
        fn save(&mut self) -> Result<(), EngineError> { Ok(()) }
        fn library_rev(&mut self) -> u64 { 1 }
        fn intern(&mut self, _path: &str) -> Option<u64> { None }
        fn text(&mut self, _track: u64) -> Option<ObservedText> { None }
        fn tick(&mut self) {}
    }
    struct TestLock;
    impl chilpa_chiltuipa_remote::unix::HoldsProfileLock for TestLock {}
    let _ = State::new(1);
    use std::os::unix::fs::PermissionsExt;
    let runtime = common::base_temp().join(format!("chiltuipa-rcover-switch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime);
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "rcover-switch").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 1);
    cfg.quiet = Duration::from_secs(60);
    let host = Host::start(listener, move || SwitchEngine { station: eng_station.clone() }, cfg).unwrap();

    let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
    let api = chiltuipa::services::new_facade();
    let mut app = App::with_playback(api, common::terminal(true, true), true, chiltuipa::app::Playback::remote(player));
    app.immersive = true;

    common::wait(&mut app, "attached window sees unsaved station A", |a| {
        a.radio_active_url().as_deref() == Some(a_url.as_str())
    });

    // Play station B with a logo while the player still reports unsaved station A,
    // and run tick() before the player switches to B.
    let b = Station::with_logo("Station B", &b_url, "US", "jazz", &b_url, &b_logo_url).unwrap();
    app.radio_play_station(b).unwrap();
    app.tick();
    assert_eq!(app.radio_active_url().as_deref(), Some(a_url.as_str()));

    // Now the player switches to B: B's logo must still be there and show up.
    *active_station.lock().unwrap() = (b_url.clone(), "Station B".into());
    common::wait(&mut app, "attached window keeps B's logo after tick on A", |a| {
        a.radio_active_url().as_deref() == Some(b_url.as_str())
            && a.radio_pictures.available_slots().contains(&PictureSlot::Logo)
            && !a.now.artwork.is_empty()
    });

    // Saving the current station in an attached window must save the logo it knows.
    app.radio_add_current().unwrap();
    let saved = app.stations.items.iter().find(|s| s.url == b_url).expect("station B saved");
    assert_eq!(saved.logo, b_logo_url);

    host.handle().shutdown(false);
    let _ = host.wait();
    drop(srv);
    let _ = std::fs::remove_dir_all(&runtime);
}

#[test]
fn online_cover_does_not_use_reissue_date_when_first_release_date_missing() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("reissue-year");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([210, 40, 40]);
    let rel_id = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let rg_id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

    let mb_body = mb_recording_json(
        "Bohemian Rhapsody",
        "Queen",
        serde_json::json!([{
            "id": rel_id,
            "title": "A Night at the Opera",
            "status": "Official",
            "date": "2005",
            "release-group": {"id": rg_id, "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else if path.starts_with("/caa/release/") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Json(404, vec![], "{}".into()))
        }
    });

    let out = fetch_and_cache_cover_at(
        &cache_dir,
        &srv.mb_api(),
        &srv.caa_url(),
        &SongTitle { artist: "Queen".into(), title: "Bohemian Rhapsody".into() },
        "0.5.0",
        None,
    );
    match out {
        OnlineCoverOutcome::Found(hit) => {
            assert_eq!(hit.album, "A Night at the Opera");
            assert_eq!(hit.year, None, "must not show reissue date 2005 when first-release-date is unknown");
        }
        other => panic!("expected cover hit without wrong year, got {other:?}"),
    }

    // When the paced release-group lookup succeeds, the real first release year is used.
    let rg_json = serde_json::json!({
        "id": rg_id,
        "first-release-date": "1975-11-21"
    })
    .to_string();
    let mb_body2 = mb_recording_json(
        "Bohemian Rhapsody",
        "Queen",
        serde_json::json!([{
            "id": rel_id,
            "title": "A Night at the Opera",
            "status": "Official",
            "date": "2005",
            "release-group": {"id": rg_id, "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let png2 = png_bytes([210, 40, 40]);
    let srv_rg = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body2.clone()))
        } else if path.starts_with(&format!("/ws/2/release-group/{rg_id}")) {
            (Duration::ZERO, MockReply::Json(200, vec![], rg_json.clone()))
        } else if path.starts_with("/caa/release/") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png2.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });
    let out_rg = fetch_and_cache_cover_at(
        &room.join("rg-cache"),
        &srv_rg.mb_api(),
        &srv_rg.caa_url(),
        &SongTitle { artist: "Queen".into(), title: "Bohemian Rhapsody".into() },
        "0.5.0",
        None,
    );
    match out_rg {
        OnlineCoverOutcome::Found(hit) => {
            assert_eq!(hit.album, "A Night at the Opera");
            assert_eq!(hit.year, Some(1975));
        }
        other => panic!("expected cover hit with release-group year, got {other:?}"),
    }
    let all_mb: Vec<_> = srv_rg.requests().into_iter().filter(|r| r.path.starts_with("/ws/2/")).collect();
    assert_eq!(all_mb.len(), 2);
    assert!(all_mb[1].at.duration_since(all_mb[0].at) >= Duration::from_secs(1));
}

#[test]
fn caa_500_transient_still_requests_artist_photo_for_current_song() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("caa-500");
    let cache_dir = room.join("radio-covers");
    let rel_id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

    let mb_body = mb_recording_json(
        "So What",
        "Miles Davis",
        serde_json::json!([{
            "id": rel_id,
            "title": "Kind of Blue",
            "status": "Official",
            "release-group": {"id": "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee", "primary-type": "Album", "secondary-types": []}
        }]),
    );
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
        } else if path.starts_with("/caa/release/") {
            (Duration::ZERO, MockReply::Bytes(500, vec![], vec![]))
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    rp.set_cover_cache_dir(&cache_dir);
    let url = "https://jazz.example/live";

    let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k1,
        gen: g1,
        song_key: SongKey::of(&s1),
        found: LibraryMatch::default(),
    }).unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    let (ck, cg, cs) = res1.online_cover.unwrap();
    rp.spawn_online_cover(ck, cg, cs);

    // Wait for cover lookup to finish with Transient (CAA 500), then wait for paced portrait.
    let until = Instant::now() + Duration::from_secs(5);
    let mut portrait_at = None;
    while Instant::now() < until {
        let res = rp.collect(|_| LibraryExtras::default());
        if res.portrait.is_some() {
            portrait_at = Some(Instant::now());
            break;
        }
        let w = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        if w.portrait.is_some() {
            portrait_at = Some(Instant::now());
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let p_at = portrait_at.expect("CAA 500 transient failure must still request artist photo for this announcement");
    let mb_at = srv.mb_requests()[0].at;
    assert!(
        p_at.duration_since(mb_at) >= Duration::from_millis(1_050),
        "artist photo after transient cover error must still respect 1.1 s pace"
    );

    // Cover is still asked again on the next announcement of the song.
    let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);
    let next = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    assert!(next.online_cover.is_some(), "transient cover error must still retry at next announcement");
}

#[test]
fn cover_miss_waits_for_musicbrainz_pace_before_starting_artist_photo() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("pace-photo");
    let cache_dir = room.join("radio-covers");

    let empty_mb = serde_json::json!({ "recordings": [] }).to_string();
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            (Duration::ZERO, MockReply::Json(200, vec![], empty_mb.clone()))
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    rp.set_cover_cache_dir(&cache_dir);
    let url = "https://jazz.example/live";

    let w1 = rp.observe(url, "Jazz FM", "", "Nina Simone - Feeling Good", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k1,
        gen: g1,
        song_key: SongKey::of(&s1),
        found: LibraryMatch::default(),
    }).unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    let (ck, cg, cs) = res1.online_cover.unwrap();
    rp.spawn_online_cover(ck, cg, cs);

    // Wait for the MusicBrainz miss to return, verifying portrait does NOT start before 1.1 s.
    let until = Instant::now() + Duration::from_secs(5);
    let portrait_at;
    loop {
        let res = rp.collect(|_| LibraryExtras::default());
        if res.portrait.is_some() {
            portrait_at = Some(Instant::now());
            break;
        }
        let w = rp.observe(url, "Jazz FM", "", "Nina Simone - Feeling Good", false, true);
        if w.portrait.is_some() {
            portrait_at = Some(Instant::now());
            break;
        }
        assert!(Instant::now() < until, "timed out waiting for portrait after cover miss");
        std::thread::sleep(Duration::from_millis(20));
    }

    let mb_at = srv.mb_requests()[0].at;
    let p_at = portrait_at.expect("portrait should start after pace");
    let gap = p_at.duration_since(mb_at);
    assert!(
        gap >= Duration::from_millis(1_050),
        "artist photo request started too soon after cover MusicBrainz miss: {gap:?}"
    );
}

#[test]
fn online_cover_503_retries_same_song_and_replaces_logo() {
    let _turn = turn();
    let _policy = PolicyGuard::allow_online();
    let room = temp_room("in-song-retry");
    let cache_dir = room.join("radio-covers");
    let png = png_bytes([40, 200, 160]);
    let logo_file = room.join("logo.png");
    std::fs::write(&logo_file, png_bytes([40, 80, 200])).unwrap();
    let rel_id = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    let rg_id = "12121212-1212-4121-8121-121212121212";

    let mb_body = mb_recording_json(
        "Time Out",
        "Dave Brubeck",
        serde_json::json!([{
            "id": rel_id,
            "title": "Time Out",
            "status": "Official",
            "date": "1959",
            "release-group": {"id": rg_id, "primary-type": "Album", "secondary-types": [], "first-release-date": "1959"}
        }]),
    );
    let phase_ok = Arc::new(AtomicBool::new(false));
    let phase_ok_srv = phase_ok.clone();
    let srv = MockServices::start(move |path, _| {
        if path.starts_with("/ws/2/recording") {
            if !phase_ok_srv.load(Ordering::Acquire) {
                (
                    Duration::ZERO,
                    MockReply::Json(503, vec![("Retry-After".into(), "1".into())], "{}".into()),
                )
            } else {
                (Duration::ZERO, MockReply::Json(200, vec![], mb_body.clone()))
            }
        } else if path == format!("/caa/release/{rel_id}/front-500") {
            (
                Duration::ZERO,
                MockReply::Bytes(200, vec![("Content-Type".into(), "image/png".into())], png.clone()),
            )
        } else {
            (Duration::ZERO, MockReply::Bytes(404, vec![], vec![]))
        }
    });

    let mut rp = RadioPictures::default();
    rp.set_cover_endpoints(srv.mb_api(), srv.caa_url());
    rp.set_cover_cache_dir(&cache_dir);
    rp.set_cover_retry_delays([Duration::from_millis(200), Duration::from_millis(400)]);
    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";

    rp.sender().send(Answer::Logo {
        logo_url: logo_url.into(),
        path: Some(logo_file.to_string_lossy().into()),
    }).unwrap();

    let w1 = rp.observe(url, "Jazz FM", logo_url, "Dave Brubeck - Time Out", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender().send(Answer::Library {
        key: k1,
        gen: g1,
        song_key: SongKey::of(&s1),
        found: LibraryMatch::default(),
    }).unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    let (ck1, cg1, cs1) = res1.online_cover.unwrap();
    rp.spawn_online_cover(ck1, cg1, cs1);

    // Wait for initial 3 503 attempts to fail transiently; station logo shows meanwhile.
    let until = Instant::now() + Duration::from_secs(15);
    while srv.mb_requests().len() < 3 {
        let _ = rp.collect(|_| LibraryExtras::default());
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = rp.collect(|_| LibraryExtras::default());
    assert_eq!(rp.shown().slot, PictureSlot::Logo);
    assert_eq!(rp.shown().path, logo_file.to_string_lossy());

    // Service recovers; keep observing the SAME song (no new announcement!) until retry succeeds.
    phase_ok.store(true, Ordering::Release);
    let until_cover = Instant::now() + Duration::from_secs(10);
    while rp.shown().slot != PictureSlot::Cover {
        let res = rp.collect(|_| LibraryExtras::default());
        if let Some((ck, cg, cs)) = res.online_cover {
            rp.spawn_online_cover(ck, cg, cs);
        }
        let w = rp.observe(url, "Jazz FM", logo_url, "Dave Brubeck - Time Out", false, true);
        if let Some((ck, cg, cs)) = w.online_cover {
            rp.spawn_online_cover(ck, cg, cs);
        }
        assert!(Instant::now() < until_cover, "in-song retry should replace logo with cover");
        std::thread::sleep(Duration::from_millis(25));
    }

    let art = rp.shown();
    assert_eq!(art.slot, PictureSlot::Cover);
    assert_eq!(art.album, "Time Out · 1959");
    assert!(Path::new(&art.path).is_file());
}
