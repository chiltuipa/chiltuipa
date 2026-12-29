//! A station left behind across a restart (#362): its own name (from saved
//! stations or remembered in chiltuipa's own data, never in Chilpa's files),
//! the radio sign, no times or progress line or seek, Space joins it live again
//! through resolve and relay, after a quit as after a crash, and other music ends that. Both standalone windows and the
//! background player with an attached window behave the same.

mod common;

use chiltuipa::radio::{self, Station};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Starts a fresh window without clearing the restored queue, like a real restart.
fn restart_app() -> chiltuipa::app::App {
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut a = chiltuipa::app::App::new(api, common::terminal(false, false), true);
    a.discover_pace(Duration::ZERO, Duration::ZERO);
    settle(&mut a, 80, 24);
    a
}

fn draw(app: &mut chiltuipa::app::App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

fn spawn_stream(icy_name: &str) -> (String, Arc<AtomicUsize>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (h, s) = (hits.clone(), stop.clone());
    let header = if icy_name.is_empty() {
        "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n".to_string()
    } else {
        format!("HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: {icy_name}\r\n\r\n")
    };
    thread::spawn(move || {
        while !s.load(Ordering::Acquire) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            // On macOS and Windows a connection takes over that the listener does not wait.
            stream.set_nonblocking(false).unwrap();
            h.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(header.as_bytes());
            let chunk = vec![0u8; 4096];
            for _ in 0..8 {
                if s.load(Ordering::Acquire) || stream.write_all(&chunk).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    });
    (format!("http://127.0.0.1:{port}/hkrivfrongdvv"), hits, stop)
}

fn write_listenlist(paths: &[&str], seconds: f64) {
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    std::fs::create_dir_all(&data).unwrap();
    let origins: Vec<serde_json::Value> = paths.iter().map(|_| serde_json::Value::Null).collect();
    let removed: Vec<bool> = paths.iter().map(|_| false).collect();
    let placement: Vec<&str> = paths.iter().map(|_| "Original").collect();
    let doc = serde_json::json!({
        "version": 1,
        "buffers": [{
            "id": 1,
            "name": "Queue",
            "renamed": false,
            "epoch": 3,
            "paths": paths,
            "origins": origins,
            "removed": removed,
            "placement": placement,
            "groups": [],
            "order": (0..paths.len()).collect::<Vec<_>>(),
            "cursor": 0,
            "seconds": seconds,
            "shuffle": false,
            "repeat": 0,
            "stop_after": null
        }],
        "active": 1,
        "selected": 1,
        "next": 2
    });
    std::fs::write(data.join("listenlist.json"), serde_json::to_string(&doc).unwrap()).unwrap();
}

fn assert_radio_bar(app: &mut chiltuipa::app::App, expected_title: &str) {
    assert!(app.now.live, "expected live=true");
    assert!(!app.now.playing && !app.now.paused, "restored station must be stopped, not paused: {:?}", app.now);
    assert_eq!(app.now.title, expected_title);
    assert_eq!(app.now.artist, "Live radio");
    assert_eq!(app.now.seconds, 0.0);
    assert_eq!(app.now.total, 0.0);

    let screen = draw(app, 100, 24);
    assert!(screen.contains(expected_title), "{screen}");
    assert!(!screen.contains("hkrivfrongdvv"), "path tail leaked as title:\n{screen}");
    assert!(!screen.contains("0:24"), "elapsed time leaked:\n{screen}");
    assert!(!screen.contains("0:00"), "total time leaked:\n{screen}");
    assert!(screen.contains("\u{1F4FB}") || screen.contains("R "), "radio sign missing:\n{screen}");
    assert!(!screen.contains("\u{1F3E0}") && !screen.contains("  L "), "library house sign shown:\n{screen}");
    let live_line = screen.lines().find(|l| l.contains("Live")).expect("Live line missing");
    assert!(!live_line.contains('─') && !live_line.contains('━') && !live_line.contains('╸'), "progress line shown: {live_line}");
    assert!(app.pointer.map.progress.is_none(), "clickable seek bar must be disabled");

    // Screen reader announces Radio and Live without emoji or times.
    app.reader.on = true;
    let sr = draw(app, 100, 24);
    assert!(sr.contains(&format!("Radio, {expected_title}")), "{sr}");
    assert!(sr.contains("Live"), "{sr}");
    assert!(!sr.contains("\u{1F4FB}"), "no emoji in screen reader mode:\n{sr}");
    assert!(!sr.contains("0:24") && !sr.contains("0:00"), "{sr}");
    app.reader.on = false;

    // There is no seeking in a station, and each way to ask for it says so.
    for (action, args) in [("playback.seek", serde_json::json!({"value": 30.0})), ("playback.seekForward", serde_json::Value::Null)] {
        app.notice.clear();
        app.run(action, &args);
        assert_eq!(app.notice, "Cannot seek in live radio.", "{action}");
    }
    app.tick();
    assert_eq!(app.now.seconds, 0.0);
}

#[test]
fn saved_station_restores_saved_name_sign_and_space_rejoins_live() {
    let _turn = turn();
    let (url, hits, stop) = spawn_stream("Old ICY Name");
    let mut saved = radio::Stations::default();
    saved.add(Station::new("Kpop Rewind", &url, "Korea", "kpop").unwrap()).unwrap();
    radio::save_stations(&saved).unwrap();

    // Even if last-radio.json had an older name, saved station wins.
    let mut last = radio::LastRadio::default();
    last.remember_station(&Station::new("Older Remembered", &url, "", "").unwrap());
    radio::save_last(&last).unwrap();

    write_listenlist(&[&url], 24.0);
    let mut a = restart_app();
    a.api.set_keep_queue(true);
    a.tick();

    assert_radio_bar(&mut a, "Kpop Rewind");
    assert_eq!(hits.load(Ordering::SeqCst), 0, "must not auto-connect on startup");

    // Space joins live again through resolve and a fresh loopback relay.
    a.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut a, "rejoined through relay", |a| {
        a.notice.contains("Playing radio") && radio::is_relay_address(&a.api.now_playing().path)
    });
    assert!(hits.load(Ordering::SeqCst) >= 1);
    stop.store(true, Ordering::Release);
}

#[test]
fn station_from_search_remembers_name_in_chiltuipa_data_only() {
    let _turn = turn();
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    let (url, hits, stop) = spawn_stream("");

    // Play an unsaved station with its name (as directory search does).
    {
        let mut a = app(false, false);
        a.api.set_keep_queue(true);
        a.radio_play_address(&url, Some("Kpop Rewind".into())).unwrap();
        assert!(!a.stations.items.iter().any(|s| s.url == url), "must not add to saved stations");
        wait(&mut a, "station relay opened", |a| {
            radio::is_relay_address(&a.api.now_playing().path) && hits.load(Ordering::SeqCst) >= 2
        });
        a.leave_station();
        drop(a.into_api());
    }

    // Name is in chiltuipa's own file, never in Chilpa's files.
    let last_path = radio::last_station_path().unwrap();
    let last_text = std::fs::read_to_string(&last_path).unwrap();
    assert!(last_text.contains("Kpop Rewind"), "{last_text}");
    for name in ["listenlist.json", "queue.json", "sounding.json", "settings.conf"] {
        let p = data.join(name);
        if p.exists() {
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            assert!(!text.contains("Kpop Rewind"), "station name leaked into Chilpa's {name}");
        }
    }

    write_listenlist(&[&url], 24.0);
    let hits_before = hits.load(Ordering::SeqCst);
    let mut restarted = restart_app();
    restarted.api.set_keep_queue(true);
    restarted.tick();

    assert_radio_bar(&mut restarted, "Kpop Rewind");
    thread::sleep(Duration::from_millis(500));
    restarted.tick();
    assert_eq!(hits.load(Ordering::SeqCst), hits_before, "must not auto-connect on startup");

    // Space joins live again through a fresh relay.
    restarted.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut restarted, "rejoined through relay", |a| {
        a.notice.contains("Playing radio") && radio::is_relay_address(&a.api.now_playing().path)
    });
    assert!(hits.load(Ordering::SeqCst) > hits_before);
    stop.store(true, Ordering::Release);
}

