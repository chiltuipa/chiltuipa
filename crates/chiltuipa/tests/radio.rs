//! Built-in internet radio (#340): `.m3u` / `.pls` resolution, error wording, directory search,
//! saved stations management, player bar display (radio sign, station name, announced song, Live),
//! screen reader announcements, and CLI validation.

mod common;

use chiltuipa::radio::{self, DirectoryQuery, RadioError, Station};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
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
    let resolved = radio::resolve_address(&format!("{hls_base}/live.m3u8"), "").unwrap();
    assert_eq!(resolved.url, format!("{hls_base}/live.m3u8"));
    assert_eq!(resolved.content_type, "application/vnd.apple.mpegurl");
    t2.join().unwrap();

    let enc = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:6,\nchunk0.ts\n";
    let (enc_base, t_enc) = spawn_http(http_reply("200 OK", "application/vnd.apple.mpegurl", "", enc));
    assert_eq!(radio::resolve_address(&format!("{enc_base}/enc.m3u8"), ""), Err(RadioError::HlsEncrypted));
    t_enc.join().unwrap();

    let fmp4 = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6,\nchunk0.m4s\n";
    let (fmp4_base, t_fmp4) = spawn_http(http_reply("200 OK", "application/vnd.apple.mpegurl", "", fmp4));
    let resolved_fmp4 = radio::resolve_address(&format!("{fmp4_base}/fmp4.m3u8"), "").unwrap();
    assert_eq!(resolved_fmp4.url, format!("{fmp4_base}/fmp4.m3u8"));
    t_fmp4.join().unwrap();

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

    // Add second station and reorder with Alt+Up.
    key(&mut app, KeyCode::Char('A'));
    for c in "https://two.example/live.mp3".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.stations.items.len(), 2);
    app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::ALT));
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

/// Ticks the engine until what it shows passes `done`.
fn until(engine: &mut chiltuipa::player::FacadeEngine, what: &str, done: impl Fn(&chilpa_chiltuipa_remote::observe::Observed) -> bool) {
    use chilpa_chiltuipa_tui_player::Engine;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        engine.tick();
        let seen = engine.observe();
        if done(&seen) {
            return;
        }
        assert!(std::time::Instant::now() < end, "{what}: {:?}", seen.sound);
        thread::sleep(std::time::Duration::from_millis(30));
    }
}

/// Mono 16-bit silence of `seconds` seconds at 8 kHz.
fn silence(seconds: u32) -> Vec<u8> {
    let data = seconds * 16_000;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for part in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 8_000u32.to_le_bytes().to_vec(), 16_000u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        wav.extend(part);
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    wav
}

/// A station server that counts how often it is asked; its stream ends after `seconds`.
fn station_server(seconds: u32) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    let reply = http_reply("200 OK", "audio/wav", "", &silence(seconds));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let reply = reply.clone();
            thread::spawn(move || {
                let _ = stream.write_all(&reply);
            });
        }
    });
    (format!("http://127.0.0.1:{port}/live.wav"), asked)
}

#[test]
fn a_player_with_no_window_steps_saved_stations_and_joins_a_broken_one_again() {
    use chilpa_chiltuipa_tui_player::{Engine, EngineError, PlayerCmd};
    let _turn = turn();
    let (one, asked) = station_server(1);
    let (two, _) = station_server(1);
    let mut saved = radio::Stations::default();
    saved.add(Station::new("One", &one, "", "").unwrap()).unwrap();
    saved.add(Station::new("Two", &two, "", "").unwrap()).unwrap();
    radio::save_stations(&saved).unwrap();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);

    engine.player(PlayerCmd::Station { url: one.clone(), name: String::new(), public: false }).unwrap();
    assert!(engine.busy(), "busy while connecting");
    assert_eq!(engine.observe().sound.station_name.as_ref(), "One", "the name of the saved list");
    until(&mut engine, "joined again after the stream ended", |seen| {
        seen.sound.station_said.contains("trying again") || seen.sound.station_said.contains("Reconnecting")
    });
    assert!(engine.busy(), "busy while joining again");
    until(&mut engine, "the station is asked again", |_| asked.load(std::sync::atomic::Ordering::SeqCst) >= 3);

    engine.player(PlayerCmd::Next).unwrap();
    assert_eq!(*engine.observe().sound.station, *two);
    engine.player(PlayerCmd::Previous).unwrap();
    assert_eq!(*engine.observe().sound.station, *one);
    engine.player(PlayerCmd::Stop).unwrap();
    assert!(!engine.busy(), "not busy after stop");
    // A request that was on its way when the stop came still arrives.
    thread::sleep(std::time::Duration::from_secs(1));
    let after = asked.load(std::sync::atomic::Ordering::SeqCst);
    for _ in 0..20 {
        engine.tick();
        thread::sleep(std::time::Duration::from_millis(150));
    }
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), after, "a stop ends the joining again");
    assert!(engine.observe().sound.live, "the station stays the source");

    // A station a window found in the public directory is held to its rule here too, also after a stop and a save.
    let (three, asked) = station_server(1);
    let refused = radio::RadioError::Refused.to_string();
    let none = |asked: &std::sync::atomic::AtomicUsize| assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "no request is made");
    engine.player(PlayerCmd::Station { url: three.clone(), name: "Found".into(), public: true }).unwrap();
    assert!(engine.observe().sound.station_public);
    until(&mut engine, "the station is refused", |seen| *seen.sound.station_said == *refused);
    none(&asked);
    saved.add(Station { public: true, ..Station::new("Found", &three, "", "").unwrap() }).unwrap();
    radio::save_stations(&saved).unwrap();
    engine.player(PlayerCmd::Station { url: two.clone(), name: String::new(), public: false }).unwrap();
    assert!(!engine.observe().sound.station_public);
    engine.player(PlayerCmd::Next).unwrap();
    assert_eq!(*engine.observe().sound.station, *three);
    until(&mut engine, "the saved station is refused", |seen| *seen.sound.station_said == *refused);
    none(&asked);

    // Chilpa's own services are never a station.
    let bad = PlayerCmd::Station { url: "https://api.chilpa.app/stream.mp3".into(), name: String::new(), public: false };
    assert_eq!(engine.player(bad), Err(EngineError::Failed));
}

