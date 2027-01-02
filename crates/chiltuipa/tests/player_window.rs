//! The window as a client of the player: it never plays or queues by its own facade, and what the
//! player sends is drawn without control characters. Real host and facade (temporary profile,
//! generated WAV files, the file output: no sound), and a scripted player for what a real one
//! does not send.
#![cfg(unix)]


mod common;

use chilpa_api::Chilpa;
use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_remote::*;
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use chilpa_chiltuipa_tui_player::{Config, Host};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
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
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
            // The player of the real program loads its plugins itself.
            api.load_plugins();
            FacadeEngine::new(api)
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

const ACTIONS: &[&str] = &[
    "playback.play", "playback.pause", "playback.toggle", "playback.seek", "playback.volume", "playback.volumeUp",
    "playback.volumeDown", "playback.mute", "playback.sleep", "playback.next", "playback.prev", "playback.shuffle",
    "playback.repeat", "playback.seekForward", "playback.seekBack", "focus.seekForwardLong", "queue.next", "queue.previous",
    "ui.queue", "ui.escape", "settings.set",
];
const STEPS: &[&str] = &["down", "play", "queue", "up", "menu", "first", "last", "favorite", "halfDown", "pageUp"];

#[test]
fn a_window_in_remote_mode_never_plays_or_queues_by_its_own_facade() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    silent(&app, "opening");
    // Enter on a record opens it, Enter on a song plays it: the part that would make sound.
    app.run("list.play", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.play", &Value::Null);
    silent(&app, "enter on a song");
    app.run("list.queue", &Value::Null);
    silent(&app, "queue a song");
    for action in ACTIONS {
        for args in [Value::Null, json!({"argument": "5", "value": 10, "relative": true}), json!({"argument": "clear"}), json!({"argument": "save x"})] {
            app.run(action, &args);
            silent(&app, action);
        }
    }
    for key in ["audio.device", "audio.backend", "audio.exclusive", "playback.gapless", "playback.keepQueue", "playback.normalize"] {
        app.run("settings.set", &json!({"key": key, "argument": "true"}));
        silent(&app, key);
        assert!(!app.notice.contains("Not yet"), "{key}: {}", app.notice);
    }
    // Every list step on the albums, an album's songs, the queue and the menu of each row.
    for page in 0..3 {
        for step in STEPS {
            app.run(&format!("list.{step}"), &Value::Null);
            silent(&app, step);
            common::settle(&mut app, 80, 24);
            if app.menu.is_some() {
                for entry in 0..4 {
                    app.run("list.down", &Value::Null);
                    app.run("list.play", &Value::Null);
                    silent(&app, &format!("menu entry {entry}"));
                    app.run("list.menu", &Value::Null);
                }
                app.menu = None;
            }
        }
        if page == 1 {
            app.run("ui.queue", &Value::Null);
        }
    }
    // The player did take commands: the album is its queue and an entry of it is the current one.
    wait_for("the player holds the album", || watcher.model().queue.len() >= 2 && watcher.model().current.is_some());
    silent(&app, "the end");
}

#[test]
fn enter_on_a_song_plays_the_album_in_the_player() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    app.run("list.play", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.play", &Value::Null);
    let m = {
        wait_for("playing", || watcher.model().transport.mode == Mode::Playing);
        watcher.model()
    };
    assert!(m.queue.len() >= 2, "the album is the queue: {}", m.queue.len());
    assert!(m.queue.iter().all(|q| q.track < chilpa_chiltuipa_remote::state::INTERNED_FROM), "library tracks go by their number");
    silent(&app, "enter");
    wait_for("shown", || {
        app.tick();
        app.now.playing && app.now.count == m.queue.len() && !app.now.title.is_empty()
    });
    // The queue page: rows by item id, and an entry's menu removes and moves in the player.
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    let first = watcher.model().queue[1].id.0;
    let before = watcher.model().queue.len();
    app.run("list.first", &Value::Null);
    app.run("list.down", &Value::Null);
    app.run("list.menu", &Value::Null);
    let acts: Vec<String> = app.menu.as_ref().unwrap().entries.iter().map(|(a, _)| a.clone()).collect();
    assert_eq!(acts, ["swarm", "listen:play", "listen:remove", "listen:up", "listen:down", "info"]);
    app.run("list.down", &Value::Null);
    app.run("list.down", &Value::Null);
    app.run("list.play", &Value::Null);
    wait_for("removed", || watcher.model().queue.len() == before - 1);
    assert!(watcher.model().queue.iter().all(|q| q.id.0 != first));
    silent(&app, "the queue page");
}

// The scripted player.

struct Script {
    _runtime: Runtime,
    listener: Listener,
}

impl Script {
    fn join(title: &str) -> (Script, App, UnixStream) {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let script = Script { _runtime: runtime, listener };
        let c = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
        let mut s = script.listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
        write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
        let item = QueueItem { id: 1, track: (1u64 << 63).to_string(), title: title.into(), artist: format!("{title}!"), album: title.into(), duration_ms: Some(200_000) };
        let transport = Transport { playing: true, paused: false, position_ms: 1_000, rate_milli: 1000 };
        write_frame(&mut s, &Message::SnapshotBegin { seq: 0, now_playing: Some(item.clone()), transport, volume: 50, outputs: vec![], library_rev: 1, queue_len: 1, current: Some(1), shuffle: false, stop_after: false, repeat: RepeatMode::Off, sound: Default::default(), server_setup: Default::default(), servers: Default::default() }).unwrap();
        write_frame(&mut s, &Message::QueueChunk { items: vec![item] }).unwrap();
        write_frame(&mut s, &Message::SnapshotEnd).unwrap();
        let app = window(c.join().unwrap().expect("connected"));
        (script, app, s)
    }
}

#[test]
fn a_title_with_an_escape_is_taken_out_everywhere_it_is_drawn() {
    let _turn = common::turn();
    let (_script, mut app, _s) = Script::join("Evil\u{1b}]0;owned\u{7}\u{9b}31m song");
    app.tick();
    assert_eq!(app.now.title, "Evil]0;owned31m song");
    assert!(!app.now.artist.chars().any(char::is_control) && !app.now.album.chars().any(char::is_control));
    app.run("ui.queue", &Value::Null);
    let screen = common::settle(&mut app, 100, 24);
    assert!(screen.contains("Evil"), "{screen}");
    assert!(!screen.chars().any(|c| c.is_control() && c != '\n'), "a control character was drawn");
    silent(&app, "reading");
}

