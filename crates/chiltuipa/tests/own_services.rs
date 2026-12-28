//! This build sends nothing to Chilpa's own online services, `api.chilpa.app` and `lyrics.chilpa.app` (#319).
//!
//! Every request goes through a proxy of the test's own (HTTPS_PROXY) that writes down where it was asked to
//! connect and refuses. So the test sees each request to the two hosts, and none reaches the internet. It looks at
//! the window with a song that has no lyrics playing, the lyrics page, the information page and an artist page; at
//! a background player started as the real program starts it; and at a one-shot command.
#![cfg(target_os = "linux")]


mod common;

use chiltuipa::app::App;
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A proxy that writes down the first line of every request (`CONNECT host:443 ...`) and answers 502.
/// The proxy is named in the environment of the process: one test at a time.
static ONE: Mutex<()> = Mutex::new(());

fn proxy() -> Arc<Mutex<Vec<String>>> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut first = String::new();
                let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut first);
                kept.lock().unwrap().push(first.trim().to_string());
                let mut stream = stream;
                let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            });
        }
    });
    for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(name, format!("http://{address}"));
    }
    for name in ["NO_PROXY", "no_proxy", "CHILPA_LYRICS_SERVICE"] {
        std::env::remove_var(name);
    }
    seen
}

fn to_chilpa(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().iter().filter(|line| line.contains("chilpa.app")).cloned().collect()
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn run_for(app: &mut App, seconds: u64) {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_window_asks_neither_service_for_lyrics_information_or_an_artist() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let seen = proxy();
    let turn = turn();
    let mut app = app(false, false);
    // A song with no lyrics of its own: the case in which Chilpa asks its lyrics service.
    let song = turn.join("music/Anna Bell/Morning Field/2 Gate.wav").display().to_string();
    app.api.play_list(&[song], false);
    common::wait(&mut app, "the song plays", |app| app.now.playing);
    run_for(&mut app, 2);
    press(&mut app, ":lyrics\n");
    run_for(&mut app, 2);
    let page = common::settle(&mut app, 120, 24);
    press(&mut app, "\u{1b}:info\n");
    run_for(&mut app, 2);
    // Connecting Last.fm goes through Chilpa's proxy.
    app.api.connect_lastfm();
    run_for(&mut app, 2);
    press(&mut app, "\u{1b}/artist Anna Bell\n");
    run_for(&mut app, 3);
    press(&mut app, "\n");
    run_for(&mut app, 3);
    let asked = to_chilpa(&seen);
    assert!(asked.is_empty(), "a request went to Chilpa's own services: {asked:?} (all: {:?})", seen.lock().unwrap());
    // The look-ups that are not Chilpa's own go on: the proxy saw MusicBrainz asked, so a silent proxy is not the reason.
    assert!(seen.lock().unwrap().iter().any(|line| line.contains("musicbrainz.org")), "MusicBrainz was not asked: {:?}", seen.lock().unwrap());
    assert!(page.contains("does not ask Chilpa"), "the lyrics page says why Chilpa's service is not asked:\n{page}");
}

/// A profile of its own for a real process: the scanned test profile, copied.
struct Home(std::path::PathBuf);

fn home() -> Home {
    use std::os::unix::fs::PermissionsExt;
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("cos-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache"] {
        copy(&turn().join("scanned").join(folder), &dir.join(folder));
    }
    for folder in ["runtime", "state"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    Home(dir)
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy(&entry.path(), &target) } else { std::fs::copy(entry.path(), target).unwrap(); }
    }
}

