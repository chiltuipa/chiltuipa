//! A window whose library version is not the player's never opens or upgrades Chilpa's library beside a running player
//! (the player says its library version in `Welcome`). Real processes: a player, and the program in a tmux pane. The
//! override of the version works only with CHILPA_DEV=1 (`CHILTUIPA_TEST_LIBRARY`).
#![cfg(target_os = "linux")]


mod common;

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{peer_pid, player_runs, start, stop, Limits, Outcome, Stopped};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Home(PathBuf);

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("clb-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

    fn env(&self, extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, PathBuf)> {
        let mut env = vec![
            ("HOME", self.0.clone()), ("XDG_CONFIG_HOME", self.0.join("config")), ("XDG_DATA_HOME", self.0.join("data")),
            ("XDG_CACHE_HOME", self.0.join("cache")), ("XDG_STATE_HOME", self.0.join("state")), ("XDG_RUNTIME_DIR", self.0.join("runtime")),
            ("CHILPA_DEV", PathBuf::from("1")), ("CHILPA_CAPTURE_REALTIME", PathBuf::from("1")), ("DBUS_SESSION_BUS_ADDRESS", PathBuf::from("unix:path=/dev/null")),
        ];
        env.extend(extra.iter().map(|(k, v)| (*k, PathBuf::from(v))));
        env
    }

    /// Connects to the player of this home, or starts one that says what `extra` makes it say.
    fn start(&self, extra: &[(&'static str, &'static str)], limits: Limits) -> Outcome {
        let env = self.env(extra);
        let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
        start(&self.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", limits)
    }

    /// The bytes of the library file, as a checksum.
    fn library(&self) -> Vec<u8> {
        Sha256::digest(std::fs::read(self.0.join("data/chilpa/library.db")).unwrap()).to_vec()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let paths = self.paths();
        if stop(&paths, "test", Duration::from_secs(5)) == Stopped::Still {
            if let Ok(pid) = peer_pid(&paths) {
                // SAFETY: the PID the kernel names for this test's own socket.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        let _ = Command::new("tmux").arg("-S").arg(self.0.join("tmux")).arg("kill-server").output();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn with(library: u32) -> Limits {
    Limits { library: Some(library), ..Limits::DEFAULT }
}

static OPENED: AtomicBool = AtomicBool::new(false);

fn opened() -> Result<(), String> {
    OPENED.store(true, Ordering::SeqCst);
    Ok(())
}

#[test]
fn a_player_of_another_library_version_is_left_alone_and_nothing_of_the_window_is_opened() {
    let h = home();
    let ours = chiltuipa::overlay::SCHEMA_WE_NEED;
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let before = h.library();
    OPENED.store(false, Ordering::SeqCst);
    let Outcome::Library(other) = h.start(&[], Limits { before_threads: opened, ..with(ours - 12) }) else { panic!("not left alone") };
    assert_eq!(other.player, Some(ours), "the player said its version");
    assert!(!OPENED.load(Ordering::SeqCst), "the window's own profile was made beside the player");
    assert_eq!(h.library(), before);
    assert!(player_runs(&h.paths()), "the music is left alone");
    let words = chiltuipa::player::start::library_words(&other, ours - 12);
    assert!(words.contains(&ours.to_string()) && words.contains(&(ours - 12).to_string()) && words.ends_with("[y/N] "), "{words}");
    // The same version is joined, and the window's profile is made then.
    let Outcome::Player(_) = h.start(&[], Limits { before_threads: opened, ..with(ours) }) else { panic!("not joined") };
    assert!(OPENED.load(Ordering::SeqCst));
}

#[test]
fn a_player_that_does_not_say_its_library_version_is_left_alone_too() {
    let h = home();
    let Outcome::Player(_) = h.start(&[("CHILTUIPA_TEST_LIBRARY", "none")], Limits::DEFAULT) else { panic!("no player") };
    let Outcome::Library(other) = h.start(&[], with(chiltuipa::overlay::SCHEMA_WE_NEED)) else { panic!("not left alone") };
    assert_eq!(other.player, None);
    assert!(chiltuipa::player::start::library_words(&other, 72).contains("does not say"));
    assert!(player_runs(&h.paths()));
}

#[test]
fn yes_ends_that_player_and_starts_one_of_this_window() {
    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let env = h.env(&[("CHILTUIPA_TEST_LIBRARY", "60")]);
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(_) = chiltuipa::player::start::replace(&h.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", with(60)) else { panic!("no new player") };
}

/// The program in a pane of tmux, in this home.
struct Pane<'a>(&'a Home, &'static str);

impl Pane<'_> {
    fn run<'a>(home: &'a Home, extra: &str, args: &str) -> Pane<'a> {
        Pane::named(home, "w", extra, args)
    }

    fn named<'a>(home: &'a Home, name: &'static str, extra: &str, args: &str) -> Pane<'a> {
        let h = &home.0;
        let command = format!(
            "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 {extra} HOME={0} XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache XDG_STATE_HOME={0}/state XDG_RUNTIME_DIR={0}/runtime TMPDIR={0} {1} --log {0}/log {args}; echo left with $?; sleep 60",
            h.display(), env!("CARGO_BIN_EXE_chiltuipa")
        );
        let pane = Pane(home, name);
        let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", name, "-x", "100", "-y", "30", &command]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
        pane
    }

    fn tmux(&self, args: &[&str]) -> std::process::Output {
        Command::new("tmux").arg("-S").arg(self.0 .0.join("tmux")).args(args).output().expect("tmux is needed for this test")
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", self.1]).stdout).into_owned()
    }

    fn wait(&self, word: &str) -> String {
        let until = Instant::now() + Duration::from_secs(40);
        while !self.screen().contains(word) {
            assert!(Instant::now() < until, "never: {word}\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(100));
        }
        self.screen()
    }

    fn type_line(&self, line: &str) {
        assert!(self.tmux(&["send-keys", "-t", self.1, "-l", line]).status.success());
        assert!(self.tmux(&["send-keys", "-t", self.1, "Enter"]).status.success());
    }
}

#[test]
fn the_window_asks_and_no_leaves_music_and_library_untouched() {
    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let before = h.library();
    let pane = Pane::run(&h, "CHILTUIPA_TEST_LIBRARY=60", "");
    let screen = pane.wait("[y/N]");
    assert!(screen.contains("60") && screen.contains("library"), "{screen}");
    pane.type_line("n");
    let screen = pane.wait("left with 1");
    assert!(screen.contains("The music was left alone"), "{screen}");
    assert_eq!(h.library(), before, "the library is byte for byte as it was");
    assert!(player_runs(&h.paths()), "the player runs on");
}

#[test]
fn upgrade_library_beside_a_player_asks_to_end_it_first_and_no_changes_nothing() {
    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let before = h.library();
    let pane = Pane::run(&h, "", "--upgrade-library");
    let screen = pane.wait("[y/N]");
    assert!(screen.contains("has the library open"), "{screen}");
    pane.type_line("n");
    let screen = pane.wait("left with 1");
    assert!(screen.contains("The music was left alone"), "{screen}");
    assert_eq!(h.library(), before);
    assert!(player_runs(&h.paths()), "the player runs on");
}

#[test]
fn upgrade_library_with_yes_ends_the_player_first() {
    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let pane = Pane::run(&h, "", "--upgrade-library");
    pane.wait("[y/N]");
    pane.type_line("y");
    let until = Instant::now() + Duration::from_secs(20);
    while player_runs(&h.paths()) {
        assert!(Instant::now() < until, "the player was not ended\n{}", pane.screen());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The paths of the files under `dir` that say `word`.
fn files_saying(dir: &Path, word: &str, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            files_saying(&path, word, found);
        } else if std::fs::read(&path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(word)) {
            found.push(path);
        }
    }
}

/// A setting of the window itself, then `:q` at once: Chilpa writes settings from a thread of its own, and the
/// window waits for it before it leaves (it forgets the facade and exits).
#[test]
fn a_setting_of_a_window_of_the_player_and_at_once_q_is_not_lost() {
    for round in 0..4 {
        let h = home();
        let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
        let slow = common::SlowDisk::new(&h.0.join("slow-disk"));
        let pane = Pane::run(&h, &format!("LD_PRELOAD={} SLOW_FSYNC_FLAG={}", slow.so.display(), slow.flag.display()), "");
        pane.wait("Connected to the player");
        slow.on();
        pane.type_line(":set appearance.density rich");
        pane.type_line(":q");
        pane.wait("left with 0");
        let mut found = Vec::new();
        slow.off();
        files_saying(&h.0.join("data/chiltuipa/profile"), "appearance.density", &mut found);
        assert!(!found.is_empty(), "round {round}: the setting of the window is nowhere on the disk\n{}", pane.screen());
    }
}

/// `:q` in one window of a player leaves the player and another window running; `:qa` ends the music and the player
/// within 2 seconds, and says so in the other window of it; `:detach` closes the window and leaves the player;
/// `--keep-playing` leaves an idle player on with `:q`.
#[test]
fn q_in_a_window_of_the_player_ends_the_player_and_detach_does_not() {
    let gone_in_2s = |h: &Home| {
        let until = Instant::now() + Duration::from_secs(2);
        while player_runs(&h.paths()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        !player_runs(&h.paths())
    };
    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let first = Pane::run(&h, "", "");
    first.wait("Connected to the player");
    let second = Pane::named(&h, "w2", "", "");
    second.wait("Connected to the player");
    second.type_line(":q");
    second.wait("left with 0");
    std::thread::sleep(Duration::from_millis(500));
    assert!(player_runs(&h.paths()), ":q in a second window ended the player");
    first.type_line(":qa");
    first.wait("left with 0");
    assert!(gone_in_2s(&h), "the player runs after :qa\n{}", first.screen());
    let third = Pane::named(&h, "w3", "", "");
    third.wait("Morning Field");
    third.type_line(":qa");
    third.wait("left with 0");

    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let first = Pane::run(&h, "", "");
    first.wait("Connected to the player");
    let second = Pane::named(&h, "w2", "", "");
    second.wait("Connected to the player");
    first.type_line(":qa");
    first.wait("left with 0");
    assert!(gone_in_2s(&h), "the player runs after :qa\n{}", first.screen());
    second.wait("The player has stopped");

    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    // Nothing plays here, so the window is started to keep playing: then the idle player stays with `:detach` as well
    // (a playing or paused one is in tools/tests/daily/headless.sh, H4 and H16).
    let pane = Pane::run(&h, "", "--keep-playing");
    pane.wait("Connected to the player");
    pane.type_line(":detach");
    pane.wait("left with 0");
    std::thread::sleep(Duration::from_secs(2));
    assert!(player_runs(&h.paths()), ":detach ended the player");

    let h = home();
    let Outcome::Player(_) = h.start(&[], Limits::DEFAULT) else { panic!("no player") };
    let pane = Pane::run(&h, "", "--keep-playing");
    pane.wait("Connected to the player");
    pane.type_line(":q");
    pane.wait("left with 0");
    std::thread::sleep(Duration::from_secs(2));
    assert!(player_runs(&h.paths()), "--keep-playing: :q ended the player");
}