#[test]
fn a_lost_player_says_so_and_the_keys_do_nothing_else() {
    let _turn = common::turn();
    let (_script, mut app, s) = Script::join("Song");
    drop(s);
    wait_for("lost", || {
        app.tick();
        app.notice.contains("The player has stopped")
    });
    assert!(!app.now.playing);
    for action in ["playback.toggle", "playback.next", "list.play"] {
        app.notice.clear();
        app.run(action, &Value::Null);
        silent(&app, action);
    }
    app.notice.clear();
    app.run("playback.toggle", &Value::Null);
    assert!(app.notice.contains("The player has stopped"), "{}", app.notice);
}

#[test]
fn the_window_shows_the_players_sound_and_mute_and_the_output_go_to_the_player() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    app.run("list.play", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.play", &Value::Null);
    // What the player says about its sound is what the window shows: source, device and the verdict of the path.
    wait_for("the sound line", || {
        app.tick();
        let sound = watcher.model().sound.clone();
        !sound.source.is_empty() && app.now.source == sound.source && !app.verdict.status.is_empty() && app.verdict.status == sound.status
    });
    assert!(!(app.device.0.is_empty() && app.device.1.is_empty()), "no device line");
    silent(&app, "the sound line");
    // Mute is the player's: the window's own facade stays out, and the mark comes back from the player.
    assert!(!app.volume.muted);
    app.set_muted(true);
    wait_for("muted in the player", || watcher.model().sound.muted);
    wait_for("muted in the window", || {
        app.tick();
        app.volume.muted
    });
    app.set_muted(false);
    wait_for("not muted", || !watcher.model().sound.muted);
    // A setting of the output goes to the player and leaves the window silent.
    app.run("settings.set", &json!({"key": "audio.device", "argument": "no-such-output"}));
    silent(&app, "an output");
}

#[test]
fn a_player_of_another_build_is_joined_and_the_window_says_so_and_names_restart() {
    let runtime = Runtime::new();
    let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let host = Host::start(listener, || {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        FacadeEngine::new(api)
    }, Config::new("0.0.1-older", 9)).unwrap();
    let app = window(RemotePlayer::connect(&paths, "test", Duration::from_secs(10)).expect("connect"));
    let words = app.connected_words();
    assert!(words.contains("0.0.1-older") && words.contains(":restart"), "{words}");
    host.handle().shutdown(false);
    let _ = host.wait();
    // The same build gets the ordinary words.
    let rig = Rig::start_with_build(&chiltuipa::player::identity().0);
    let app = window(rig.client());
    assert_eq!(app.connected_words(), chiltuipa::player::start::connected());
}

/// The favorite key in a window marks the song that plays in the player, in the library, and says so.
#[test]
fn the_favorite_key_marks_the_song_the_player_plays() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    app.run("list.play", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.play", &Value::Null);
    wait_for("shown", || {
        app.tick();
        app.now.playing && !app.now.title.is_empty() && watcher.model().current.is_some()
    });
    let id = app.playing_id("").expect("the library id of the song");
    let favorite = |app: &mut App| app.api.marks().expect("marks").favorite("track", &id.to_string());
    assert!(!favorite(&mut app));
    app.run("playback.favorite", &Value::Null);
    assert!(app.notice.starts_with("Favorite: "), "{}", app.notice);
    wait_for("favorite saved in library", || {
        app.tick();
        favorite(&mut app)
    });
    app.run("playback.favorite", &Value::Null);
    assert!(app.notice.starts_with("Not a favorite: "), "{}", app.notice);
    wait_for("favorite cleared in library", || {
        app.tick();
        !favorite(&mut app)
    });
    silent(&app, "the favorite key");
}

// A slow player: it answers a queue edit only after a delay, and what it holds is the library's own songs.

use std::sync::{Arc, Mutex};

/// What the scripted player writes: every change with the next number.
struct Wire {
    out: Mutex<(UnixStream, u64)>,
}

impl Wire {
    fn change(&self, change: Change) {
        let mut g = self.out.lock().unwrap();
        g.1 += 1;
        let seq = g.1;
        write_frame(&mut g.0, &Message::Change { seq, change }).unwrap();
    }

    fn done(&self, req: u64, result: CmdResult) {
        write_frame(&mut self.out.lock().unwrap().0, &Message::Done { req, result }).unwrap();
    }
}

fn library_item(id: u64) -> QueueItem {
    QueueItem { id, track: id.to_string(), title: String::new(), artist: String::new(), album: String::new(), duration_ms: Some(30_000) }
}

/// A player with the library's first five songs queued, the first one playing; it answers after `delay`, or
/// refuses every edit when `refuse` is set.
fn slow_player(delay: Duration, refuse: Arc<std::sync::atomic::AtomicBool>) -> (Script, App, Arc<Wire>) {
    slow_player_with(delay, refuse, (1..=5).map(library_item).collect())
}

/// The same with a queue of its own; the first entry plays, and the entries are numbered from 1.
fn slow_player_with(delay: Duration, refuse: Arc<std::sync::atomic::AtomicBool>, items: Vec<QueueItem>) -> (Script, App, Arc<Wire>) {
    let runtime = Runtime::new();
    let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let script = Script { _runtime: runtime, listener };
    let c = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
    let mut s = script.listener.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
    write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
    let transport = Transport { playing: true, paused: false, position_ms: 1_000, rate_milli: 1000 };
    write_frame(&mut s, &Message::SnapshotBegin { seq: 0, now_playing: Some(items[0].clone()), transport, volume: 50, outputs: vec![], library_rev: 1, queue_len: items.len() as u64, current: Some(1), shuffle: false, stop_after: false, repeat: RepeatMode::Off, sound: Default::default(), server_setup: Default::default(), servers: Default::default() }).unwrap();
    for piece in items.chunks(message::QUEUE_CHUNK) {
        write_frame(&mut s, &Message::QueueChunk { items: piece.to_vec() }).unwrap();
    }
    write_frame(&mut s, &Message::SnapshotEnd).unwrap();
    let wire = Arc::new(Wire { out: Mutex::new((s.try_clone().unwrap(), 0)) });
    let serve = wire.clone();
    std::thread::spawn(move || {
        let mut ids: Vec<u64> = items.iter().map(|item| item.id).collect();
        let mut next = 100_000;
        while let Ok(Some(msg)) = read_frame(&mut s) {
            let Message::Command { req, cmd } = msg else { continue };
            std::thread::sleep(delay);
            if refuse.load(Ordering::Relaxed) {
                serve.done(req, CmdResult::Err { code: Code::NotFound, args: vec![] });
                continue;
            }
            match cmd {
                Cmd::Remove { ids: gone } => {
                    ids.retain(|i| !gone.contains(i));
                    serve.change(Change::QueueRemove { ids: gone });
                }
                Cmd::Move { id, after } => {
                    ids.retain(|i| *i != id);
                    ids.insert(after.and_then(|a| ids.iter().position(|i| *i == a)).map_or(0, |p| p + 1), id);
                    serve.change(Change::QueueMove { id, after });
                }
                Cmd::Enqueue { tracks, at } => {
                    let after = match at {
                        At::After { id } => Some(id),
                        At::Next => Some(1),
                        _ => ids.last().copied(),
                    };
                    let added: Vec<QueueItem> = tracks.iter().map(|t| {
                        next += 1;
                        QueueItem { track: t.clone(), ..library_item(next) }
                    }).collect();
                    let place = after.and_then(|a| ids.iter().position(|i| *i == a)).map_or(0, |p| p + 1);
                    ids.splice(place..place, added.iter().map(|item| item.id));
                    serve.change(Change::QueueInsert { after, items: added });
                }
                _ => {}
            }
            serve.done(req, CmdResult::Ok);
        }
    });
    let app = window(c.join().unwrap().expect("connected"));
    (script, app, wire)
}