#[cfg(unix)]
#[test]
fn a_window_that_attaches_shows_the_players_station_and_next_save_and_mark_work() {
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, Host, PlayerCmd};
    use std::os::unix::fs::PermissionsExt;
    struct TestLock;
    impl chilpa_chiltuipa_remote::unix::HoldsProfileLock for TestLock {}
    let _turn = turn();
    let (one, _) = station_server(60);
    let (two, _) = station_server(60);
    let mut saved = radio::Stations::default();
    saved.add(Station::new("Two", &two, "", "").unwrap()).unwrap();
    radio::save_stations(&saved).unwrap();

    let runtime = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-radio-attach-{}", std::process::id())));
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "radio-attach").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
    let mut cfg = Config::new("test", 1);
    cfg.quiet = std::time::Duration::from_secs(60);
    let url = one.clone();
    let host = Host::start(listener, move || {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        let mut engine = chiltuipa::player::FacadeEngine::new(api);
        engine.player(PlayerCmd::Station { url, name: "One".into(), public: false }).unwrap();
        engine
    }, cfg).unwrap();

    let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", std::time::Duration::from_secs(5)).unwrap();
    let api = chiltuipa::services::new_facade();
    let mut app = chiltuipa::app::App::with_playback(api, common::terminal(false, false), false, chiltuipa::app::Playback::remote(player));
    wait(&mut app, "the station is heard of", |app| app.now.live && app.now.playing);

    // Save the station that plays; it gets the playing mark, and Space is offered.
    app.open_radio();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.stations.items.len(), 2, "{}", app.radio_page.as_ref().unwrap().notice);
    let screen = settle(&mut app, 120, 24);
    let mark = screen.lines().find(|l| l.contains('▶')).unwrap_or_else(|| panic!("no playing mark: {screen}"));
    assert!(mark.contains("One"), "{screen}");
    assert!(screen.contains("Space stop/start"), "{screen}");
    key(&mut app, KeyCode::Esc);

    // Next from One (last in the list) wraps to Two; the player does the step.
    wait(&mut app, "an entry to step from", |app| app.now.playing);
    app.run("playback.next", &serde_json::Value::Null);
    wait(&mut app, "the player is at the next station", |app| app.now.title.contains("Two") || app.now.artist.contains("Two"));

    host.handle().shutdown(false);
    let _ = host.wait();
}

#[test]
fn a_station_that_is_connecting_does_not_borrow_the_last_tracks_title() {
    let _turn = turn();
    let mut app = app(false, false);
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "a library track plays", |app| app.now.playing && !app.now.title.is_empty());
    let track = app.now.title.clone();
    app.radio_play_address("https://slow.invalid/live", Some("Slow FM".into())).unwrap();
    app.tick();
    assert!(app.now.title != track && app.now.artist != track, "{} / {}", app.now.title, app.now.artist);
}

#[test]
fn the_search_sentence_is_drawn_once_and_space_is_offered_only_with_a_station() {
    let _turn = turn();
    let mut app = app(false, false);
    app.open_radio();
    let screen = settle(&mut app, 120, 24);
    assert!(screen.contains("Enter play"), "{screen}");
    assert!(!screen.contains("Space stop/start"), "no station, no Space: {screen}");
    key(&mut app, KeyCode::Char('s'));
    let screen = settle(&mut app, 120, 24);
    assert_eq!(screen.matches("only when you press Enter").count(), 1, "{screen}");
    assert!(app.radio_page.as_ref().unwrap().notice.contains("only when you press Enter"), "kept for the screen reader");
}

