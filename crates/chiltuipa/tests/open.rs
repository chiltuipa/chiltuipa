//! Files, folders and links given to the program: a wrong word is refused on the plain screen,
//! a folder opens as media that is never written to, and `:open` does the same from the window.

mod common;

use crossterm::event::{KeyCode, KeyEvent};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_chiltuipa");

fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        if entry.file_type().unwrap().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push((entry.path(), std::fs::read(entry.path()).unwrap()));
        }
    }
    found.sort();
    found
}

struct Session {
    root: PathBuf,
    socket: PathBuf,
}

impl Session {
    fn new(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!("chiltuipa-open-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        common::library(&root.join("music"));
        Session { socket: root.join("tmux"), root }
    }

    fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").arg("-S").arg(&self.socket).args(args).output().expect("tmux is needed for this test")
    }

    fn start(&self, words: &str) {
        let command = format!(
            "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} {2} --output file:capture --log {0}/log; echo left with $?; sleep 60",
            self.root.display(), BIN, words
        );
        let started = self.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    }

    fn keys(&self, keys: &[&str]) {
        for key in keys {
            assert!(self.tmux(&["send-keys", "-t", "chilpa", key]).status.success());
            if *key == "Escape" {
                // A key right behind Escape is the Alt chord to every terminal program.
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }

    /// The whole line of the screen that holds `word`, without the blanks at its ends.
    fn row(&self, word: &str) -> String {
        let screen = self.wait(word);
        screen.lines().find(|l| l.contains(word)).unwrap().trim().to_string()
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

impl Drop for Session {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_wrong_word_is_refused_before_the_terminal_changes() {
    for (words, said) in [
        (vec!["/nowhere/at/all"], "That file or folder is not there: /nowhere/at/all\n"),
        (vec!["/"], "Not opened: that folder is not a place for music: /\n"),
        (vec!["http://example.org/a"], "Paste a valid HTTPS music link\n"),
        (vec!["https://user:pw@example.org/"], "Chilpa cannot read this link\n"),
        (vec!["https://user:pw@example.org/", "x"], "That file or folder is not there: (a link) x\n"),
        (vec!["x", "https://user:pw@example.org/"], "That file or folder is not there: x (a link)\n"),
        (vec!["\"https://user:pw@example.org/\""], "Chilpa cannot read this link\n"),
    ] {
        let out = Command::new(BIN).args(&words).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{words:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), said, "{words:?}");
    }
}

#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn a_folder_given_on_the_command_line_opens_and_is_not_changed() {
    let session = Session::new("folder");
    let before = files(&session.root.join("music"));
    session.start(&format!("'{}/music/Anna Bell/Morning Field'", session.root.display()));
    let screen = session.wait("Dew");
    assert!(screen.contains("Gate") && screen.contains("Lark"), "{screen}");
    session.keys(&["Enter"]);
    session.keys(&["C-q"]);
    session.wait("left with 0");
    assert_eq!(files(&session.root.join("music")), before, "the music was changed");
}

#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn the_open_command_opens_a_folder_and_says_what_is_wrong() {
    let session = Session::new("command");
    session.start("");
    session.wait("Albums");
    session.keys(&[":", "open /nowhere/at/all", "Enter"]);
    session.wait("not there");
    session.keys(&["Escape", ":", &format!("open {}/music/夜の庭園/Stones", session.root.display()), "Enter"]);
    let screen = session.wait("Lantern");
    assert!(screen.contains("Moss") && screen.contains("Rain"), "{screen}");
    session.keys(&["C-q"]);
    session.wait("left with 0");
}

#[test]
fn the_help_lists_the_argument_and_a_bad_option_is_escaped() {
    let out = Command::new(BIN).arg("--help").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("FILE-OR-FOLDER...  play files or folders"));
    let out = Command::new(BIN).arg("--bad\u{1b}[2J\u{202e}").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("unknown option --bad\\u{1b}[2J"), "{err}");
    assert!(!err.contains('\u{202e}') && !err.contains('\u{1b}'), "{err}");
}