fn titles(app: &App) -> Vec<String> {
    (0..20).filter_map(|at| app.item_of_queue(at)).collect()
}

fn press(app: &mut App, code: crossterm::event::KeyCode) {
    app.key(crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE));
}

fn on_the_song(app: &mut App, title: &str) {
    for _ in 0..12 {
        if app.queue_cursor_title() == title {
            return;
        }
        app.run("list.down", &Value::Null);
    }
    panic!("the cursor never reached {title}: {:?}", titles(app));
}

fn settle_queue(app: &mut App, what: &str, mut ok: impl FnMut(&App) -> bool) {
    wait_for(what, || {
        app.tick();
        ok(app)
    });
}

#[test]
fn a_queue_edit_does_not_hold_the_window_and_is_taken_up_when_the_answer_comes() {
    let _turn = common::turn();
    let (_script, mut app, _wire) = slow_player(Duration::from_millis(700), Arc::default());
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    let all = titles(&app);
    assert_eq!(all.len(), 5, "{all:?}");
    on_the_song(&mut app, &all[2]);
    let started = Instant::now();
    press(&mut app, crossterm::event::KeyCode::Char('d'));
    assert!(started.elapsed() < Duration::from_millis(250), "the key held the window for {:?}", started.elapsed());
    assert!(!app.notice.contains("could not"), "{}", app.notice);
    // A second edit while the first is on its way is said, not sent.
    press(&mut app, crossterm::event::KeyCode::Char('d'));
    assert_eq!(app.notice, "The player is still changing the queue");
    assert_eq!(titles(&app), all, "nothing changed before the answer");
    // The new queue can be there a moment before the answer that names the edit.
    settle_queue(&mut app, "the song is gone, and it is said", |app| titles(app).len() == 4 && app.notice == "Remove from queue");
    let kept: Vec<String> = all.iter().filter(|t| **t != all[2]).cloned().collect();
    assert_eq!(titles(&app), kept);
    // The undo is slow too, and puts the song back where it stood.
    let started = Instant::now();
    press(&mut app, crossterm::event::KeyCode::Char('u'));
    assert!(started.elapsed() < Duration::from_millis(250), "the undo held the window for {:?}", started.elapsed());
    settle_queue(&mut app, "the song is back, and it is said", |app| titles(app).len() == 5 && app.notice == "Undo queue edit");
    assert_eq!(titles(&app), all);
    silent(&app, "slow queue edits");
}

/// 1,500 entries: the first song of the library 1,200 times, a file of the player's own that no library has, then the
/// next four songs in turn. So nothing near the start has read the songs near the end.
fn long_queue() -> Vec<QueueItem> {
    (1..=1_500u64).map(|id| match id {
        1..=1_200 => QueueItem { track: "1".into(), ..library_item(id) },
        1_201 => QueueItem { track: ((1u64 << 63) + 7).to_string(), title: "Loose file".into(), ..library_item(id) },
        _ => QueueItem { track: (2 + id % 4).to_string(), ..library_item(id) },
    }).collect()
}

#[test]
fn a_long_queue_shows_every_song_and_its_whole_length() {
    let _turn = common::turn();
    let (_script, mut app, _wire) = slow_player_with(Duration::from_millis(10), Arc::default(), long_queue());
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    settle_queue(&mut app, "the whole length", |app| app.queue_total().contains("12") && app.queue_total().contains("30 min"));
    assert!(app.queue_total().contains("1500"), "{}", app.queue_total());
    // With no tick and no picture between the keys, as when they come fast.
    app.run("list.last", &Value::Null);
    assert!(!app.queue_cursor_title().is_empty(), "the song under the cursor is not known");
    let screen = common::settle(&mut app, 80, 24);
    let rows = app.page().rows.len();
    for at in rows - 40..rows {
        assert!(app.item_of_queue(at).is_some_and(|title| !title.is_empty()), "row {at} is empty:\n{screen}");
    }
    // Up through all of it by pages: no row that is on the screen is empty.
    while app.page().cursor > 2 {
        app.run("list.pageUp", &Value::Null);
        let cursor = app.page().cursor;
        for at in cursor.saturating_sub(app.room)..(cursor + app.room).min(rows) {
            assert!(app.item_of_queue(at).is_none_or(|title| !title.is_empty()), "row {at} is empty with the cursor at {cursor}");
        }
    }
    silent(&app, "a long queue");
}

#[test]
fn a_long_queue_is_saved_whole_and_says_what_is_left_out() {
    let _turn = common::turn();
    let items = long_queue();
    let library: Vec<i64> = items.iter().filter_map(|item| item.track.parse().ok()).filter(|id| *id < 1i64 << 62).collect();
    let (_script, mut app, _wire) = slow_player_with(Duration::from_millis(10), Arc::default(), items);
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.key(KeyEvent::new(KeyCode::Char('W'), KeyModifiers::SHIFT));
    let (_, ids) = app.picker.as_ref().expect("the choice of a playlist is open");
    assert_eq!(ids.len(), 1_499);
    assert_eq!(*ids, library, "every song of the library, in the order of the queue");
    assert_eq!(app.notice, "1 song is not in the library and is left out");
    let screen = common::settle(&mut app, 100, 24);
    assert!(screen.contains("is left out"), "{screen}");
}

#[test]
fn an_edit_far_down_a_long_queue_can_be_taken_back() {
    let _turn = common::turn();
    let (_script, mut app, _wire) = slow_player_with(Duration::from_millis(10), Arc::default(), long_queue());
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.run("list.last", &Value::Null);
    app.run("list.up", &Value::Null);
    let (at, title) = (app.page().cursor, app.queue_cursor_title());
    assert!(!title.is_empty());
    let after = app.item_of_queue(at + 1);
    press(&mut app, KeyCode::Char('d'));
    settle_queue(&mut app, "the song is gone", |app| app.notice == "Remove from queue");
    assert_eq!(app.item_of_queue(at), after);
    press(&mut app, KeyCode::Char('u'));
    settle_queue(&mut app, "the song is back", |app| app.notice == "Undo queue edit");
    assert_eq!(app.item_of_queue(at), Some(title));
    assert_eq!(app.item_of_queue(at + 1), after);
}