#[test]
fn a_huge_stations_file_is_not_read_in() {
    let _turn = turn();
    let path = radio::stations_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pad = " ".repeat(5 * 1024 * 1024);
    std::fs::write(&path, format!(r#"{{"stations":[{{"url":"https://a.example/live"}}]{pad}}}"#)).unwrap();
    assert!(radio::load_stations().items.is_empty());
}

#[test]
fn a_broken_stations_file_is_said_and_never_written_over() {
    let _turn = turn();
    let path = radio::stations_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let broken = r#"{"stations":[{"url":"https://a.example/live"}"#;
    std::fs::write(&path, broken).unwrap();
    let mut app = app(false, false);
    app.open_radio();
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("The saved stations file cannot be read."), "{screen}");
    key(&mut app, KeyCode::Char('A'));
    typed(&mut app, "https://b.example/live");
    key(&mut app, KeyCode::Enter);
    assert!(app.radio_page.as_ref().unwrap().notice.contains("nothing is saved"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn what_another_window_saved_stays_when_this_one_adds_renames_moves_and_removes() {
    let _turn = turn();
    let station = |n: &str| Station::new(n, &format!("https://{n}.example/live"), "", "").unwrap();
    let mut app = app(false, false);
    app.open_radio();
    key(&mut app, KeyCode::Char('A'));
    typed(&mut app, "https://one.example/live");
    key(&mut app, KeyCode::Enter);

    // The other window: puts its station first.
    let mut other = radio::load_stations();
    radio::change_stations(&mut other, |s| s.add(station("two")).map(|_| s.move_item(0, 1))).unwrap();

    // This window still shows only its own; the new name goes to that one, not to what stands in its place now.
    key(&mut app, KeyCode::Char('e'));
    typed(&mut app, "Mine");
    key(&mut app, KeyCode::Enter);
    let saved = radio::load_stations();
    let shown: Vec<_> = saved.items.iter().map(|s| (s.name.as_str(), s.url.as_str())).collect();
    assert_eq!(shown, [("two", "https://two.example/live"), ("Mine", "https://one.example/live")]);
    assert_eq!((app.stations.clone(), app.radio_page.as_ref().unwrap().cursor), (saved, 1));

    radio::change_stations(&mut other, |s| s.add(station("three"))).unwrap();
    app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::ALT));
    let urls = || radio::load_stations().items.iter().map(|s| s.url.clone()).collect::<Vec<_>>();
    assert_eq!(urls(), ["https://one.example/live", "https://two.example/live", "https://three.example/live"]);
    key(&mut app, KeyCode::Char('d'));
    settle(&mut app, 90, 24);
    key(&mut app, KeyCode::Char('y'));
    assert_eq!(urls(), ["https://two.example/live", "https://three.example/live"]);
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
                    // On macOS and Windows a connection takes over that the listener does not wait.
                    stream.set_nonblocking(false).unwrap();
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
fn a_song_chosen_on_the_queue_page_while_a_station_is_looked_for_is_not_replaced_by_it() {
    let _turn = turn();
    let mut app = app(false, false);
    library_track(&mut app);
    // A station whose server takes the call and answers late.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/live.mp3", listener.local_addr().unwrap());
    let (answer, late) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut late = Some(late);
        for mut stream in listener.incoming().flatten() {
            use std::io::{Read, Write};
            let _ = stream.read(&mut [0u8; 1024]);
            if let Some(late) = late.take() {
                let _ = late.recv();
            }
            let _ = stream.write_all(&http_reply("200 OK", "audio/mpeg", "icy-name: Late FM\r\n", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
        }
    });
    app.radio_play_address(&url, Some("Late FM".into())).unwrap();
    app.run("ui.queue", &serde_json::Value::Null);
    settle(&mut app, 80, 24);
    let before = app.now.path.clone();
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert!(!app.radio_active(), "the choice lets the station go");
    wait(&mut app, "the chosen song plays", |app| app.now.playing && app.now.path != before);
    answer.send(()).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < end {
        app.tick();
        assert!(!app.radio_active() && !app.now.path.starts_with("http"), "the station took the place of {}", app.now.path);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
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

    // Help sheet lists Alt+Up, Alt+Down (no J, K, or arrow glyphs), and the key line says Alt+↑↓ order.
    key(&mut app, KeyCode::Esc);
    let hints = app.hints();
    assert!(hints.contains("Alt+↑↓ order"), "{hints}");
    assert!(!hints.contains("J/K"), "{hints}");
    key(&mut app, KeyCode::Esc);
    app.run("ui.showShortcuts", &serde_json::Value::Null);
    let sheet = app.sheet.as_ref().unwrap();
    let radio_row = sheet.lines.iter().find(|(_, desc)| desc.contains("Reorder saved stations")).unwrap();
    assert!(radio_row.0.contains("Alt+Up") && radio_row.0.contains("Alt+Down"), "{radio_row:?}");
    assert!(!radio_row.0.contains('J') && !radio_row.0.contains('K'), "{radio_row:?}");
    assert!(!radio_row.0.contains('↑') && !radio_row.0.contains('↓'), "{radio_row:?}");
}

#[cfg(unix)]
#[test]
fn reattached_window_keeps_live_radio_bar_and_space_stops_instead_of_pausing() {
    use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
    use chilpa_chiltuipa_remote::state::{Mode, Repeat, Sound, State, INTERNED_FROM};
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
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
                stop_after: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText {
                    title: "Miles Davis - So What".into(),
                    artist: "Harbor FM".into(),
                    album: String::new(),
                    duration_ms: 0,
                }),
                texts,
                sound: Sound { live: true, source: "MP3 128".into(), ..Default::default() },
                server_setup: Default::default(),
                servers: Default::default(),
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
    let runtime = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-radio-reattach-{}", std::process::id())));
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
}

#[test]
fn a_detached_radio_relay_keeps_serving_in_the_player_until_the_queue_is_cleared() {
    use chilpa_chiltuipa_tui_player::{Engine, QueueCmd};
    let _turn = turn();
    let mut window = app(false, false);
    let (base, _server) = spawn_http_loop(http_reply("200 OK", "audio/mpeg", "", b"ID3\x03\x00\x00\x00\x00\x00\x00"));
    let url = format!("{base}/live.mp3");
    window.radio_play_address(&url, Some("Handed FM".into())).unwrap();
    wait(&mut window, "station resolved", |app| app.notice.contains("Playing radio"));
    let handed = window.take_detached_radio();
    drop(window);
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api).with_radio(handed);
    let seen = engine.observe();
    assert!(seen.sound.live, "the handed-over station must still be live");
    assert_eq!(*seen.sound.station, *url);
    assert_eq!(&*seen.sound.station_name, "Handed FM");
    engine.queue(QueueCmd::Clear).unwrap();
    assert!(!engine.observe().sound.live);
    assert!(engine.observe().sound.station.is_empty());
}

#[test]
fn the_live_line_is_said_in_the_listeners_language() {
    let _turn = turn();
    let mut app = app(false, false);
    let other = chilpa_i18n::languages().iter().find(|language| {
        chilpa_i18n::set_language(language);
        chilpa_i18n::t("Live") != "Live"
    });
    assert!(other.is_some(), "no catalogue words Live differently");
    app.now.path = "https://harbor.example/live".into();
    app.now.playing = true;
    app.now.live = true;
    let word = chilpa_i18n::t("Live");
    let screen = draw(&mut app, 90, 24);
    chilpa_i18n::set_language("en");
    // A wide letter takes two cells; the screen text has a space after it.
    let plain = |text: &str| text.chars().filter(|c| *c != ' ').collect::<String>();
    assert!(plain(&screen).contains(&plain(&word)), "{word}: {screen}");
}

fn count(asked: &std::sync::atomic::AtomicUsize) -> usize {
    asked.load(std::sync::atomic::Ordering::SeqCst)
}

/// Runs `tick` for `seconds`, longer than the first wait before a station is joined again.
fn go_on(seconds: f32, mut tick: impl FnMut()) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds);
    while std::time::Instant::now() < end {
        tick();
        thread::sleep(std::time::Duration::from_millis(30));
    }
}

