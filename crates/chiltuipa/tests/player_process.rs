//! `chiltuipa player` as a real process: one lives per profile, SIGTERM saves in time, a crash leaves
//! no obstacle, a hangup does nothing, the quiet period ends it, and the lock outlives the facade.
//! Every test has folders of its own (a copy of the scanned test profile), the file output and no
//! session bus; only children a test started are stopped, by handle, also when it fails.
#![cfg(target_os = "linux")]


mod common;

use chilpa_chiltuipa_remote::convert::update_from_wire;
use chilpa_chiltuipa_remote::mirror::Mirror;
use chilpa_chiltuipa_remote::unix::{connect_retry, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_remote::*;
use chiltuipa::overlay::{already_running_for, lock_at};
use chiltuipa::player::process::{wait_then_release, EXIT_HELD, PROFILE};
use sha2::{Digest, Sha256};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The folders of one run.
struct Home {
    dir: PathBuf,
}

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let scanned = common::turn().join("scanned");
    let dir = std::env::temp_dir().join(format!("cpp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache"] {
        copy(&scanned.join(folder), &dir.join(folder));
    }
    std::fs::create_dir_all(dir.join("runtime")).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    Home { dir }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy(&entry.path(), &target); } else { std::fs::copy(entry.path(), target).unwrap(); }
    }
}

impl Home {
    fn paths(&self) -> SocketPaths {
        SocketPaths::new(Some(&self.dir.join("runtime")), PROFILE).unwrap()
    }

    fn library(&self) -> PathBuf {
        let file = self.dir.join("data/chilpa/library.db");
        assert!(file.is_file(), "no library at {}", file.display());
        file
    }

