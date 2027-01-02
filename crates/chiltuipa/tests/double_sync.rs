//! Opening a window on a running background player must not start a second
//! sync of the music servers: the player owns `start_servers`, and a window
//! attached to it must leave servers alone. Closing the last window with `:q` while
//! a server is being read leaves the reading to the player (#466).
#![cfg(target_os = "linux")]

mod common;

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{peer_pid, player_runs, start, stop, Limits, Outcome, Stopped};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct Home(PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

static ENV_TURN: Mutex<()> = Mutex::new(());
/// Serializes tests that mutate process-global `HOME` / `XDG_*` env vars via `Home::apply_env`.
static HOME_TURN: Mutex<()> = Mutex::new(());

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn base_env() -> &'static (PathBuf, Option<std::ffi::OsString>, Option<std::ffi::OsString>) {
    static BASE: std::sync::OnceLock<(PathBuf, Option<std::ffi::OsString>, Option<std::ffi::OsString>)> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        let _turn = ENV_TURN.lock().unwrap_or_else(|e| e.into_inner());
        (common::base_temp(), std::env::var_os("PATH"), std::env::var_os("LD_LIBRARY_PATH"))
    })
}

impl Home {
    fn new() -> Home {
        static N: AtomicUsize = AtomicUsize::new(0);
        let turn = HOME_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let scanned = common::turn().join("scanned");
        let dir = base_env().0.join(format!("cds-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["config", "data", "cache"] {
            copy(&scanned.join(folder), &dir.join(folder));
        }
        for folder in ["runtime", "state"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
        Home(dir, turn)
    }

    fn paths(&self) -> SocketPaths {
        SocketPaths::new(Some(&self.0.join("runtime")), PROFILE).unwrap()
    }

    fn env(&self) -> Vec<(&'static str, PathBuf)> {
        vec![
            ("HOME", self.0.clone()),
            ("XDG_CONFIG_HOME", self.0.join("config")),
            ("XDG_DATA_HOME", self.0.join("data")),
            ("XDG_CACHE_HOME", self.0.join("cache")),
            ("XDG_STATE_HOME", self.0.join("state")),
            ("XDG_RUNTIME_DIR", self.0.join("runtime")),
            ("CHILPA_DEV", PathBuf::from("1")),
            ("CHILPA_CAPTURE_REALTIME", PathBuf::from("1")),
            ("DBUS_SESSION_BUS_ADDRESS", PathBuf::from("unix:path=/dev/null")),
        ]
    }

    fn apply_env(&self) {
        for (k, v) in self.env() {
            std::env::set_var(k, v);
        }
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
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ServerState {
    hold_al2: Mutex<bool>,
    gate: Condvar,
    al2_waiting: AtomicBool,
    refuse_auth: AtomicBool,
    pl1_holds_tr1: AtomicBool,
    al1_has_tr3: AtomicBool,
    offers: AtomicUsize,
    scans: AtomicUsize,
    al1_gets: AtomicUsize,
    al2_gets: AtomicUsize,
    playlists_gets: AtomicUsize,
    playlist_updates: AtomicUsize,
    playlist_deletes: AtomicUsize,
    /// The answer to `updatePlaylist` is kept back.
    hold_updates: AtomicBool,
    playlist_add_queries: Mutex<Vec<String>>,
    set_ratings: AtomicUsize,
    artist_info_gets: AtomicUsize,
    stop: AtomicBool,
}

impl ServerState {
    fn reset_counts(&self) {
        self.offers.store(0, Ordering::SeqCst);
        self.scans.store(0, Ordering::SeqCst);
        self.al1_gets.store(0, Ordering::SeqCst);
        self.al2_gets.store(0, Ordering::SeqCst);
        self.playlists_gets.store(0, Ordering::SeqCst);
        self.playlist_updates.store(0, Ordering::SeqCst);
        self.playlist_add_queries.lock().unwrap().clear();
        self.set_ratings.store(0, Ordering::SeqCst);
        self.artist_info_gets.store(0, Ordering::SeqCst);
    }

    fn set_hold(&self, hold: bool) {
        let mut guard = self.hold_al2.lock().unwrap();
        *guard = hold;
        self.gate.notify_all();
    }
}

fn json_ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
}

fn start_server() -> (String, Arc<ServerState>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(ServerState {
        hold_al2: Mutex::new(false),
        gate: Condvar::new(),
        al2_waiting: AtomicBool::new(false),
        refuse_auth: AtomicBool::new(false),
        pl1_holds_tr1: AtomicBool::new(false),
        al1_has_tr3: AtomicBool::new(false),
        offers: AtomicUsize::new(0),
        scans: AtomicUsize::new(0),
        al1_gets: AtomicUsize::new(0),
        al2_gets: AtomicUsize::new(0),
        playlists_gets: AtomicUsize::new(0),
        playlist_updates: AtomicUsize::new(0),
        playlist_deletes: AtomicUsize::new(0),
        hold_updates: AtomicBool::new(false),
        playlist_add_queries: Mutex::new(Vec::new()),
        set_ratings: AtomicUsize::new(0),
        artist_info_gets: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
    });
    let shared = Arc::clone(&state);
    std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        while !shared.stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let st = Arc::clone(&shared);
                    std::thread::spawn(move || {
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut first = String::new();
                        let _ = reader.read_line(&mut first);
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                                break;
                            }
                        }
                        let path = first.split_whitespace().nth(1).unwrap_or("");
                        let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
                        let reply = if st.refuse_auth.load(Ordering::SeqCst) {
                            json_ok(r#"{"subsonic-response":{"status":"failed","version":"1.16.1","error":{"code":40,"message":"Wrong username or password"}}}"#)
                        } else {
                            match endpoint {
                            "ping" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#),
                            "getOpenSubsonicExtensions" => {
                                st.offers.fetch_add(1, Ordering::SeqCst);
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#)
                            }
                            "getMusicFolders" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#),
                            "getScanStatus" => {
                                st.scans.fetch_add(1, Ordering::SeqCst);
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":2}}}"#)
                            }
                            "getAlbumList2" | "getAlbumList" => json_ok(
                                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al1","name":"First Record","artist":"First Band","songCount":1,"duration":180},{"id":"al2","name":"Second Record","artist":"Second Band","songCount":1,"duration":180}]}}}"#,
                            ),
                            "getAlbum" if path.contains("id=al2") => {
                                st.al2_gets.fetch_add(1, Ordering::SeqCst);
                                {
                                    let mut guard = st.hold_al2.lock().unwrap();
                                    if *guard {
                                        st.al2_waiting.store(true, Ordering::SeqCst);
                                    }
                                    while *guard && !st.stop.load(Ordering::Relaxed) {
                                        guard = st.gate.wait_timeout(guard, Duration::from_millis(50)).unwrap().0;
                                    }
                                    st.al2_waiting.store(false, Ordering::SeqCst);
                                }
                                json_ok(
                                    r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al2","name":"Second Record","artist":"Second Band","song":[{"id":"tr2","title":"Second Song","album":"Second Record","artist":"Second Band","albumId":"al2","duration":180,"track":1,"suffix":"wav"}]}}}"#,
                                )
                            }
                            "getAlbum" => {
                                st.al1_gets.fetch_add(1, Ordering::SeqCst);
                                if st.al1_has_tr3.load(Ordering::SeqCst) {
                                    json_ok(
                                        r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al1","name":"First Record","artist":"First Band","song":[{"id":"tr1","title":"First Song","album":"First Record","artist":"First Band","albumId":"al1","duration":180,"track":1,"suffix":"wav"},{"id":"tr3","title":"Third Song","album":"First Record","artist":"First Band","albumId":"al1","duration":180,"track":2,"suffix":"wav"}]}}}"#,
                                    )
                                } else {
                                    json_ok(
                                        r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al1","name":"First Record","artist":"First Band","song":[{"id":"tr1","title":"First Song","album":"First Record","artist":"First Band","albumId":"al1","duration":180,"track":1,"suffix":"wav"}]}}}"#,
                                    )
                                }
                            }
                            "getPlaylists" => {
                                st.playlists_gets.fetch_add(1, Ordering::SeqCst);
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[{"id":"pl1","name":"Server Mix","owner":"user"}]}}}"#)
                            }
                            "getPlaylist" => {
                                if st.pl1_holds_tr1.load(Ordering::SeqCst) {
                                    json_ok(
                                        r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl1","name":"Server Mix","entry":[{"id":"tr1","title":"First Song","album":"First Record","artist":"First Band","albumId":"al1","duration":180,"track":1,"suffix":"wav"}]}}}"#,
                                    )
                                } else {
                                    json_ok(
                                        r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl1","name":"Server Mix","entry":[]}}}"#,
                                    )
                                }
                            }
                            "search3" => {
                                if path.contains("First") {
                                    json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","searchResult3":{"artist":[{"id":"ar1","name":"First Band"}]}}}"#)
                                } else {
                                    json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","searchResult3":{"artist":[]}}}"#)
                                }
                            }
                            "getArtistInfo2" => {
                                st.artist_info_gets.fetch_add(1, Ordering::SeqCst);
                                if path.contains("id=ar1") {
                                    json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artistInfo2":{"similarArtist":[{"id":"ar2","name":"Second Band"}]}}}"#)
                                } else {
                                    json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artistInfo2":{"similarArtist":[]}}}"#)
                                }
                            }
                            "deletePlaylist" => {
                                assert!(path.contains("id=pl1"), "{path}");
                                st.playlist_deletes.fetch_add(1, Ordering::SeqCst);
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#)
                            }
                            "updatePlaylist" => {
                                st.playlist_add_queries.lock().unwrap().push(path.to_string());
                                st.playlist_updates.fetch_add(1, Ordering::SeqCst);
                                while st.hold_updates.load(Ordering::SeqCst) && !st.stop.load(Ordering::Relaxed) {
                                    std::thread::sleep(Duration::from_millis(10));
                                }
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#)
                            }
                            "getLicense" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#),
                            "setRating" => {
                                st.set_ratings.fetch_add(1, Ordering::SeqCst);
                                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#)
                            }
                            _ => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#),
                            }
                        };
                        let _ = stream.write_all(reply.as_bytes());
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
    });
    (base, state)
}

