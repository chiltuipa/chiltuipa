//! The sleep timer and the A-B loop on a real terminal (tmux, sound to a file): both show in words
//! beside the transport, change only when their words change, and go away when cleared.

mod common;

use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

struct Pane<'a> {
    socket: &'a Path,
}

impl Pane<'_> {
    fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").arg("-S").arg(self.socket).args(args).output().expect("tmux is needed for this test")
    }

    fn keys(&self, keys: &[&str]) {
        let mut args = vec!["send-keys", "-t", "chilpa"];
        args.extend(keys);
        assert!(self.tmux(&args).status.success());
    }

    /// Waits until `word` is no longer on the screen.
    fn wait_gone(&self, word: &str) -> String {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned();
            if !screen.contains(word) {
                return screen;
            }
            assert!(Instant::now() < until, "{word:?} never went:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait(&self, word: &str) -> String {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned();
            if screen.contains(word) {
                return screen;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

struct Cleanup(std::path::PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Drop for Pane<'_> {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn a_listener_sets_a_sleep_timer_and_a_loop() {
    let root = std::env::temp_dir().join(format!("chiltuipa-timers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let _cleanup = Cleanup(root.clone());
    common::library(&root.join("music"));
    common::discover_off(&root);
    let socket = root.join("tmux");
    let pane = Pane { socket: &socket };
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/music --output file:capture --log {0}/log; echo left with $?; sleep 60",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    pane.wait("Anna Bell");
    pane.keys(&["Enter"]);
    pane.wait("1  Dew");
    pane.keys(&["Enter"]);
    pane.wait("\u{25b6}");
    pane.keys(&[":", "s", "l", "e", "e", "p", "Space", "3", "0", "Enter"]);
    let set = pane.wait("sleep 30 min left");
    assert!(set.contains("sleep 30 min left"), "{set}");
    pane.keys(&[":", "l", "o", "o", "p", "Space", "a", "Enter"]);
    pane.wait("loop from");
    pane.keys(&[":", "l", "o", "o", "p", "Space", "o", "f", "f", "Enter"]);
    pane.wait("Loop off");
    pane.keys(&[":", "s", "l", "e", "e", "p", "Space", "o", "f", "f", "Enter"]);
    pane.wait("Sleep timer off");
    let off = pane.wait_gone("min left");
    assert!(!off.contains("sleep 30"), "{off}");
    pane.keys(&["C-q"]);
    pane.wait("left with 0");
    drop(pane);
}
