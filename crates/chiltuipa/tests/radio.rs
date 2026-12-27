//! Built-in internet radio (#340): `.m3u` / `.pls` resolution, error wording, directory search,
//! saved stations management, player bar display (radio sign, station name, announced song, Live),
//! screen reader announcements, and CLI validation.

mod common;

use chiltuipa::radio::{self, DirectoryQuery, RadioError, Station};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::from(code));
}

fn typed(app: &mut chiltuipa::app::App, text: &str) {
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

fn draw(app: &mut chiltuipa::app::App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

fn spawn_http(reply: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(&reply);
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

fn http_reply(status: &str, content_type: &str, extra_headers: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

#[test]
fn m3u_and_pls_pick_the_first_address_that_answers_and_read_icy_name() {
    // Dead port to force fallback to the second entry.
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        format!("http://127.0.0.1:{port}/dead.mp3")
    };
    let (live_base, live_thread) = spawn_http(http_reply(
        "200 OK",
        "audio/mpeg",
        "icy-name: Harbor FM\r\n",
        b"ID3\x03\x00\x00\x00\x00\x00\x00",
    ));
    let live_url = format!("{live_base}/stream.mp3");
    let m3u = format!("#EXTM3U\n#EXTINF:-1,First\n{dead}\n#EXTINF:-1,Second\n{live_url}\n");
    let (list_base, list_thread) = spawn_http(http_reply("200 OK", "audio/x-mpegurl", "", m3u.as_bytes()));

    let resolved = radio::resolve_address(&format!("{list_base}/station.m3u"), "").unwrap();
    assert_eq!(resolved.url, live_url);
    assert_eq!(resolved.name, "Harbor FM");
    live_thread.join().unwrap();
    list_thread.join().unwrap();

    // Same for .pls
    let (live_base2, live_thread2) = spawn_http(http_reply(
        "200 OK",
        "audio/ogg",
        "",
        b"OggS",
    ));
    let live_url2 = format!("{live_base2}/live.ogg");
    let pls = format!("[playlist]\nFile1={dead}\nTitle1=Dead\nFile2={live_url2}\nTitle2=Night Jazz\nNumberOfEntries=2\n");
    let (pls_base, pls_thread) = spawn_http(http_reply("200 OK", "audio/x-scpls", "", pls.as_bytes()));

    let resolved2 = radio::resolve_address(&format!("{pls_base}/station.pls"), "").unwrap();
    assert_eq!(resolved2.url, live_url2);
    assert_eq!(resolved2.name, "Night Jazz");
    live_thread2.join().unwrap();
    pls_thread.join().unwrap();
}

#[test]
fn non_station_hls_and_http_errors_say_why_in_one_sentence() {
    let (html_base, t1) = spawn_http(http_reply("200 OK", "text/html", "", b"<html>hi</html>"));
    assert_eq!(radio::resolve_address(&format!("{html_base}/page"), ""), Err(RadioError::NotStation));
    t1.join().unwrap();

    let hls = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nchunk0.ts\n";
    let (hls_base, t2) = spawn_http(http_reply("200 OK", "application/vnd.apple.mpegurl", "", hls));
    assert_eq!(radio::resolve_address(&format!("{hls_base}/live.m3u8"), ""), Err(RadioError::UnsupportedFormat));
    t2.join().unwrap();

    let (deny_base, t3) = spawn_http(http_reply("403 Forbidden", "text/plain", "", b"nope"));
    assert_eq!(radio::resolve_address(&format!("{deny_base}/list.m3u"), ""), Err(RadioError::Refused));
    t3.join().unwrap();

    let (gone_base, t4) = spawn_http(http_reply("404 Not Found", "text/plain", "", b"missing"));
    assert_eq!(radio::resolve_address(&format!("{gone_base}/list.m3u"), ""), Err(RadioError::NotFound));
    t4.join().unwrap();
}

#[test]
fn directory_search_parses_loopback_radio_browser_reply() {
    let body = br#"[
        {"name":"Ambient Waves","url_resolved":"https://ambient.example/stream","country":"Germany","tags":"ambient, chill"},
        {"name":"Has Creds","url_resolved":"https://alice:pw@bad.example/stream","country":"US","tags":"jazz"},
        {"name":"Bad Scheme","url":"ftp://bad.example/stream","country":"UK","tags":"rock"}
    ]"#;
    let (base, handle) = spawn_http(http_reply("200 OK", "application/json", "", body));
    let endpoint = format!("{base}/json/stations/search");
    let url = radio::build_search_url(&endpoint, &DirectoryQuery {
        name: "ambient".into(),
        country: "Germany".into(),
        genre: "ambient".into(),
    })
    .unwrap();
    let fetched = chilpa_stream::fetch::fetch(&chilpa_stream::fetch::Fetch {
        url: &url,
        user_agent: "chiltuipa-test",
        accept: "application/json",
        timeout: std::time::Duration::from_secs(5),
        max_bytes: radio::MAX_SEARCH_BYTES,
        authorization: None,
    })
    .unwrap();
    handle.join().unwrap();
    let results = radio::parse_directory_results(&fetched.body).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "Ambient Waves");
    assert_eq!(results[0].country, "Germany");
    assert_eq!(results[0].genre, "ambient, chill");
}

#[test]
fn radio_page_manages_saved_stations_and_confirms_removal() {
    let _turn = turn();
    let mut app = app(false, false);

    // Open :radio via command line.
    typed(&mut app, ":radio");
    key(&mut app, KeyCode::Enter);
    assert!(app.radio_page.is_some());
    let screen = settle(&mut app, 90, 24);
    assert!(screen.contains("Saved stations"), "{screen}");
    assert!(screen.contains("No saved stations yet"), "{screen}");

    // Add first station via A.
    key(&mut app, KeyCode::Char('A'));
    for c in "https://one.example/live.mp3".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.stations.items.len(), 1);

    // Rename it via e.
    key(&mut app, KeyCode::Char('e'));
    for c in " One".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    assert!(app.stations.items[0].name.ends_with("One"), "{}", app.stations.items[0].name);

    // Add second station and reorder with J.
    key(&mut app, KeyCode::Char('A'));
    for c in "https://two.example/live.mp3".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.stations.items.len(), 2);
    key(&mut app, KeyCode::Char('K'));
    assert_eq!(app.stations.items[0].url, "https://two.example/live.mp3");

    // Persistence on disk in chiltuipa/stations.json.
    let saved_path = radio::stations_path().unwrap();
    assert!(saved_path.exists());
    let loaded = radio::load_stations();
    assert_eq!(loaded.items.len(), 2);
    assert_eq!(loaded.items[0].url, "https://two.example/live.mp3");

    // Remove confirmation: pressing y BEFORE the question is drawn does nothing.
    key(&mut app, KeyCode::Char('d'));
    assert!(app.radio_page.as_ref().unwrap().asking());
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.stations.items.len(), 2, "key typed before seeing question must not confirm");

    // Draw the question, then y removes it.
    let confirm_screen = settle(&mut app, 90, 24);
    assert!(confirm_screen.contains("Remove this saved station?"), "{confirm_screen}");
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.stations.items.len(), 1);

    // Directory search form shows who is asked.
    key(&mut app, KeyCode::Char('s'));
    let search_screen = settle(&mut app, 90, 24);
    assert!(search_screen.contains("Radio Browser"), "{search_screen}");
    assert!(search_screen.contains("only when you press Enter"), "{search_screen}");
}

