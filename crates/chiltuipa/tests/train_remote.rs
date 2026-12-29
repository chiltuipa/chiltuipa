//! What the parts of 0.4.0 start (a search result, a home tile, a playlist in the shown order, Song Swarm) goes to the
//! player and never to the window's own facade, in a window that is attached to a player. Real host and facade
//! (temporary profile, generated WAV files, the file output: no sound).
#![cfg(unix)]


mod common;

use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use chilpa_chiltuipa_tui_player::{Config, Host};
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
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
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



fn press(app: &mut App, keys: &str) {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn enter_on_a_search_result_plays_in_the_player() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    press(&mut app, "/gate\n");
    common::settle(&mut app, 100, 30);
    // The cursor stands on the best result; Enter plays it.
    press(&mut app, "\n");
    common::settle(&mut app, 100, 30);
    wait_for("playing", || watcher.model().transport.mode == Mode::Playing);
    assert!(!watcher.model().queue.is_empty());
    silent(&app, "a search result");
}

#[test]
fn enter_on_a_tile_of_the_home_page_plays_in_the_player() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    // Discover may still be put together: the cursor is on a record once it is, and Enter does nothing before.
    wait_for("a record under the cursor", || {
        common::settle(&mut app, 100, 30);
        let at = app.page().cursor;
        matches!(app.item(at), Some(chiltuipa::app::Item::Album(_) | chiltuipa::app::Item::Found { .. }))
    });
    press(&mut app, "\n");
    common::settle(&mut app, 100, 30);
    press(&mut app, "\n");
    wait_for("playing", || watcher.model().transport.mode == Mode::Playing);
    silent(&app, "a home tile");
}

#[test]
fn a_playlist_plays_in_the_order_shown_in_the_player() {
    let _turn = common::turn();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    press(&mut app, ":playlist new Road\n");
    common::settle(&mut app, 100, 30);
    press(&mut app, "\u{1b}P");
    common::settle(&mut app, 100, 30);
    press(&mut app, "road\n");
    common::settle(&mut app, 100, 30);
    press(&mut app, ":playlists\n");
    common::settle(&mut app, 100, 30);
    press(&mut app, "\n");
    common::settle(&mut app, 100, 30);
    // Title order, reversed: Lark first, where the own order has Dew.
    for _ in 0..8 {
        press(&mut app, "O");
        let screen = common::settle(&mut app, 100, 30);
        if screen.contains("reversed") && screen.contains("title") { break; }
    }
    let screen = common::settle(&mut app, 100, 30);
    let (dew, lark) = (screen.find("Dew"), screen.find("Lark"));
    assert!(dew.is_some() && lark.is_some(), "{screen}");
    let shown_first = if lark < dew { "Lark" } else { "Dew" };
    press(&mut app, ":playlist play\n");
    common::settle(&mut app, 100, 30);
    wait_for("playing", || watcher.model().transport.mode == Mode::Playing);
    wait_for("the title is shown", || { app.tick(); app.now.playing && !app.now.title.is_empty() });
    assert_eq!(app.now.title, shown_first, "the player starts with the first row shown");
    silent(&app, "a playlist in another order");
}
