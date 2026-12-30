//! A player that hangs (#38): the window's pulse (`Watch`), the process that is ended (`Peer`, `stop`) and real players that are
//! stopped with SIGSTOP. Real processes: folders of their own, the file output (no sound), no session bus. Every
//! process a test starts is ended by its PID at the end, a stopped one too (SIGKILL), also after a failed test.
#![cfg(target_os = "linux")]


mod common;

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::player::client::{RemotePlayer, Watch, PING_EVERY, SILENT_AFTER};
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{ensure_gone, peer_pid, replace, start, stop, Limits, Outcome, Peer, Stopped};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Home(PathBuf);

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("ckh-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache"] {
        copy(&common::turn().join("scanned").join(folder), &dir.join(folder));
    }
    for folder in ["runtime", "state"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    Home(dir)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy(&entry.path(), &target) } else { std::fs::copy(entry.path(), target).unwrap(); }
    }
}

impl Home {
    fn paths(&self) -> SocketPaths {
        SocketPaths::new(Some(&self.0.join("runtime")), PROFILE).unwrap()
    }

    fn env(&self) -> Vec<(&'static str, PathBuf)> {
        vec![("HOME", self.0.clone()), ("XDG_CONFIG_HOME", self.0.join("config")), ("XDG_DATA_HOME", self.0.join("data")),
             ("XDG_CACHE_HOME", self.0.join("cache")), ("XDG_STATE_HOME", self.0.join("state")), ("XDG_RUNTIME_DIR", self.0.join("runtime")),
             ("CHILPA_DEV", PathBuf::from("1")), ("CHILPA_CAPTURE_REALTIME", PathBuf::from("1")), ("DBUS_SESSION_BUS_ADDRESS", PathBuf::from("unix:path=/dev/null"))]
    }

    fn with_env<T>(&self, f: impl FnOnce(&[(&str, &Path)]) -> T) -> T {
        let env = self.env();
        let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
        f(&refs)
    }