/// A player with no window that plays to a file.
fn player() -> chiltuipa::player::FacadeEngine {
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    chiltuipa::player::FacadeEngine::new(api)
}

/// Starts the first song of the library.
fn library_track(app: &mut chiltuipa::app::App) -> String {
    key(app, KeyCode::Enter);
    settle(app, 80, 24);
    key(app, KeyCode::Enter);
    wait(app, "a library track plays", |app| app.now.playing && !app.now.title.is_empty() && app.now.path.ends_with(".wav") && !app.now.path.starts_with("http"));
    app.now.path.clone()
}

/// An address on this machine where nothing listens.
fn dead_address() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://127.0.0.1:{}/dead.mp3", listener.local_addr().unwrap().port())
}

/// The saved queue as Chilpa wrote it, with the paths of Windows as they are and not as JSON writes them.
fn saved_queue() -> String {
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    ["listenlist.json", "queue.json"].iter().map(|name| std::fs::read_to_string(data.join(name)).unwrap_or_default().replace(r"\\", r"\")).collect()
}

#[test]
fn the_sleep_timer_and_a_cleared_queue_and_the_last_track_mark_end_a_station_in_a_window() {
    let _turn = turn();
    for how in ["sleep", "clear", "last"] {
        let (url, asked) = station_server(if how == "last" { 2 } else { 60 });
        let mut app = app(false, false);
        app.radio_play_address(&url, Some("Night FM".into())).unwrap();
        wait(&mut app, "the station plays", |app| app.now.playing && app.now.seconds >= 1.0);
        match how {
            "sleep" => app.api.set_sleep_timer(Some(std::time::Duration::from_millis(300))),
            "clear" => {
                typed(&mut app, ":queue clear");
                key(&mut app, KeyCode::Enter);
            }
            _ => assert!(app.api.set_stop_after(Some(0))),
        }
        wait(&mut app, "the station ends", |app| !app.now.playing);
        let before = count(&asked);
        let mut said = Vec::new();
        go_on(3.5, || {
            app.tick();
            said.push(app.notice.clone());
            assert!(!app.now.playing, "{how}: it plays again");
        });
        assert_eq!(count(&asked), before, "{how}: the station was asked again");
        assert!(!said.iter().any(|line| line.contains("trying again")), "{how}: {said:?}");
        assert_eq!(app.radio_active(), how != "clear", "{how}: Space starts it again, unless the queue was emptied");
    }
}

#[test]
fn the_sleep_timer_ends_a_station_in_the_player_also_when_it_broke_before() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    // One that plays when the time comes, and one whose stream ended before: the facade forgets its timer there.
    for (seconds, timer) in [(60, 1500), (1, 2500)] {
        let (url, asked) = station_server(seconds);
        let mut engine = player();
        engine.player(PlayerCmd::Station { url, name: "Night FM".into(), public: false }).unwrap();
        until(&mut engine, "the station plays", |seen| seen.sound.station_said.contains("Playing radio"));
        engine.api().set_sleep_timer(Some(std::time::Duration::from_millis(timer)));
        go_on(timer as f32 / 1000.0 + 0.5, || engine.tick());
        let before = count(&asked);
        go_on(6.0, || {
            engine.tick();
            assert!(!engine.api().now_playing().playing, "a station of {seconds} s plays after the timer");
        });
        assert_eq!(count(&asked), before, "a station of {seconds} s was asked again after the timer");
        assert_eq!(engine.observe().sound.station_said.as_ref(), "", "nothing is left of what it said");
    }
}

#[test]
fn a_station_that_fails_leaves_the_music_that_plays_alone() {
    let _turn = turn();
    let mut app = app(false, false);
    let path = library_track(&mut app);
    let title = app.now.title.clone();
    app.radio_play_address(&dead_address(), Some("Dead FM".into())).unwrap();
    wait(&mut app, "the failure is said", |app| app.notice.contains("No network connection"));
    app.tick();
    assert!(!app.radio_active() && !app.now.live, "the song is the source");
    assert_eq!((&app.now.path, &app.now.title), (&path, &title));
    app.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut app, "Space pauses the song", |app| app.now.playing && app.now.paused);
    app.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut app, "Space goes on with the song", |app| app.now.playing && !app.now.paused);
    app.run("playback.next", &serde_json::Value::Null);
    wait(&mut app, "Next is the next song", |app| app.now.playing && app.now.path != path && app.now.path.ends_with(".wav") && !app.now.path.starts_with("http"));
}