#[test]
fn music_another_program_left_in_the_queue_after_the_station_is_what_was_on_last() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let song = a_song();
    let url = "https://stream.zeno.fm/hkrivfrongdvv";
    let kept = || {
        let mut last = radio::LastRadio::default();
        last.remember_station(&Station::new("Kpop Rewind", url, "", "").unwrap());
        last.on = Some(url.into());
        radio::save_last(&last).unwrap();
        write_listenlist(&[&song], 2.0);
    };

    kept();
    let mut a = restart_app();
    a.api.set_keep_queue(true);
    for _ in 0..3 {
        a.tick();
    }
    assert!(!a.radio_active() && !a.now.live && a.now.paused && a.now.path == song, "{:?}", a.now);
    assert!(a.now.seconds >= 1.9, "at its place: {:?}", a.now);
    assert_eq!(radio::load_last().on, None);
    a.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut a, "the song goes on", |a| a.now.playing && !a.now.paused && a.now.path == song);
    drop(a.into_api());

    kept();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);
    for _ in 0..3 {
        engine.tick();
        thread::sleep(Duration::from_millis(120));
        let seen = engine.observe();
        assert_eq!((seen.mode, seen.sound.live, seen.sound.station.as_ref()), (chilpa_chiltuipa_remote::state::Mode::Paused, false, ""));
    }
    assert_eq!(radio::load_last().on, None);
    engine.player(PlayerCmd::Toggle).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while engine.observe().mode != chilpa_chiltuipa_remote::state::Mode::Playing {
        assert!(Instant::now() < end, "the song goes on");
        engine.tick();
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(engine.api().now_playing().path, song);
}