    fn command(&self, quiet_ms: Option<u64>) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        // CHILPA_SANDBOX_SYSTEM names the folder of the plugin sandbox where that is not /usr (NixOS, a container).
        c.arg("player").env_clear().envs(std::env::vars().filter(|(k, _)| k == "PATH" || k == "LD_LIBRARY_PATH" || k == "CHILPA_SANDBOX_SYSTEM"))
            .env("HOME", &self.dir).env("XDG_CONFIG_HOME", self.dir.join("config")).env("XDG_DATA_HOME", self.dir.join("data"))
            .env("XDG_CACHE_HOME", self.dir.join("cache")).env("XDG_STATE_HOME", self.dir.join("state"))
            .env("XDG_RUNTIME_DIR", self.dir.join("runtime")).env("CHILPA_DEV", "1").env("CHILPA_CAPTURE_REALTIME", "1")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(ms) = quiet_ms {
            c.env("CHILTUIPA_PLAYER_QUIET_MS", ms.to_string());
        }
        c
    }

    fn start(&self) -> Proc {
        self.start_with(None)
    }

    fn start_with(&self, quiet_ms: Option<u64>) -> Proc {
        Proc(Some(self.command(quiet_ms).spawn().unwrap()))
    }

    fn window(&self) -> Win {
        let stream = connect_retry(&self.paths(), Policy::current(), Duration::from_secs(30), || {}).expect("the player answers");
        Win::join(stream)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A child this test started; killed by its handle when the test ends, however it ends.
struct Proc(Option<Child>);

impl Proc {
    fn child(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }

    fn signal(&mut self, signal: libc::c_int) {
        // SAFETY: the pid is of a child this test started and has not yet waited for.
        assert_eq!(unsafe { libc::kill(self.child().id() as libc::pid_t, signal) }, 0);
    }

    fn wait_within(&mut self, within: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + within;
        loop {
            if let Some(status) = self.child().try_wait().unwrap() {
                return Some(status);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn alive(&mut self) -> bool {
        self.child().try_wait().unwrap().is_none()
    }

    fn kill9(&mut self) {
        self.child().kill().unwrap();
        self.child().wait().unwrap();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// A window: a connection and the mirror it keeps.
struct Win {
    stream: UnixStream,
    mirror: Mirror,
    run: u64,
    req: u64,
}

fn recv(stream: &mut UnixStream, timeout: Duration) -> Option<Message> {
    stream.set_read_timeout(Some(timeout)).unwrap();
    read_frame(stream).ok().flatten()
}

impl Win {
    fn join(mut stream: UnixStream) -> Win {
        write_frame(&mut stream, &Message::Hello { protocol: CURRENT, build: "test".into(), client: ClientKind::Window }).unwrap();
        let run = match recv(&mut stream, Duration::from_secs(30)) {
            Some(Message::Welcome { player_run, .. }) => player_run,
            other => panic!("no welcome: {other:?}"),
        };
        write_frame(&mut stream, &Message::Subscribe { topics: vec![Topic::Playback, Topic::Queue] }).unwrap();
        let mut w = Win { stream, mirror: Mirror::new(), run, req: 0 };
        while w.mirror.needs_snapshot() || w.mirror.is_loading() {
            let m = recv(&mut w.stream, Duration::from_secs(30)).expect("a snapshot");
            w.apply(&m);
        }
        w
    }

    fn apply(&mut self, msg: &Message) {
        if let Some(u) = update_from_wire(msg, self.run).unwrap() {
            self.mirror.apply(u).unwrap();
        }
    }

    fn call(&mut self, cmd: Cmd) -> CmdResult {
        self.req += 1;
        let req = self.req;
        write_frame(&mut self.stream, &Message::Command { req, cmd }).unwrap();
        loop {
            let m = recv(&mut self.stream, Duration::from_secs(10)).expect("an answer");
            if let Message::Done { req: r, result } = &m {
                if *r == req {
                    return result.clone();
                }
            }
            self.apply(&m);
        }
    }

    /// Reads until the condition holds on this window's copy.
    fn until(&mut self, what: &str, done: impl Fn(&chilpa_chiltuipa_remote::state::Model) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !self.mirror.model().is_some_and(&done) {
            assert!(Instant::now() < end, "never: {what}");
            if let Some(m) = recv(&mut self.stream, Duration::from_millis(100)) {
                self.apply(&m);
            }
        }
    }

    fn tracks(&self) -> Vec<u64> {
        self.mirror.model().unwrap().queue.iter().map(|i| i.track).collect()
    }

    fn place(&self) -> Option<usize> {
        let m = self.mirror.model().unwrap();
        m.queue.iter().position(|i| Some(i.id) == m.current)
    }
}

/// The library ids of the six generated tracks.
fn ids() -> Vec<u64> {
    let _turn = common::turn();
    let mut api = chiltuipa::services::new_facade();
    let mut ids: Vec<u64> = api.albums(100, 0).iter().flat_map(|a| api.album_tracks(a.id)).map(|t| t.id as u64).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 6);
    ids
}

/// Plays the six tracks from the third one and waits until it does.
fn six_playing(w: &mut Win) -> Vec<u64> {
    let ids = ids();
    let tracks = ids.iter().map(u64::to_string).collect();
    assert_eq!(w.call(Cmd::PlayTracks { tracks, start: 2 }), CmdResult::Ok);
    w.until("playing the third", |m| m.transport.mode == chilpa_chiltuipa_remote::state::Mode::Playing && m.queue.len() == 6);
    assert_eq!(w.place(), Some(2));
    ids
}

fn integrity(home: &Home) {
    let out = Command::new("sqlite3").arg(home.library()).arg("PRAGMA integrity_check").output().expect("the sqlite3 program is needed for this test");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
}

fn bytes_of(home: &Home) -> Vec<u8> {
    let mut all = Sha256::new();
    for name in ["library.db", "library.db-wal"] {
        all.update(std::fs::read(home.dir.join("data/chilpa").join(name)).unwrap_or_default());
    }
    all.finalize().to_vec()
}

/// A new player on the same folders has the queue and the place.
fn restored(home: &Home, ids: &[u64], place: Option<usize>) {
    let mut p = home.start();
    let w = home.window();
    assert_eq!(w.tracks(), ids);
    if place.is_some() {
        assert_eq!(w.place(), place, "the place in the queue");
    }
    p.signal(libc::SIGTERM);
    assert_eq!(p.wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0));
}

#[test]
fn eight_at_once_one_lives_and_seven_are_told_it_is_held() {
    let home = home();
    let mut all: Vec<Proc> = (0..8).map(|_| home.start()).collect();
    let end = Instant::now() + Duration::from_secs(60);
    let mut held = 0;
    while held < 7 {
        assert!(Instant::now() < end, "only {held} ended");
        held = all.iter_mut().map(|p| !p.alive()).filter(|ended| *ended).count();
        std::thread::sleep(Duration::from_millis(50));
    }
    for p in all.iter_mut() {
        if p.alive() {
            continue;
        }
        assert_eq!(p.child().wait().unwrap().code(), Some(EXIT_HELD));
    }
    let mut alive: Vec<&mut Proc> = all.iter_mut().filter_map(|p| p.alive().then_some(p)).collect();
    assert_eq!(alive.len(), 1);
    home.window();
    alive[0].signal(libc::SIGTERM);
    assert_eq!(alive[0].wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0));
}

#[test]
fn sigterm_saves_and_ends_within_five_seconds_and_a_new_player_has_the_queue_and_place() {
    let home = home();
    let mut p = home.start();
    let mut w = home.window();
    let ids = six_playing(&mut w);
    p.signal(libc::SIGTERM);
    assert_eq!(p.wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0), "gone in time, code 0");
    assert!(!home.paths().socket().exists(), "the socket is gone");
    integrity(&home);
    restored(&home, &ids, Some(2));
}

#[test]
fn after_kill_9_the_left_socket_is_no_obstacle_and_the_queue_is_there() {
    let home = home();
    let mut p = home.start();
    let mut w = home.window();
    let ids = six_playing(&mut w);
    // The player writes it soon after a change, and the place with it.
    std::thread::sleep(Duration::from_millis(3500));
    p.kill9();
    assert!(home.paths().socket().exists(), "the crash left its socket");
    integrity(&home);
    restored(&home, &ids, Some(2));
    integrity(&home);
}

#[test]
fn a_hangup_does_nothing() {
    let home = home();
    let mut p = home.start();
    home.window();
    p.signal(libc::SIGHUP);
    std::thread::sleep(Duration::from_millis(700));
    assert!(p.alive(), "still alive");
    home.window();
    p.signal(libc::SIGTERM);
    assert_eq!(p.wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0));
}

#[test]
fn with_the_socket_file_deleted_sigterm_still_saves_in_time() {
    let home = home();
    let mut p = home.start();
    let mut w = home.window();
    let ids = six_playing(&mut w);
    std::fs::remove_file(home.paths().socket()).unwrap();
    p.signal(libc::SIGTERM);
    assert_eq!(p.wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0));
    integrity(&home);
    restored(&home, &ids, Some(2));
}