#[test]
fn a_station_that_fails_leaves_the_station_that_plays_alone_and_next_gets_past_it() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let ((one, _), dead, (three, _)) = (station_server(60), dead_address(), station_server(60));
    let mut saved = radio::Stations::default();
    for (name, url) in [("One", &one), ("Dead", &dead), ("Three", &three)] {
        saved.add(Station::new(name, url, "", "").unwrap()).unwrap();
    }
    radio::save_stations(&saved).unwrap();
    let mut engine = player();
    engine.player(PlayerCmd::Station { url: one.clone(), name: String::new(), public: false }).unwrap();
    until(&mut engine, "One plays", |seen| seen.sound.station_said.contains("Playing radio"));
    engine.player(PlayerCmd::Next).unwrap();
    assert_eq!(*engine.observe().sound.station, *dead);
    until(&mut engine, "the failure is said", |seen| seen.sound.station_said.contains("No network connection"));
    let seen = engine.observe();
    assert_eq!((&*seen.sound.station, &*seen.sound.station_name), (one.as_str(), "One"));
    assert!(engine.api().now_playing().playing, "One was not stopped");
    let wire = engine.api().now_playing().path.clone();
    go_on(1.0, || engine.tick());
    assert!(engine.api().now_playing().playing && engine.api().now_playing().path == wire, "One plays on through its relay");
    engine.player(PlayerCmd::Next).unwrap();
    assert_eq!(*engine.observe().sound.station, *three, "Next goes on behind the one that failed");
    until(&mut engine, "Three plays", |seen| seen.sound.station_said.contains("Playing radio: Three"));
    engine.player(PlayerCmd::Toggle).unwrap();
    assert!(!engine.api().now_playing().playing, "Space stops what sounds");
}