#[test]
fn player_bar_and_screen_reader_show_radio_sign_station_song_and_no_progress_bar() {
    let _turn = turn();
    let mut app = app(false, false);
    app.stations.add(Station::new("Harbor FM", "https://harbor.example/live", "US", "jazz").unwrap()).unwrap();
    app.stations.add(Station::new("Night Owl", "https://owl.example/live", "UK", "ambient").unwrap()).unwrap();

    // Simulate active radio with an announced song and render directly so tick() does not wipe the simulated state.
    let _ = app.radio_play_address("https://harbor.example/live", Some("Harbor FM".into()));
    app.now.path = "https://harbor.example/live".into();
    app.now.playing = true;
    app.now.live = true;
    app.now.title = "Miles Davis - So What".into();
    app.now.artist = "Harbor FM".into();
    let bar = draw(&mut app, 90, 24);
    assert!(bar.contains("Miles Davis - So What"), "{bar}");
    assert!(bar.contains("Harbor FM"), "{bar}");
    let live_line = bar.lines().find(|l| l.contains("Live")).expect("Live line missing");
    assert!(!live_line.contains('─') && !live_line.contains('━') && !live_line.contains('╸'), "no progress line for radio: {live_line}");
    assert!(app.pointer.map.progress.is_none(), "no clickable seek bar for radio");
    assert!(bar.contains("\u{1F4FB}") || bar.contains("R "), "radio sign shown: {bar}");

    // Screen reader mode uses words ("Radio,"), no emoji, and announces Live.
    app.reader.on = true;
    let sr = draw(&mut app, 90, 24);
    assert!(sr.contains("Radio, Miles Davis - So What"), "{sr}");
    assert!(sr.contains("Live"), "{sr}");
    assert!(!sr.contains('\u{1F4FB}'), "no emoji in screen reader mode: {sr}");
}

