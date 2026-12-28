//! The menu of a row on a record and a playlist, with a background player: the window is a client of the player, so
//! what the menu adds goes to the player's queue and the window's own facade queues nothing. A banned song stays out.
#![cfg(unix)]


mod common;

use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_tui_player::{Config, Host};
use chiltuipa::app::{App, Item, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use common::{level, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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


const WHO: &str = "Nebelkrähe";

fn songs(root: &Path) {
    let place = root.join("mix");
    std::fs::create_dir_all(&place).unwrap();
    for (n, (title, artist)) in [("Mix A", "Otto Quill"), ("Mix B", WHO), ("Mix C", "Otto Quill")].iter().enumerate() {
        let number = (n + 1).to_string();
        level(&place.join(format!("{number} {title}.wav")), 12, 0x1111, &[("TIT2", title), ("TPE1", artist), ("TPE2", "Various Artists"), ("TALB", "Mixed Field"), ("TRCK", &number)]);
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn record(app: &mut App) {
    app.run("nav.go", &serde_json::json!({"argument": "albums"}));
    settle(app, 129, 29);
    let at = (0..app.page().rows.len()).find(|&at| matches!(app.item(at), Some(Item::Album(a)) if a.title == "Mixed Field")).expect("the record");
    app.page().cursor = at;
}

fn choose(app: &mut App, text: &str) {
    key(app, KeyCode::Char('o'));
    let menu = app.menu.as_mut().expect("a menu is open");
    menu.cursor = menu.entries.iter().position(|e| e.1 == text).unwrap_or_else(|| panic!("no {text:?}"));
    key(app, KeyCode::Enter);
}

#[test]
fn the_menu_of_a_record_adds_to_the_players_queue_and_leaves_a_banned_song_out() {
    let _turn = turn_with(songs);
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "start = albums\nban_strict = on\n").unwrap();
    {
        let mut first = common::app(false, false);
        assert_eq!(first.api.blacklist_toggle_artist(WHO, ""), Some(true));
        let end = Instant::now() + Duration::from_millis(1_500);
        while Instant::now() < end {
            first.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = rig.window();
    record(&mut app);
    choose(&mut app, "Add to queue");
    until("the player holds songs", || !watcher.model().queue.is_empty());
    for _ in 0..40 {
        app.tick();
        std::thread::sleep(Duration::from_millis(25));
    }
    let ids: Vec<i64> = watcher.model().queue.iter().map(|q| q.track as i64).collect();
    let titles: Vec<String> = app.api.track_rows(&ids).into_iter().flatten().map(|r| r.title).collect();
    assert_eq!(titles.len(), 2, "{titles:?}");
    assert!(!titles.contains(&"Mix B".to_string()), "{titles:?}");
    assert!(app.api.queue_paths().is_empty(), "the window's own facade queued nothing");
    assert!(app.notice.contains("left out"), "{:?}", app.notice);
}