#[test]
fn a_station_that_always_ends_after_a_second_is_given_up_after_three_tries() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let (url, asked) = station_server(1);
    let mut engine = player();
    engine.player(PlayerCmd::Station { url: url.clone(), name: "Short FM".into(), public: false }).unwrap();
    let (mut said, end) = (Vec::<String>::new(), std::time::Instant::now() + std::time::Duration::from_secs(60));
    while !said.last().is_some_and(|line| line.contains("after 3 tries")) {
        engine.tick();
        let line = engine.observe().sound.station_said.to_string();
        if said.last() != Some(&line) {
            said.push(line);
        }
        assert!(std::time::Instant::now() < end, "never given up: {said:?}");
        thread::sleep(std::time::Duration::from_millis(30));
    }
    for n in 1..=3 {
        assert_eq!(said.iter().filter(|line| line.contains(&format!("({n} of 3)"))).count(), 1, "{said:?}");
    }
    let before = count(&asked);
    go_on(10.5, || engine.tick());
    assert_eq!(count(&asked), before);
    let seen = engine.observe();
    assert_eq!((&*seen.sound.station, &*seen.sound.station_said), (url.as_str(), ""), "Space can try again; the line is old news");
}

#[test]
fn no_relay_address_stays_in_the_saved_queue_after_quitting_or_a_crash() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    let (url, _) = station_server(60);

    // A window, with a song queued behind the station.
    let mut window = app(false, false);
    let song = library_track(&mut window);
    window.radio_play_address(&url, Some("Left FM".into())).unwrap();
    wait(&mut window, "the station plays", |app| app.now.playing && app.now.seconds >= 1.0);
    window.enqueue_here(std::slice::from_ref(&song));
    // Written now, not at the next of Chilpa's own moments.
    window.api.set_keep_queue(true);
    assert!(saved_queue().contains("http://127.0.0.1:"), "Chilpa saves the address while the station plays: {}", saved_queue());
    let killed = std::fs::read(data.join("listenlist.json")).unwrap();
    window.leave_station();
    drop(window.into_api());
    let kept = saved_queue();
    assert!(!kept.contains("http://127.0.0.1:") && kept.contains(&song), "{kept}");

    // Killed on the station: the next start takes the address out, and the song is still there.
    std::fs::write(data.join("listenlist.json"), killed).unwrap();
    let api = chiltuipa::services::new_facade();
    assert!(!api.now_playing().path.starts_with("http"), "{}", api.now_playing().path);
    let kept = saved_queue();
    assert!(!kept.contains("http://127.0.0.1:") && kept.contains(&song), "{kept}");
    drop(api);

    // The player.
    let mut engine = player();
    engine.player(PlayerCmd::Station { url, name: "Left FM".into(), public: false }).unwrap();
    until(&mut engine, "the station plays", |seen| seen.position_ms >= 1000);
    assert!(saved_queue().contains("http://127.0.0.1:"), "{}", saved_queue());
    engine.save().unwrap();
    drop(engine);
    assert!(!saved_queue().contains("http://127.0.0.1:"), "{}", saved_queue());
}

#[test]
fn the_line_of_a_station_goes_with_the_station() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd, QueueCmd};
    let _turn = turn();
    let (url, _) = station_server(60);
    let mut engine = player();
    engine.player(PlayerCmd::Station { url, name: "Old FM".into(), public: false }).unwrap();
    until(&mut engine, "the station plays", |seen| seen.sound.station_said.contains("Playing radio"));
    engine.queue(QueueCmd::Clear).unwrap();
    assert_eq!(engine.observe().sound.station_said.as_ref(), "");
}