impl Home {
    fn env(&self) -> Vec<(&'static str, std::path::PathBuf)> {
        vec![("HOME", self.0.clone()), ("XDG_CONFIG_HOME", self.0.join("config")), ("XDG_DATA_HOME", self.0.join("data")),
             ("XDG_CACHE_HOME", self.0.join("cache")), ("XDG_STATE_HOME", self.0.join("state")), ("XDG_RUNTIME_DIR", self.0.join("runtime")),
             ("CHILPA_DEV", "1".into()), ("CHILPA_CAPTURE_REALTIME", "1".into()), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null".into())]
    }

    fn paths(&self) -> chilpa_chiltuipa_remote::unix::SocketPaths {
        chilpa_chiltuipa_remote::unix::SocketPaths::new(Some(&self.0.join("runtime")), chiltuipa::player::process::PROFILE).unwrap()
    }

    /// The real binary with this home and the proxy of the test (the environment carries it), and nothing else of ours.
    fn command(&self, args: &[&str]) -> std::process::Command {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        command.args(args).stdin(std::process::Stdio::null());
        for (key, value) in self.env() {
            command.env(key, value);
        }
        command
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // The player this home started: asked through its socket, then by the PID that socket names.
        use chiltuipa::player::start::{peer_pid, stop, Stopped};
        let paths = self.paths();
        if stop(&paths, "test", Duration::from_secs(5)) == Stopped::Still {
            if let Ok(pid) = peer_pid(&paths) {
                // SAFETY: the PID the kernel names for this test's own socket.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_player_without_a_window_asks_neither_service_for_the_lyrics_of_what_it_plays() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    use chiltuipa::player::start::{start, Limits, Outcome};
    let seen = proxy();
    let song = turn().join("music/Anna Bell/Morning Field/2 Gate.wav").display().to_string();
    let h = home();
    let env = h.env();
    let refs: Vec<(&str, &std::path::Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&h.paths(), std::path::Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else { panic!("no player") };
    player.play(&[song], 0).expect("the song is sent");
    let until = Instant::now() + Duration::from_secs(25);
    while player.model().now_playing.is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    // The player looks for lyrics when the song starts; a few seconds are plenty for a request to be made.
    std::thread::sleep(Duration::from_secs(6));
    let asked = to_chilpa(&seen);
    assert!(asked.is_empty(), "the player asked Chilpa's own services: {asked:?} (all: {:?})", seen.lock().unwrap());
}

#[test]
fn a_one_shot_command_asks_neither_service() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let seen = proxy();
    let h = home();
    // Starts music from words, as `chiltuipa --play` does, then fails to open a window: there is no terminal here.
    let mut child = h.command(&["--play", "Anna Bell"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let pid = child.id();
    let until = Instant::now() + Duration::from_secs(8);
    while child.try_wait().unwrap().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    if child.try_wait().unwrap().is_none() {
        // SAFETY: the PID of the child this test started.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    let _ = child.wait();
    let asked = to_chilpa(&seen);
    assert!(asked.is_empty(), "a one-shot command asked Chilpa's own services: {asked:?} (all: {:?})", seen.lock().unwrap());
}

#[test]
fn the_settings_page_says_the_two_switches_are_off_and_leaves_the_file_alone() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let _seen = proxy();
    let turn = turn();
    let mut app = app(false, false);
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let before = snapshot(&turn.join("config"));
    let rows = chiltuipa::services::told(chilpa_chiltuipa_settings::read(&mut app.api));
    for key in ["integrations.proxy.enabled", "integrations.lyrics.service"] {
        let row = rows.iter().find(|row| row.key == key).unwrap_or_else(|| panic!("no row {key}"));
        assert_eq!((row.shown().as_str(), row.kind), ("Off", chilpa_chiltuipa_settings::Kind::Fixed), "{key}");
        assert!(row.description.contains("Off in this program"), "{key}: {}", row.description);
    }
    // With a lyrics service of the listener's own, the switch is the listener's.
    std::env::set_var("CHILPA_LYRICS_SERVICE", "http://127.0.0.1:9");
    let rows = chiltuipa::services::told(chilpa_chiltuipa_settings::read(&mut app.api));
    assert_ne!(rows.iter().find(|row| row.key == "integrations.lyrics.service").unwrap().kind, chilpa_chiltuipa_settings::Kind::Fixed);
    assert_eq!(rows.iter().find(|row| row.key == "integrations.proxy.enabled").unwrap().shown(), "Off");
    std::env::remove_var("CHILPA_LYRICS_SERVICE");
    chilpa_api::settle_preferences(Duration::from_secs(10));
    assert_eq!(before, snapshot(&turn.join("config")), "a file of the settings was written");
    drop(turn);
}

/// Every file below `folder` with its bytes.
fn snapshot(folder: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().unwrap().is_dir() { all.extend(snapshot(&entry.path())); } else { all.push((entry.path(), std::fs::read(entry.path()).unwrap_or_default())); }
    }
    all.sort();
    all
}