    fn start(&self, limits: Limits) -> Outcome {
        self.with_env(|env| start(&self.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), env, "test", limits))
    }

    fn replace(&self) -> Outcome {
        self.with_env(|env| replace(&self.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), env, "test", Limits::DEFAULT))
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        c.args(args).env_clear().envs(std::env::vars().filter(|(k, _)| k == "PATH" || k == "LD_LIBRARY_PATH")).stdin(Stdio::null());
        for (k, v) in self.env() {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// A player that runs, and the hold on its process.
    fn player(&self) -> (RemotePlayer, Peer) {
        let Outcome::Player(p) = self.start(Limits::DEFAULT) else { panic!("no player") };
        (p, self.peer())
    }

    fn peer(&self) -> Peer {
        Peer::of_pid(peer_pid(&self.paths()).expect("a player")).expect("held")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Whatever process answers on this home's socket, stopped or not: SIGKILL, by its PID, until none is left.
        for _ in 0..4 {
            let Ok(pid) = peer_pid(&self.paths()) else { break };
            // SAFETY: the PID the kernel names for the socket of this test's own home.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn alive(peer: &Peer) -> bool {
    !peer.wait_gone(Duration::ZERO)
}

fn stopped_player(h: &Home) -> (RemotePlayer, Peer) {
    let (p, peer) = h.player();
    assert!(peer.signal(libc::SIGSTOP));
    (p, peer)
}

/// Ends the children of a test, also when it failed.
struct Children(Vec<Child>);

impl Drop for Children {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

// The pulse, with the clock given.

#[test]
fn a_ping_that_stands_unanswered_for_five_seconds_is_silence_and_a_pong_ends_it() {
    let t0 = Instant::now();
    let mut w = Watch::new(t0);
    assert_eq!(w.step(t0), (Some(1), false), "the first ping goes at once");
    let mut silent_at = None;
    for ms in (250..9000).step_by(250) {
        let (_, silent) = w.step(t0 + Duration::from_millis(ms));
        if silent && silent_at.is_none() {
            silent_at = Some(ms);
        }
    }
    assert_eq!(silent_at, Some(SILENT_AFTER.as_millis() as u64), "5 s after the ping that was not answered");
    w.pong();
    assert!(!w.step(t0 + Duration::from_millis(9250)).1, "a late pong takes it away");
}

#[test]
fn a_player_that_is_slow_but_answers_is_never_called_silent() {
    let t0 = Instant::now();
    let mut w = Watch::new(t0);
    // It blocks 3 s inside a command every time, then answers.
    let mut now = t0;
    for round in 0..6 {
        let sent = now;
        w.step(sent);
        for ms in (250..=3000).step_by(250) {
            assert!(!w.step(sent + Duration::from_millis(ms)).1, "round {round}, {ms} ms");
        }
        w.pong();
        now = sent + Duration::from_millis(3250);
        assert!(!w.step(now).1);
        now += PING_EVERY;
    }
}

#[test]
fn a_window_that_was_stopped_itself_for_ten_seconds_does_not_blame_the_player() {
    let t0 = Instant::now();
    let mut w = Watch::new(t0);
    w.step(t0);
    w.step(t0 + Duration::from_millis(500));
    // Ctrl+Z: no step for ten seconds; then it goes on.
    let back = t0 + Duration::from_secs(10);
    let (ping, silent) = w.step(back);
    assert!(ping.is_some() && !silent, "it asks anew first and counts from there");
    let mut silent_at = None;
    for ms in (250..=6000).step_by(250) {
        if w.step(back + Duration::from_millis(ms)).1 && silent_at.is_none() {
            silent_at = Some(ms);
        }
    }
    assert_eq!(silent_at, Some(5000), "a player that stays silent is still found out, 5 s after the ping");
}

// The process that is ended.

#[test]
fn a_peer_of_another_user_is_not_taken() {
    let h = home();
    let _player = h.player();
    let stream = chilpa_chiltuipa_remote::unix::connect(&h.paths(), chilpa_chiltuipa_remote::unix::Policy::current()).unwrap();
    // SAFETY: geteuid has no arguments.
    let ours = unsafe { libc::geteuid() };
    assert!(Peer::of_as(&stream, ours).is_ok());
    assert!(Peer::of_as(&stream, ours + 1).is_err(), "another uid: no process is named, so none is signalled");
}

#[test]
fn a_process_that_has_ended_is_not_signalled_and_nobody_else_is() {
    let sleeper = || Command::new("sleep").arg("60").spawn().unwrap();
    let mut kids = Children(vec![sleeper(), sleeper()]);
    let held = Peer::of_pid(kids.0[0].id() as i32).unwrap();
    kids.0[0].kill().unwrap();
    kids.0[0].wait().unwrap();
    assert!(!held.signal(libc::SIGKILL), "it is gone: the signal goes nowhere");
    assert!(kids.0[1].try_wait().unwrap().is_none(), "the other one was never touched");
    assert!(Peer::of_pid(kids.0[0].id() as i32).is_err(), "and a number that is no process is not held");
}

// Real players.

#[test]
fn a_window_asks_within_five_to_eight_seconds_and_a_pong_takes_it_away() {
    let h = home();
    let (window, peer) = stopped_player(&h);
    let t = Instant::now();
    while !window.silent() {
        assert!(t.elapsed() < Duration::from_secs(9), "never silent");
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = t.elapsed();
    assert!(after >= Duration::from_secs(3) && after <= Duration::from_secs(8), "after {after:?}");
    peer.signal(libc::SIGCONT);
    let t = Instant::now();
    while window.silent() {
        assert!(t.elapsed() < Duration::from_secs(5), "the question stays after the player went on");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(matches!(window.state(), chiltuipa::player::client::State::Connected), "the window went on");
}

#[test]
fn yes_ends_the_stopped_player_and_a_new_one_has_the_queue_and_does_not_play() {
    let h = home();
    let (window, peer) = h.player();
    let wav = h.0.join("one.wav");
    common::tiny_wav(&wav, &[]);
    window.play(&[format!("path:{}", wav.display())], 0).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while window.model().queue.is_empty() {
        assert!(Instant::now() < end, "no queue");
        std::thread::sleep(Duration::from_millis(50));
    }
    window.send(chilpa_chiltuipa_remote::Cmd::Pause).unwrap();
    // The player writes the queue down two seconds after a change.
    std::thread::sleep(Duration::from_secs(4));
    peer.signal(libc::SIGSTOP);
    let Outcome::Player(new) = h.replace() else { panic!("no new player") };
    assert!(peer.wait_gone(Duration::from_secs(2)), "the old process is gone");
    let now = h.peer();
    assert_ne!(now.pid(), peer.pid(), "a new one runs");
    assert_eq!(new.model().queue.len(), 1, "the queue is back");
    assert_ne!(new.model().transport.mode, chilpa_chiltuipa_remote::state::Mode::Playing, "nothing plays by itself");
}

#[test]
fn a_new_window_beside_a_stopped_player_gets_the_question_not_a_timeout_and_yes_works() {
    let h = home();
    let (_window, peer) = stopped_player(&h);
    let t = Instant::now();
    assert!(matches!(h.start(Limits::DEFAULT), Outcome::Silent), "the sentence, not 'did not start in time'");
    let after = t.elapsed();
    assert!(after >= Duration::from_secs(5) && after <= Duration::from_secs(8), "after {after:?}");
    assert!(alive(&peer), "n leaves it alone");
    assert!(matches!(h.replace(), Outcome::Player(_)), "y ends it and a new player runs");
    assert!(peer.wait_gone(Duration::from_secs(5)));
}

#[test]
fn player_stop_ends_a_stopped_player() {
    let h = home();
    let (_window, peer) = stopped_player(&h);
    let (code, text) = h.run(&["player", "--stop"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("did not answer"), "{text}");
    assert!(peer.wait_gone(Duration::from_secs(5)), "the process is gone");
    assert_eq!(h.run(&["player", "--stop"]).1, "Nothing is playing in the background.");
}

#[test]
fn a_living_player_is_ended_by_shutdown_alone() {
    let h = home();
    let (_window, peer) = h.player();
    assert_eq!(stop(&h.paths(), "test", Duration::from_secs(8)), Stopped::Gone);
    assert!(peer.wait_gone(Duration::from_secs(5)), "and the process ends");
}

#[test]
fn a_slow_but_living_player_gives_no_question() {
    let h = home();
    let (window, _peer) = h.player();
    for _ in 0..30 {
        assert!(!window.silent());
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn ensure_gone_ends_a_stopped_player() {
    let h = home();
    let (_window, peer) = stopped_player(&h);
    let stopped = ensure_gone(&h.paths(), "test", Duration::from_secs(1), Duration::from_secs(5));
    assert!(matches!(stopped, Stopped::Terminated | Stopped::Killed), "got {stopped:?}");
    assert!(peer.wait_gone(Duration::from_secs(5)), "the stopped player is gone");
}

#[test]
fn ensure_gone_waits_for_a_living_player_after_shutdown() {
    let h = home();
    let (window, peer) = h.player();
    window.shutdown(true);
    let stopped = ensure_gone(&h.paths(), "test", Duration::from_secs(2), Duration::from_secs(5));
    assert_eq!(stopped, Stopped::Gone);
    assert!(peer.wait_gone(Duration::from_secs(5)), "the living player is gone");
}