#[test]
fn a_station_that_cannot_be_reached_stays_and_can_be_tried_again() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    // Nothing listens there.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/hkrivfrongdvv");
    let mut last = radio::LastRadio::default();
    last.remember_station(&Station::new("Kpop Rewind", &url, "", "").unwrap());
    radio::save_last(&last).unwrap();

    write_listenlist(&[&url], 24.0);
    let mut a = restart_app();
    a.api.set_keep_queue(true);
    a.tick();
    for _ in 0..2 {
        a.run("playback.toggle", &serde_json::Value::Null);
        assert!(a.notice.contains("Connecting to Kpop Rewind"), "looked up again: {}", a.notice);
        wait(&mut a, "the error", |a| !a.now.error.is_empty());
        assert!(a.radio_active() && !a.now.playing, "{:?}", a.now);
        assert_eq!((a.now.title.as_str(), a.now.live), ("Kpop Rewind", true));
        assert_ne!(a.api.now_playing().path, url, "Chilpa never gets the bare address");
    }
    drop(a.into_api());

    // Not joined, and still there at the next start; the same in the player.
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);
    for _ in 0..2 {
        engine.player(PlayerCmd::Toggle).unwrap();
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            engine.tick();
            let seen = engine.observe();
            assert_eq!(seen.sound.station_name.as_ref(), "Kpop Rewind");
            if !seen.sound.station_said.is_empty() && !seen.sound.station_said.contains("Connecting") {
                assert_eq!(seen.mode, chilpa_chiltuipa_remote::state::Mode::Stopped);
                break;
            }
            assert!(Instant::now() < end, "no error: {:?}", seen.sound);
            thread::sleep(Duration::from_millis(25));
        }
        assert_ne!(engine.api().now_playing().path, url);
    }
}

#[test]
fn unknown_address_shows_host_not_path_tail_with_radio_sign() {
    let _turn = turn();
    let bare = "https://stream.zeno.fm/hkrivfrongdvv";
    write_listenlist(&[bare], 24.0);

    let mut a = restart_app();
    a.api.set_keep_queue(true);
    a.tick();

    assert_radio_bar(&mut a, "stream.zeno.fm");
}