#[test]
fn a_refused_queue_edit_keeps_the_sentence_of_the_player_and_is_not_remembered() {
    let _turn = common::turn();
    let refuse = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (_script, mut app, _wire) = slow_player(Duration::from_millis(50), refuse);
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    let all = titles(&app);
    on_the_song(&mut app, &all[2]);
    press(&mut app, crossterm::event::KeyCode::Char('d'));
    settle_queue(&mut app, "the answer", |app| app.notice.contains("The player does not have that"));
    assert_eq!(titles(&app), all);
    press(&mut app, crossterm::event::KeyCode::Char('u'));
    assert_eq!(app.notice, "Nothing to undo");
}

#[test]
fn the_undo_stays_right_when_the_queue_changes_while_the_answer_is_late() {
    let _turn = common::turn();
    let (_script, mut app, wire) = slow_player(Duration::from_millis(600), Arc::default());
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    let all = titles(&app);
    on_the_song(&mut app, &all[2]);
    press(&mut app, crossterm::event::KeyCode::Char('d'));
    // Another window adds a song at the end before the answer comes.
    wire.change(Change::QueueInsert { after: Some(5), items: vec![library_item(50).with_track("6")] });
    settle_queue(&mut app, "both are in", |app| titles(app).len() == 5 && app.notice == "Remove from queue");
    let after_both = titles(&app);
    assert!(!after_both.contains(&all[2]));
    // The undo puts the song back between its old neighbours, the other window's song stays.
    press(&mut app, crossterm::event::KeyCode::Char('u'));
    // The rows change a moment before the player's answer is in; until then the page takes no other edit.
    settle_queue(&mut app, "back", |app| titles(app).len() == 6 && app.notice == "Undo queue edit");
    let back = titles(&app);
    assert_eq!(&back[..5], &all[..], "{back:?}");
    // Another window takes a song away after that: the next undo has nothing to stand on.
    press(&mut app, crossterm::event::KeyCode::Char('d'));
    settle_queue(&mut app, "removed again", |app| titles(app).len() == 5 && app.notice == "Remove from queue");
    wire.change(Change::QueueRemove { ids: vec![50] });
    settle_queue(&mut app, "other window's removal", |app| titles(app).len() == 4);
    press(&mut app, crossterm::event::KeyCode::Char('u'));
    assert_eq!(app.notice, "The queue has changed, nothing to undo");
}

trait WithTrack {
    fn with_track(self, track: &str) -> Self;
}

impl WithTrack for QueueItem {
    fn with_track(mut self, track: &str) -> Self {
        self.track = track.into();
        self
    }
}

#[test]
fn the_outputs_page_of_a_window_follows_the_output_of_the_player() {
    let _turn = common::turn();
    let (_script, mut app, wire) = slow_player(Duration::from_millis(1), Arc::default());
    app.open_outputs();
    let first = common::settle(&mut app, 100, 30);
    assert!(app.outputs.is_some(), "the outputs page is not open:\n{first}");
    assert!(!first.contains("Desk DAC"), "{first}");
    // The player moves to another device: the page that is open says so without a key.
    wire.change(Change::Sound(Sound { output: "Desk DAC".into(), route: "USB, 44100 Hz".into(), ..Default::default() }));
    wait_for("the page follows", || {
        app.tick();
        common::settle(&mut app, 100, 30).contains("Desk DAC")
    });
    assert_eq!(app.device.0, "Desk DAC");
}

#[test]
fn the_queue_page_is_not_built_again_for_a_pause_a_seek_or_a_volume() {
    let _turn = common::turn();
    let (_script, mut app, wire) = slow_player(Duration::from_millis(1), Arc::default());
    app.run("ui.queue", &Value::Null);
    common::settle(&mut app, 80, 24);
    app.tick();
    let built = app.queue_rebuilds();
    assert!(built >= 1);
    for ms in [20_000, 21_000, 22_000] {
        wire.change(Change::Transport(Transport { playing: true, paused: false, position_ms: ms, rate_milli: 1000 }));
        wire.change(Change::Volume { volume: (ms / 100) as u16 });
    }
    wait_for("the last transport arrives", || {
        app.tick();
        app.now.seconds >= 22.0
    });
    assert_eq!(app.queue_rebuilds(), built, "the page was rebuilt for a change of the transport");
    // A change of the queue builds it again.
    wire.change(Change::QueueRemove { ids: vec![5] });
    wait_for("the queue changes", || {
        app.tick();
        titles(&app).len() == 4
    });
    assert!(app.queue_rebuilds() > built);
}

#[test]
fn infinite_play_in_a_window_says_it_cannot_yet_and_changes_nothing() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let _turn = common::turn();
    let rig = Rig::start();
    let mut app = window(rig.client());
    assert!(!app.api.infinite());
    for line in [":infinite on\n", ":infinite\n", ":swarm on\n"] {
        app.notice.clear();
        for c in line.chars() {
            app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
        }
        assert_eq!(app.notice, "Not yet while the music plays in the background", "{line:?}");
        assert!(!app.api.infinite(), "{line:?} changed the window's own facade");
        assert!(!app.infinite_on());
    }
}

#[test]
fn a_setting_that_is_neither_the_players_nor_the_windows_is_refused_in_words_and_changes_nothing() {
    let _turn = common::turn();
    let rig = Rig::start();
    let mut app = window(rig.client());
    for key in ["integrations.offline", "integrations.proxy.enabled", "integrations.lyrics.enabled", "appearance.theme"] {
        let before = app.api.preference(key);
        app.notice.clear();
        app.run("settings.set", &json!({"key": key, "argument": "true"}));
        assert!(app.notice.contains("cannot be changed in a window of the player"), "{key}: {:?}", app.notice);
        assert_eq!(app.api.preference(key), before, "{key} was written into the window's own profile, where it would be lost");
    }
}

#[test]
fn a_setting_of_the_sound_sections_goes_to_the_player_and_the_window_says_nothing_against_it() {
    let _turn = common::turn();
    let rig = Rig::start();
    let mut app = window(rig.client());
    // The loudness target and the back button are in the schema's playback section: the player's, though no list of ours named them.
    for (key, value) in [("playback.normalizeTarget", "-14"), ("playback.backButton", "restart")] {
        assert!(chiltuipa::player::engine::is_player_setting(key), "{key}");
        app.notice.clear();
        app.run("settings.set", &json!({"key": key, "argument": value}));
        assert!(!app.notice.contains("cannot be changed"), "{key}: {}", app.notice);
    }
    assert!(!chiltuipa::player::engine::is_player_setting("integrations.lastfm.enabled"));
}

