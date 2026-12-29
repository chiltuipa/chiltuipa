//! What the parts of 0.4.0 start (Song Swarm, in a library of its own: it is the only one that needs the made-up styles) goes to the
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
fn song_swarm_plays_in_the_player() {
    let _turn = common::turn_with(common::styles);
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = window(rig.client());
    press(&mut app, ":search Jazz song 1\n");
    common::settle(&mut app, 100, 30);
    press(&mut app, ":swarm\n");
    common::settle(&mut app, 100, 30);
    // The mix is a page of songs: Enter on the first plays it.
    press(&mut app, "\n");
    common::settle(&mut app, 100, 30);
    wait_for("playing", || watcher.model().transport.mode == Mode::Playing);
    silent(&app, "a swarm");
}
