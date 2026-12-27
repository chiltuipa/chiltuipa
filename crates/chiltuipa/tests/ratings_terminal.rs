//! The star key and the number keys on a real terminal (tmux): a rating is set, shown in the
//! list, said in words and cleared, from an empty profile.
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
fn a_listener_rates_a_track_and_takes_the_rating_back() {
    rate_in(80);
}

/// The question must fit and come first at 40 columns.
#[test]
fn the_star_prompt_fits_in_forty_columns() {
    rate_in(40);
}

fn rate_in(columns: u32) {
    let root = std::env::temp_dir().join(format!("chiltuipa-stars-{}-{columns}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // Declared before the pane, so it is dropped after it: the folder goes also when an assertion fails.
    let _cleanup = Cleanup(root.clone());
    common::library(&root.join("music"));
    common::discover_off(&root);
    let socket = root.join("tmux");
    let pane = Pane { socket: &socket };
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/music --output file:capture --log {0}/log; echo left with $?; sleep 60",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", &columns.to_string(), "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    pane.wait("Anna Bell");
    pane.keys(&["Enter"]);
    pane.wait("1  Dew");
    pane.keys(&["*", "3"]);
    let rated = pane.wait("3 stars: Dew");
    assert!(rated.lines().any(|line| line.contains("1  Dew") && line.contains("3\u{2605}")), "{rated}");
    pane.keys(&["*", "3"]);
    let cleared = pane.wait("Unrated: Dew");
    assert!(!cleared.contains('\u{2605}'), "{cleared}");
    pane.keys(&["*"]);
    let asked = pane.wait("0 to 5 stars, Esc cancels");
    assert!(asked.lines().any(|line| line.trim() == "0 to 5 stars, Esc cancels"), "{asked}");
    pane.keys(&["Escape"]);
    let gone = pane.wait_gone("0 to 5 stars");
    assert!(gone.contains("1  Dew") && !gone.contains('\u{2605}'), "{gone}");
    pane.keys(&["*", "x"]);
    let other = pane.wait_gone("0 to 5 stars");
    assert!(!other.contains('\u{2605}'), "{other}");
    pane.keys(&["f"]);
    pane.wait("Favorite: Dew");
    pane.keys(&["C-q"]);
    pane.wait("left with 0");
    drop(pane);
}