#[test]
fn the_pages_of_a_window_follow_the_output_id_the_player_says() {
    let _turn = common::turn();
    let (_script, mut app, wire) = slow_player(Duration::from_millis(1), Arc::default());
    assert_ne!(app.api.chosen_output().0, "file:other");
    wire.change(Change::Sound(Sound { output: "Other".into(), output_id: "file:other".into(), ..Default::default() }));
    wait_for("the window's facade follows", || {
        app.tick();
        app.api.chosen_output().0 == "file:other"
    });
}

/// A player that says Welcome and gives its snapshot, then answers a ping only while `answer` is set.
fn mute_player(answer: Arc<std::sync::atomic::AtomicBool>) -> (Script, App) {
    let runtime = Runtime::new();
    let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let script = Script { _runtime: runtime, listener };
    let c = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
    let mut s = script.listener.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
    write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
    let transport = Transport { playing: false, paused: false, position_ms: 0, rate_milli: 1000 };
    write_frame(&mut s, &Message::SnapshotBegin { seq: 0, now_playing: None, transport, volume: 50, outputs: vec![], library_rev: 1, queue_len: 0, current: None, shuffle: false, stop_after: false, repeat: RepeatMode::Off, sound: Default::default(), server_setup: Default::default(), servers: Default::default() }).unwrap();
    write_frame(&mut s, &Message::SnapshotEnd).unwrap();
    let mut out = s.try_clone().unwrap();
    std::thread::spawn(move || {
        while let Ok(Some(msg)) = read_frame(&mut s) {
            if let Message::Ping { n } = msg {
                if answer.load(Ordering::Relaxed) {
                    let _ = write_frame(&mut out, &Message::Pong { n });
                }
            }
        }
    });
    let app = window(c.join().unwrap().expect("connected"));
    (script, app)
}

#[test]
fn a_player_that_does_not_answer_makes_the_window_ask_and_n_leaves_it_and_a_pong_takes_the_question_away() {
    let _turn = common::turn();
    let answer = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (_script, mut app) = mute_player(answer.clone());
    let asked = |app: &App| app.notice.contains("The player does not answer");
    // It answers: no question, however long.
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(7) {
        app.tick();
        assert!(!asked(&app), "a player that answers is never asked about");
        std::thread::sleep(Duration::from_millis(100));
    }
    // It stops answering: the sentence and the question within 5 to 8 seconds.
    answer.store(false, Ordering::Relaxed);
    let t = Instant::now();
    while !asked(&app) {
        assert!(t.elapsed() < Duration::from_secs(9), "no question");
        app.tick();
        std::thread::sleep(Duration::from_millis(100));
    }
    let after = t.elapsed();
    assert!(after >= Duration::from_secs(3) && after <= Duration::from_secs(8), "after {after:?}");
    assert!(app.notice.contains("[y/N]"), "{}", app.notice);
    // n leaves it, and the question does not come back at once.
    press(&mut app, crossterm::event::KeyCode::Char('n'));
    for _ in 0..30 {
        app.tick();
        assert!(!asked(&app), "n goes on waiting");
        std::thread::sleep(Duration::from_millis(100));
    }
    // A key some seconds later asks again; a Pong then takes the question away without a key.
    std::thread::sleep(Duration::from_secs(3));
    press(&mut app, crossterm::event::KeyCode::Char('x'));
    let t = Instant::now();
    while !asked(&app) {
        assert!(t.elapsed() < Duration::from_secs(3), "no question again after a key");
        app.tick();
        std::thread::sleep(Duration::from_millis(100));
    }
    answer.store(true, Ordering::Relaxed);
    let t = Instant::now();
    while asked(&app) {
        assert!(t.elapsed() < Duration::from_secs(5), "the question stays after the player answers");
        app.tick();
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_question_about_a_player_that_does_not_answer_shows_its_keys_at_80_and_100_columns_and_the_cursor_stands_on_it() {
    let _turn = common::turn();
    let answer = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_script, mut app) = mute_player(answer);
    let t = Instant::now();
    while !app.notice.contains("The player does not answer") {
        assert!(t.elapsed() < Duration::from_secs(12), "no question");
        app.tick();
        std::thread::sleep(Duration::from_millis(100));
    }
    for width in [80u16, 100, 120] {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        terminal.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let shown = common::text(terminal.backend());
        // On one line, whole: what is asked and the keys, not cut off before them.
        assert!(shown.lines().any(|line| line.contains("The player does not answer") && line.contains("[y/N]")), "{width}: {shown}");
        // The cursor stands on that line, where a screen reader looks.
        let at = terminal.get_cursor_position().unwrap();
        let row = shown.lines().nth(usize::from(at.y)).unwrap_or("");
        assert!(row.contains("[y/N]"), "{width}: cursor row {} is {row:?}", at.y);
    }
}

// Pages of a source (#245) in a window of a player.

mod source_pages {
    use super::*;
    use chiltuipa::app::Item;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    const ID: &str = "com.test.lateness";
    const SONGS: &str = r#""result":{"album":{"kind":"album","ref":"album:late","title":"Fixture Record","artist":"Fixture Band"},"tracks":[{"kind":"track","ref":"track:one","title":"Late Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000},{"kind":"track","ref":"track:two","title":"Later Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}]}"#;

    fn plugin() {
        let folder = Chilpa::plugins_dir().join(ID);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Late fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
        let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 member=''
 case "$method" in
 initialize) member='"result":{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Late fixture"}}' ;;
 search) member='"result":{{"albums":[{{"kind":"album","ref":"album:late","title":"Fixture Record","artist":"Fixture Band"}}]}}' ;;
 album.get) sleep 1; member='{SONGS}' ;;
 *) member='"result":{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,%s}}\n' "$id" "$member"