#[test]
fn the_quiet_period_ends_an_idle_player_but_not_one_that_plays() {
    let home = home();
    let mut idle = home.start_with(Some(1500));
    assert_eq!(idle.wait_within(Duration::from_secs(60)).and_then(|s| s.code()), Some(0), "ends by itself");
    let mut p = home.start_with(Some(1500));
    let mut w = home.window();
    six_playing(&mut w);
    drop(w);
    std::thread::sleep(Duration::from_secs(5));
    assert!(p.alive(), "music plays: it stays");
    p.signal(libc::SIGTERM);
    assert_eq!(p.wait_within(Duration::from_secs(5)).and_then(|s| s.code()), Some(0));
}

/// An engine that takes a while to be dropped, as the facade does while it writes the queue.
struct Slow(Arc<AtomicBool>);

impl chilpa_chiltuipa_tui_player::Engine for Slow {
    fn observe(&mut self) -> chilpa_chiltuipa_remote::observe::Observed {
        chilpa_chiltuipa_remote::observe::Observed {
            queue: Vec::new(), current: None, mode: chilpa_chiltuipa_remote::state::Mode::Stopped, position_ms: 0, rate_milli: 1000, volume: 50,
            shuffle: false, stop_after: false, repeat: chilpa_chiltuipa_remote::state::Repeat::Off, now_playing: None, texts: Default::default(), sound: Default::default(), server_setup: Default::default(), servers: Default::default(),
        }
    }
    fn player(&mut self, _: chilpa_chiltuipa_tui_player::PlayerCmd) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { Ok(()) }
    fn queue(&mut self, _: chilpa_chiltuipa_tui_player::QueueCmd) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { Ok(()) }
    fn save(&mut self) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { Ok(()) }
    fn library_rev(&mut self) -> u64 { 1 }
    fn found(&mut self, _: &str, _: Vec<chilpa_chiltuipa_remote::FoundCard>) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { Ok(()) }
    fn intern(&mut self, _: &str) -> Option<u64> { None }
    fn text(&mut self, _: u64) -> Option<chilpa_chiltuipa_remote::observe::ObservedText> { None }
    fn tick(&mut self) {}
}