fn until(what: &str, limit: Duration, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + limit;
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn open_pty() -> (OwnedFd, OwnedFd) {
    // SAFETY: posix_openpt, grantpt, unlockpt and ptsname_r are the usual pty calls.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "posix_openpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::grantpt(master), 0, "grantpt: {}", std::io::Error::last_os_error());
        assert_eq!(libc::unlockpt(master), 0, "unlockpt: {}", std::io::Error::last_os_error());
        let mut name: [libc::c_char; 128] = [0; 128];
        let rc = libc::ptsname_r(master, name.as_mut_ptr(), name.len());
        assert_eq!(rc, 0, "ptsname_r: {}", std::io::Error::from_raw_os_error(rc));
        let slave = libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
        assert!(slave >= 0, "open slave: {}", std::io::Error::last_os_error());
        let size = libc::winsize { ws_row: 30, ws_col: 100, ws_xpixel: 0, ws_ypixel: 0 };
        assert_eq!(libc::ioctl(slave, libc::TIOCSWINSZ, &size), 0, "TIOCSWINSZ");
        let flags = libc::fcntl(master, libc::F_GETFL);
        assert!(flags >= 0);
        assert_eq!(libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
        (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    }
}

struct Screen {
    cells: Vec<Vec<Option<char>>>,
    row: usize,
    col: usize,
    pending: Vec<u8>,
    history: Vec<String>,
    last_frame: String,
}

impl Screen {
    const ROWS: usize = 30;
    const COLS: usize = 100;

    fn new() -> Self {
        Self {
            cells: vec![vec![Some(' '); Self::COLS]; Self::ROWS],
            row: 0,
            col: 0,
            pending: Vec::new(),
            history: Vec::new(),
            last_frame: String::new(),
        }
    }

    fn text(&self) -> String {
        let mut out = String::with_capacity(Self::ROWS * (Self::COLS + 1));
        for row in &self.cells {
            for cell in row.iter().flatten() {
                out.push(*cell);
            }
            out.push('\n');
        }
        out
    }

    fn snapshot(&mut self) {
        let frame = self.text();
        if frame != self.last_frame {
            self.last_frame = frame.clone();
            self.history.push(frame);
        }
    }

    fn clear_history(&mut self) {
        self.history.clear();
        self.last_frame = self.text();
    }

    fn scroll_up(&mut self) {
        self.cells.remove(0);
        self.cells.push(vec![Some(' '); Self::COLS]);
    }

    fn feed(&mut self, bytes: &[u8]) {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut i = 0;
        let len = buf.len();
        while i < len {
            let b = buf[i];
            if b == 0x1b {
                if i + 1 >= len {
                    break;
                }
                match buf[i + 1] {
                    b'[' => {
                        let Some(end_rel) = buf[i + 2..].iter().position(|c| (0x40..=0x7e).contains(c)) else {
                            break;
                        };
                        let final_idx = i + 2 + end_rel;
                        let final_byte = buf[final_idx];
                        let params = std::str::from_utf8(&buf[i + 2..final_idx]).unwrap_or("");
                        self.apply_csi(params, final_byte);
                        i = final_idx + 1;
                    }
                    b']' | b'_' | b'P' => {
                        let is_osc = buf[i + 1] == b']';
                        let mut j = i + 2;
                        let mut end = None;
                        while j < len {
                            if is_osc && buf[j] == 0x07 {
                                end = Some(j + 1);
                                break;
                            }
                            if buf[j] == 0x1b && j + 1 < len && buf[j + 1] == b'\\' {
                                end = Some(j + 2);
                                break;
                            }
                            j += 1;
                        }
                        let Some(next_i) = end else { break };
                        i = next_i;
                    }
                    b'(' | b')' | b'*' | b'+' => {
                        if i + 2 >= len {
                            break;
                        }
                        i += 3;
                    }
                    _ => i += 2,
                }
            } else if b == b'\r' {
                self.col = 0;
                i += 1;
            } else if b == b'\n' {
                if self.row + 1 < Self::ROWS {
                    self.row += 1;
                } else {
                    self.scroll_up();
                }
                i += 1;
            } else if b == 0x08 {
                self.col = self.col.saturating_sub(1);
                i += 1;
            } else if b < 0x20 {
                i += 1;
            } else {
                let seq_len = match b {
                    0x00..=0x7f => 1,
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                let end = (i + seq_len).min(len);
                match std::str::from_utf8(&buf[i..end]) {
                    Ok(s) => {
                        let ch = s.chars().next().unwrap();
                        self.put_char(ch);
                        i += seq_len;
                    }
                    Err(e) if e.error_len().is_none() => break,
                    Err(e) => i += e.error_len().unwrap_or(1),
                }
            }
        }
        self.pending = buf.split_off(i);
        self.snapshot();
    }

    fn put_char(&mut self, ch: char) {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
        if w == 0 || self.col >= Self::COLS {
            return;
        }
        // Clear any leftover half of a wide char overlapped on the left or right.
        if self.cells[self.row][self.col].is_none() && self.col > 0 {
            self.cells[self.row][self.col - 1] = Some(' ');
        }
        if self.col + w < Self::COLS && self.cells[self.row][self.col + w].is_none() {
            self.cells[self.row][self.col + w] = Some(' ');
        }
        self.cells[self.row][self.col] = Some(ch);
        if w == 2 && self.col + 1 < Self::COLS {
            self.cells[self.row][self.col + 1] = None;
        }
        self.col = (self.col + w).min(Self::COLS);
    }

    fn apply_csi(&mut self, params: &str, final_byte: u8) {
        if params.starts_with('?') {
            if params == "?2026" && final_byte == b'l' {
                self.snapshot();
            }
            return;
        }
        let nums: Vec<usize> = params.split(';').map(|p| p.parse::<usize>().unwrap_or(0)).collect();
        let n0 = nums.first().copied().unwrap_or(0);
        let n1 = nums.get(1).copied().unwrap_or(0);
        match final_byte {
            b'H' | b'f' => {
                self.row = n0.saturating_sub(1).min(Self::ROWS - 1);
                self.col = n1.saturating_sub(1).min(Self::COLS - 1);
            }
            b'G' => self.col = n0.saturating_sub(1).min(Self::COLS - 1),
            b'd' => self.row = n0.saturating_sub(1).min(Self::ROWS - 1),
            b'A' => self.row = self.row.saturating_sub(n0.max(1)),
            b'B' => self.row = (self.row + n0.max(1)).min(Self::ROWS - 1),
            b'C' => self.col = (self.col + n0.max(1)).min(Self::COLS - 1),
            b'D' => self.col = self.col.saturating_sub(n0.max(1)),
            b'K' => match n0 {
                0 => self.cells[self.row][self.col.min(Self::COLS)..].fill(Some(' ')),
                1 => self.cells[self.row][..=self.col.min(Self::COLS - 1)].fill(Some(' ')),
                2 => self.cells[self.row].fill(Some(' ')),
                _ => {}
            },
            b'J' => match n0 {
                0 => {
                    self.cells[self.row][self.col.min(Self::COLS)..].fill(Some(' '));
                    for r in &mut self.cells[self.row + 1..] {
                        r.fill(Some(' '));
                    }
                }
                1 => {
                    for r in &mut self.cells[..self.row] {
                        r.fill(Some(' '));
                    }
                    self.cells[self.row][..=self.col.min(Self::COLS - 1)].fill(Some(' '));
                }
                2 | 3 => {
                    for r in &mut self.cells {
                        r.fill(Some(' '));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

struct Window {
    master: File,
    child: Child,
    screen: Screen,
}

impl Window {
    fn open(home: &Home) -> Window {
        Window::open_with(home, &[])
    }

    fn open_with(home: &Home, more: &[(&str, &str)]) -> Window {
        let (master, slave) = open_pty();
        let slave_in = slave.try_clone().unwrap();
        let slave_out = slave.try_clone().unwrap();
        let slave_err = slave.try_clone().unwrap();
        drop(slave);
        let (_, path_env, ld_env) = base_env();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        cmd.args(["--log"])
            .arg(home.0.join("win.log"))
            .env_clear()
            .envs(path_env.iter().map(|v| ("PATH", v)))
            .envs(ld_env.iter().map(|v| ("LD_LIBRARY_PATH", v)))
            .env("TERM", "xterm-256color")
            .env("TMPDIR", &home.0)
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave_err));
        for (k, v) in home.env() {
            cmd.env(k, v);
        }
        cmd.envs(more.iter().copied());
        // SAFETY: setsid and TIOCSCTTY run in the child before exec; fd 0 is the slave.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().expect("chiltuipa window");
        Window { master: File::from(master), child, screen: Screen::new() }
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 4096];
        loop {
            match self.master.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => self.screen.feed(&buf[..n]),
                Err(why) if why.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(why) if why.raw_os_error() == Some(libc::EIO) => return,
                Err(why) => panic!("read master: {why}"),
            }
        }
    }

    fn clear_seen(&mut self) {
        self.drain();
        self.screen.clear_history();
    }

    fn wait_for(&mut self, word: &str) {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            self.drain();
            if self.screen.history.iter().any(|frame| frame.contains(word)) {
                return;
            }
            assert!(Instant::now() < end, "{word:?} never appeared on window:\n{}", self.screen.text());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
        self.master.flush().unwrap();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Adds the pretend Subsonic server once, waits for its catalogue and playlists
/// to sync, and clears `synced_at` so the background player starts a fresh sync.
fn seed_server_due_for_sync(home: &Home, base: &str) {
    let _turn = ENV_TURN.lock().unwrap_or_else(|e| e.into_inner());
    {
        home.apply_env();
        let mut api = chiltuipa::services::new_facade();
        api.start_servers();
        api.use_output("file:capture", false);
        api.setup_server("subsonic");
        api.setup_address(base);
        until("address accepted", Duration::from_secs(15), || {
            api.poll();
            api.server_setup().step == "signin"
        });
        api.setup_sign_in("user", "pass", false);
        until("sign-in accepted", Duration::from_secs(15), || {
            api.poll();
            matches!(api.server_setup().step.as_str(), "libraries" | "done")
        });
        if api.server_setup().step == "libraries" {
            let libs: Vec<String> = api.server_setup().choices.iter().map(|c| c.0.clone()).collect();
            assert!(api.setup_finish(&libs), "{}", api.server_setup().error);
        }
        // Wait for both the catalogue sync and the trailing playlist sync so the
        // syncer thread is not still writing to `library.db` when `api` drops.
        until("setup server synced", Duration::from_secs(30), || {
            api.poll();
            api.servers().first().is_some_and(|s| !s.syncing && s.tracks >= 2)
                && api.playlists().iter().any(|p| p.name == "Server Mix")
        });
        drop(api);
        chilpa_api::settle_preferences(Duration::from_secs(5));
    }

    // Wait on any background worker (`chilpa-reach`) finishing its last transaction.
    let db = home.0.join("data/chilpa/library.db");
    let sql = Command::new("sqlite3")
        .arg(&db)
        .arg("PRAGMA busy_timeout = 10000; UPDATE servers SET synced_at = NULL;")
        .output()
        .expect("sqlite3 is needed");
    assert!(sql.status.success(), "sqlite3: {}", String::from_utf8_lossy(&sql.stderr));
}

#[test]
fn opening_a_window_on_a_running_player_does_not_sync_servers_again() {
    let home = Home::new();
    let (base, state) = start_server();

    // Add the pretend Subsonic server to the profile once and make it due for sync again
    // (as on a fresh start after STALE or an unfinished first sync), then park the
    // player's sync mid-flight on al2 so `synced_at` stays NULL when the window opens.
    seed_server_due_for_sync(&home, &base);

    state.reset_counts();
    state.set_hold(true);

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    until("player reaches al2 in its single sync", Duration::from_secs(20), || state.al2_waiting.load(Ordering::SeqCst));
    assert_eq!(state.offers.load(Ordering::SeqCst), 1, "player started one sync");
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 1);
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 1);

    // Open a window on the running player in a pty; the window must not call start_servers or sync again.
    let mut win = Window::open(&home);
    win.wait_for("Albums");
    // Give any rogue startup sync thread a moment to hit the server if it were spawned.
    std::thread::sleep(Duration::from_secs(1));

    assert_eq!(state.offers.load(Ordering::SeqCst), 1, "opening a window must not start a second server sync (offers)");
    assert_eq!(state.scans.load(Ordering::SeqCst), 1, "opening a window must not call getScanStatus again");
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 1, "al1 must be fetched only once");
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 1, "al2 must be fetched only once");

    // Let the player finish its single sync and close both cleanly.
    state.set_hold(false);
    until("player finishes its sync", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 1);
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 1);
    assert_eq!(state.offers.load(Ordering::SeqCst), 1);
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn q_while_a_server_is_read_leaves_the_reading_to_the_player_which_ends_after_it() {
    let home = Home::new();
    let (base, state) = start_server();
    seed_server_due_for_sync(&home, &base);
    state.reset_counts();
    state.set_hold(true);

    // A window of its own, nothing plays: the server is read by this process.
    let mut win = Window::open_with(&home, &[("CHILTUIPA_PLAYER_QUIET_MS", "1500")]);
    win.wait_for("Albums");
    until("the window reads the server", Duration::from_secs(20), || {
        win.drain();
        state.al2_waiting.load(Ordering::SeqCst)
    });
    win.wait_for("Reading the library of");
    assert!(!win.screen.history.iter().any(|frame| frame.contains("starts over")), "nothing starts over after :q:\n{}", win.screen.text());
    win.clear_seen();
    win.send(b":q\r");
    win.wait_for("chiltuipa is still reading your music server in the background");
    until("the shell is free", Duration::from_secs(10), || win.child.try_wait().unwrap().is_some());

    // Twice the quiet period: only the reading keeps the player.
    std::thread::sleep(Duration::from_secs(3));
    assert!(player_runs(&home.paths()), "the player ended in the middle of the reading");

    // A window of that player closes the same way and does not end it either.
    let mut second = Window::open(&home);
    second.wait_for("Connected to the player");
    // The state of the servers comes with the player's first answers.
    std::thread::sleep(Duration::from_secs(1));
    second.clear_seen();
    second.send(b":q\r");
    second.wait_for("chiltuipa is still reading your music server in the background");
    until("the second window is closed", Duration::from_secs(10), || second.child.try_wait().unwrap().is_some());
    assert!(player_runs(&home.paths()), ":q in a window of the player ended the reading");

    // The server answers: the reading gets to its end, and then the player ends by itself.
    state.set_hold(false);
    until("the player ends after the reading", Duration::from_secs(30), || !player_runs(&home.paths()));
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 1, "the server was read once, from the first page to the last");
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 1);
    let read = Command::new("sqlite3")
        .arg(home.0.join("data/chilpa/library.db"))
        .arg("PRAGMA busy_timeout = 10000; SELECT count(*) FROM servers WHERE synced_at IS NOT NULL;")
        .output()
        .expect("sqlite3 is needed");
    assert_eq!(String::from_utf8_lossy(&read.stdout).lines().last(), Some("1"), "the library knows that the server was read: {}", String::from_utf8_lossy(&read.stderr));
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn q_ends_everything_when_asked_to_also_while_a_server_is_read() {
    let home = Home::new();
    let (base, state) = start_server();
    seed_server_due_for_sync(&home, &base);
    let config = home.0.join("config/chiltuipa/config");
    let kept = std::fs::read_to_string(&config).unwrap_or_default();
    std::fs::write(&config, format!("{kept}\nquit_stops_music = on\n")).unwrap();
    state.reset_counts();
    state.set_hold(true);

    let mut win = Window::open(&home);
    win.wait_for("Albums");
    until("the window reads the server", Duration::from_secs(20), || {
        win.drain();
        state.al2_waiting.load(Ordering::SeqCst)
    });
    win.wait_for("(starts over");
    win.send(b":q\r");
    until("the window is closed", Duration::from_secs(15), || {
        win.drain();
        win.child.try_wait().unwrap().is_some()
    });
    assert!(!player_runs(&home.paths()), "quit_stops_music = on leaves nothing behind");
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn a_window_of_the_player_that_ends_it_with_q_says_that_the_reading_starts_over() {
    let home = Home::new();
    let (base, state) = start_server();
    seed_server_due_for_sync(&home, &base);
    state.reset_counts();
    state.set_hold(true);

    let mut win = Window::open(&home);
    win.wait_for("Reading the library of");
    win.send(b":q\r");
    win.wait_for("chiltuipa is still reading your music server in the background");
    until("the shell is free", Duration::from_secs(10), || win.child.try_wait().unwrap().is_some());

    let config = home.0.join("config/chiltuipa/config");
    let kept = std::fs::read_to_string(&config).unwrap_or_default();
    std::fs::write(&config, format!("{kept}\nquit_stops_music = on\n")).unwrap();
    let mut second = Window::open(&home);
    second.wait_for("Connected to the player");
    // That notice covers the line about the reading until a key is pressed.
    second.send(b"j");
    second.wait_for("(starts over");
    second.send(b":q\r");
    until("the window is closed", Duration::from_secs(20), || {
        second.drain();
        second.child.try_wait().unwrap().is_some()
    });
    assert!(!player_runs(&home.paths()), "quit_stops_music = on ends the player");
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn q_says_so_when_the_reading_cannot_go_on_in_the_background() {
    let home = Home::new();
    let (base, state) = start_server();
    seed_server_due_for_sync(&home, &base);
    state.reset_counts();
    state.set_hold(true);

    let mut win = Window::open(&home);
    win.wait_for("Reading the library of");
    // A folder where the player's socket belongs: the player cannot be prepared.
    std::fs::create_dir_all(home.paths().socket()).unwrap();
    win.clear_seen();
    win.send(b":q\r");
    win.wait_for("could not be read on in the background");
    until("the window is closed", Duration::from_secs(15), || {
        win.drain();
        win.child.try_wait().unwrap().is_some()
    });
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn window_on_a_running_player_adds_syncs_and_rates_server_via_player() {
    let home = Home::new();
    let (base, state) = start_server();

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    let mut win = Window::open(&home);
    win.wait_for("Albums");

    // Open :servers and add the Subsonic server from the attached window (routed to the player).
    win.send(b":servers\r");
    win.wait_for("Music servers");
    win.send(b"a1");
    win.wait_for("Address of the server:");
    win.send(format!("{base}\r").as_bytes());
    win.wait_for("User:");
    win.send(b"user\tpass\r");
    win.wait_for("[x] Music");
    // Reset counts after setup probing so assertions below count only the syncs after setup_finish.
    state.reset_counts();
    win.send(b"\r");
    win.wait_for("Added \"");

    // The player's single syncer performs the initial sync of the newly added server.
    until("player finishes syncing added server", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);
    assert_eq!(state.offers.load(Ordering::SeqCst), 1, "expected exactly one initial sync");
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 1);
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 1);

    // Pressing `s` on the :servers page triggers a sync on the player.
    win.send(b"s");
    win.wait_for("to sync");
    until("player syncs server after s", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 2);
    assert_eq!(state.offers.load(Ordering::SeqCst), 2);
    assert_eq!(state.al1_gets.load(Ordering::SeqCst), 2);
    assert_eq!(state.al2_gets.load(Ordering::SeqCst), 2);

    // Close :servers, open the synced server album, and rate a server track: player delivers setRating.
    win.send(b"\x1b");
    win.wait_for("First Record");
    win.send(b"\x1b[Hj\r");
    win.wait_for("First Song");
    win.send(b"*3");
    win.wait_for("3 stars");
    until("player delivers rating to server", Duration::from_secs(20), || state.set_ratings.load(Ordering::SeqCst) >= 1);
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn window_on_a_running_player_adds_song_to_server_playlist() {
    let home = Home::new();
    let (base, state) = start_server();

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    let mut win = Window::open(&home);
    win.wait_for("Albums");

    win.send(b":servers\r");
    win.wait_for("Music servers");
    win.send(b"a1");
    win.wait_for("Address of the server:");
    win.send(format!("{base}\r").as_bytes());
    win.wait_for("User:");
    win.send(b"user\tpass\r");
    win.wait_for("[x] Music");
    win.send(b"\r");
    win.wait_for("Added \"");
    until("player finishes syncing added server and playlists", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);

    win.send(b"\x1b");
    win.wait_for("First Record");
    win.send(b"\x1b[Hj\r");
    win.wait_for("First Song");
    win.send(b"P");
    win.wait_for("Server Mix");
    state.hold_updates.store(true, Ordering::SeqCst);
    win.send(b"Server Mix\r");
    win.wait_for("Sent 1 track to Server Mix");

    until("server receives updatePlaylist request", Duration::from_secs(20), || state.playlist_updates.load(Ordering::SeqCst) >= 1);
    let queries = state.playlist_add_queries.lock().unwrap().clone();
    assert!(queries.iter().any(|q| q.contains("playlistId=pl1") && q.contains("songIdToAdd=tr1")), "unexpected playlist queries: {queries:?}");

    // The same playlist is deleted through the player too, and the window says so once it is gone.
    win.send(b":playlists Server Mix\r");
    win.wait_for("1 of ");
    // While the added song is still on its way the player refuses a second change, and the window says so.
    win.send(b"D");
    win.wait_for("y deletes it there");
    std::thread::sleep(Duration::from_millis(300));
    win.send(b"y");
    win.wait_for("The player could not do that");
    assert_eq!(state.playlist_deletes.load(Ordering::SeqCst), 0);
    state.hold_updates.store(false, Ordering::SeqCst);
    until("server receives deletePlaylist request", Duration::from_secs(20), || {
        win.clear_seen();
        win.send(b"D");
        win.wait_for("y deletes it there");
        std::thread::sleep(Duration::from_millis(300));
        win.send(b"y");
        std::thread::sleep(Duration::from_millis(700));
        state.playlist_deletes.load(Ordering::SeqCst) >= 1
    });
    win.wait_for("Deleted the playlist Server Mix");
    assert_eq!(state.playlist_deletes.load(Ordering::SeqCst), 1);
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn servers_page_in_attached_window_shows_held_sync_and_refused_signin() {
    let home = Home::new();
    let (base, state) = start_server();

    // Add server first, complete its initial sync, and hold sync on al2 so the player's
    // sync stays in flight while the window views :servers.
    seed_server_due_for_sync(&home, &base);
    state.reset_counts();
    state.set_hold(true);

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    until("player holds sync on al2", Duration::from_secs(20), || state.al2_waiting.load(Ordering::SeqCst));

    let mut win = Window::open(&home);
    win.wait_for("Albums");
    win.send(b":servers\r");
    win.wait_for("Music servers");
    win.wait_for("syncing");

    // Release sync, wait for completion, then refuse auth and verify :servers shows refused sign-in.
    state.set_hold(false);
    until("held sync finishes", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);
    win.wait_for("2 tracks in 2 records");

    state.refuse_auth.store(true, Ordering::SeqCst);
    // Trigger a sync attempt so the window shows the failed sync error from the player.
    win.send(b"s");
    win.wait_for("the server did not accept the user or the password");

    // Restart the player while auth is refused so its Watcher runs its initial check and marks sign-in refused.
    drop(win);
    assert_ne!(stop(&home.paths(), "test", Duration::from_secs(5)), Stopped::Still);
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not restart");
    };
    drop(player);

    let mut win2 = Window::open(&home);
    win2.wait_for("Albums");
    win2.send(b":servers\r");
    win2.wait_for("Sign-in was refused");
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn window_on_a_running_player_says_held_song_is_already_in_server_playlist() {
    let home = Home::new();
    let (base, state) = start_server();
    state.pl1_holds_tr1.store(true, Ordering::SeqCst);
    state.al1_has_tr3.store(true, Ordering::SeqCst);

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    let mut win = Window::open(&home);
    win.wait_for("Albums");

    win.send(b":servers\r");
    win.wait_for("Music servers");
    win.send(b"a1");
    win.wait_for("Address of the server:");
    win.send(format!("{base}\r").as_bytes());
    win.wait_for("User:");
    win.send(b"user\tpass\r");
    win.wait_for("[x] Music");
    win.send(b"\r");
    win.wait_for("Added \"");
    until("player finishes syncing added server and playlists", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);

    // Adding a track that is already in Server Mix must say so and send no updatePlaylist.
    win.send(b"\x1b");
    win.wait_for("First Record");
    win.send(b"\x1b[Hj\r");
    win.wait_for("First Song");
    win.send(b"P");
    win.wait_for("Server Mix");
    win.send(b"Server Mix\r");
    win.wait_for("1 track is already in Server Mix");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(state.playlist_updates.load(Ordering::SeqCst), 0, "no updatePlaylist when all tracks are already held");

    // Adding First Record (tr1 held + tr3 new) must say Sent 1 track and send only tr3.
    win.clear_seen();
    win.send(b"\x1b");
    win.wait_for("First Record");
    win.send(b"\x1b[HjP");
    win.wait_for("Server Mix");
    win.send(b"Server Mix\r");
    win.wait_for("Sent 1 track to Server Mix");

    until("server receives updatePlaylist for tr3 only", Duration::from_secs(20), || state.playlist_updates.load(Ordering::SeqCst) >= 1);
    let queries = state.playlist_add_queries.lock().unwrap().clone();
    assert!(queries.iter().any(|q| q.contains("playlistId=pl1") && q.contains("songIdToAdd=tr3") && !q.contains("songIdToAdd=tr1")), "expected only tr3 in queries: {queries:?}");
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn swarm_similar_on_in_attached_window_asks_server_via_player() {
    let home = Home::new();
    let (base, state) = start_server();

    let env = home.env();
    let refs: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let Outcome::Player(player) = start(&home.paths(), Path::new(env!("CARGO_BIN_EXE_chiltuipa")), &refs, "test", Limits::DEFAULT) else {
        panic!("player did not start");
    };
    drop(player);

    let mut win = Window::open(&home);
    win.wait_for("Albums");

    win.send(b":servers\r");
    win.wait_for("Music servers");
    win.send(b"a1");
    win.wait_for("Address of the server:");
    win.send(format!("{base}\r").as_bytes());
    win.wait_for("User:");
    win.send(b"user\tpass\r");
    win.wait_for("[x] Music");
    win.send(b"\r");
    win.wait_for("Added \"");
    until("player finishes syncing added server", Duration::from_secs(20), || state.playlists_gets.load(Ordering::SeqCst) >= 1);

    win.send(b"\x1b");
    win.wait_for("First Record");
    win.send(b":swarm similar on\r");
    win.wait_for("Similar artists are asked for");
    win.send(b"\x1b[Hj\r");
    win.wait_for("First Song");
    win.send(b":swarm\r");
    win.wait_for("Second Song");
    assert!(state.artist_info_gets.load(Ordering::SeqCst) >= 1, "expected getArtistInfo2 call on pretend server");
    state.stop.store(true, Ordering::SeqCst);
}

#[test]
fn screen_overwriting_wide_characters_keeps_narrow_text() {
    let mut screen = Screen::new();
    screen.feed(b"\x1b[1;1HStones  \xe5\xa4\x9c\xe3\x81\xae\xe5\xba\xad\xe5\x9c\x92");
    screen.feed(b"\x1b[1;1HFirst Record  First Band");
    let first_row = screen.text().lines().next().unwrap().to_owned();
    assert!(first_row.starts_with("First Record  First Band"), "row was: {first_row:?}");
}

#[test]
fn screen_split_multibyte_char_keeps_cursor_moves() {
    let drawing = b"\x1b[1;1H\xe2\x96\x80\x1b[2;5H\xe2\x96\x80\x1b[3;10HFirst";
    let mut whole = Screen::new();
    whole.feed(drawing);
    let expected = whole.text();

    for split in 1..drawing.len() {
        let mut screen = Screen::new();
        screen.feed(&drawing[..split]);
        screen.feed(&drawing[split..]);
        assert_eq!(screen.text(), expected, "mismatch when split at byte {split}");
    }

    let mut byte_by_byte = Screen::new();
    for b in drawing {
        byte_by_byte.feed(std::slice::from_ref(b));
    }
    assert_eq!(byte_by_byte.text(), expected, "mismatch when fed one byte at a time");
}