#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn a_file_that_is_no_music_and_an_empty_folder_say_so() {
    let session = Session::new("nomusic");
    std::fs::write(session.root.join("notes.txt"), b"words").unwrap();
    std::fs::create_dir_all(session.root.join("empty")).unwrap();
    let before = files(&session.root.join("music"));
    session.start("");
    session.wait("Albums");
    session.keys(&[":", &format!("open {}/notes.txt", session.root.display()), "Enter"]);
    assert_eq!(session.row("No playable tracks found."), "volume 100%  No playable tracks found.");
    session.keys(&[":", &format!("open {}/empty", session.root.display()), "Enter"]);
    session.wait("No playable tracks found.");
    session.keys(&[":", "open", "Enter"]);
    session.wait("open needs a file, a folder or a link, for example :open ~/Music/Album");
    session.keys(&["Escape", ":", "open /dev/null", "Enter"]);
    session.wait("That file or folder is not there");
    session.keys(&["Escape", ":", &format!("open {}/music/Anna Bell/Morning Field/1 Dew.wav", session.root.display()), "Enter"]);
    session.wait("Opened Dew, one track");
    session.keys(&["Escape", ":", "open /", "Enter"]);
    session.wait("Not opened: that folder is not a place for music");
    session.keys(&["C-q"]);
    session.wait("left with 0");
    assert_eq!(files(&session.root.join("music")), before, "a file was changed");
}

#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn a_relative_path_and_add_together_with_a_file_open_and_the_notice_is_exact() {
    let session = Session::new("relative");
    let before = files(&session.root.join("music"));
    let command = format!(
        "cd {0}/music/'Anna Bell' && env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/music 'Morning Field/1 Dew.wav' --output file:capture --log {0}/log; echo left with $?; sleep 60",
        session.root.display(), BIN
    );
    let started = session.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success());
    assert_eq!(session.row("Opened Dew, one track"), "volume 100%  Opened Dew, one track");
    session.keys(&["C-q"]);
    session.wait("left with 0");
    assert_eq!(files(&session.root.join("music")), before, "the music was changed");
}


/// A second request before the first reader has answered is refused with a sentence, and the
/// first still opens.
#[test]
fn a_second_request_while_one_is_being_read_is_refused() {
    let _turn = common::turn();
    let root = std::env::temp_dir().join(format!("chiltuipa-open-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    common::library(&root);
    let folder = root.join("Anna Bell").join("Morning Field");
    let mut app = common::app(false, false);
    app.open_paths(std::slice::from_ref(&folder));
    app.open_paths(&[folder]);
    assert_eq!(app.notice, "Not opened: still reading the last one");
    common::wait(&mut app, "the first request opens", |app| app.notice == "Opened Morning Field, 3 tracks");
    let _ = std::fs::remove_dir_all(&root);
}

/// What was opened from outside is not in the library, so it takes no stars and goes into no playlist, and
/// each says why. A page that lies over the opened tracks is closed when others are opened.
#[test]
fn opened_tracks_are_not_rated_or_listed_and_what_is_opened_is_seen() {
    let _turn = common::turn();
    let root = std::env::temp_dir().join(format!("chiltuipa-open-marks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    common::library(&root);
    let mut app = common::app(false, false);
    // What the start said (a volume that was put right) is not lost under the answer.
    app.notice = "Player volume at 30%".into();
    app.open_given(&chilpa_chiltuipa_open::Target::Paths(vec![root.join("Anna Bell").join("Morning Field")]));
    common::wait(&mut app, "the folder opens", |app| app.notice == "Player volume at 30%. Opened Morning Field, 3 tracks");
    for key in "*4".chars() {
        app.key(KeyEvent::from(KeyCode::Char(key)));
    }
    assert_eq!(app.notice, "Only tracks in the library can be rated");
    app.key(KeyEvent::from(KeyCode::Char('P')));
    assert!(app.picker.is_none());
    assert_eq!(app.notice, "Only tracks in the library can be added to a playlist");
    app.open_settings();
    assert!(app.page_over());
    app.open_paths(&[root.join("Anna Bell").join("Morning Field").join("1 Dew.wav")]);
    common::wait(&mut app, "the file opens", |app| app.notice == "Opened Dew, one track");
    assert!(!app.page_over(), "the settings page hides what was opened");
    let _ = std::fs::remove_dir_all(&root);
}
