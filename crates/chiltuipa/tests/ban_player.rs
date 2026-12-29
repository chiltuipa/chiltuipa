//! The ban with a background player: the window is a client and its own facade never plays, so every question the ban
//! asks of a queue is asked of the player's queue, and every song it takes out is taken out of the player's.
//!
//! The player here is a real host with a real facade (temporary profile, generated songs, the file output); the window
//! is a client of it. A song that is banned must not be in the player's queue after the window has done what it does
//! (a start, a ban while songs wait, leaving), and what plays is never one of them.
#![cfg(unix)]


mod common;

use chilpa_api::TrackRow;
use chilpa_chiltuipa_ban::Names;
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_tui_player::{Config, Host};
use chiltuipa::app::{App, Item, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use common::{level, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const WHO: &str = "Nebelkrähe";

fn songs(root: &Path) {
    let put = |folder: &str, number: &str, title: &str, artist: &str, album: &str, by: &str| {
        let place = root.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        let mut tags = vec![("TIT2", title)];
        for (id, text) in [("TPE1", artist), ("TPE2", by), ("TALB", album), ("TRCK", number)] {
            if !text.is_empty() { tags.push((id, text)); }
        }
        level(&place.join(format!("{number} {title}.wav")), 12, 0x1111, &tags);
    };
    for (n, (title, artist)) in [
        ("Mix A", "Otto Quill"),
        ("Mix B", "THE NEBELKRAHE"),
        ("Mix C", "nebelkra\u{308}he feat. Otto Quill"),
        ("Mix D", "Nebelkrähenflug"),
        ("Mix E", "Otto Quill; Nebelkrähe"),
        ("Mix F", "Otto Quill feat. Nebelkrähe"),
        ("Mix G", "Nebelkrähe, The"),
        ("Mix H", "Otto Quill"),
    ].iter().enumerate() {
        put("mix", &(n + 1).to_string(), title, artist, "Mixed Field", "Various Artists");
    }
}

struct Runtime(PathBuf);

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Lock;
impl HoldsProfileLock for Lock {}

/// A real player, and the way to join it.
struct Rig {
    host: Option<Host>,
    paths: SocketPaths,
    _runtime: Runtime,
}

impl Rig {
    fn start() -> Rig {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("bp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = SocketPaths::new(Some(&dir), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let host = Host::start(listener, || {
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
            FacadeEngine::new(api)
        }, Config::new("test", 9)).unwrap();
        Rig { host: Some(host), paths, _runtime: Runtime(dir) }
    }

    fn client(&self) -> RemotePlayer {
        RemotePlayer::connect(&self.paths, "test", Duration::from_secs(10)).expect("connect")
    }

    /// The window: a client of the player, with a facade of its own that plays nothing.
    fn window(&self) -> App {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        api.clear_queue();
        let mut app = App::with_playback(api, common::terminal(false, false), true, Playback::remote(self.client()));
        settle(&mut app, 110, 40);
        app
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(host) = self.host.take() {
            host.handle().shutdown(false);
            let _ = host.wait();
        }
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn title_of(app: &mut App, at: usize) -> String {
    match app.item(at) {
        Some(Item::Track { row, .. }) => row.title,
        Some(Item::Album(album)) => album.title,
        _ => String::new(),
    }
}

fn row(app: &mut App, title: &str) {
    let count = app.page().rows.len();
    let at = (0..count).find(|&at| title_of(app, at) == title).unwrap_or_else(|| panic!("no row {title:?}"));
    app.page().cursor = at;
}

/// To the page of the record of many.
fn record(app: &mut App) {
    app.run("nav.go", &serde_json::json!({"argument": "albums"}));
    settle(app, 110, 40);
    row(app, "Mixed Field");
    key(app, KeyCode::Enter);
    settle(app, 110, 40);
}

fn ban(app: &mut App) {
    assert_eq!(app.api.blacklist_toggle_artist(WHO, ""), Some(true));
    let until = Instant::now() + Duration::from_millis(1_500);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn names() -> Names {
    [WHO].into_iter().collect()
}

/// The songs of the player's queue (the window's facade reads their rows from the library).
fn queue_of(rig_window: &mut App, watcher: &RemotePlayer) -> Vec<TrackRow> {
    let ids: Vec<i64> = watcher.model().queue.iter().map(|q| q.track as i64).collect();
    rig_window.api.track_rows(&ids).into_iter().flatten().collect()
}

fn banned_in(rows: &[TrackRow]) -> Vec<String> {
    let names = names();
    rows.iter().filter(|row| names.bans(&row.artist, &row.title, |_| Vec::new())).map(|row| row.title.clone()).collect()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn strict() {
    let path = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::write(path, "start = albums\nban_strict = on\n").unwrap();
}

#[test]
fn a_start_with_a_player_leaves_banned_songs_out_of_the_players_queue() {
    let _turn = turn_with(songs);
    strict();
    {
        let mut first = common::app(false, false);
        ban(&mut first);
    }
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = rig.window();
    record(&mut app);
    row(&mut app, "Mix A");
    key(&mut app, KeyCode::Enter);
    until("the player holds songs", || watcher.model().queue.len() >= 2);
    for _ in 0..40 {
        app.tick();
        std::thread::sleep(Duration::from_millis(25));
    }
    let rows = queue_of(&mut app, &watcher);
    assert!(!rows.is_empty());
    assert_eq!(banned_in(&rows), Vec::<String>::new(), "queue {:?}", rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>());
    assert!(rows.iter().any(|r| r.title == "Mix D"), "the longer name stays");
    assert!(app.notice.contains("by a banned artist left out"), "{:?}", app.notice);
    assert!(app.api.queue_paths().is_empty(), "the window's own facade queued nothing");
}

#[test]
fn a_ban_made_while_the_player_holds_songs_takes_them_out_of_its_queue_and_what_sounds_gives_way() {
    let _turn = turn_with(songs);
    strict();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = rig.window();
    record(&mut app);
    row(&mut app, "Mix B");
    key(&mut app, KeyCode::Enter);
    until("the banned song to play", || watcher.model().queue.len() >= 8 && watcher.model().current.is_some());
    assert_eq!(banned_in(&queue_of(&mut app, &watcher)).len(), 5, "before the ban they are all there");
    ban(&mut app);
    until("the queue to be clean", || {
        app.tick();
        banned_in(&queue_of(&mut app, &watcher)).is_empty()
    });
    wait(&mut app, "a song that may play", |a| a.now.playing && !a.now.title.is_empty());
    assert!(!banned_in(&queue_of(&mut app, &watcher)).contains(&app.now.title), "what plays is not banned: {:?}", app.now.title);
    assert!(app.api.queue_paths().is_empty(), "the window's own facade queued nothing");
}

#[test]
fn a_ban_made_just_before_the_window_leaves_holds_for_what_is_in_the_players_queue() {
    let _turn = turn_with(songs);
    strict();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = rig.window();
    record(&mut app);
    row(&mut app, "Mix A");
    key(&mut app, KeyCode::Enter);
    until("the player holds the record", || watcher.model().queue.len() >= 8);
    // The listener blocks the artist and quits at once: no tick of the window has looked at the list since.
    assert_eq!(app.api.blacklist_toggle_artist(WHO, ""), Some(true));
    assert!(!banned_in(&queue_of(&mut app, &watcher)).is_empty(), "nobody has looked yet");
    app.ban_leaving();
    until("the player's queue to be clean", || banned_in(&queue_of(&mut app, &watcher)).is_empty());
}
