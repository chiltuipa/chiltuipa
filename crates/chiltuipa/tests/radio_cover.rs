//! Live radio song cover, artist photo, station logo and picture cycling (#375).
//!
//! Uses only local HTTP servers on 127.0.0.1 with blocking accepted sockets and
//! generous timeouts; never touches the internet.

mod common;

use chiltuipa::app::radio_cover::{
    fetch_and_cache_logo, lookup_library, Answer, LibraryExtras, LibraryMatch, PictureSlot, SongKey,
};
use chiltuipa::app::App;
use chiltuipa::radio::{self, DirectoryQuery, Station, SongTitle};
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
    let offline_result = radio::fetch_logo(&origin, &logo_url);
    assert_eq!(offline_result.err(), Some(radio::RadioError::Offline));
    assert_eq!(logo_hits.load(Ordering::SeqCst), 0);
    chilpa_stream::network::configure(chilpa_stream::network::Policy { offline: false, ..prev });

    // Valid PNG logo is downloaded and cached on disk.
    let first = fetch_and_cache_logo(&cache_dir, &origin, &logo_url).expect("logo cached");
    assert!(Path::new(&first).is_file());
    assert_eq!(logo_hits.load(Ordering::SeqCst), 1);

    // Second lookup reads the cached file without contacting the server again.
    let second = fetch_and_cache_logo(&cache_dir, &origin, &logo_url).expect("logo reused");
    assert_eq!(second, first);
    assert_eq!(logo_hits.load(Ordering::SeqCst), 1);

    // SVG is rejected cleanly.
    let svg_url = logo_url.replace("/logo.png", "/bad.svg");
    assert!(fetch_and_cache_logo(&cache_dir, &origin, &svg_url).is_none());

    // Public station cannot fetch a loopback logo.
    assert_eq!(radio::fetch_logo("https://public.example/live.mp3", &logo_url).err(), Some(radio::RadioError::Refused));
    // Chilpa's own services are always refused.
    assert_eq!(radio::fetch_logo(&origin, "https://api.chilpa.app/logo.png").err(), Some(radio::RadioError::Refused));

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