#[test]
fn directory_search_reports_left_out_stations_and_announces_for_reader() {
    let _turn = turn();
    let body = br#"[
        {"name":"Good MP3","url_resolved":"https://mp3.example/live","hls":0,"codec":"MP3","country":"US","tags":"jazz"},
        {"name":"Good HLS","url_resolved":"https://hls.example/live.m3u8","hls":1,"codec":"AAC+","country":"KR","tags":"news"},
        {"name":"Flash Stream","url_resolved":"https://flv.example/live","hls":0,"codec":"FLV","country":"US","tags":"pop"},
        {"name":"Windows Audio","url_resolved":"https://wma.example/live","hls":0,"codec":"WMA","country":"US","tags":"rock"},
        {"name":"No Codec","url_resolved":"https://none.example/live","hls":0,"codec":"","country":"US","tags":"talk"}
    ]"#;
    let (base, handle) = spawn_http(http_reply("200 OK", "application/json", "", body));
    let endpoint = format!("{base}/json/stations/search");
    std::env::set_var(radio::DIRECTORY_ENV, &endpoint);
    let mut app = app(false, false);
    app.reader.on = true;
    typed(&mut app, ":radio search jazz");
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "search results arrived", |app| {
        app.radio_page.as_ref().is_some_and(|p| p.notice.contains("Found 3 stations"))
    });
    std::env::remove_var(radio::DIRECTORY_ENV);
    handle.join().unwrap();

    let notice = app.radio_page.as_ref().unwrap().notice.clone();
    assert_eq!(notice, "Found 3 stations (2 left out).");
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Found 3 stations (2 left out)."), "{screen}");
    let reader_line: String = screen.lines().skip(usize::from(app.reader.place.y)).map(str::trim).collect();
    assert!(reader_line.contains("2 left out"), "screen reader did not announce skipped count: {reader_line}");
    assert!(screen.contains("Good HLS"), "{screen}");
    assert!(screen.contains("Flash Stream"), "{screen}");
}

#[test]
fn fmp4_box_disguised_as_ts_segment_reports_fmp4_error_without_retrying() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let asked_bg = asked.clone();
    let stop_srv = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = stop_srv.clone();
    let srv = thread::spawn(move || {
        while !stop_bg.load(std::sync::atomic::Ordering::Acquire) {
            let Ok((mut s, _)) = listener.accept() else {
                thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            // On macOS and Windows a connection takes over that the listener does not wait.
            s.set_nonblocking(false).unwrap();
            let mut req = [0u8; 1024];
            let n = s.read(&mut req).unwrap_or(0);
            let path = String::from_utf8_lossy(&req[..n])
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            let reply = match path.as_str() {
                "/live.m3u8" => {
                    asked_bg.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    http_reply(
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        "",
                        b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nchunk0\n",
                    )
                }
                "/chunk0" => http_reply("200 OK", "video/mp2t", "", b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isom"),
                _ => http_reply("404 Not Found", "text/plain", "", b""),
            };
            let _ = s.write_all(&reply);
        }
    });

    let url = format!("http://127.0.0.1:{port}/live.m3u8");
    let mut engine = player();
    engine.player(PlayerCmd::Station { url, name: "Box FM".into(), public: false }).unwrap();
    until(&mut engine, "fMP4 error reported", |seen| {
        seen.sound.station_said.contains("format chiltuipa cannot play")
    });
    let before = count(&asked);
    go_on(2.6, || engine.tick());
    stop_srv.store(true, std::sync::atomic::Ordering::Release);
    srv.join().unwrap();
    assert_eq!(count(&asked), before, "non-retryable fMP4 error must not trigger reconnect retries");
}

#[test]
fn sleep_off_cancels_timer_in_background_player() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let mut engine = player();
    engine.player(PlayerCmd::Sleep(10)).unwrap();
    assert!(engine.api().sleep_timer_remaining().is_some());
    engine.player(PlayerCmd::Sleep(0)).unwrap();
    assert!(engine.api().sleep_timer_remaining().is_none(), "Sleep(0) must clear the sleep timer");
}

#[test]
fn seek_on_station_in_background_player_says_not_possible() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let (url, _) = station_server(60);
    let mut engine = player();
    engine.player(PlayerCmd::Station { url, name: "Live FM".into(), public: false }).unwrap();
    until(&mut engine, "the station plays", |seen| seen.position_ms >= 500);
    engine.player(PlayerCmd::Seek { to_ms: 5000 }).unwrap();
    assert_eq!(engine.observe().sound.station_said.as_ref(), "Cannot seek in live radio.");
}

#[test]
fn the_queue_page_names_the_station_and_not_its_relay_address() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let (url, _) = station_server(60);
    let mut app = app(false, false);
    app.radio_play_address(&url, Some("Night FM".into())).unwrap();
    wait(&mut app, "the station plays", |app| app.now.playing && app.now.seconds >= 0.5);
    let relay = app.api.now_playing().path.clone();
    let tail = relay.rsplit('/').next().unwrap().to_owned();
    app.run("ui.queue", &serde_json::Value::Null);
    let screen = settle(&mut app, 120, 24);
    assert!(!screen.contains(&tail), "{screen}");
    assert!(screen.lines().filter(|line| line.contains("Night FM")).count() >= 2, "the row and the player bar: {screen}");
    app.api.stop();
    drop(app);

    // The same for the rows a player without a window sends.
    let mut engine = player();
    engine.player(PlayerCmd::Station { url, name: "Night FM".into(), public: false }).unwrap();
    until(&mut engine, "the station plays", |seen| seen.position_ms >= 500 && !seen.queue.is_empty());
    let row = engine.observe().queue[0].track;
    assert_eq!(engine.text(row).unwrap().title, "Night FM");
}