done
"##);
        std::fs::write(folder.join("plugin"), script).unwrap();
        std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn press(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn until(app: &mut App, what: &str, done: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let screen = common::settle(app, 100, 30);
            if done(&screen) {
                return screen;
            }
            assert!(Instant::now() < end, "{what} never came\n{screen}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "the fixture service is a plugin of the Linux sandbox")]
    fn a_record_a_source_found_opens_in_a_window_of_a_player_and_a_song_of_it_plays_or_says_why_not() {
        let _turn = common::turn();
        plugin();
        // The plugin is approved before the player starts, as it is for a player that was started afterwards.
        {
            let mut api = chiltuipa::services::new_facade();
            api.load_plugins();
            api.approve_plugin(ID);
        }
        let rig = Rig::start();
        let watcher = rig.client();
        let mut app = window(rig.client());
        app.api.load_plugins();
        app.api.approve_plugin(ID);
        if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
            assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
            eprintln!("skipped: the plugin sandbox is not available here");
            return;
        }
        for c in "/fixture\n".chars() {
            press(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
        }
        until(&mut app, "the record in the search", |s| s.contains("Fixture Record"));
        press(&mut app, KeyCode::Home);
        for _ in 0..40 {
            let at = app.page().cursor;
            if matches!(app.item(at), Some(Item::Source { title, .. }) if title == "Fixture Record") {
                break;
            }
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        let screen = common::settle(&mut app, 100, 30);
        assert!(screen.contains("Reading it from Late fixture"), "{screen}");
        until(&mut app, "the songs", |s| s.contains("Late Song"));
        app.run("list.play", &Value::Null);
        // The song is the player's: it plays, or the window says in words why it does not. Silence is the fault.
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            let screen = common::settle(&mut app, 100, 30);
            let m = watcher.model();
            let playing = m.transport.mode == Mode::Playing;
            if playing || !app.notice.is_empty() || !m.sound.trouble.is_empty() {
                eprintln!("OUTCOME playing={playing} notice={:?} trouble={:?} queue={}", app.notice, m.sound.trouble, m.queue.len());
                break;
            }
            assert!(Instant::now() < end, "nothing played and nothing was said\n{screen}");
            std::thread::sleep(Duration::from_millis(50));
        }
        until(&mut app, "the reason on the screen", |s| s.contains("unavailable track"));
        silent(&app, "a song of a source");
    }
}

#[test]
fn a_player_that_does_not_know_found_is_told_once_and_the_window_says_so() {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");
    let mut row = chilpa_api::FoundRow::Remote(Default::default());
    if let chilpa_api::FoundRow::Remote(r) = &mut row {
        r.source = "com.test.service".into();
        r.id = "track:1".into();
        r.title = "Song of a service".into();
    }
    app.act_on_found(row, "play");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut asked = 0;
    loop {
        match read_frame(&mut s).unwrap() {
            Some(Message::Command { req, cmd: Cmd::Found { act, rows } }) => {
                assert_eq!((act.as_str(), rows.len()), ("play", 1));
                asked += 1;
                write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code: Code::Unsupported, args: vec![] } }).unwrap();
                break;
            }
            Some(_) => {}
            None => panic!("the window never sent it"),
        }
    }
    wait_for("the notice", || {
        app.tick();
        app.notice.contains("The player cannot do that yet")
    });
    // Once: nothing more comes without another key.
    s.set_read_timeout(Some(Duration::from_millis(700))).unwrap();
    while let Ok(Some(msg)) = read_frame(&mut s) {
        assert!(!matches!(msg, Message::Command { cmd: Cmd::Found { .. }, .. }), "sent again");
    }
    assert_eq!(asked, 1);
    silent(&app, "a command the player does not know");
}

#[test]
fn rating_in_attached_window_keeps_other_tabs_and_does_not_repeat_search() {
    let _turn = common::turn();
    let rig = Rig::start();
    let mut app = window(rig.client());

    // Keep an Albums tab cached in the background, then open a search tab for "Dew".
    let albums_visit = app.tabs.visit();
    app.run("nav.search", &json!({"argument": "Dew", "target": "local"}));
    wait_for("search results loaded", || {
        app.tick();
        !matches!(app.pages.get(&app.tabs.visit()).map(|p| &p.rows), Some(chiltuipa::app::Rows::Loading))
            && (0..app.page().rows.len()).any(|at| matches!(app.item(at), Some(chiltuipa::app::Item::Track { .. })))
    });
    let search_visit = app.tabs.visit();
    let tabs_before = app.pages.len();
    assert!(tabs_before >= 2, "expected at least 2 cached tabs, got {tabs_before}");

    // Find a track row on the open search tab so we also verify the active search is not re-run.
    let mut track_id = None;
    for at in 0..app.page().rows.len() {
        if let Some(chiltuipa::app::Item::Track { row, .. }) = app.item(at) {
            track_id = Some(row.id);
            app.page().cursor = at;
            break;
        }
    }
    let track_id = track_id.expect("track row in search");

    // Rate and favorite the track in the attached window.
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('*'), crossterm::event::KeyModifiers::NONE));
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('3'), crossterm::event::KeyModifiers::NONE));
    wait_for("rating saved and visible in marks", || {
        app.tick();
        app.stars(track_id).count() == 3
    });
    app.run("list.favorite", &Value::Null);
    wait_for("favorite saved and visible in marks", || {
        app.tick();
        app.favorite(track_id)
    });

    // Neither rating nor favorite may drop other tabs' pages or repeat the search.
    assert!(app.pages.contains_key(&albums_visit), "other tab page was dropped");
    assert!(app.pages.contains_key(&search_visit), "search tab page was dropped");
    assert_eq!(app.pages.len(), tabs_before, "cached pages were dropped");
    assert!(!app.api.search_changed(), "search was repeated after rating/favorite");
    silent(&app, "rating and favoriting a track");
}

#[test]
fn closing_servers_page_while_setup_pending_clears_busy_after_answer() {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");
    app.open_servers();
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('a'), crossterm::event::KeyModifiers::NONE));
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('1'), crossterm::event::KeyModifiers::NONE));
    assert!(app.busy(), "setup_pending keeps app busy while command is unanswered");

    // Close :servers while setup command is in flight (Esc leaves setup, second Esc closes page).
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE));
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE));
    assert!(app.servers_page.is_none());

    // Answer both Begin and Cancel from the player.
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut answered = 0;
    while answered < 2 {
        if let Some(Message::Command { req, .. }) = read_frame(&mut s).unwrap() {
            write_frame(&mut s, &Message::Done { req, result: CmdResult::Ok }).unwrap();
            answered += 1;
        }
    }

    wait_for("busy clears outside :servers once player answered", || {
        app.tick();
        !app.busy()
    });
}

fn assert_refused_server_setup_begin(step: &str, product: &str, code: Code) {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");

    write_frame(
        &mut s,
        &Message::Change {
            seq: 1,
            change: Change::ServerSetup(ServerSetup {
                step: step.into(),
                product: product.into(),
                ..Default::default()
            }),
        },
    )
    .unwrap();
    write_frame(
        &mut s,
        &Message::Change {
            seq: 2,
            change: Change::NowPlaying {
                item: Some(QueueItem {
                    id: 1,
                    track: (1u64 << 63).to_string(),
                    title: "Ready".into(),
                    artist: "A".into(),
                    album: "B".into(),
                    duration_ms: Some(1000),
                }),
            },
        },
    )
    .unwrap();
    wait_for("initial setup arrives", || {
        app.tick();
        app.now.title == "Ready"
    });

    app.open_servers();
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('a'), crossterm::event::KeyModifiers::NONE));
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('1'), crossterm::event::KeyModifiers::NONE));

    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    loop {
        if let Some(Message::Command { req, cmd: Cmd::ServerSetup { .. } }) = read_frame(&mut s).unwrap() {
            write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code, args: vec![] } }).unwrap();
            break;
        }
    }

    wait_for("refused setup returns to list", || {
        app.servers_tick();
        !app.busy()
    });

    let page = app.servers_page.as_ref().expect(":servers page stays open");
    assert_eq!(*page.mode(), chilpa_chiltuipa_serverlist::Mode::List);
    assert_eq!(page.notice, chiltuipa::player::client::code_text(code));
}

