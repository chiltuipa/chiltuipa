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
    let _turn = turn();
    let body = br#"[
        {"name":"Ambient Waves","url_resolved":"https://ambient.example/stream","country":"Germany","tags":"ambient, chill"},
        {"name":"Has Creds","url_resolved":"https://alice:pw@bad.example/stream","country":"US","tags":"jazz"},
        {"name":"Bad Scheme","url":"ftp://bad.example/stream","country":"UK","tags":"rock"}
    ]"#;
    let (base, handle) = spawn_http(http_reply("200 OK", "application/json", "", body));
    let endpoint = format!("{base}/json/stations/search");
    std::env::set_var(radio::DIRECTORY_ENV, &endpoint);
    let results = radio::search_directory(&DirectoryQuery {
        name: "ambient".into(),
        country: "Germany".into(),
        genre: "ambient".into(),
    });
    std::env::remove_var(radio::DIRECTORY_ENV);
    handle.join().unwrap();
    let results = results.unwrap();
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

    // An external track change (facade playing a library track) clears radio state on tick().
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "library track plays on facade", |app| {
        app.now.playing && !app.now.path.is_empty() && !app.now.path.starts_with("http")
    });
    assert!(!app.radio_active(), "tick() should clear radio when a library track plays");
}

#[test]
fn facade_engine_accepts_http_radio_url_for_background_player() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);
    let url = "http://127.0.0.1:9/stream.mp3";
    use chilpa_tui_player::{Engine, EngineError, QueueCmd};
    let track = engine.intern(url).expect("http URL should be interned");
    engine.queue(QueueCmd::PlayTracks { tracks: vec![track], start: 0 }).expect("PlayTracks should route URL to play_url");
    let obs = engine.observe();
    assert_eq!(obs.queue.len(), 1);
    assert!(obs.sound.live, "radio stream must set sound.live");
    assert_eq!(engine.text(track).unwrap().title, "stream.mp3");

    // Refused Chilpa service URL must return EngineError::Failed rather than a dummy relay URL.
    let bad = engine.intern("https://api.chilpa.app/stream.mp3").unwrap();
    assert_eq!(engine.queue(QueueCmd::PlayTracks { tracks: vec![bad], start: 0 }), Err(EngineError::Failed));

    // Clear clears live radio state.
    engine.queue(QueueCmd::Clear).unwrap();
    let obs_cleared = engine.observe();
    assert!(!obs_cleared.sound.live);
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

#[test]
fn radio_step_and_rename_follow_dynamic_order_and_add_current_mentions_capital_a() {
    let _turn = turn();
    let mut app = app(false, false);

    // Error message names A for adding an address.
    let err = app.radio_add_current().unwrap_err();
    assert!(err.contains("press A"), "{err}");

    app.stations.add(Station::new("Alpha", "https://alpha.example/live", "", "").unwrap()).unwrap();
    app.stations.add(Station::new("Beta", "https://beta.example/live", "", "").unwrap()).unwrap();
    app.stations.add(Station::new("Gamma", "https://gamma.example/live", "", "").unwrap()).unwrap();
    radio::save_stations(&app.stations).unwrap();

    // Play Beta (index 1), then remove Alpha (index 0) and rename Beta -> "Beta Renamed".
    app.radio_play_saved(1);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 0;
    key(&mut app, KeyCode::Char('d'));
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(app.stations.items.len(), 2);
    // Cursor is now on Beta (index 0); rename it.
    key(&mut app, KeyCode::Char('e'));
    for _ in 0..4 {
        key(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "Beta Renamed");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.radio_display().unwrap().0, "Beta Renamed");

    // Next from Beta (now at index 0) must move to Gamma (index 1), not wrap awkwardly.
    app.run("playback.next", &serde_json::Value::Null);
    assert_eq!(app.radio_display().unwrap().0, "Gamma");
}

#[test]
fn radio_page_persists_scroll_for_clicks_ignores_wheel_in_form_and_help_avoids_arrow_glyphs() {
    let _turn = turn();
    let mut app = app(false, false);
    for i in 0..12 {
        app.stations.add(Station::new(&format!("Station {i:02}"), &format!("https://s{i}.example/live"), "", "").unwrap()).unwrap();
    }
    app.open_radio();
    let page = app.radio_page.as_mut().unwrap();
    page.cursor = 10;
    let _ = settle(&mut app, 80, 12);
    assert!(app.radio_page.as_ref().unwrap().top > 0, "drawing scrolled list must persist page.top");

    // Wheel is ignored while SearchForm is active.
    key(&mut app, KeyCode::Char('s'));
    assert!(app.radio_page.as_ref().unwrap().notice.contains("only when you press Enter"));
    let before = app.radio_page.as_ref().unwrap().mode.clone();
    app.mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::ScrollDown,
        column: 5,
        row: 5,
        modifiers: crossterm::event::KeyModifiers::NONE,
    });
    assert_eq!(app.radio_page.as_ref().unwrap().mode, before, "wheel must not move SearchForm field");

    // Help sheet lists Alt+Up, Alt+Down (no arrow glyphs).
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Esc);
    app.run("ui.showShortcuts", &serde_json::Value::Null);
    let sheet = app.sheet.as_ref().unwrap();
    let radio_row = sheet.lines.iter().find(|(_, desc)| desc.contains("Reorder saved stations")).unwrap();
    assert!(radio_row.0.contains("Alt+Up") && radio_row.0.contains("Alt+Down"), "{radio_row:?}");
    assert!(!radio_row.0.contains('↑') && !radio_row.0.contains('↓'), "{radio_row:?}");
}