#[test]
fn music_that_cannot_start_leaves_the_station_on() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd, QueueCmd};
    const BLOCKED: &str = "Anna Bell";
    let _turn = turn();
    let mut engine = player();
    let api = engine.api();
    let (mut blocked, mut open) = (Vec::new(), Vec::new());
    for album in api.albums(50, 0) {
        let songs = api.album_tracks(album.id);
        let into = if album.artist == BLOCKED { &mut blocked } else { &mut open };
        into.extend(songs.into_iter().map(|t| (t.id as u64, t.path)));
    }
    assert_eq!(api.blacklist_toggle_artist(BLOCKED, ""), Some(true));
    // The blacklist hides in the background.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        engine.api().clear_queue();
        engine.api().play_from(&[blocked[0].1.clone()], 0);
        if engine.api().queue_paths().is_empty() {
            break;
        }
        assert!(std::time::Instant::now() < end, "the blacklist never took hold");
        go_on(0.1, || engine.tick());
    }

    let (url, _) = station_server(60);
    engine.player(PlayerCmd::Station { url: url.clone(), name: "Night FM".into(), public: false }).unwrap();
    until(&mut engine, "the station plays", |seen| seen.sound.station_said.contains("Playing radio"));
    let relay = engine.api().now_playing().path.clone();
    engine.queue(QueueCmd::PlayTracks { tracks: vec![blocked[0].0], start: 0 }).unwrap();
    go_on(1.0, || engine.tick());
    assert_eq!(*engine.observe().sound.station, *url, "the station is still the source");
    assert!(engine.api().now_playing().playing && engine.api().now_playing().path == relay, "it plays on");

    engine.queue(QueueCmd::PlayTracks { tracks: vec![open[0].0], start: 0 }).unwrap();
    until(&mut engine, "the song took its place", |seen| seen.sound.station.is_empty() && seen.position_ms > 0);
    assert_eq!(engine.api().now_playing().path, open[0].1);
}

/// The same in a window that plays by itself, with the program's own look at the blacklist and with Chilpa's alone.
#[test]
fn a_blocked_record_leaves_the_station_on_in_a_window_that_plays_itself() {
    const BLOCKED: &str = "Anna Bell";
    let _turn = turn();
    let mut app = app(false, false);
    let (mut blocked, mut open) = (Vec::new(), Vec::new());
    for album in app.api.albums(50, 0) {
        let into = if album.artist == BLOCKED { &mut blocked } else { &mut open };
        into.extend(app.api.album_track_rows(album.id));
    }
    assert!(!blocked.is_empty() && !open.is_empty());
    assert_eq!(app.api.blacklist_toggle_artist(BLOCKED, ""), Some(true));
    // Chilpa's own blacklist hides in the background.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        app.api.clear_queue();
        app.api.play_from(&[blocked[0].path.clone()], 0);
        if app.api.queue_paths().is_empty() {
            break;
        }
        assert!(std::time::Instant::now() < end, "the blacklist never took hold");
        go_on(0.1, || {
            app.tick();
        });
    }

    let (url, _) = station_server(60);
    app.radio_play_address(&url, Some("Night FM".into())).unwrap();
    wait(&mut app, "the station plays", |app| app.now.playing && app.now.seconds >= 0.5);
    let relay = app.api.now_playing().path.clone();
    for strict in [true, false] {
        app.config.ban_strict = strict;
        for whole in [true, false] {
            // The window rounds down to whole seconds, too coarse for one second of listening.
            let before = app.api.now_playing().seconds;
            if whole {
                app.start_all(&blocked);
            } else {
                app.start_song(&blocked, 0);
            }
            go_on(1.0, || {
                app.tick();
            });
            let case = format!("strict {strict}, whole record {whole}: {:?}", app.now);
            assert_eq!(app.radio_active_url().as_deref(), Some(url.as_str()), "the station is still the source; {case}");
            assert_eq!(app.api.now_playing().path, relay, "{case}");
            let after = app.api.now_playing().seconds;
            assert!(app.now.playing && after > before, "it still sounds, {before} to {after}; {case}");
            assert!(!app.now.error.contains("No network"), "music that cannot start is no fault of the station; {case}");
        }
    }

    app.start_all(&open);
    assert!(!app.radio_active(), "music that starts takes the station's place");
    wait(&mut app, "the song plays", |app| app.now.playing && app.now.path == open[0].path);
}