#[test]
fn busy_server_setup_returns_to_server_list_with_notice() {
    assert_refused_server_setup_begin("address", "", Code::Busy);
}

#[test]
fn refused_begin_server_setup_returns_to_server_list_without_reading_done() {
    assert_refused_server_setup_begin("done", "OldServer", Code::RateLimited);
}

#[test]
fn older_player_that_does_not_know_add_to_playlist_says_so_and_does_not_hang() {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");

    // Add a server playlist and move "Dew" onto that server in SQLite so the picker routes add_to via Cmd::AddToPlaylist.
    let pid = app.api.create_playlist("Server Mix").expect("create Server Mix");
    let db = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()).join("chilpa/library.db");
    let sql = format!(
        "INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'inst1', 'TestSrv', 'server');
         INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:1', 0);
         UPDATE playlists SET source_id = (SELECT source_id FROM servers WHERE address='http://127.0.0.1:1'), external_id = 'pl1' WHERE id = {pid};
         UPDATE tracks SET source_id = (SELECT source_id FROM servers WHERE address='http://127.0.0.1:1'), external_id = 'tr1' WHERE title = 'Dew';"
    );
    let sql_out = std::process::Command::new("sqlite3")
        .args(["-cmd", ".timeout 10000"])
        .arg(&db)
        .arg(&sql)
        .output()
        .expect("sqlite3 is needed");
    if !sql_out.status.success() {
        let schema = std::process::Command::new("sqlite3").arg(&db).arg(".schema playlists").output().unwrap();
        panic!("sqlite3: {}\n{}", String::from_utf8_lossy(&sql_out.stderr), String::from_utf8_lossy(&schema.stdout));
    }

    app.run("nav.search", &json!({"argument": "Dew", "target": "local"}));
    wait_for("search loaded with Dew", || {
        app.tick();
        for at in 0..app.page().rows.len() {
            if matches!(app.item(at), Some(chiltuipa::app::Item::Track { row, .. }) if row.title == "Dew") {
                app.page().cursor = at;
                return true;
            }
        }
        false
    });

    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char('P'), crossterm::event::KeyModifiers::SHIFT));
    assert!(app.picker.is_some());
    for c in "Server Mix".chars() {
        app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char(c), crossterm::event::KeyModifiers::NONE));
    }
    app.key(crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE));
    assert!(app.busy(), "waiting for player Done answer");

    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    loop {
        if let Some(Message::Command { req, cmd: Cmd::AddToPlaylist { .. } }) = read_frame(&mut s).unwrap() {
            write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code: Code::Unsupported, args: vec![] } }).unwrap();
            break;
        }
    }

    wait_for("unsupported notice and not busy", || {
        app.tick();
        app.notice.contains("The player cannot do that yet") && !app.busy()
    });
}

fn seed_server_playlist() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let srv = std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    std::thread::spawn(move || {
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut first = String::new();
                        let _ = reader.read_line(&mut first);
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                                break;
                            }
                        }
                        let path = first.split_whitespace().nth(1).unwrap_or("");
                        let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
                        let body: &str = match endpoint {
                            "ping" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#,
                            "getOpenSubsonicExtensions" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#,
                            "getMusicFolders" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#,
                            "getScanStatus" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":1}}}"#,
                            "getAlbumList2" | "getAlbumList" => {
                                if !path.contains("offset=") || path.contains("offset=0") {
                                    r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al1","name":"Big Album","artist":"Big Band","songCount":1,"duration":1}]}}}"#
                                } else {
                                    r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[]}}}"#
                                }
                            }
                            "getAlbum" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al1","name":"Big Album","artist":"Big Band","song":[{"id":"big_1","title":"Big Track 1","album":"Big Album","artist":"Big Band","albumId":"al1","duration":1,"track":1,"suffix":"flac"}]}}}"#,
                            "getPlaylists" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[{"id":"pl1","name":"Big Server Mix","owner":"user"}]}}}"#,
                            "getPlaylist" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl1","name":"Big Server Mix","entry":[]}}}"#,
                            "getLicense" => r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#,
                            _ => r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
                        };
                        let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                        let _ = stream.write_all(reply.as_bytes());
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
    });

    let mut api = chiltuipa::services::new_facade();
    api.start_servers();
    api.use_output("file:capture", false);
    api.setup_server("subsonic");
    api.setup_address(&base);
    wait_for("address accepted", || {
        api.poll();
        api.server_setup().step == "signin"
    });
    api.setup_sign_in("user", "pass", false);
    wait_for("sign-in accepted", || {
        api.poll();
        matches!(api.server_setup().step.as_str(), "libraries" | "done")
    });
    if api.server_setup().step == "libraries" {
        let libs: Vec<String> = api.server_setup().choices.iter().map(|c| c.0.clone()).collect();
        assert!(api.setup_finish(&libs), "{}", api.server_setup().error);
    }
    let end = Instant::now() + Duration::from_secs(30);
    while !(api.servers().first().is_some_and(|srv| !srv.syncing && srv.tracks >= 1)
        && api.playlists().iter().any(|p| p.name == "Big Server Mix"))
    {
        api.poll();
        assert!(
            Instant::now() < end,
            "never synced server playlist: servers={:?} playlists={:?}",
            api.servers(),
            api.playlists().iter().map(|p| &p.name).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(api);
    chilpa_api::settle_preferences(Duration::from_secs(5));
    stop.store(true, Ordering::SeqCst);
    let _ = srv.join();
}

#[test]
fn adding_more_than_5000_tracks_to_server_playlist_refuses_before_sending() {
    let _turn = common::turn();
    seed_server_playlist();
    let (_script, mut app, mut s) = Script::join("Song");

    let pid = app.api.playlists().into_iter().find(|p| p.name == "Big Server Mix").expect("Big Server Mix").id;
    let ids: Vec<i64> = (1..=5001).collect();
    app.add_ids_to_playlist(pid, &ids);

    assert!(app.notice.contains("cannot take these tracks"), "expected refusal notice, got: {}", app.notice);
    assert!(!app.busy(), "must not wait on player when refusing > 5000 tracks");

    s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    while let Ok(Some(msg)) = read_frame(&mut s) {
        assert!(!matches!(msg, Message::Command { cmd: Cmd::AddToPlaylist { .. }, .. }), "must not send AddToPlaylist when > 5000 tracks");
    }
}

#[test]
fn deleting_a_server_playlist_asks_the_player_to_and_renaming_one_says_it_cannot() {
    let _turn = common::turn();
    seed_server_playlist();
    let (_script, mut app, mut s) = Script::join("Song");

    let pid = app.api.playlists().into_iter().find(|p| p.name == "Big Server Mix").expect("Big Server Mix").id;
    app.run("commands.open", &Value::Null);
    for c in "playlists".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    common::settle(&mut app, 80, 24);
    let mut found = false;
    for at in 0..app.page().rows.len() {
        if matches!(app.item(at), Some(chiltuipa::app::Item::Playlist { id, .. }) if id == pid) {
            app.page().cursor = at;
            found = true;
            break;
        }
    }
    assert!(found, "Big Server Mix must be in the playlist list");
    app.key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT));
    assert!(app.confirm.as_ref().is_some_and(|ask| ask.id == pid && !ask.origin.is_empty()), "the question names the server: {:?}", app.confirm);
    common::settle(&mut app, 80, 24);
    app.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
    assert!(app.notice.starts_with("Asked ") && app.notice.contains("to delete Big Server Mix"), "got: {}", app.notice);
    assert!(app.busy(), "waiting for the player's answer");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    loop {
        if let Some(Message::Command { req, cmd: Cmd::DeletePlaylist { playlist } }) = read_frame(&mut s).unwrap() {
            assert_eq!(playlist, pid);
            write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code: Code::Unsupported, args: vec![] } }).unwrap();
            break;
        }
    }
    wait_for("the answer of an older player", || {
        app.tick();
        app.notice.contains("The player cannot do that yet") && !app.busy()
    });
    assert!(app.api.playlist(pid).is_some());

    // A new name is not handed to the player: the window must not say that it was sent.
    app.notice.clear();
    app.run("commands.open", &Value::Null);
    for c in "playlist rename Other".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let screen = common::settle(&mut app, 100, 24);
    assert!(screen.contains("The player cannot do that yet") && !screen.contains("Sent rename"), "{screen}");
}