#[test]
fn the_station_that_was_on_comes_back_after_a_quit_and_after_a_crash_and_other_music_ends_that() {
    let _turn = turn();
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    let (url, hits, stop) = spawn_stream("");
    let mut a = app(false, false);
    a.api.set_keep_queue(true);
    a.radio_play_address(&url, Some("Kpop Rewind".into())).unwrap();
    // One request looks the station up and one is the relay's; the server takes them one after the other.
    wait(&mut a, "the station's relay", |a| radio::is_relay_address(&a.api.now_playing().path) && hits.load(Ordering::SeqCst) >= 2);
    // Written now, as a program that is killed here would leave it.
    a.api.set_keep_queue(true);
    let killed = std::fs::read(data.join("listenlist.json")).unwrap();
    let relay = a.api.now_playing().path.clone();
    assert!(String::from_utf8_lossy(&killed).contains(&relay));
    a.leave_station();
    drop(a.into_api());

    for crashed in [false, true] {
        if crashed {
            std::fs::write(data.join("listenlist.json"), &killed).unwrap();
        }
        let asked = hits.load(Ordering::SeqCst);
        let mut a = restart_app();
        a.api.set_keep_queue(true);
        a.tick();
        assert_radio_bar(&mut a, "Kpop Rewind");
        thread::sleep(Duration::from_millis(500));
        a.tick();
        assert_eq!(hits.load(Ordering::SeqCst), asked, "nothing is asked before the listener wants it");
        let kept = std::fs::read_to_string(data.join("listenlist.json")).unwrap();
        assert!(!kept.contains(&relay), "{kept}");
        a.run("playback.toggle", &serde_json::Value::Null);
        wait(&mut a, "live again", |a| radio::is_relay_address(&a.api.now_playing().path) && hits.load(Ordering::SeqCst) >= asked + 2);
        assert_ne!(a.api.now_playing().path, relay);
        a.leave_station();
        drop(a.into_api());
    }

    // Whoever does not keep the queue gets no station back either.
    let mut api = chiltuipa::services::new_facade();
    api.set_keep_queue(false);
    let mut a = chiltuipa::app::App::new(api, common::terminal(false, false), true);
    settle(&mut a, 80, 24);
    assert!(!a.radio_active() && !a.now.live, "{:?}", a.now);
    a.api.set_keep_queue(true);
    drop(a.into_api());

    // Other music is what was on last.
    let mut a = restart_app();
    a.tick();
    assert!(a.radio_active());
    a.key(KeyEvent::from(KeyCode::Enter));
    settle(&mut a, 80, 24);
    a.key(KeyEvent::from(KeyCode::Enter));
    wait(&mut a, "library track", |a| a.now.playing && a.now.path.ends_with(".wav"));
    assert_eq!(radio::load_last().on, None);
    drop(a.into_api());
    let mut a = restart_app();
    a.tick();
    assert!(!a.radio_active() && !a.now.live, "{:?}", a.now);
    stop.store(true, Ordering::Release);
}

/// The path of a track of the library, found by playing it.
fn a_song() -> String {
    let mut a = app(false, false);
    a.key(KeyEvent::from(KeyCode::Enter));
    settle(&mut a, 80, 24);
    a.key(KeyEvent::from(KeyCode::Enter));
    wait(&mut a, "library track", |a| a.now.playing && a.now.path.ends_with(".wav"));
    a.now.path.clone()
}

