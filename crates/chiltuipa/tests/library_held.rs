//! Starts beside a program that writes to the library, and after a plugin update (#469). Real program, real
//! terminal (tmux), and a real SQLite in another process that holds the library's write lock.
#![cfg(unix)]

mod common;

use chiltuipa::library_user::held;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// By when something has to be on the screen, by the program's own clock.
const FIRST_SCREEN_MS: u64 = 2000;

struct Run {
    root: common::TempDir,
}

impl Run {
    /// A profile with six songs in its library, made by the program itself.
    fn new(name: &str) -> Run {
        let root = common::TempDir::new(common::base_temp().join(format!("chiltuipa-held-{}-{name}", std::process::id())));
        common::library(&root.join("music"));
        common::discover_off(&root);
        let run = Run { root };
        run.start(&format!("--add {}/music", run.root.display()));
        run.wait("Anna Bell");
        run.quit();
        run
    }

    fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").arg("-S").arg(self.root.join("tmux")).args(args).output().expect("tmux is needed for this test")
    }

    fn start(&self, more: &str) {
        self.start_with("", &format!("{more} --output file:capture"));
    }

    fn start_with(&self, env: &str, options: &str) {
        let _ = std::fs::remove_file(self.root.join("log"));
        let command = format!(
            "exec env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {env} {1} {options} --log {0}/log",
            self.root.display(), env!("CARGO_BIN_EXE_chiltuipa")
        );
        let started = self.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "100", "-y", "30", &command]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }

    fn wait(&self, word: &str) -> String {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let screen = self.screen();
            if screen.contains(word) {
                return screen;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}\n--- log\n{}", self.log());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Ctrl+Q, and the program is gone soon after.
    fn quit(&self) {
        assert!(self.tmux(&["send-keys", "-t", "chilpa", "C-q"]).status.success());
        let until = Instant::now() + Duration::from_secs(10);
        while self.tmux(&["has-session", "-t", "chilpa"]).status.success() {
            assert!(Instant::now() < until, "still there after Ctrl+Q:\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn library(&self) -> PathBuf {
        self.root.join("data/chilpa/library.db")
    }

    fn wait_for(&self, what: &str, mut ok: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < until, "never: {what}\n{}\n--- log\n{}", self.screen(), self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The next start restores a queue whose first song comes from a plugin.
    fn restore_a_streamed_song(&self) {
        let _ = std::fs::remove_file(self.root.join("data/chilpa/listenlist.json"));
        let queue = r#"{"entries":[{"path":"remote:plugin/app.example.first/track/12","placement":"original","group":null}],"seconds":3.0}"#;
        std::fs::write(self.root.join("data/chilpa/queue.json"), queue).unwrap();
    }

    /// A music server that nothing answers for is stored in the library.
    fn store_a_server(&self) {
        let sql = "INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'aaaa1111aaaa1111', 'Home', 'server'); \
                   INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:9', 0);";
        assert!(Command::new("sqlite3").arg(self.library()).arg(sql).status().unwrap().success());
    }

    /// How many starts Chilpa counts as crashed.
    fn crashes(&self) -> String {
        std::fs::read_to_string(self.root.join("data/chilpa/startup_probe")).unwrap_or_default()
    }

    /// When the first screen of either kind was there, in ms after the start. The program writes that line after it
    /// has drawn the screen, so a test that has seen the screen can be here before the line.
    fn first_screen(&self) -> u64 {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let log = self.log();
            let after = |words: &str| log.lines().filter_map(|line| line.split_once(words)?.1.split_once(' ')?.0.parse().ok()).next();
            if let Some(ms) = [after("waiting screen after "), after("first frame after ")].into_iter().flatten().min() {
                return ms;
            }
            assert!(Instant::now() < until, "no screen:\n{log}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

/// Gives sqlite3 its statements and waits until they are done. Its own output may stay in a buffer; `.shell` does not.
fn tell(sqlite: &mut Child, statements: &str) {
    write!(sqlite.stdin.as_mut().unwrap(), ".bail on\n{statements}.shell echo done\n").unwrap();
    let mut lines = BufReader::new(sqlite.stdout.as_mut().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap() == "done"), "sqlite3 refused: {statements}");
}

/// Another program that is in the middle of writing to the library.
struct Writer(Child);

impl Writer {
    fn on(library: &Path) -> Writer {
        let mut child = Command::new("sqlite3").arg(library).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the sqlite3 program is needed for this test");
        tell(&mut child, ".timeout 10000\nBEGIN IMMEDIATE;\n");
        Writer(child)
    }
}

impl Drop for Writer {
    /// It ends without a commit, and the system takes its lock away.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_holder_of_the_write_lock_is_seen_without_waiting() {
    let run = Run::new("seen");
    // A reader keeps the write log in use and is not a writer.
    let mut reader = Command::new("sqlite3").arg(run.library()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    tell(&mut reader, "BEGIN;\nSELECT count(*) FROM tracks;\n");
    assert_eq!(held(&run.library()), None, "a reader holds nothing up");
    let writer = Writer::on(&run.library());
    let begun = Instant::now();
    assert_eq!(held(&run.library()).and_then(|held| held.pid), Some(writer.0.id()));
    assert!(begun.elapsed() < Duration::from_millis(500), "it waited: {:?}", begun.elapsed());
    drop(writer);
    assert_eq!(held(&run.library()), None);
    let _ = reader.kill();
    let _ = reader.wait();
}

#[test]
fn a_held_library_is_named_can_be_left_and_opens_when_it_is_free() {
    let run = Run::new("held");
    run.restore_a_streamed_song();
    let writer = Writer::on(&run.library());

    run.start("");
    let screen = run.wait("The library is in use by another program.");
    assert!(run.first_screen() < FIRST_SCREEN_MS, "{}", run.log());
    assert!(!screen.contains("music folder") && !screen.contains("remote:"), "{screen}");
    run.quit();
    assert_eq!(run.crashes(), "0", "a start the listener ended was counted as a crash");

    run.start("");
    run.wait("The library is in use by another program.");
    // Longer than one of Chilpa's own tries to get the lock.
    std::thread::sleep(Duration::from_secs(7));
    run.wait("The library is in use by another program.");
    drop(writer);
    let freed = Instant::now();
    let screen = run.wait("Anna Bell");
    assert!(freed.elapsed() < Duration::from_secs(10), "the window came {:?} after the library was free\n{}", freed.elapsed(), run.log());
    assert!(!screen.contains("could not be opened"), "an error that is over is still shown:\n{screen}");
    run.quit();
    assert_eq!(run.crashes(), "0");
}

#[test]
fn the_start_after_a_plugin_update_is_not_held_up() {
    let run = Run::new("plugins");
    let install = |version: &str| {
        for id in ["app.example.first", "app.example.second"] {
            let folder = run.root.join("data/chilpa/plugins").join(id);
            std::fs::create_dir_all(&folder).unwrap();
            let manifest = format!(r#"{{"id":"{id}","name":"{id}","version":"{version}","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}]}}"#);
            std::fs::write(folder.join("manifest.json"), manifest).unwrap();
            std::fs::write(folder.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
        }
    };
    install("1.0.0");
    run.start("");
    run.wait("Anna Bell");
    run.quit();
    install("1.1.0");
    run.restore_a_streamed_song();

    // The update alone.
    run.start("");
    run.wait("Anna Bell");
    assert!(run.first_screen() < FIRST_SCREEN_MS, "{}", run.log());
    run.quit();

    // The update, and another program on the library.
    install("1.2.0");
    let writer = Writer::on(&run.library());
    run.start("");
    run.wait("The library is in use by another program.");
    assert!(run.first_screen() < FIRST_SCREEN_MS, "{}", run.log());
    drop(writer);
    run.wait("Anna Bell");
    run.quit();
    assert_eq!(run.crashes(), "0");
}

/// The lock is taken again between the opened library and the window, as a scan does between two batches. Chilpa
/// writes to the library for each music server when the servers are started; the window does not wait for that.
#[test]
fn a_library_taken_again_before_the_window_does_not_hold_it_up() {
    let run = Run::new("again");
    run.store_a_server();
    run.start_with("CHILTUIPA_START_STALL_MS=1500", "--output file:capture");
    run.wait_for("the library is open", || run.log().contains("its library ready after"));
    let writer = Writer::on(&run.library());
    assert!(!run.log().contains("first frame after"), "the lock came too late for this test:\n{}", run.log());
    run.wait("Anna Bell");
    // The program writes the line after it has drawn the frame.
    run.wait_for("the first frame in the log", || run.log().contains("first frame after "));
    let log = run.log();
    let frame: u64 = log.lines().find_map(|line| line.split_once("first frame after ")?.1.split(' ').next()?.parse().ok()).unwrap();
    // The pause of 1.5 seconds is part of it. One refused write alone takes five seconds.
    assert!(frame < 5000, "the window waited for a write: {frame} ms\n{log}");
    drop(writer);
    run.quit();
    assert_eq!(run.crashes(), "0");
}

/// `--play` needs the playlists of the music servers before its words are read, so it starts them before the window.
/// While the library is held that is waited for on the waiting screen, not on a blank terminal.
#[test]
fn a_start_with_words_to_play_shows_that_it_waits_for_a_held_library() {
    let run = Run::new("words");
    run.store_a_server();
    run.start_with("CHILTUIPA_START_STALL_MS=1500", "--play 'Anna Bell' --output file:capture");
    run.wait_for("the library is open", || run.log().contains("its library ready after"));
    let writer = Writer::on(&run.library());
    run.wait("The library is in use by another program.");
    // Past the pause of 1.5 seconds, and in the time Chilpa would wait for its first refused write.
    std::thread::sleep(Duration::from_secs(4));
    let screen = run.screen();
    assert!(screen.contains("The library is in use by another program."), "the waiting screen is gone:\n{screen}\n--- log\n{}", run.log());
    assert!(run.first_screen() < FIRST_SCREEN_MS, "{}", run.log());
    drop(writer);
    // The server does not answer: its playlists are waited for, eight seconds at most.
    run.wait("Anna Bell");
    run.wait_for("the first frame in the log", || run.log().contains("first frame after "));
}

/// With the music in a process of its own the window waits for that process, which waits for the library.
#[cfg(target_os = "linux")]
#[test]
fn a_window_of_the_background_player_waits_for_a_held_library_too() {
    use chilpa_chiltuipa_remote::unix::SocketPaths;
    use chiltuipa::player::process::PROFILE;
    use chiltuipa::player::start::{player_runs, stop};
    use std::os::unix::fs::PermissionsExt;

    let run = Run::new("bg");
    let runtime = run.root.join("run");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&runtime), PROFILE).unwrap();
    /// No player outlives the test, however it ends.
    struct Ends<'a>(&'a SocketPaths);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            stop(self.0, "test", Duration::from_secs(8));
        }
    }
    let _ends = Ends(&paths);
    let env = format!("XDG_RUNTIME_DIR={} XDG_STATE_HOME={}/state", runtime.display(), run.root.display());
    let writer = Writer::on(&run.library());

    // Left while it waits: the player it started goes too, and nothing counts as a crash.
    run.start_with(&env, "--keep-playing");
    let begun = Instant::now();
    run.wait("The library is in use by another program.");
    assert!(begun.elapsed() < Duration::from_millis(FIRST_SCREEN_MS + 1000), "{:?}", begun.elapsed());
    run.wait_for("the player is on its way", || player_runs(&paths));
    run.quit();
    run.wait_for("the player ends", || !player_runs(&paths));
    run.wait_for("no crash is counted", || run.crashes() == "0");

    run.start_with(&env, "--keep-playing");
    run.wait("The library is in use by another program.");
    // Longer than a player may take to start.
    std::thread::sleep(Duration::from_secs(17));
    run.wait("The library is in use by another program.");
    drop(writer);
    let screen = run.wait("Connected to the player");
    assert!(!screen.contains("could not be opened"), "{screen}");
    assert!(run.first_screen() < FIRST_SCREEN_MS, "{}", run.log());
    run.quit();
    run.wait_for("the player ends", || !player_runs(&paths));
    assert_eq!(run.crashes(), "0");
}
