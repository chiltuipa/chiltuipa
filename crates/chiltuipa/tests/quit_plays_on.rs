//! Vim-style closing in a real pseudo-terminal (#38):
//! - `:q`, `:wq`, `:x`, `ZZ` close only this window while music plays on, free the shell, close an ssh-like pty on `exit`,
//!   and let a new window or `chiltuipa player --status` find the player;
//! - `:q` when paused or stopped ends everything when alone, and leaves the first window open when two are open;
//! - a radio station keeps playing across `:q`;
//! - `quit_stops_music = on` makes `:q` end everything again;
//! - `:qa`, `Ctrl+Q` and `Ctrl+C` twice end everything (music, player, all windows).
#![cfg(target_os = "linux")]

mod common;

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{peer_pid, player_runs};
use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Home {
    dir: PathBuf,
    _turn: std::sync::MutexGuard<'static, PathBuf>,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let turn = common::turn();
    let dir = std::env::temp_dir().join(format!("cqpo-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache"] {
        copy_dir(&turn.join("scanned").join(folder), &dir.join(folder));
    }
    for folder in ["runtime", "state"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    Home { dir, _turn: turn }
}

impl Home {
    fn paths(&self) -> SocketPaths {
        SocketPaths::new(Some(&self.dir.join("runtime")), PROFILE).unwrap()
    }

    fn capture(&self) -> Option<PathBuf> {
        for folder in [self.dir.as_path(), &self.dir.join("data"), &self.dir.join("cache")] {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().contains("captur") {
                    return Some(entry.path());
                }
            }
        }
        None
    }

    fn run_cli(&self, args: &[&str]) -> (i32, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        c.args(args)
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| k == "PATH" || k == "LD_LIBRARY_PATH"))
            .env("HOME", &self.dir)
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_DATA_HOME", self.dir.join("data"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("XDG_STATE_HOME", self.dir.join("state"))
            .env("XDG_RUNTIME_DIR", self.dir.join("runtime"))
            .env("TMPDIR", &self.dir)
            .env("CHILPA_DEV", "1")
            .env("CHILPA_CAPTURE_REALTIME", "1")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .stdin(Stdio::null());
        let out = c.output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Ok(pid) = peer_pid(&self.paths()) {
            // SAFETY: the PID the kernel names for this test's own socket.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open_pty() -> (OwnedFd, OwnedFd) {
    // SAFETY: posix_openpt, grantpt, unlockpt and ptsname_r are the usual pty calls.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "posix_openpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::grantpt(master), 0, "grantpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::unlockpt(master), 0, "unlockpt: {}", std::io::Error::last_os_error());
        // Not `ptsname`: its one buffer is shared by the tests that run side by side, and two could open one terminal.
        let mut name: [libc::c_char; 128] = [0; 128];
        let rc = libc::ptsname_r(master, name.as_mut_ptr(), name.len());
        assert_eq!(rc, 0, "ptsname_r: {}", std::io::Error::from_raw_os_error(rc));
        let slave = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
        assert!(slave >= 0, "open slave: {}", std::io::Error::last_os_error());
        let size = libc::winsize { ws_row: 24, ws_col: 120, ws_xpixel: 0, ws_ypixel: 0 };
        assert_eq!(libc::ioctl(slave, libc::TIOCSWINSZ, &size), 0, "TIOCSWINSZ");
        let flags = libc::fcntl(master, libc::F_GETFL);
        assert!(flags >= 0);
        assert_eq!(libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
        (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    }
}

struct Session {
    master: File,
    shell: Child,
    seen: Vec<u8>,
}

impl Session {
    fn start(home: &Home) -> Session {
        let (master, slave) = open_pty();
        let slave_in = slave.try_clone().unwrap();
        let slave_out = slave.try_clone().unwrap();
        let slave_err = slave.try_clone().unwrap();
        drop(slave);
        let mut command = Command::new("bash");
        command
            .args(["--norc", "--noprofile"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LD_LIBRARY_PATH", std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default())
            .env("HOME", &home.dir)
            .env("TERM", "xterm")
            .env("PS1", "\\$ ")
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave_err));
        // SAFETY: setsid and TIOCSCTTY run in the child before exec; the slave is already fd 0.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let shell = command.spawn().expect("bash on the pty");
        Session { master: File::from(master), shell, seen: Vec::new() }
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 4096];
        loop {
            match self.master.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => self.seen.extend_from_slice(&buf[..n]),
                Err(why) if why.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(why) if why.raw_os_error() == Some(libc::EIO) => return,
                Err(why) => panic!("read master: {why}"),
            }
        }
    }

    fn text(&self) -> String {
        let raw = String::from_utf8_lossy(&self.seen);
        let mut out = String::with_capacity(raw.len());
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                match chars.peek().copied() {
                    Some('[') => {
                        chars.next();
                        let mut final_byte = '\0';
                        for ch in chars.by_ref() {
                            if ('@'..='~').contains(&ch) {
                                final_byte = ch;
                                break;
                            }
                        }
                        if matches!(final_byte, 'H' | 'f' | 'G' | 'C') && !out.ends_with([' ', '\n']) {
                            out.push(' ');
                        }
                    }
                    Some(']') => {
                        chars.next();
                        while let Some(ch) = chars.next() {
                            if ch == '\x07' || (ch == '\x1b' && chars.peek() == Some(&'\\')) {
                                if ch == '\x1b' {
                                    chars.next();
                                }
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            } else if c != '\r' {
                out.push(c);
            }
        }
        out
    }

    fn wait_for(&mut self, word: &str) {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            self.drain();
            if self.text().contains(word) {
                return;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{}", self.text());
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn wait_for_since(&mut self, start_byte: usize, word: &str) {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            self.drain();
            let tail = String::from_utf8_lossy(&self.seen[start_byte.min(self.seen.len())..]);
            if tail.contains(word) {
                return;
            }
            assert!(Instant::now() < until, "{word:?} never came after offset {start_byte}:\n{}", self.text());
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
        self.master.flush().unwrap();
    }

    fn wait_shell_free(&mut self) {
        let shell = self.shell.id();
        wait_until("the shell has the prompt back", || {
            self.drain();
            children_of(shell).is_empty()
        });
    }

    fn ended_within(&mut self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        loop {
            let mut buf = [0u8; 4096];
            match self.master.read(&mut buf) {
                Ok(0) => return true,
                Ok(n) => self.seen.extend_from_slice(&buf[..n]),
                Err(why) if why.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(why) if why.raw_os_error() == Some(libc::EIO) => return true,
                Err(why) => panic!("read master: {why}"),
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.shell.kill();
        let _ = self.shell.wait();
    }
}

fn children_of(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    std::fs::read_to_string(path).unwrap_or_default().split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < until, "never: {what}");
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn start_window(session: &mut Session, home: &Home, log: &str, extra: &str) {
    let bin = env!("CARGO_BIN_EXE_chiltuipa");
    let root = home.dir.display();
    let line = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 HOME={root} XDG_CONFIG_HOME={root}/config XDG_DATA_HOME={root}/data XDG_CACHE_HOME={root}/cache XDG_STATE_HOME={root}/state XDG_RUNTIME_DIR={root}/runtime TMPDIR={root} {bin} --log {root}/{log} {extra}\n"
    );
    session.send(line.as_bytes());
}

fn player_pid(home: &Home) -> i32 {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if player_runs(&home.paths()) {
            if let Ok(pid) = peer_pid(&home.paths()) {
                return pid;
            }
        }
        assert!(Instant::now() < until, "the player never answered on its socket");
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn still_alive(pid: i32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn wait_player_gone(home: &Home) {
    wait_until("the player ends", || !player_runs(&home.paths()));
}

fn file_grows(path: &Path) -> bool {
    let before = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > before {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn start_playing_dew(session: &mut Session, home: &Home, log: &str) {
    start_window(session, home, log, "--output file:capture");
    session.wait_for("Morning Field");
    session.send(b"\r");
    session.wait_for("Dew");
    session.send(b"\r");
    session.wait_for("Unchanged samples");
}

#[test]
fn music_on_and_q_keeps_playing_frees_shell_closes_pty_status_and_reattaches() {
    let home = home();
    let mut s1 = Session::start(&home);
    start_playing_dew(&mut s1, &home, "log1");
    let cap = home.capture().expect("capture file");
    assert!(file_grows(&cap), "sound goes to file output before :q");

    let mark = s1.seen.len();
    s1.send(b":q\r");
    s1.wait_shell_free();
    s1.wait_for_since(mark, "chiltuipa is still running in the background");
    let shell_text = String::from_utf8_lossy(&s1.seen[mark..]).into_owned();
    assert!(
        shell_text.contains("To open it again, type chiltuipa.")
            && shell_text.contains(":qa")
            && shell_text.contains("chiltuipa player --stop."),
        "shell line must say how to open and both ways to stop it: {shell_text}"
    );

    let pid = player_pid(&home);
    // SSH-like session: shell exits and the pty master must reach EOF while the player stays alive.
    s1.send(b"exit\r");
    let ended = s1.ended_within(Duration::from_secs(5));
    assert!(still_alive(pid), "player ended before ssh check");
    assert!(ended, "pty stayed open after exit");
    assert!(file_grows(&cap), "sound must continue in capture file after :q and exit");

    // `chiltuipa player --status` finds the player and reports the playing track.
    let (code, status) = home.run_cli(&["player", "--status"]);
    assert_eq!(code, 0, "{status}");
    assert!(status.contains("State: Playing") && status.contains("Title: Dew"), "{status}");

    // A second start attaches, shows the same song, and :q alone leaves the player running.
    let mut s2 = Session::start(&home);
    start_window(&mut s2, &home, "log2", "");
    s2.wait_for("Connected to the player");
    s2.wait_for("Dew");
    let mark2 = s2.seen.len();
    s2.send(b":q\r");
    s2.wait_shell_free();
    s2.wait_for_since(mark2, "chiltuipa is still running in the background");
    assert!(still_alive(pid) && file_grows(&cap), "player stopped when sole client closed on :q");

    // A third start attaches and :qa ends everything.
    let mut s3 = Session::start(&home);
    start_window(&mut s3, &home, "log3", "");
    s3.wait_for("Connected to the player");
    s3.send(b":qa\r");
    s3.wait_shell_free();
    wait_player_gone(&home);
}

#[test]
fn q_when_paused_or_nothing_playing_ends_everything_when_alone() {
    // Nothing playing: :q ends everything.
    {
        let home = home();
        let mut s = Session::start(&home);
        start_window(&mut s, &home, "log", "--output file:capture");
        s.wait_for("Morning Field");
        s.send(b":q\r");
        s.wait_shell_free();
        assert!(!player_runs(&home.paths()), "nothing playing: :q must leave no player");
        let (code, status) = home.run_cli(&["player", "--status"]);
        assert_eq!((code, status.as_str()), (1, "Nothing is playing in the background."));
    }

    // Paused: :q ends everything when alone.
    {
        let home = home();
        let mut s = Session::start(&home);
        start_playing_dew(&mut s, &home, "log");
        let mark = s.seen.len();
        s.send(b" ");
        s.wait_for_since(mark, "‖");
        s.send(b":q\r");
        s.wait_shell_free();
        assert!(!player_runs(&home.paths()), "paused and alone: :q must end everything");
    }
}

#[test]
fn q_in_second_window_never_stops_first_window_playing_or_paused() {
    let home = home();
    let mut seed = Session::start(&home);
    start_playing_dew(&mut seed, &home, "log0");
    seed.send(b":q\r");
    seed.wait_shell_free();
    let pid = player_pid(&home);
    let cap = home.capture().expect("capture file");

    let mut w1 = Session::start(&home);
    start_window(&mut w1, &home, "log1", "");
    w1.wait_for("Connected to the player");
    w1.wait_for("Dew");

    let mut w2 = Session::start(&home);
    start_window(&mut w2, &home, "log2", "");
    w2.wait_for("Connected to the player");
    w2.wait_for("Dew");

    // Playing: :q in second window closes only second window.
    w2.send(b":q\r");
    w2.wait_shell_free();
    assert!(still_alive(pid) && file_grows(&cap), "player stopped when second window closed");

    // Paused with two windows: :q in second window keeps player and first window alive; then :q in first ends it.
    let mut w2 = Session::start(&home);
    start_window(&mut w2, &home, "log2b", "");
    w2.wait_for("Connected to the player");
    w2.wait_for("Dew");
    // Drain w1's pty master so a full tty output buffer never blocks w1 from reading Space.
    w1.drain();
    let mark = w2.seen.len();
    w1.send(b" ");
    let until = Instant::now() + Duration::from_secs(40);
    loop {
        w1.drain();
        w2.drain();
        let tail = String::from_utf8_lossy(&w2.seen[mark.min(w2.seen.len())..]);
        if tail.contains("‖") {
            break;
        }
        assert!(Instant::now() < until, "\"‖\" never came after offset {mark}:\nw1:\n{}\nw2:\n{}", w1.text(), w2.text());
        std::thread::sleep(Duration::from_millis(40));
    }
    let (code, status) = home.run_cli(&["player", "--status"]);
    assert_eq!(code, 0, "{status}");
    assert!(status.contains("State: Paused"), "{status}");
    w2.send(b":q\r");
    w2.wait_shell_free();
    assert!(still_alive(pid), "paused player stopped while first window is still open");
    w1.send(b":q\r");
    w1.wait_shell_free();
    wait_player_gone(&home);
}

#[test]
fn wq_x_and_zz_close_window_and_keep_music_playing() {
    for keys in [&b":wq\r"[..], &b":x\r"[..], &b"ZZ"[..]] {
        let home = home();
        let mut s = Session::start(&home);
        start_playing_dew(&mut s, &home, "log");
        let cap = home.capture().expect("capture file");
        let mark = s.seen.len();
        s.send(keys);
        s.wait_shell_free();
        s.wait_for_since(mark, "chiltuipa is still running in the background");
        assert!(player_runs(&home.paths()) && file_grows(&cap), "music stopped after {keys:?}");
        let (code, _) = home.run_cli(&["player", "--stop"]);
        assert_eq!(code, 0);
    }
}

#[test]
fn quit_stops_music_setting_makes_q_end_everything() {
    // Standalone window: :q ends everything when quit_stops_music = on.
    {
        let home = home();
        std::fs::write(home.dir.join("config/chiltuipa/config"), "start = albums\nquit_stops_music = on\n").unwrap();
        let mut s = Session::start(&home);
        start_playing_dew(&mut s, &home, "log");
        s.send(b":q\r");
        s.wait_shell_free();
        assert!(!player_runs(&home.paths()), "quit_stops_music = on must end everything on :q");
    }

    // Client window connected to a running player: :q ends everything when quit_stops_music = on.
    {
        let home = home();
        let mut s1 = Session::start(&home);
        start_playing_dew(&mut s1, &home, "log1");
        s1.send(b":q\r");
        s1.wait_shell_free();
        assert!(player_runs(&home.paths()));

        std::fs::write(home.dir.join("config/chiltuipa/config"), "start = albums\nquit_stops_music = on\n").unwrap();
        let mut s2 = Session::start(&home);
        start_window(&mut s2, &home, "log2", "");
        s2.wait_for("Connected to the player");
        s2.send(b":q\r");
        s2.wait_shell_free();
        wait_player_gone(&home);
    }
}

#[test]
fn qa_ctrl_q_and_double_ctrl_c_end_everything_across_windows() {
    for keys in [&b":qa\r"[..], &b"\x11"[..], &b"\x03\x03"[..]] {
        let home = home();
        let mut seed = Session::start(&home);
        start_playing_dew(&mut seed, &home, "log0");
        seed.send(b":q\r");
        seed.wait_shell_free();

        let mut w1 = Session::start(&home);
        start_window(&mut w1, &home, "log1", "");
        w1.wait_for("Connected to the player");
        let mut w2 = Session::start(&home);
        start_window(&mut w2, &home, "log2", "");
        w2.wait_for("Connected to the player");

        w1.send(keys);
        w1.wait_shell_free();
        wait_player_gone(&home);
        w2.wait_for("The player has stopped");
    }
}

fn spawn_radio_stream() -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    std::thread::spawn(move || {
        while !s.load(Ordering::Acquire) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Harbor FM\r\n\r\n");
            let chunk = vec![0u8; 4096];
            while !s.load(Ordering::Acquire) {
                if stream.write_all(&chunk).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    (format!("http://127.0.0.1:{port}/live.mp3"), stop)
}

#[test]
fn q_with_radio_station_keeps_station_playing_and_status_shows_it() {
    let home = home();
    let (url, stop) = spawn_radio_stream();
    let mut s1 = Session::start(&home);
    start_window(&mut s1, &home, "log1", &format!("--output file:capture --radio {url}"));
    s1.wait_for("Harbor FM");
    s1.wait_for("Live");

    let mark = s1.seen.len();
    s1.send(b":q\r");
    s1.wait_shell_free();
    s1.wait_for_since(mark, "chiltuipa is still running in the background");
    let pid = player_pid(&home);
    assert!(still_alive(pid));

    let (code, status) = home.run_cli(&["player", "--status"]);
    assert_eq!(code, 0, "{status}");
    assert!(status.contains("State: Playing") && status.contains("Station: Harbor FM"), "{status}");

    let mut s2 = Session::start(&home);
    start_window(&mut s2, &home, "log2", "");
    s2.wait_for("Connected to the player");
    s2.wait_for("Harbor FM");
    s2.send(b":qa\r");
    s2.wait_shell_free();
    wait_player_gone(&home);
    stop.store(true, Ordering::Release);
}

fn spawn_late_radio_stream(station_name: &'static str) -> (String, Arc<AtomicBool>, Arc<AtomicBool>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let probe_seen = Arc::new(AtomicBool::new(false));
    let allow_reply = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (ps, ar, s) = (probe_seen.clone(), allow_reply.clone(), stop.clone());
    std::thread::spawn(move || {
        while !s.load(Ordering::Acquire) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let (ps, ar, s) = (ps.clone(), ar.clone(), s.clone());
            std::thread::spawn(move || {
                stream.set_nonblocking(false).unwrap();
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                ps.store(true, Ordering::Release);
                while !ar.load(Ordering::Acquire) && !s.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if s.load(Ordering::Acquire) {
                    return;
                }
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: {station_name}\r\n\r\n");
                let _ = stream.write_all(head.as_bytes());
                let chunk = vec![0u8; 4096];
                while !s.load(Ordering::Acquire) {
                    if stream.write_all(&chunk).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
    });
    (format!("http://127.0.0.1:{port}/late.mp3"), probe_seen, allow_reply, stop)
}

#[test]
fn q_in_player_window_keeps_connecting_radio_station_alive_and_plays() {
    let home = home();
    let (url, probe_seen, allow_reply, stop) = spawn_late_radio_stream("Late FM");

    // Start a player in the background (idle, with file output) and detach it with :detach.
    let mut seed = Session::start(&home);
    start_window(&mut seed, &home, "log0", "--output file:capture");
    seed.wait_for("Morning Field");
    seed.send(b":detach\r");
    seed.wait_shell_free();
    let pid = player_pid(&home);

    // Attach a window of the player and start a station whose server has not replied yet.
    let mut s1 = Session::start(&home);
    start_window(&mut s1, &home, "log1", "");
    s1.wait_for("Connected to the player");
    let cmd = format!(":radio {url}\r");
    s1.send(cmd.as_bytes());
    wait_until("radio probe reached late server", || probe_seen.load(Ordering::Acquire));

    // Close the window with :q while the station is still connecting: player must stay alive.
    let mark = s1.seen.len();
    s1.send(b":q\r");
    s1.wait_shell_free();
    s1.wait_for_since(mark, "chiltuipa is still running in the background");
    assert!(still_alive(pid) && player_runs(&home.paths()), "player ended while station was connecting");

    // Let the server reply and wait until the player plays the station.
    allow_reply.store(true, Ordering::Release);
    wait_until("player finishes connecting and plays Late FM", || {
        let (code, status) = home.run_cli(&["player", "--status"]);
        code == 0 && status.contains("State: Playing") && status.contains("Station: Late FM")
    });

    let (code, _) = home.run_cli(&["player", "--stop"]);
    assert_eq!(code, 0);
    wait_player_gone(&home);
    stop.store(true, Ordering::Release);
}

#[test]
fn q_in_player_window_starts_pending_station_step_and_keeps_playing() {
    let home = home();
    let (url1, stop1) = spawn_radio_stream();
    let (url2, probe_seen, allow_reply, stop2) = spawn_late_radio_stream("Step FM");
    let mut stations = chilpa_chiltuipa_radio::Stations::default();
    stations.add(chilpa_chiltuipa_radio::Station::new("Harbor FM", &url1, "", "").unwrap()).unwrap();
    stations.add(chilpa_chiltuipa_radio::Station::new("Step FM", &url2, "", "").unwrap()).unwrap();
    std::fs::create_dir_all(home.dir.join("config/chiltuipa")).unwrap();
    stations.save_to(&home.dir.join("config/chiltuipa/stations.json")).unwrap();

    // Start a player in the background (idle, with file output) and detach it with :detach.
    let mut seed = Session::start(&home);
    start_window(&mut seed, &home, "log0", "--output file:capture");
    seed.wait_for("Morning Field");
    seed.send(b":detach\r");
    seed.wait_shell_free();
    let pid = player_pid(&home);

    // Attach a window, enter immersive radio view, step to Step FM (pending_tune), and press :q at once.
    let mut s1 = Session::start(&home);
    start_window(&mut s1, &home, "log1", "");
    s1.wait_for("Connected to the player");
    s1.send(b":radio\r");
    s1.wait_for("Harbor FM");
    s1.send(b"z");
    s1.wait_for("station");
    let mark = s1.seen.len();
    s1.send(b"j:q\r");
    s1.wait_shell_free();
    s1.wait_for_since(mark, "chiltuipa is still running in the background");
    assert!(still_alive(pid) && player_runs(&home.paths()), "player ended while pending station step waited");
    wait_until("pending station step reached late server", || probe_seen.load(Ordering::Acquire));

    allow_reply.store(true, Ordering::Release);
    wait_until("player plays stepped station Step FM", || {
        let (code, status) = home.run_cli(&["player", "--status"]);
        code == 0 && status.contains("State: Playing") && status.contains("Station: Step FM")
    });

    let (code, _) = home.run_cli(&["player", "--stop"]);
    assert_eq!(code, 0);
    wait_player_gone(&home);
    stop1.store(true, Ordering::Release);
    stop2.store(true, Ordering::Release);
}

#[test]
fn q_without_runtime_dir_closes_window_ends_music_and_prints_reason() {
    let home = home();
    let mut s = Session::start(&home);
    let bin = env!("CARGO_BIN_EXE_chiltuipa");
    let root = home.dir.display();
    let line = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY -u XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 HOME={root} XDG_CONFIG_HOME={root}/config XDG_DATA_HOME={root}/data XDG_CACHE_HOME={root}/cache XDG_STATE_HOME={root}/state TMPDIR={root} {bin} --log {root}/log --output file:capture\n"
    );
    s.send(line.as_bytes());
    s.wait_for("Morning Field");
    s.send(b"\r");
    s.wait_for("Dew");
    s.send(b"\r");
    s.wait_for("Unchanged samples");
    let cap = home.capture().expect("capture file");
    assert!(file_grows(&cap), "sound goes to file output before :q");

    let mark = s.seen.len();
    s.send(b":q\r");
    s.wait_shell_free();
    s.wait_for_since(mark, "The music cannot be left playing:");
    assert!(!player_runs(&home.paths()), "no player should run without runtime dir");
    assert!(!home.dir.join("config/chiltuipa/play-leave.json").exists(), "play_leave must not run when prepare fails");
}
