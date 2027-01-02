//! Songs of services in a window of a background player (#292).
#![cfg(unix)]


mod common;

use chilpa_api::Chilpa;
use chilpa_chiltuipa_remote::state::Mode;
use chiltuipa::app::Item;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_remote::*;
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use chilpa_chiltuipa_tui_player::{Config, Host};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Lock;
impl HoldsProfileLock for Lock {}

struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Runtime {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("pw-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        Runtime(p)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Rig {
    host: Option<Host>,
    paths: SocketPaths,
    _runtime: Runtime,
}

impl Rig {
    fn start() -> Rig {
        Rig::start_with_build("test")
    }

    fn start_with_build(build: &str) -> Rig {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let host = Host::start(listener, || {
            // The player of the real program loads the plugins itself.
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
            api.load_plugins();
            api.approve_plugin(ID);
            // Through the wrapper the real player has: a method it did not forward would answer "not yet" here too.
            chiltuipa::player::process::ProcessEngine::with(FacadeEngine::new(api), None::<chiltuipa::media::Media>)
        }, Config::new(build, 9)).unwrap();
        Rig { host: Some(host), paths, _runtime: runtime }
    }

    fn client(&self) -> RemotePlayer {
        RemotePlayer::connect(&self.paths, "test", Duration::from_secs(10)).expect("connect")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(h) = self.host.take() {
            h.handle().shutdown(false);
            let _ = h.wait();
        }
    }
}

fn window(player: RemotePlayer) -> App {
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    api.clear_queue();
    let mut app = App::with_playback(api, common::terminal(false, false), true, Playback::remote(player));
    common::settle(&mut app, 80, 24);
    app
}


fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The window's own facade has made no sound and holds no queue.
fn silent(app: &App, what: &str) {
    assert!(!app.api.now_playing().playing, "the window's own facade plays after {what}");
    assert!(app.api.queue_paths().is_empty(), "the window's own facade queued after {what}: {:?}", app.api.queue_paths());
}

// A window of a background player starts songs, records and playlists of a service (a plugin) and its stations (#292):
// the player loads the plugin and plays; the window shows the title and the queue. Real host and facade, a plugin of
// shell script in the sandbox, one WAV served on the loopback, the file output: no sound, no account.

const ID: &str = "com.test.headless";

/// Serves one file over HTTP, with the ranges a player asks for.
fn serve(file: std::path::PathBuf) -> String {
    use std::io::{BufRead, BufReader, Write};
    let body = std::fs::read(file).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/song.wav", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let body = body.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut range) = (String::new(), None);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() { break; }
                    if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
                        let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
                        range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
                    }
                    head.push_str(&line);
                }
                let mut stream = stream;
                let total = body.len();
                let (status, from, to) = match range {
                    Some((a, b)) => ("206 Partial Content", a.min(total), b.map_or(total, |b| (b + 1).min(total))),
                    None => ("200 OK", 0, total),
                };
                let slice = &body[from..to.max(from)];
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{total}\r\nConnection: close\r\n\r\n", slice.len(), to.saturating_sub(1));
                if !head.starts_with("HEAD") { let _ = stream.write_all(slice); }
            });
        }
    });
    url
}