#[test]
fn a_song_behind_the_station_does_not_hide_it_and_playing_it_ends_the_station_for_good() {
    let _turn = turn();
    let (url, _hits, stop) = spawn_stream("");
    let song = a_song();
    let mut a = app(false, false);
    a.api.set_keep_queue(true);
    a.radio_play_address(&url, Some("Kpop Rewind".into())).unwrap();
    wait(&mut a, "the station's relay", |a| radio::is_relay_address(&a.api.now_playing().path));
    a.enqueue_here(std::slice::from_ref(&song));
    a.leave_station();
    drop(a.into_api());

    let mut a = restart_app();
    a.tick();
    assert_radio_bar(&mut a, "Kpop Rewind");
    a.key(KeyEvent::from(KeyCode::Enter));
    settle(&mut a, 80, 24);
    a.key(KeyEvent::from(KeyCode::Enter));
    wait(&mut a, "library track", |a| a.now.playing && a.now.path.ends_with(".wav"));
    assert_eq!(radio::load_last().on, None);
    a.run("ui.queue", &serde_json::json!({"argument": "clear"}));
    settle(&mut a, 80, 24);
    assert!(!a.radio_active() && !a.now.live, "{:?}", a.now);
    drop(a.into_api());

    // Not brought back at the start, and so not later either: the first look is the only one.
    let mut last = radio::load_last();
    last.on = Some(url.clone());
    radio::save_last(&last).unwrap();
    write_listenlist(&[&song], 2.0);
    let mut api = chiltuipa::services::new_facade();
    api.set_keep_queue(false);
    let mut a = chiltuipa::app::App::new(api, common::terminal(false, false), true);
    settle(&mut a, 80, 24);
    a.api.set_keep_queue(true);
    a.run("ui.queue", &serde_json::json!({"argument": "clear"}));
    settle(&mut a, 80, 24);
    assert!(!a.radio_active() && !a.now.live, "{:?}", a.now);
    stop.store(true, Ordering::Release);
}

#[test]
fn a_station_of_chilpas_own_radio_plugin_stays_chilpas() {
    use chilpa_chiltuipa_tui_player::Engine;
    let _turn = turn();
    let data = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap()).join("chilpa");
    let (url, _hits, stop) = spawn_stream("");
    let card = serde_json::json!({"url": url, "source": "radio", "picture": "",
        "entry": {"id": "one", "title": "Plugin FM", "subtitle": "", "kind": "item", "live": true, "playable": true}});
    let kept = || {
        write_listenlist(&[&url], 24.0);
        std::fs::write(data.join("sounding.json"), card.to_string()).unwrap();
    };
    kept();
    let mut a = restart_app();
    a.api.set_keep_queue(true);
    a.tick();
    let known = a.api.now_playing();
    assert!(known.live && known.title == "Plugin FM", "Chilpa knows its station: {known:?}");
    assert!(!a.radio_active());
    assert_eq!(a.now.title, "Plugin FM");
    // Space is Chilpa's own: it plays the address itself, and a pause does not make it ours either.
    a.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut a, "Chilpa plays it", |a| a.api.now_playing().playing && !a.api.now_playing().paused);
    assert_eq!(a.api.now_playing().path, url);
    a.set_paused(true);
    a.tick();
    // The stream of this test holds no sound, so what is said of it then is Chilpa's; it is shown as it is.
    assert!(!a.radio_active(), "{:?}", a.now);
    let said = a.api.now_playing().title.clone();
    assert_eq!(a.now.title, said);
    drop(a.into_api());

    kept();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);
    let seen = engine.observe();
    assert_eq!(seen.sound.station.as_ref(), "", "not one of ours");
    assert!(seen.now_playing.is_some_and(|now| now.title.contains("Plugin FM")));
    stop.store(true, Ordering::Release);
}

#[test]
fn normal_file_is_untouched_after_restart() {
    let _turn = turn();
    let song = a_song();

    write_listenlist(&[&song], 2.0);
    let mut a = restart_app();
    a.api.set_keep_queue(true);
    a.tick();

    assert!(!a.now.live, "normal file must not be treated as live radio");
    assert!(!a.radio_active());
    let screen = draw(&mut a, 100, 24);
    assert!(screen.contains("Dew"), "normal file keeps its title:\n{screen}");
    assert!(screen.contains("0:30"), "normal file keeps its duration:\n{screen}");
    assert!(screen.contains('─') || screen.contains('━'), "normal file keeps its progress line:\n{screen}");
    assert!(!screen.contains("\u{1F4FB}") && !screen.contains(" R "), "normal file must not show radio sign:\n{screen}");
}

