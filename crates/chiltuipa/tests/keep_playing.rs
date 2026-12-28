//! The start and the stop of the player from a window (`player/start.rs`), with real processes:
//! folders of their own, the file output (no sound), no session bus. Players a test started are
//! ended through their socket and, failing that, by the PID the kernel names for it.
#![cfg(target_os = "linux")]


mod common;

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::overlay::lock_at;
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{peer_pid, start, stop, Limits, Outcome, Stopped};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Home(PathBuf);

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("ckp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

    fn start(&self, limits: Limits) -> Outcome {
        let env = self.env();
        let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
        start(&self.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", limits)
    }

    /// The binary with this home, for `player --stop`.
    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        c.args(args).env_clear().envs(std::env::vars().filter(|(k, _)| k == "PATH" || k == "LD_LIBRARY_PATH")).stdin(Stdio::null());
        for (k, v) in self.env() {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // The player this home started: asked through its socket, then by the PID of that socket.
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
fn nothing_playing_is_said_and_is_no_error() {
    let h = home();
    assert_eq!(h.run(&["player", "--stop"]), (0, "Nothing is playing in the background.".to_string()));
}

#[test]
fn two_starts_at_the_same_moment_are_one_player() {
    let h = home();
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| h.start(Limits::DEFAULT));
        let b = s.spawn(|| h.start(Limits::DEFAULT));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!(matches!((&a, &b), (Outcome::Player(_), Outcome::Player(_))), "both windows have a player");
    let pid = peer_pid(&h.paths()).expect("one socket, one process");
    assert!(pid > 0);
    let (code, text) = h.run(&["player", "--stop"]);
    assert_eq!((code, text.as_str()), (0, "The music has stopped."));
    assert_eq!(h.run(&["player", "--stop"]).0, 0, "and then there is nothing");
}

#[test]
fn a_profile_held_by_a_window_of_one_process_is_held_after_six_seconds() {
    let h = home();
    let root = h.0.join("data/chiltuipa/profile");
    let _held = lock_at(&root).unwrap();
    let began = std::time::Instant::now();
    let outcome = h.start(Limits { total: Duration::from_secs(15), held: Duration::from_secs(1), ..Limits::DEFAULT });
    assert!(matches!(outcome, Outcome::Held));
    assert!(began.elapsed() < Duration::from_secs(10), "it did not wait for the whole total");
}

#[test]
fn a_player_that_was_killed_is_started_again() {
    let h = home();
    assert!(matches!(h.start(Limits::DEFAULT), Outcome::Player(_)));
    let pid = peer_pid(&h.paths()).unwrap();
    // SAFETY: the PID of the player this test started.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    let gone = chiltuipa::player::start::wait_gone(&h.paths(), Duration::from_secs(5));
    assert!(gone, "the killed player no longer answers");
    assert!(matches!(h.start(Limits::DEFAULT), Outcome::Player(_)), "a new one starts, the lock having gone with the old");
}

impl Home {
    /// The same, with the environment of the player changed (the version pair works with CHILPA_DEV=1, which the home sets).
    fn start_with(&self, extra: &[(&'static str, &'static str)], limits: Limits) -> Outcome {
        let mut env = self.env();
        env.extend(extra.iter().map(|(k, v)| (*k, PathBuf::from(v))));
        let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
        start(&self.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", limits)
    }
}

#[test]
fn a_player_of_another_build_and_the_same_major_is_joined_and_says_its_build() {
    let h = home();
    let Outcome::Player(old) = h.start_with(&[("CHILTUIPA_TEST_BUILD", "0.0.1-old")], Limits::DEFAULT) else { panic!("no player") };
    assert_eq!(old.build(), "0.0.1-old");
    // A window of this build joins it all the same.
    let Outcome::Player(again) = h.start(Limits::DEFAULT) else { panic!("not joined") };
    assert_eq!(again.build(), "0.0.1-old");
}

#[test]
fn a_player_of_another_major_refuses_says_which_and_no_leaves_it_alone() {
    let h = home();
    assert!(matches!(h.start_with(&[("CHILTUIPA_TEST_PROTOCOL", "2.0"), ("CHILTUIPA_TEST_BUILD", "9.0.0")], Limits::DEFAULT), Outcome::Player(_) | Outcome::Refused(_)), "the first start has a player or is turned away by its own");
    let Outcome::Refused(refusal) = h.start(Limits::DEFAULT) else { panic!("not refused") };
    assert_eq!((refusal.protocol.major, refusal.protocol.minor, refusal.build.as_str()), (2, 0, "9.0.0"));
    let words = chiltuipa::player::start::refusal_words(&refusal, &chiltuipa::player::identity());
    assert!(words.contains("9.0.0") && words.contains("2.0") && words.ends_with("[y/N] "), "{words}");
    // "no": nothing was done, the player is still there.
    assert!(!chiltuipa::player::start::confirm(&mut "n\n".as_bytes()));
    assert!(chiltuipa::player::start::player_runs(&h.paths()), "the music is left alone");
}

#[test]
fn yes_ends_the_player_of_another_major_and_starts_this_ones_own() {
    let h = home();
    let _ = h.start_with(&[("CHILTUIPA_TEST_PROTOCOL", "2.0"), ("CHILTUIPA_TEST_BUILD", "9.0.0")], Limits::DEFAULT);
    let env = h.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(new) = chiltuipa::player::start::replace(&h.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else { panic!("no new player") };
    assert_eq!(new.build(), chiltuipa::player::identity().0);
}