#[test]
fn reattached_window_keeps_live_radio_bar_and_space_stops_instead_of_pausing() {
    use chilpa_remote::observe::{Observed, ObservedItem, ObservedText};
    use chilpa_remote::state::{Mode, Repeat, Sound, State, INTERNED_FROM};
    use chilpa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
    use std::sync::{Arc, Mutex};

    let _turn = turn();
    let cmds: Arc<Mutex<Vec<PlayerCmd>>> = Arc::new(Mutex::new(Vec::new()));
    let cmds_eng = cmds.clone();

    struct MockLiveEngine {
        cmds: Arc<Mutex<Vec<PlayerCmd>>>,
        playing: bool,
    }
    impl Engine for MockLiveEngine {
        fn observe(&mut self) -> Observed {
            let mut texts = std::collections::HashMap::new();
            texts.insert(INTERNED_FROM, ObservedText {
                title: "Miles Davis - So What".into(),
                artist: "Harbor FM".into(),
                album: String::new(),
                duration_ms: 0,
            });
            Observed {
                queue: vec![ObservedItem { track: INTERNED_FROM, key: Some(1) }],
                current: Some(0),
                mode: if self.playing { Mode::Playing } else { Mode::Stopped },
                position_ms: 0,
                rate_milli: 1000,
                volume: 80,
                shuffle: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText {
                    title: "Miles Davis - So What".into(),
                    artist: "Harbor FM".into(),
                    album: String::new(),
                    duration_ms: 0,
                }),
                texts,
                sound: Sound { live: true, source: "MP3 128".into(), ..Default::default() },
            }
        }
        fn player(&mut self, cmd: PlayerCmd) -> Result<(), EngineError> {
            self.cmds.lock().unwrap().push(cmd.clone());
            match cmd {
                PlayerCmd::Stop => self.playing = false,
                PlayerCmd::Play => self.playing = true,
                _ => {}
            }
            Ok(())
        }
        fn queue(&mut self, _cmd: QueueCmd) -> Result<(), EngineError> { Ok(()) }
        fn found(&mut self, _act: &str, _rows: Vec<chilpa_remote::FoundCard>) -> Result<(), EngineError> { Ok(()) }
        fn save(&mut self) -> Result<(), EngineError> { Ok(()) }
        fn library_rev(&mut self) -> u64 { 1 }
        fn intern(&mut self, _path: &str) -> Option<u64> { None }
        fn text(&mut self, _track: u64) -> Option<ObservedText> { None }
        fn tick(&mut self) {}
    }
    struct TestLock;
    impl chilpa_remote::unix::HoldsProfileLock for TestLock {}
    let _ = State::new(1);
    use std::os::unix::fs::PermissionsExt;
    let runtime = std::env::temp_dir().join(format!("chiltuipa-radio-reattach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime);
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "radio-reattach").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 1);
    cfg.quiet = std::time::Duration::from_secs(60);
    let host = Host::start(listener, move || MockLiveEngine { cmds: cmds_eng.clone(), playing: true }, cfg).unwrap();

    let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", std::time::Duration::from_secs(5)).unwrap();
    let api = chiltuipa::services::new_facade();
    let mut app = chiltuipa::app::App::with_playback(api, common::terminal(false, false), false, chiltuipa::app::Playback::remote(player));
    app.tick();
    assert!(app.now.live, "re-attached window must receive live=true");
    let screen = draw(&mut app, 90, 24);
    assert!(screen.contains("Live"), "{screen}");
    assert!(screen.contains("\u{1F4FB}") || screen.contains("R "), "{screen}");
    assert!(app.pointer.map.progress.is_none());

    // Space sends Stop (not Pause/Toggle) when live radio plays in background.
    app.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut app, "player received Stop", |_| !cmds.lock().unwrap().is_empty());
    assert_eq!(*cmds.lock().unwrap(), vec![PlayerCmd::Stop]);

    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&runtime);
}

#[test]
fn a_detached_radio_relay_keeps_serving_in_the_player_until_the_queue_is_cleared() {
    use chilpa_tui_player::{Engine, QueueCmd};
    let _turn = turn();
    // A public address: nothing is asked of it until a client asks the relay.
    let url = "https://radio.example/live";
    let relay = radio::PlayRelay::start(url, url).unwrap();
    let addr = relay.local_url().strip_prefix("http://").unwrap().split('/').next().unwrap().to_string();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api).with_radio(Some(relay), Some(url.into()), Some("Handed FM".into()));
    let seen = engine.observe();
    assert!(seen.sound.live, "the handed-over station must still be live");
    assert!(std::net::TcpStream::connect(&addr).is_ok(), "the relay must still listen after the handover");
    engine.queue(QueueCmd::Clear).unwrap();
    assert!(!engine.observe().sound.live);
    for _ in 0..250 {
        if std::net::TcpStream::connect(&addr).is_err() {
            return;
        }
        thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the relay did not close");
}
