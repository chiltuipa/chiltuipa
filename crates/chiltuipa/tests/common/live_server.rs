//! Shared helpers for the live music server tests (`navidrome_live.rs`, `jellyfin_live.rs`).
//! Each test runs a public server image in podman with generated songs and a throwaway user,
//! drives chiltuipa through `:servers` and its pages, and checks sound at Chilpa's file output.
#![allow(dead_code)]

use crate::common::{settle, terminal, wait};
use chilpa_api::Chilpa;
use chilpa_chiltuipa_serverlist::Mode;
use chiltuipa::app::{App, Item};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Removes the container however the test ends.
pub struct Container(pub String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = podman_command("podman").args(["rm", "-f", &self.0]).output();
    }
}

/// Removes the temporary test folder on drop.
pub struct TestRoot(pub PathBuf);

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Caller environment saved before `prepare_profile` points `HOME`/`XDG_*` at a temp profile,
/// so `podman` keeps using the caller's image store (including images pre-pulled by CI).
static CALLER_ENV: OnceLock<Vec<(&'static str, Option<std::ffi::OsString>)>> = OnceLock::new();

const PODMAN_ENV_VARS: &[&str] = &[
    "DBUS_SESSION_BUS_ADDRESS",
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

pub fn save_caller_env() {
    let _ = CALLER_ENV.get_or_init(|| {
        PODMAN_ENV_VARS.iter().map(|&k| (k, std::env::var_os(k))).collect()
    });
}

/// A command for podman with the caller's session bus and container store restored, and cargo's
/// test proxy removed (`.cargo/config.toml` sets `HTTPS_PROXY=http://127.0.0.1:9` for tests).
pub fn podman_command(program: &str) -> Command {
    let mut command = Command::new(program);
    if let Some(saved) = CALLER_ENV.get() {
        for (k, v) in saved {
            match v {
                Some(val) => command.env(k, val),
                None => command.env_remove(k),
            };
        }
    }
    for var in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy", "ALL_PROXY", "all_proxy"] {
        command.env_remove(var);
    }
    command
}

pub fn run(program: &str, args: &[&str]) -> String {
    let out = podman_command(program).args(args).output().unwrap_or_else(|e| panic!("{program} is needed: {e}"));
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Uses an already-pulled image (CI pulls before `cargo test`), otherwise pulls with one retry.
pub fn ensure_image(image: &str) {
    if podman_command("podman").args(["image", "exists", image]).status().is_ok_and(|s| s.success()) {
        return;
    }
    if !podman_command("podman").args(["pull", image]).status().is_ok_and(|s| s.success()) {
        std::thread::sleep(Duration::from_secs(5));
        run("podman", &["pull", image]);
    }
}

pub fn curl(args: &[&str]) -> String {
    Command::new("curl")
        .args(["--noproxy", "127.0.0.1", "-sS", "-m", "10"])
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn curl_status(args: &[&str]) -> String {
    Command::new("curl")
        .args(["--noproxy", "127.0.0.1", "-sS", "-o", "/dev/null", "-w", "%{http_code}", "-m", "10"])
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

pub fn until(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

pub fn random_password() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    format!("pw{}x{nanos}", std::process::id())
}

/// Sets up an isolated profile, home and temp folder (so Chilpa's file output lands at
/// `root/tmp/chilpa-capture.raw`).
pub fn prepare_profile(name: &str) -> (TestRoot, PathBuf, PathBuf) {
    save_caller_env();
    let root = std::env::temp_dir().join(format!("chiltuipa-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
        std::env::set_var(var, root.join(folder));
    }
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    for var in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(var, &tmp);
    }
    std::env::set_var("HOME", &root);
    let config_dir = root.join("config/chiltuipa");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("config"), "start = albums\n").unwrap();
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    (TestRoot(root), tmp, music)
}

pub fn new_app() -> App {
    let mut api = Chilpa::new();
    api.start_servers();
    api.use_output("file:capture", false);
    let mut app = App::new(api, terminal(true, false), true);
    let _ = settle(&mut app, 110, 30);
    app
}

pub fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

pub fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
}

pub fn to_album(app: &mut App, title: &str) {
    key(app, KeyCode::Home);
    for _ in 0..80 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == title) {
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("no album {title}");
}

pub fn songs(app: &mut App) -> Vec<String> {
    (0..app.page().rows.len())
        .filter_map(|i| app.item(i))
        .filter_map(|i| if let Item::Track { row, .. } = i { Some(row.title) } else { None })
        .collect()
}

pub fn clear_capture(tmp: &Path) {
    let _ = std::fs::remove_file(tmp.join("chilpa-capture.raw"));
}

pub fn capture_bytes(tmp: &Path) -> Vec<u8> {
    std::fs::read(tmp.join("chilpa-capture.raw")).unwrap_or_default()
}

/// Waits until `title` is playing and Chilpa's file output contains real non-zero audio bytes.
pub fn wait_for_capture(app: &mut App, tmp: &Path, title: &str) {
    wait(app, "the song plays and writes audio to the file output", |a| {
        if a.now.title != title || !a.now.playing {
            return false;
        }
        let bytes = capture_bytes(tmp);
        bytes.len() >= 4096 && bytes.iter().any(|&b| b != 0)
    });
}

/// Plays the first song of the open list after its server came back. Chilpa looks once a minute whether a server
/// answers; a look that fell into the pause keeps its songs unplayable until the next one, and Enter is refused with
/// a sentence. A listener presses Enter again, and so does this, for two rounds of that look.
pub fn play_when_back(app: &mut App, tmp: &Path, title: &str) {
    let end = Instant::now() + Duration::from_secs(130);
    loop {
        clear_capture(tmp);
        key(app, KeyCode::Home);
        key(app, KeyCode::Enter);
        let again = Instant::now() + Duration::from_secs(5);
        while Instant::now() < again {
            app.tick();
            if app.now.title == title && app.now.playing && capture_bytes(tmp).iter().any(|&b| b != 0) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(Instant::now() < end, "never: {title} plays after the server came back; {:?}", app.now);
    }
}

/// Runs `app.tick()` until `done` returns true, allowing mutable access to `app` (e.g. `app.api.servers()`).
fn wait_mut(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    while !done(app) {
        app.tick();
        if Instant::now() >= end {
            let servers = app.api.servers();
            panic!("never: {what}; servers={servers:?}; now={:?}", app.now);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Adds a music server the way a person does on `:servers`: opens the page, picks the kind
/// (`'1'` for OpenSubsonic/Navidrome, `'2'` for Jellyfin), types address, user and password,
/// accepts the libraries, waits for the first sync, checks the page shows the server, and closes it.
pub fn add_server_on_page(app: &mut App, kind_key: char, base: &str, user: &str, pass: &str, min_albums: usize) -> String {
    type_text(app, ":servers\n");
    assert!(app.servers_page.is_some(), ":servers did not open");
    let opening = settle(app, 110, 30);
    assert!(opening.contains("Music servers"), "servers page title missing\n{opening}");
    key(app, KeyCode::Char('a'));
    key(app, KeyCode::Char(kind_key));
    wait(app, "the address step", |a| a.servers_page.as_ref().is_some_and(|p| p.step.name == "address" && !p.step.busy));
    type_text(app, base);
    key(app, KeyCode::Enter);
    wait(app, "the sign-in step", |a| {
        a.servers_page.as_ref().is_some_and(|p| !p.step.busy && (p.step.name == "signin" || !p.step.error.is_empty()))
    });
    let err = app.servers_page.as_ref().unwrap().step.error.clone();
    assert!(err.is_empty(), "address step refused {base}: {err}");
    type_text(app, user);
    key(app, KeyCode::Tab);
    type_text(app, pass);
    key(app, KeyCode::Enter);
    wait(app, "libraries or done after sign-in", |a| {
        a.servers_page.as_ref().is_some_and(|p| {
            !p.step.busy && (*p.mode() == Mode::List || p.step.name == "libraries" || p.step.name == "password" || !p.step.error.is_empty())
        })
    });
    let (mode_step, err) = {
        let p = app.servers_page.as_ref().unwrap();
        (p.step.name.clone(), p.step.error.clone())
    };
    assert!(err.is_empty(), "sign-in refused at step {mode_step}: {err}");
    if mode_step == "password" {
        key(app, KeyCode::Char('y'));
        wait(app, "libraries or done after password confirmation", |a| {
            a.servers_page.as_ref().is_some_and(|p| !p.step.busy && (*p.mode() == Mode::List || p.step.name == "libraries" || !p.step.error.is_empty()))
        });
    }
    if app.servers_page.as_ref().is_some_and(|p| *p.mode() == Mode::Setup && p.step.name == "libraries") {
        let libs_screen = settle(app, 110, 30);
        assert!(!app.servers_page.as_ref().unwrap().step.choices.is_empty(), "no libraries offered\n{libs_screen}");
        key(app, KeyCode::Enter);
    }
    wait(app, "the setup returns to the server list", |a| {
        a.servers_page.as_ref().is_some_and(|p| *p.mode() == Mode::List || !p.step.error.is_empty())
    });
    let err = app.servers_page.as_ref().unwrap().step.error.clone();
    assert!(err.is_empty(), "finishing server setup failed: {err}");
    wait_mut(app, "the server finishes syncing", |a| {
        a.api.servers().first().is_some_and(|s| !s.syncing && s.albums >= min_albums)
    });
    let list = settle(app, 110, 30);
    let name = app.api.servers()[0].name.clone();
    assert!(list.contains(&name), "server name {name:?} missing on :servers\n{list}");
    key(app, KeyCode::Esc);
    assert!(app.servers_page.is_none(), "Esc closed :servers");
    name
}

/// Triggers a sync on `:servers` with `s` and cuts connections mid-flight using `relay`
/// once at least one request has reached the backend, verifying the previously synced albums remain.
pub fn sync_cut_short_keeps_albums(app: &mut App, relay: &Relay, container_id: &str, server_name: &str, expected_albums: &[&str]) {
    type_text(app, ":servers\n");
    assert!(app.servers_page.is_some());
    let _ = settle(app, 110, 30);
    relay.arm_cut(1);
    key(app, KeyCode::Char('s'));
    let said = app.servers_page.as_ref().unwrap().notice.clone();
    assert!(said.contains("Asked to sync"), "unexpected sync notice: {said}");
    until("the relay cut a sync request", 30, || relay.cut_triggered());
    run("podman", &["stop", "-t", "2", container_id]);
    relay.close_listener();
    wait_mut(app, "the cut sync finishes or fails", |a| a.api.servers().first().is_some_and(|s| !s.syncing));
    let servers_screen = settle(app, 110, 30);
    assert!(servers_screen.contains(server_name), "server still listed after cut sync\n{servers_screen}");
    key(app, KeyCode::Esc);
    let albums_screen = settle(app, 110, 30);
    for album in expected_albums {
        assert!(albums_screen.contains(album), "album {album} disappeared after cut sync\n{albums_screen}");
    }
}

/// A small loopback TCP relay so the test can deterministically interrupt a sync mid-flight
/// and close the listening port while the container is stopped.
struct RelayState {
    backend_port: u16,
    open: AtomicBool,
    cut_armed: AtomicBool,
    cut_seen: AtomicUsize,
    cut_triggered: AtomicBool,
    shutdown: AtomicBool,
}

pub struct Relay {
    pub port: u16,
    state: Arc<RelayState>,
    handle: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn start(backend_port: u16) -> Self {
        let port = free_port();
        let state = Arc::new(RelayState {
            backend_port,
            open: AtomicBool::new(true),
            cut_armed: AtomicBool::new(false),
            cut_seen: AtomicUsize::new(0),
            cut_triggered: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        });
        let worker_state = Arc::clone(&state);
        let handle = std::thread::spawn(move || relay_loop(port, worker_state));
        until("the relay listens", 10, || TcpStream::connect(("127.0.0.1", port)).is_ok());
        Self { port, state, handle: Some(handle) }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Lets `allow` HTTP requests reach the backend (works with HTTP keep-alive too), then cuts
    /// the next request mid-flight and closes the listener.
    pub fn arm_cut(&self, allow: usize) {
        self.state.cut_triggered.store(false, Ordering::SeqCst);
        self.state.cut_seen.store(0, Ordering::SeqCst);
        // `cut_after` is written via `cut_seen` threshold; store in `AtomicUsize`? Keep simple:
        // caller passes `allow == 1` (let 1 request through, cut on the 2nd).
        assert_eq!(allow, 1, "arm_cut supports allow=1");
        self.state.cut_armed.store(true, Ordering::SeqCst);
    }

    pub fn cut_triggered(&self) -> bool {
        self.state.cut_triggered.load(Ordering::SeqCst)
    }

    /// Closes the listening socket so connects receive connection refused.
    pub fn close_listener(&self) {
        self.state.open.store(false, Ordering::SeqCst);
        self.state.cut_armed.store(false, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(200));
        until("the relay port closes", 10, || TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(100)).is_err());
    }

    /// Reopens the listening socket on the same port.
    pub fn reopen_listener(&self) {
        self.state.cut_armed.store(false, Ordering::SeqCst);
        self.state.open.store(true, Ordering::SeqCst);
        until("the relay port reopens", 10, || TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(100)).is_ok());
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        self.state.open.store(false, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(200));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn relay_loop(port: u16, state: Arc<RelayState>) {
    while !state.shutdown.load(Ordering::SeqCst) {
        if !state.open.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let _ = listener.set_nonblocking(true);
        while state.open.load(Ordering::SeqCst) && !state.shutdown.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((client, _)) => {
                    let _ = client.set_nonblocking(false);
                    let st = Arc::clone(&state);
                    std::thread::spawn(move || handle_client(client, st));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    }
}

fn handle_client(mut client: TcpStream, state: Arc<RelayState>) {
    let Ok(mut backend) = TcpStream::connect(("127.0.0.1", state.backend_port)) else {
        return;
    };
    let (Ok(mut c_read), Ok(mut b_write)) = (client.try_clone(), backend.try_clone()) else {
        return;
    };
    let st_up = Arc::clone(&state);
    let up = std::thread::spawn(move || copy_up(&mut c_read, &mut b_write, &st_up));
    copy_while_open(&mut backend, &mut client, &state);
    let _ = up.join();
}

fn copy_up(from: &mut TcpStream, to: &mut TcpStream, state: &RelayState) {
    let mut buf = [0u8; 8192];
    let _ = from.set_read_timeout(Some(Duration::from_secs(5)));
    while state.open.load(Ordering::SeqCst) && !state.shutdown.load(Ordering::SeqCst) {
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let data = &buf[..n];
                if state.cut_armed.load(Ordering::SeqCst)
                    && (data.starts_with(b"GET ") || data.starts_with(b"POST ") || data.starts_with(b"HEAD "))
                {
                    let seen = state.cut_seen.fetch_add(1, Ordering::SeqCst);
                    if seen >= 1 {
                        state.cut_triggered.store(true, Ordering::SeqCst);
                        state.open.store(false, Ordering::SeqCst);
                        let _ = from.shutdown(std::net::Shutdown::Both);
                        let _ = to.shutdown(std::net::Shutdown::Both);
                        break;
                    }
                }
                if to.write_all(data).is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(_) => break,
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Both);
}

fn copy_while_open(from: &mut TcpStream, to: &mut TcpStream, state: &RelayState) {
    let mut buf = [0u8; 8192];
    let _ = from.set_read_timeout(Some(Duration::from_secs(5)));
    while state.open.load(Ordering::SeqCst) && !state.shutdown.load(Ordering::SeqCst) {
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(_) => break,
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Both);
}
