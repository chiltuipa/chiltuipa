//! Live radio song cover, artist photo, station logo and picture cycling (#375).
//!
//! Uses only local HTTP servers on 127.0.0.1 with blocking accepted sockets and
//! generous timeouts; never touches the internet.

mod common;

use chiltuipa::app::radio_cover::{
    fetch_and_cache_logo, lookup_library, Answer, LibraryMatch, PictureSlot, SongKey,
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
    let room = common::room("rcover", "logo");
    let cache_dir = room.dir.join("cache/chiltuipa/radio-logos");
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
    let _ = app.radio_pictures.collect(|_| (None, Some(1959), None));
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