#[test]
fn adding_to_a_server_playlist_shows_the_late_or_refusing_notice() {
    let _turn = common::turn();
    seed_server_playlist();
    let (_script, mut app, mut s) = Script::join("Song");

    let pl = app.api.playlists().into_iter().find(|p| p.name == "Big Server Mix").expect("Big Server Mix");
    let pid = pl.id;
    let track_id = app.api.playlist_rows(pid).first().map(|r| r.id).unwrap_or(1);

    // Adding a track that is not already in the server playlist sends it and says it waits for the server.
    let candidate = app.api.album_track_rows(1).into_iter().find(|r| r.id != track_id).map(|r| r.id);
    if let Some(id) = candidate {
        app.add_ids_to_playlist(pid, &[id]);
        assert!(
            app.notice.contains("Sent 1 track to Big Server Mix") || app.notice.contains("cannot take these tracks"),
            "unexpected server playlist notice: {}",
            app.notice
        );
    }

    // Drain any queued frame without failing if the server refused it locally.
    s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let _ = read_frame(&mut s);
}

#[test]
fn two_quick_favorite_presses_in_attached_window_toggle_both_ways() {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");

    app.run("nav.search", &json!({"argument": "Dew", "target": "local"}));
    wait_for("search loaded with Dew", || {
        app.tick();
        for at in 0..app.page().rows.len() {
            if matches!(app.item(at), Some(chiltuipa::app::Item::Track { row, .. }) if row.title == "Dew") {
                app.page().cursor = at;
                return true;
            }
        }
        false
    });

    // Two quick favorite presses before the player processes or answers the first one.
    app.run("list.favorite", &Value::Null);
    assert!(app.notice.starts_with("Favorite:"), "first press: {}", app.notice);
    app.run("list.favorite", &Value::Null);
    assert!(app.notice.starts_with("Not a favorite:"), "second press: {}", app.notice);

    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut sent = Vec::new();
    while sent.len() < 2 {
        if let Some(Message::Command { cmd: Cmd::SetFavorite { on, .. }, .. }) = read_frame(&mut s).unwrap() {
            sent.push(on);
        }
    }
    assert_eq!(sent, vec![true, false], "two quick presses must send true then false");
}

#[test]
fn older_player_that_does_not_know_similar_artists_falls_back_cleanly() {
    let _turn = common::turn();
    let (_script, mut app, mut s) = Script::join("Song");

    app.run("nav.search", &json!({"argument": "Dew", "target": "local"}));
    wait_for("search loaded with Dew", || {
        app.tick();
        for at in 0..app.page().rows.len() {
            if matches!(app.item(at), Some(chiltuipa::app::Item::Track { row, .. }) if row.title == "Dew") {
                app.page().cursor = at;
                return true;
            }
        }
        false
    });

    for c in ":swarm similar on\n".chars() {
        app.key(crossterm::event::KeyEvent::new(
            if c == '\n' { crossterm::event::KeyCode::Enter } else { crossterm::event::KeyCode::Char(c) },
            crossterm::event::KeyModifiers::NONE,
        ));
    }
    assert!(app.notice.contains("Similar artists are asked for"), "{}", app.notice);

    for c in ":swarm\n".chars() {
        app.key(crossterm::event::KeyEvent::new(
            if c == '\n' { crossterm::event::KeyCode::Enter } else { crossterm::event::KeyCode::Char(c) },
            crossterm::event::KeyModifiers::NONE,
        ));
    }

    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let answered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answered_clone = std::sync::Arc::clone(&answered);
    let responder = std::thread::spawn(move || {
        while let Ok(Some(msg)) = read_frame(&mut s) {
            if let Message::Command { req, cmd: Cmd::SimilarArtists { .. } } = msg {
                answered_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code: Code::Unsupported, args: vec![] } });
                break;
            }
        }
    });

    wait_for("swarm finishes loading after Unsupported", || {
        app.tick();
        matches!(&app.page().rows, chiltuipa::app::Rows::Mixed(items) if items.iter().any(|i| matches!(i, chiltuipa::app::Item::Pick { .. })))
    });
    assert!(answered.load(std::sync::atomic::Ordering::SeqCst), "Cmd::SimilarArtists was not sent");
    let _ = responder.join();
    assert!(!app.notice.contains("The player cannot do that yet"), "unexpected error notice: {}", app.notice);
}
