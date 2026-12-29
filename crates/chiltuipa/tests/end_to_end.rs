//! The program itself in a pseudo-terminal, which tmux is: keys go in as
//! bytes, the screen comes out as text, and what was played is compared with
//! the file.
#![cfg(unix)]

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
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Pane<'_> {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

/// A process that ended and waits to be collected has no command line.
#[cfg(target_os = "linux")]
fn running(pid: &str) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| !line.is_empty())
}

#[cfg(not(target_os = "linux"))]
fn running(pid: &str) -> bool {
    let state = Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap().stdout;
    !state.is_empty() && !state.starts_with(b"Z")
}

#[test]
fn it_ends_when_its_terminal_is_closed() {
    let root = std::env::temp_dir().join(format!("chiltuipa-close-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let socket = root.join("tmux");
    let pane = Pane { socket: &socket };
    let command = format!(
        "echo $$ > {0}/pid; exec env DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1} --output file:capture --log {0}/log",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "other", "sleep 100"]);
    pane.tmux(&["new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    pane.wait("Nothing playing");
    let pid = std::fs::read_to_string(root.join("pid")).unwrap().trim().to_string();
    pane.tmux(&["kill-session", "-t", "chilpa"]);
    let until = Instant::now() + Duration::from_secs(8);
    while running(&pid) {
        if Instant::now() >= until && cfg!(target_os = "macos") {
            // Where it hangs.
            println!("{}", String::from_utf8_lossy(&Command::new("sample").args([&pid, "1", "-mayDie"]).output().unwrap().stdout));
        }
        assert!(Instant::now() < until, "still running without a terminal");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(pane);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn from_an_empty_profile_to_the_right_samples() {
    let root = std::env::temp_dir().join(format!("chiltuipa-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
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
    pane.wait("▶ Dew");
    pane.wait("Unchanged samples");
    pane.wait("0:03");
    pane.keys(&["Space"]);
    pane.wait("‖ Dew");

    // Smaller, larger and back, with the picture in place.
    for (width, height) in [("40", "12"), ("120", "40"), ("80", "24")] {
        assert!(pane.tmux(&["resize-window", "-t", "chilpa", "-x", width, "-y", height]).status.success());
        // The old frame still has "Dew" and "‖ Dew"; wait until the player rule matches the new width.
        pane.wait(&"─".repeat(width.parse().unwrap()));
        pane.wait("‖ Dew");
    }
    // Ctrl+Shift+Right is the vi keymap's own key for seeking; Ctrl+Q quits.
    pane.keys(&["Space"]);
    pane.wait("▶ Dew");
    pane.keys(&["C-S-Right", "C-S-Right"]);
    pane.wait("0:1");
    pane.keys(&["?"]);
    pane.wait("Keyboard Shortcuts");
    pane.keys(&["Escape"]);
    std::thread::sleep(Duration::from_millis(300));
    pane.keys(&["C-q"]);
    let last = pane.wait("left with 0");
    assert!(!last.contains("Dew"), "the terminal was not put back:\n{last}");

    // The file output takes the samples as they are handed over: the start
    // of the track, bit for bit.
    let captured = std::fs::read(root.join("chilpa-capture.raw")).expect("the capture");
    let file = std::fs::read(root.join("music/Anna Bell/Morning Field/1 Dew.wav")).unwrap();
    let at = file.windows(4).position(|w| w == b"data").unwrap() + 8;
    let seconds = 2 * 44_100 * 4;
    assert!(captured.len() > seconds, "{} bytes", captured.len());
    assert!(captured[..seconds] == file[at..at + seconds], "the samples are not the file's");
    let log = std::fs::read_to_string(root.join("log")).unwrap();
    assert!(log.contains("first frame after"), "{log}");
    drop(pane);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_key_pressed_before_the_first_frame_is_not_lost() {
    let root = std::env::temp_dir().join(format!("chiltuipa-early-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    common::discover_off(&root);
    let socket = root.join("tmux");
    let pane = Pane { socket: &socket };
    // The shell waits before the program starts: the key is typed before there is a frame, as while a large library is
    // read, and the terminal keeps it until the program reads it (#149).
    let command = format!(
        "sleep 2; env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --output file:capture --log {0}/log; sleep 60",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    pane.keys(&["?"]);
    assert!(!root.join("log").exists(), "the program had started before the key");
    pane.wait("Keyboard Shortcuts");
    let log = std::fs::read_to_string(root.join("log")).unwrap();
    assert!(log.contains("first frame after"), "{log}");
    drop(pane);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_add_options_in_one_start_add_both_folders() {
    let root = std::env::temp_dir().join(format!("chiltuipa-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // The test library has two artists; each folder gets one of them.
    common::library(&root.join("first"));
    std::fs::create_dir_all(root.join("second")).unwrap();
    std::fs::rename(root.join("first/夜の庭園"), root.join("second/夜の庭園")).unwrap();
    let socket = root.join("tmux");
    let pane = Pane { socket: &socket };
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/first --add {0}/second --output file:capture --log {0}/log; sleep 60",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    pane.wait("Anna Bell");
    pane.wait("Stones");
    drop(pane);
    let _ = std::fs::remove_dir_all(&root);
}
