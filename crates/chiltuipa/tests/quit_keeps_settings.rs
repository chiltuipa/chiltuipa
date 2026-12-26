//! A setting changed just before the program ends is still there at the next start (#208).
//!
//! Chilpa 0.1.6 keeps a setting at once in memory and writes the file from a thread of its own. The program
//! ends the moment the window is left, so without waiting for that thread the last change is often lost:
//! a volume set and `:q` typed at once came back as 100 % in three starts out of four. Real program, real
//! terminal (tmux), a new empty profile for each round, the end by every way there is.
#![cfg(unix)]


use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

/// Rounds for each way out.
const ROUNDS: u32 = 2;

/// A slow disk, made to order: while the file `SLOW_FSYNC_FLAG` names exists, every fsync takes 250 ms. Chilpa
/// writes a setting as a temporary file, fsync and rename, so the file is on its way for that long and the
/// result no longer depends on how fast the machine is.
const SLOW_DISK: &str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
static void slow(void) { const char *f = getenv("SLOW_FSYNC_FLAG"); struct stat s; if (f && stat(f, &s) == 0) usleep(250000); }
int fsync(int fd) { static int (*real)(int); if (!real) real = dlsym(RTLD_NEXT, "fsync"); slow(); return real(fd); }
int fdatasync(int fd) { static int (*real)(int); if (!real) real = dlsym(RTLD_NEXT, "fdatasync"); slow(); return real(fd); }
"#;

struct Pane { socket: PathBuf, root: PathBuf }

impl Pane {
    fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").arg("-S").arg(&self.socket).args(args).output().expect("tmux is needed for this test")
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned()
    }

    fn wait(&self, word: &str) -> String {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = self.screen();
            if screen.contains(word) {
                return screen;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Starts the program on the profile of this round. The pane runs it by `exec`, so the pane's process is the program.
    fn start(&self) -> libc::pid_t {
        let root = self.root.display();
        let command = format!(
            "exec env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 LD_PRELOAD={root}/slow.so SLOW_FSYNC_FLAG={root}/slow XDG_CONFIG_HOME={root}/config XDG_DATA_HOME={root}/data XDG_CACHE_HOME={root}/cache TMPDIR={root} {} --output file:capture --log {root}/log",
            env!("CARGO_BIN_EXE_chiltuipa")
        );
        let started = self.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "100", "-y", "30", &command]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
        let pid = String::from_utf8_lossy(&self.tmux(&["display", "-p", "-t", "chilpa", "#{pane_pid}"]).stdout).trim().parse().expect("the pane's process");
        self.wait("volume");
        pid
    }

    fn type_text(&self, text: &str) {
        assert!(self.tmux(&["send-keys", "-t", "chilpa", "-l", text]).status.success());
    }

    /// Waits until the program is gone; false when it is still there after a while.
    fn gone(pid: libc::pid_t) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        // SAFETY: signal 0 only asks whether the process is there.
        while unsafe { libc::kill(pid, 0) } == 0 {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug)]
enum Way {
    /// `:vol 20` and `:q`, both typed at once.
    Quit,
    /// `:vol 20` and Ctrl+Q.
    CtrlQ,
    /// The terminal is closed.
    Hangup,
    /// Stopped from outside.
    Terminate,
}

/// What the screen of the next start says about the volume, after the change and the end by `way`.
fn volume_after(way: Way, round: u32, base: &Path) -> String {
    let root = base.join(format!("{way:?}-{round}"));
    for folder in ["config", "data", "cache"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let source = root.join("slow.c");
    std::fs::write(&source, SLOW_DISK).unwrap();
    let built = Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(root.join("slow.so")).arg(&source).arg("-ldl").status().expect("a C compiler is needed for this test");
    assert!(built.success());
    let pane = Pane { socket: base.join(format!("tmux-{way:?}-{round}")), root };
    let pid = pane.start();
    // The disk is slow from here on: the settings below are on their way to it when the program ends.
    std::fs::write(pane.root.join("slow"), "").unwrap();
    match way {
        // Typed at once, as a fast typist does, with nothing awaited between the change and the end.
        Way::Quit => pane.type_text(":vol 20\r:infinite on\r:q\r"),
        Way::CtrlQ => pane.type_text(":vol 20\r:infinite on\r\x11"),
        Way::Hangup | Way::Terminate => {
            pane.type_text(":vol 20\r:infinite on\r");
            pane.wait("Infinite play is on");
            pane.wait("volume 20%");
            let signal = if matches!(way, Way::Hangup) { libc::SIGHUP } else { libc::SIGTERM };
            // SAFETY: the process was started for this round and is the one signalled.
            assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        }
    }
    assert!(Pane::gone(pid), "{way:?}: the program did not end");
    pane.tmux(&["kill-server"]);
    std::fs::remove_file(pane.root.join("slow")).unwrap();
    let again = pane.start();
    let screen = pane.screen();
    let file = std::fs::read_to_string(pane.root.join("data/chiltuipa/profile/config/chilpa/settings.conf")).unwrap_or_default();
    // SAFETY: the process of the second start, ended the way a stop from outside does.
    unsafe { libc::kill(again, libc::SIGTERM) };
    Pane::gone(again);
    if !file.contains("queue.infinite = true") {
        let log = std::fs::read_to_string(pane.root.join("log")).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(4).collect();
        return format!("infinite play lost (volume line: {}); log end {tail:?}; file {file:?}", screen.contains("volume 20%"));
    }
    screen.split("volume ").nth(1).map(|rest| format!("volume {}", rest.split_whitespace().next().unwrap_or(""))).unwrap_or_default()
}

/// A new folder only this user can enter, with a name nobody can guess: the compiled `slow.so` is loaded with `LD_PRELOAD`,
/// so another user must not be able to create the folder first or put a link in its place. `create` fails if the name exists.
fn private_dir(way: Way) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    for _ in 0..100 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("chiltuipa-quit-{}-{nanos:x}-{count}-{way:?}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create {}: {error}", path.display()),
        }
    }
    panic!("no free folder name for the test")
}

fn kept_in_every_round(way: Way) {
    let base = private_dir(way);
    let _cleanup = Cleanup(base.clone());
    let seen: Vec<String> = (1..=ROUNDS).map(|round| volume_after(way, round, &base)).collect();
    assert!(seen.iter().all(|shown| shown == "volume 20%"), "{way:?}: what the next start showed in each of {ROUNDS} rounds, after a volume and infinite play were set just before the end: {seen:?}");
}

#[test]
fn a_volume_set_and_quit_at_once_is_kept() {
    kept_in_every_round(Way::Quit);
}

#[test]
fn a_volume_set_and_ctrl_q_at_once_is_kept() {
    kept_in_every_round(Way::CtrlQ);
}

#[test]
fn a_volume_set_and_a_closed_terminal_is_kept() {
    kept_in_every_round(Way::Hangup);
}

#[test]
fn a_volume_set_and_a_stop_from_outside_is_kept() {
    kept_in_every_round(Way::Terminate);
}