/// The plugin: a search with two songs and a record, the record's page, and an address for every song.
fn plugin(url: &str) {
    let folder = Chilpa::plugins_dir().join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Headless fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Headless fixture"}}' ;;
 search) result='{{"tracks":[{{"kind":"track","ref":"track:one","title":"Service Song One","artist":"Fixture Band","album":"Fixture Record","duration_ms":1000}},{{"kind":"track","ref":"track:two","title":"Service Song Two","artist":"Fixture Band","album":"Fixture Record","duration_ms":1000}},{{"kind":"track","ref":"station:one","title":"Fixture Radio","artist":"Radio","duration_ms":0}}],"albums":[{{"kind":"album","ref":"album:one","title":"Fixture Record","artist":"Fixture Band"}}]}}' ;;
 album.get) result='{{"album":{{"kind":"album","ref":"album:one","title":"Fixture Record","artist":"Fixture Band"}},"tracks":[{{"kind":"track","ref":"track:one","title":"Service Song One","artist":"Fixture Band","album":"Fixture Record","duration_ms":1000}},{{"kind":"track","ref":"track:two","title":"Service Song Two","artist":"Fixture Band","album":"Fixture Record","duration_ms":1000}}]}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"wav"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn until(app: &mut App, what: &str, done: impl Fn(&str) -> bool) -> String {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        let screen = common::settle(app, 100, 30);
        if done(&screen) {
            return screen;
        }
        assert!(Instant::now() < end, "{what} never came\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn titles(m: &chilpa_chiltuipa_remote::state::Model) -> Vec<String> {
    m.queue.iter().map(|q| q.text.as_ref().map(|t| t.title.clone()).unwrap_or_default()).collect()
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The window with the plugin searched; None when the sandbox is not there.
fn searched(watch: bool) -> Option<(Rig, App, RemotePlayer)> {
    let wav = TempFile(std::env::temp_dir().join(format!("headless-{}.wav", std::process::id())));
    common::playable_wav(&wav.0, &[]);
    let url = serve(wav.0.clone());
    drop(wav);
    plugin(&url);
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return None;
    }
    let _ = watch;
    for c in "/fixture\n".chars() {
        press(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    until(&mut app, "the songs in the search", |s| s.contains("Service Song One"));
    Some((rig, app, watcher))
}

fn onto(app: &mut App, title: &str) {
    press(app, KeyCode::Home);
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Source { title: t, .. }) if t == title) {
            return;
        }
        press(app, KeyCode::Down);
    }
    panic!("no row {title}");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_song_of_a_service_found_in_the_search_plays_in_the_player_with_its_title() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = searched(false) else { return };
    onto(&mut app, "Service Song One");
    press(&mut app, KeyCode::Enter);
    wait_for("the song plays in the player", || {
        let m = watcher.model();
        m.transport.mode == Mode::Playing && titles(&m).first().is_some_and(|t| t == "Service Song One")
    });
    assert!(app.notice.is_empty() || !app.notice.contains("Not yet"), "{}", app.notice);
    until(&mut app, "the title in the window", |s| s.contains("Service Song One"));
    silent(&app, "a song of a service");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_record_of_a_service_plays_from_its_page_and_the_list_follows() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = searched(false) else { return };
    onto(&mut app, "Fixture Record");
    press(&mut app, KeyCode::Enter);
    until(&mut app, "the page of the record", |s| s.contains("Service Song Two"));
    press(&mut app, KeyCode::Enter);
    wait_for("both songs are in the player's queue", || titles(&watcher.model()) == ["Service Song One", "Service Song Two"]);
    wait_for("it plays", || watcher.model().transport.mode == Mode::Playing);
    silent(&app, "a record of a service");
    // The window is gone (:q): the one second song ends and the next one of the list follows it in the player alone.
    drop(app);
    wait_for("the next song follows", || {
        let m = watcher.model();
        m.current.and_then(|c| m.queue.iter().position(|q| q.id == c)).is_some_and(|i| i + 1 == m.queue.len())
    });
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_song_of_a_records_page_is_queued_in_the_player_with_its_title() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = searched(false) else { return };
    onto(&mut app, "Fixture Record");
    press(&mut app, KeyCode::Enter);
    until(&mut app, "the page of the record", |s| s.contains("Service Song Two"));
    app.run("list.queue", &Value::Null);
    wait_for("the song is queued", || titles(&watcher.model()).len() == 1 && titles(&watcher.model())[0].starts_with("Service Song"));
    silent(&app, "queueing a song of a service");
}