#[test]
fn background_player_restores_station_and_rejoins_live_on_toggle() {
    use chilpa_chiltuipa_tui_player::{Engine, PlayerCmd};
    let _turn = turn();
    let (url, hits, stop) = spawn_stream("");

    let mut last = radio::LastRadio::default();
    last.remember_station(&Station::new("Kpop Rewind", &url, "Korea", "kpop").unwrap());
    radio::save_last(&last).unwrap();

    write_listenlist(&[&url], 24.0);
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    api.set_keep_queue(true);
    let mut engine = chiltuipa::player::FacadeEngine::new(api);

    let seen = engine.observe();
    assert!(seen.sound.live, "player must mark restored station live");
    assert_eq!(seen.mode, chilpa_chiltuipa_remote::state::Mode::Stopped);
    assert_eq!(seen.position_ms, 0);
    assert_eq!(seen.sound.station.as_ref(), url.as_str());
    assert_eq!(seen.sound.station_name.as_ref(), "Kpop Rewind");
    // The title belongs to an entry of the queue, and the station is in none before it is joined.
    assert!(seen.queue.is_empty() && seen.now_playing.is_none());
    assert_eq!(hits.load(Ordering::SeqCst), 0, "player must not auto-connect on startup");

    // Seek does nothing on restored station.
    engine.player(PlayerCmd::Seek { to_ms: 15_000 }).unwrap();
    engine.player(PlayerCmd::SeekBy { by_ms: 5_000 }).unwrap();
    assert_eq!(engine.observe().position_ms, 0);

    // It stays so however long nobody asks for it, and its bare address is out of Chilpa's queue.
    for _ in 0..4 {
        engine.tick();
        thread::sleep(Duration::from_millis(120));
        let seen = engine.observe();
        assert_eq!((seen.mode, seen.position_ms, seen.sound.station_name.as_ref()), (chilpa_chiltuipa_remote::state::Mode::Stopped, 0, "Kpop Rewind"));
        assert_ne!(engine.api().now_playing().path, url);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Toggle joins live again through resolve and a fresh relay.
    engine.player(PlayerCmd::Toggle).unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        engine.tick();
        let seen = engine.observe();
        if seen.sound.station_said.contains("Playing radio") {
            assert!(radio::is_relay_address(&engine.api().now_playing().path));
            break;
        }
        assert!(Instant::now() < end, "player never rejoined: {:?}", seen.sound);
        thread::sleep(Duration::from_millis(25));
    }
    assert!(hits.load(Ordering::SeqCst) >= 1);
    stop.store(true, Ordering::Release);
}

#[cfg(unix)]
#[test]
fn attached_window_shows_restored_station_and_space_rejoins_live() {
    use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Host};
    use std::os::unix::fs::PermissionsExt;

    struct Lock;
    impl HoldsProfileLock for Lock {}

    let room = turn();
    let (url, hits, stop) = spawn_stream("");

    let mut last = radio::LastRadio::default();
    last.remember_station(&Station::new("Kpop Rewind", &url, "Korea", "kpop").unwrap());
    radio::save_last(&last).unwrap();
    write_listenlist(&[&url], 24.0);

    let rt = room.join("rt");
    std::fs::create_dir_all(&rt).unwrap();
    std::fs::set_permissions(&rt, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&rt), "station-back").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let host = Host::start(listener, || {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        api.set_keep_queue(true);
        chiltuipa::player::FacadeEngine::new(api)
    }, Config::new("test", 1)).unwrap();

    let remote = chiltuipa::player::client::RemotePlayer::connect(&paths, "test", Duration::from_secs(10)).unwrap();
    let mut win = chiltuipa::app::App::with_playback(
        chilpa_api::Chilpa::with_listed(Vec::new(), Vec::new()),
        common::terminal(false, false),
        true,
        chiltuipa::app::Playback::remote(remote),
    );
    win.tick();

    assert_radio_bar(&mut win, "Kpop Rewind");
    assert_eq!(hits.load(Ordering::SeqCst), 0, "must not auto-connect on attach");

    win.run("playback.toggle", &serde_json::Value::Null);
    wait(&mut win, "attached window rejoined live", |w| {
        w.notice.contains("Playing radio")
    });
    assert!(hits.load(Ordering::SeqCst) >= 1);

    stop.store(true, Ordering::Release);
    host.handle().shutdown(true);
    let _ = host.wait();
}