impl Drop for Slow {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(1500));
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn the_profile_lock_is_held_after_the_socket_is_gone_and_freed_after_the_facade_is_dropped() {
    let dir = std::env::temp_dir().join(format!("cpp-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (profile, runtime) = (dir.join("profile"), dir.join("run"));
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let lock = lock_at(&profile).unwrap();
    let paths = SocketPaths::new(Some(&runtime), "g").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), lock.clone()).unwrap();
    let dropped = Arc::new(AtomicBool::new(false));
    let engine = Slow(dropped.clone());
    let host = chilpa_chiltuipa_tui_player::Host::start(listener, move || engine, chilpa_chiltuipa_tui_player::Config::new("t", 1)).unwrap();
    let handle = host.handle();
    let ending = std::thread::spawn(move || wait_then_release(host, lock));
    handle.shutdown(false);
    let end = Instant::now() + Duration::from_secs(10);
    while paths.socket().exists() {
        assert!(Instant::now() < end, "the socket never went");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The listener is gone; the facade (here a slow engine) is not yet.
    assert!(!dropped.load(Ordering::SeqCst), "the engine is still being dropped");
    // This process holds it, and the message names it.
    assert_eq!(lock_at(&profile).unwrap_err(), already_running_for(Some(std::process::id())), "the lock is held");
    ending.join().unwrap();
    assert!(dropped.load(Ordering::SeqCst));
    lock_at(&profile).expect("free after the engine is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_too_old_or_unreadable_ends_with_code_1_and_is_not_touched() {
    for how in ["old", "cut"] {
        let home = home();
        let file = home.library();
        let mut data = std::fs::read(&file).unwrap();
        let _ = std::fs::remove_file(file.with_file_name("library.db-wal"));
        if how == "old" {
            data[60..64].copy_from_slice(&5u32.to_be_bytes());
        } else {
            data.truncate(10);
        }
        std::fs::write(&file, &data).unwrap();
        let before = bytes_of(&home);
        let mut p = home.start();
        let status = p.wait_within(Duration::from_secs(30)).expect("it ends");
        assert_eq!(status.code(), Some(1), "{how}");
        let mut text = String::new();
        std::io::Read::read_to_string(p.child().stdout.as_mut().unwrap(), &mut text).unwrap();
        assert!(text.contains("Chilpa's library"), "{how}: {text}");
        assert_eq!(bytes_of(&home), before, "{how}: the library is as it was");
        // And the combination with an upgrade is refused.
        let refused = home.command(None).arg("--upgrade-library").output().unwrap();
        assert_eq!(refused.status.code(), Some(2));
        assert_eq!(bytes_of(&home), before);
    }
}

#[test]
fn a_start_that_never_gets_ready_ends_by_the_hard_limit_with_code_1() {
    let home = home();
    // The engine hangs while it is made (an hour); the start may take 300 ms.
    let mut c = home.command(None);
    c.env("CHILTUIPA_PLAYER_STALL_MS", "3600000").env("CHILTUIPA_PLAYER_READY_MS", "300");
    let mut p = Proc(Some(c.spawn().unwrap()));
    let status = p.wait_within(Duration::from_secs(10));
    assert_eq!(status.and_then(|s| s.code()), Some(1), "the process ends by itself, with code 1, though the engine never came");
}

#[test]
fn sigterm_during_a_start_that_hangs_ends_it_within_a_few_seconds() {
    let home = home();
    let mut c = home.command(None);
    c.env("CHILTUIPA_PLAYER_STALL_MS", "3600000");
    let mut p = Proc(Some(c.spawn().unwrap()));
    // The socket is bound before the engine is made: wait for it, then ask the player to end.
    let until = Instant::now() + Duration::from_secs(20);
    while !home.paths().socket().exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(home.paths().socket().exists(), "the socket is bound");
    p.signal(libc::SIGTERM);
    assert!(p.wait_within(Duration::from_secs(8)).is_some(), "SIGTERM is heard while the engine is not ready");
}

/// The last setting before an end: the volume set over the socket, then the end at once, by `how`; a new
/// player on the same folders has that volume. Chilpa writes settings from a thread of its own, and the end waits for it.
fn the_volume_set_just_before_the_end_is_there_after_it(how: &str) {
    for round in 0..3u16 {
        let home = home();
        let slow = common::SlowDisk::new(&home.dir.join("slow-disk"));
        let mut c = home.command(None);
        slow.for_command(&mut c);
        let mut p = Proc(Some(c.spawn().unwrap()));
        let mut w = home.window();
        slow.on();
        let volume = 20 + 6 * round;
        // Not waiting for the answer: the end follows the command at once.
        write_frame(&mut w.stream, &Message::Command { req: 99, cmd: Cmd::SetVolume { volume: volume * 10 } }).unwrap();
        let began = Instant::now();
        match how {
            "sigterm" => p.signal(libc::SIGTERM),
            "stop" => {
                let out = home.command(None).args(["--stop"]).output().unwrap();
                assert!(out.status.success(), "player --stop: {out:?}");
            }
            _ => write_frame(&mut w.stream, &Message::Shutdown { save: true }).unwrap(),
        }
        assert_eq!(p.wait_within(Duration::from_secs(6)).and_then(|s| s.code()), Some(0), "gone in time ({how}, round {round})");
        // The save and the wait for the settings together stay inside the hard limit of 4.5 s.
        assert!(began.elapsed() < Duration::from_millis(4800), "the end took {:?} ({how}, round {round})", began.elapsed());
        slow.off();
        let _again = home.start();
        let w = home.window();
        assert_eq!(u16::from(w.mirror.model().unwrap().volume), volume, "the volume set just before the end ({how}, round {round})");
    }
}

#[test]
fn a_volume_set_and_at_once_sigterm_is_not_lost() {
    the_volume_set_just_before_the_end_is_there_after_it("sigterm");
}

#[test]
fn a_volume_set_and_at_once_player_stop_is_not_lost() {
    the_volume_set_just_before_the_end_is_there_after_it("stop");
}

#[test]
fn a_volume_set_and_at_once_shutdown_over_the_socket_is_not_lost() {
    the_volume_set_just_before_the_end_is_there_after_it("shutdown");
}

#[test]
fn player_waits_briefly_for_plugins_without_blocking_on_load_plugins() {
    let source = include_str!("../src/player/process.rs");
    let (_, after_main) = source.split_once("pub fn main()").expect("player::process::main");
    let (body, _) = after_main.split_once("ready_tx.send(())").expect("ready_tx.send");
    assert!(body.contains("api.start_plugins()"), "player::process::main must keep async api.start_plugins()");
    assert!(body.contains("wait_for_plugins(&mut api, PLUGINS_WAIT)"), "player::process::main must wait with a bounded timeout before signalling ready");
    assert!(!body.contains("api.load_plugins()"), "player::process::main must not call blocking api.load_plugins()");
}

/// Regression test for #299 review: an approved plugin that never answers `initialize` must not
/// hold up `Welcome` or library playback beyond the window's 15 s start limit.
#[test]
fn a_hung_plugin_does_not_block_player_welcome_or_library_playback() {
    use std::os::unix::fs::PermissionsExt;

    const ID: &str = "com.test.hungplugin";
    let home = home();
    let plugin_dir = home.dir.join("data/chilpa/plugins").join(ID);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("manifest.json"),
        format!(r#"{{"id":"{ID}","name":"Hung fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}}]}}"#),
    ).unwrap();
    let bin = plugin_dir.join("plugin");
    std::fs::write(&bin, "#!/usr/bin/bash\nwhile IFS= read -r _; do sleep 60; done\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let sandbox_ok = {
        let _turn = common::turn();
        let vars = [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")];
        let saved = vars.map(|(k, _)| (k, std::env::var_os(k)));
        for (k, sub) in vars {
            std::env::set_var(k, home.dir.join(sub));
        }
        let mut api = chiltuipa::services::new_facade();
        api.load_plugins();
        api.approve_plugin(ID);
        let unavailable = api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable");
        drop(api);
        chilpa_api::settle_preferences(Duration::from_secs(5));
        for (k, old) in saved {
            match old {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        !unavailable
    };
    if !sandbox_ok {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return;
    }

    let started = Instant::now();
    let _player = home.start();
    let mut w = home.window();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(12), "hung plugin delayed Welcome by {elapsed:?} (limit 15 s)");
    six_playing(&mut w);
}

/// Serves one WAV file over loopback HTTP, supporting byte ranges.
fn serve_wav(file: &Path) -> String {
    use std::io::{BufRead, BufReader, Write};
    let body = std::fs::read(file).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/song.wav", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_nonblocking(false);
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

/// Regression test for #299: with a used profile that already holds a library and an approved
/// streaming plugin, the very first song asked of `chiltuipa player` right after start must be
/// sent to the plugin and play rather than being rejected or skipped as unavailable.
#[test]
fn first_service_song_after_player_start_plays_on_a_used_profile() {
    use chilpa_chiltuipa_remote::state::Mode;
    use std::os::unix::fs::PermissionsExt;

    const ID: &str = "com.test.firstsong";
    let home = home();
    let wav = home.dir.join("song.wav");
    common::playable_wav(&wav, &[]);
    let url = serve_wav(&wav);
    let plugin_dir = home.dir.join("data/chilpa/plugins").join(ID);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("manifest.json"),
        format!(r#"{{"id":"{ID}","name":"First song fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}}]}}"#),
    ).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"First song fixture"}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"wav"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    let bin = plugin_dir.join("plugin");
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Approve the plugin inside this profile before starting the player process, matching a used profile.
    // Guarded with `common::turn()` and restoring XDG_* afterwards so other tests are unaffected.
    let sandbox_ok = {
        let _turn = common::turn();
        let vars = [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")];
        let saved = vars.map(|(k, _)| (k, std::env::var_os(k)));
        for (k, sub) in vars {
            std::env::set_var(k, home.dir.join(sub));
        }
        let mut api = chiltuipa::services::new_facade();
        api.load_plugins();
        api.approve_plugin(ID);
        let unavailable = api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable");
        drop(api);
        chilpa_api::settle_preferences(Duration::from_secs(5));
        for (k, old) in saved {
            match old {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        !unavailable
    };
    if !sandbox_ok {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return;
    }

    let _player = home.start();
    let mut w = home.window();
    let card = FoundCard {
        source: ID.into(),
        id: "track:one".into(),
        title: "First Service Song".into(),
        detail: "Fixture Band".into(),
        art: String::new(),
        duration_ms: 1000,
        collection: false,
        entity: "track".into(),
        item: String::new(),
    };
    write_frame(&mut w.stream, &Message::Command { req: 1, cmd: Cmd::Found { act: "play".into(), rows: vec![card] } }).unwrap();

    w.stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut played = false;
    while Instant::now() < deadline {
        match read_frame(&mut w.stream) {
            Ok(Some(Message::Done { req: 1, result: CmdResult::Err { code, args } })) => {
                panic!("first service song was rejected by player: {code:?} {args:?}");
            }
            Ok(Some(msg)) => {
                w.apply(&msg);
                let m = w.mirror.model().unwrap();
                assert!(!m.sound.trouble.contains("unavailable track"), "first service song was skipped: {}", m.sound.trouble);
                if m.transport.mode == Mode::Playing {
                    played = true;
                    break;
                }
            }
            Ok(None) => panic!("player closed connection unexpectedly"),
            Err(Error::Io(std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)) => {}
            Err(e) => panic!("read error: {e}"),
        }
    }
    assert!(played, "first service song never started playing within deadline");
}