fn card(id: &str, collection: bool) -> FoundCard {
    FoundCard { source: ID.into(), id: id.into(), title: "x".into(), collection, entity: if collection { "album" } else { "track" }.into(), ..Default::default() }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_station_of_a_service_without_a_length_plays_with_its_title() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = searched(false) else { return };
    onto(&mut app, "Fixture Radio");
    press(&mut app, KeyCode::Enter);
    wait_for("the station plays in the player", || {
        let m = watcher.model();
        m.transport.mode == Mode::Playing && titles(&m).first().is_some_and(|t| t == "Fixture Radio")
    });
    silent(&app, "a station");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_record_sent_to_the_player_plays_its_songs_and_what_is_not_allowed_is_refused() {
    let _turn = common::turn();
    let Some((_rig, app, watcher)) = searched(false) else { return };
    // Refused with an answer, nothing taken: an act that writes to an account, a plugin the player does not know, a row that
    // is no service's, an id with an escape sequence in it.
    let mut answers = Vec::new();
    let ask = |act: &str, row: FoundCard| {
        watcher.send_all(vec![Cmd::Found { act: act.into(), rows: vec![row] }]).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let got = watcher.answers();
            if let Some(f) = got.first() {
                return f.code;
            }
            assert!(Instant::now() < end, "no answer to {act}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let with = |source: &str, id: &str| FoundCard { source: source.into(), id: id.into(), ..card("track:one", false) };
    answers.push(ask("favorite", with(ID, "track:one")));
    answers.push(ask("play", with("com.test.unknown", "track:one")));
    answers.push(ask("play", with("", "track:one")));
    answers.push(ask("play", with(ID, "track:\u{1b}[31mone")));
    assert_eq!(answers, [Code::BadRequest, Code::NotFound, Code::BadRequest, Code::BadRequest]);
    assert!(watcher.model().queue.is_empty(), "{:?}", titles(&watcher.model()));
    // Text the service wrote has no control characters when it arrives.
    let mut row = card("track:one", false);
    row.title = "Red\u{1b}[31mText".into();
    row.item = r#"{"kind":"track","ref":"track:one","title":"Red\u001b[31mText","artist":"A\u001b]0;x\u0007"}"#.into();
    watcher.send_all(vec![Cmd::Found { act: "queue".into(), rows: vec![row] }]).unwrap();
    wait_for("queued", || !watcher.model().queue.is_empty());
    assert!(titles(&watcher.model()).iter().all(|t| !t.chars().any(char::is_control)), "{:?}", titles(&watcher.model()));
    watcher.send_all(vec![Cmd::Clear]).unwrap();
    wait_for("cleared", || watcher.model().queue.is_empty());
    watcher.send_all(vec![Cmd::Found { act: "play".into(), rows: vec![card("album:one", true)] }]).unwrap();
    wait_for("the songs of the record are in the queue", || titles(&watcher.model()).iter().any(|t| t == "Service Song Two"));
    wait_for("it plays", || watcher.model().transport.mode == Mode::Playing);
    drop(app);
}

#[test]
fn the_player_bar_of_a_window_of_the_player_has_the_cover_of_a_library_song() {
    let _turn = common::turn();
    let rig = Rig::start();
    let _watcher = rig.client();
    let mut app = window(rig.client());
    app.run("list.play", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.play", &Value::Null);
    wait_for("a song plays in the player", || {
        app.tick();
        app.now.playing && !app.now.title.is_empty()
    });
    wait_for("its cover is in the bar", || {
        app.tick();
        !app.now.artwork.is_empty()
    });
    assert!(std::path::Path::new(&app.now.artwork).is_file(), "{}", app.now.artwork);
}

/// Asserts for a while that the player never plays, nor holds, a song of the banned artist.
fn never_heard(app: &mut App, watcher: &RemotePlayer, what: &str) {
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        app.tick();
        let m = watcher.model();
        assert!(m.transport.mode != Mode::Playing, "{what}: the player plays ({:?})", titles(&m));
        assert!(titles(&m).iter().all(|t| !t.starts_with("Service Song")), "{what}: the player holds {:?}", titles(&m));
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn banned() -> Option<(Rig, App, RemotePlayer)> {
    let (rig, mut app, watcher) = searched(false)?;
    assert_eq!(app.api.blacklist_toggle_artist("Fixture Band", ""), Some(true));
    for _ in 0..20 {
        common::settle(&mut app, 100, 30);
        std::thread::sleep(Duration::from_millis(50));
    }
    Some((rig, app, watcher))
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_banned_song_of_a_service_is_not_started_by_enter_and_what_plays_goes_on() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = banned() else { return };
    onto(&mut app, "Service Song One");
    press(&mut app, KeyCode::Enter);
    assert!(!app.notice.is_empty(), "a sentence says why");
    never_heard(&mut app, &watcher, "play");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_banned_song_of_a_service_is_not_queued() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = banned() else { return };
    onto(&mut app, "Service Song One");
    app.run("list.queue", &Value::Null);
    never_heard(&mut app, &watcher, "queue");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_banned_song_of_a_service_is_not_put_next() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = banned() else { return };
    onto(&mut app, "Service Song One");
    app.run("list.next", &Value::Null);
    never_heard(&mut app, &watcher, "next");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
fn a_record_of_a_banned_artist_goes_over_its_page_and_no_song_of_it_plays() {
    let _turn = common::turn();
    let Some((_rig, mut app, watcher)) = banned() else { return };
    onto(&mut app, "Fixture Record");
    app.run("list.queue", &Value::Null);
    never_heard(&mut app, &watcher, "record queue");
    onto(&mut app, "Fixture Record");
    app.run("list.play", &Value::Null);
    never_heard(&mut app, &watcher, "record play");
    until(&mut app, "the page of the record", |s| s.contains("Service Song Two"));
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    never_heard(&mut app, &watcher, "page enter");
    app.run("list.queue", &Value::Null);
    never_heard(&mut app, &watcher, "page queue");
}