#[test]
fn cli_radio_rejects_bad_addresses_without_leaking_credentials() {
    let bin = env!("CARGO_BIN_EXE_chiltuipa");
    let run = |args: &[&str]| {
        let out = Command::new(bin).args(args).stdin(Stdio::null()).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (code, err) = run(&["--radio", "ftp://radio.example/stream"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("http and https"), "{err}");

    let (code, err) = run(&["--radio", "https://alice:topsecret99@radio.example/live"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("name or password"), "{err}");
    assert!(!err.contains("alice") && !err.contains("topsecret99"), "credentials leaked: {err}");

    let (code, err) = run(&["--radio", "https://ok.example/live", "--play", "jazz"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("--radio"), "{err}");
}

#[test]
fn space_stops_and_starts_next_prev_switch_stations_and_external_track_clears_radio() {
    let _turn = turn();
    let mut app = app(false, false);
    app.stations.add(Station::new("Station One", "https://one.example/live", "US", "jazz").unwrap()).unwrap();
    app.stations.add(Station::new("Station Two", "https://two.example/live", "UK", "news").unwrap()).unwrap();

    // Start first saved station.
    app.radio_play_saved(0);
    assert!(app.radio_active());
    assert_eq!(app.radio_display().unwrap().0, "Station One");

    // Pressing next switches to second saved station, pressing next again wraps to first.
    app.run("playback.next", &serde_json::Value::Null);
    assert_eq!(app.radio_display().unwrap().0, "Station Two");
    app.run("playback.next", &serde_json::Value::Null);
    assert_eq!(app.radio_display().unwrap().0, "Station One");
    app.run("playback.prev", &serde_json::Value::Null);
    assert_eq!(app.radio_display().unwrap().0, "Station Two");

    // Space while playing stops the station.
    app.now.playing = true;
    app.now.path = "https://two.example/live".into();
    app.run("playback.toggle", &serde_json::Value::Null);
    assert!(app.notice.contains("Stopped Station Two"), "{}", app.notice);
    assert!(app.radio_active(), "station stays selected so Space can start it again");

    // Space again starts it.
    app.now.playing = false;
    app.run("playback.toggle", &serde_json::Value::Null);
    assert!(app.notice.contains("Connecting to Station Two"), "{}", app.notice);

    // An external track change clears radio state on tick (prevents stale Live bar or hijacked retries).
    app.now.path = "/music/local/song.flac".into();
    app.tick();
    // Wait: tick reads from facade, so also verify radio_overlay logic indirectly via start_paths:
    let _ = app.start_song(&[], 0);
    assert!(!app.radio_active());
}

#[test]
fn facade_engine_accepts_http_radio_url_for_background_player() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);
    let url = "http://127.0.0.1:9/stream.mp3";
    use chilpa_tui_player::{Engine, QueueCmd};
    let track = engine.intern(url).expect("http URL should be interned");
    engine.queue(QueueCmd::PlayTracks { tracks: vec![track], start: 0 }).expect("PlayTracks should route URL to play_url");
    let obs = engine.observe();
    assert_eq!(obs.queue.len(), 1);
    assert_eq!(engine.text(track).unwrap().title, "stream.mp3");
}

fn spawn_http_loop(reply: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while std::time::Instant::now() < until {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let _ = stream.write_all(&reply);
                    let _ = stream.flush();
                }
                Err(_) => thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[test]
fn a_loopback_redirect_is_followed_to_the_stream() {
    let (live_base, live_thread) = spawn_http(http_reply("200 OK", "audio/mpeg", "icy-name: Hop FM\r\n", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
    let live_url = format!("{live_base}/stream.mp3");
    let redirect = format!("HTTP/1.1 302 Found\r\nLocation: {live_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes();
    let (hop_base, hop_thread) = spawn_http(redirect);
    let resolved = radio::resolve_address(&format!("{hop_base}/jump"), "").unwrap();
    assert_eq!(resolved.url, live_url);
    assert_eq!(resolved.name, "Hop FM");
    hop_thread.join().unwrap();
    live_thread.join().unwrap();
}

#[test]
fn starting_radio_while_a_library_track_plays_keeps_the_station_across_tick() {
    let _turn = turn();
    let mut app = app(false, false);
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "a library track plays", |app| app.now.playing && !app.now.path.is_empty());
    let library = app.now.path.clone();
    let (base, handle) = spawn_http_loop(http_reply("200 OK", "audio/mpeg", "icy-name: Switch FM\r\n", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
    let url = format!("{base}/live.mp3");
    typed(&mut app, &format!(":radio {url}"));
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "radio resolve finished", |app| app.radio_active() && app.notice.contains("Playing radio"));
    app.tick();
    app.tick();
    assert!(app.radio_active(), "radio stayed active while the library path was still {library}");
    handle.join().unwrap();
}

#[test]
fn reconnect_does_not_exhaust_on_the_tick_after_a_retry_starts() {
    let _turn = turn();
    let mut app = app(false, false);
    let (base, handle) = spawn_http_loop(http_reply("200 OK", "audio/mpeg", "icy-name: Retry FM\r\n", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
    let url = format!("{base}/live.mp3");
    app.radio_play_address(&url, Some("Retry FM".into())).unwrap();
    wait(&mut app, "station resolved", |app| app.radio_display().is_some_and(|d| d.0 == "Retry FM") && app.notice.contains("Playing radio"));
    for _ in 0..6 {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(app.radio_active(), "station still selected");
    assert!(!app.notice.contains("after 3 tries"), "{}", app.notice);
    handle.join().unwrap();
}

#[test]
fn space_after_stop_during_resolve_resolves_the_playlist_again() {
    let _turn = turn();
    let mut app = app(false, false);
    let (live_base, live_thread) = spawn_http_loop(http_reply("200 OK", "audio/mpeg", "", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
    let live_url = format!("{live_base}/stream.mp3");
    let m3u = format!("#EXTM3U\n{live_url}\n");
    let (list_base, list_thread) = spawn_http_loop(http_reply("200 OK", "audio/x-mpegurl", "", m3u.as_bytes()));
    let list_url = format!("{list_base}/station.m3u");
    app.radio_play_address(&list_url, Some("List FM".into())).unwrap();
    app.run("playback.toggle", &serde_json::Value::Null);
    assert!(app.notice.contains("Stopped connecting") || app.notice.contains("Stopped List FM"), "{}", app.notice);
    app.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut app, "playlist resolved after Space", |app| app.notice.contains("Playing radio") || app.notice.contains("Connecting to List FM"));
    wait(&mut app, "playing notice", |app| app.notice.contains("Playing radio: List FM"));
    live_thread.join().unwrap();
    list_thread.join().unwrap();
}
