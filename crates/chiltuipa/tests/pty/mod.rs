//! A pseudo-terminal with a pretend terminal at its far end.
//!
//! The program runs on the slave side, with a session and a controlling
//! terminal of its own, as in a real one. The master side keeps every byte it
//! writes and answers the questions it asks (what are you, what is your
//! background, can you show pictures) the way a chosen terminal would, so the
//! same binary can be tried against each of them. The state of the terminal,
//! its modes as the escape sequences set them and its termios, is read back
//! afterwards.
#![allow(dead_code)]

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the pretend terminal answers.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// XTVERSION; empty is a terminal that does not answer it.
    pub name: &'static str,
    pub kitty: bool,
    pub sixel: bool,
    /// The kitty keyboard protocol.
    pub keyboard: bool,
    /// Its background and its size in pixels.
    pub pixels: bool,
}

impl Profile {
    /// A terminal that says nothing but the two things every one says: what it
    /// is as a VT100 and that it is there. What ssh to an old machine is.
    pub const PLAIN: Profile = Profile { name: "", kitty: false, sixel: false, keyboard: false, pixels: false };
    pub const KITTY: Profile = Profile { name: "kitty(0.40.1)", kitty: true, sixel: false, keyboard: true, pixels: true };
    pub const XTERM_SIXEL: Profile = Profile { name: "XTerm(390)", kitty: false, sixel: true, keyboard: false, pixels: true };
    pub const FOOT: Profile = Profile { name: "foot(1.20.2)", kitty: false, sixel: true, keyboard: true, pixels: true };
    pub const VTE: Profile = Profile { name: "VTE(8401)", kitty: false, sixel: false, keyboard: false, pixels: true };
}

/// How to start the program.
pub struct Run {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub term: String,
    pub rows: u16,
    pub cols: u16,
    pub profile: Profile,
    /// Where the library is, when there is one.
    pub music: Option<PathBuf>,
}

impl Run {
    pub fn new() -> Run {
        Run { args: Vec::new(), env: Vec::new(), term: "xterm-256color".into(), rows: 24, cols: 80, profile: Profile::PLAIN, music: None }
    }

    pub fn term(mut self, term: &str) -> Run {
        self.term = term.into();
        self
    }

    pub fn size(mut self, rows: u16, cols: u16) -> Run {
        (self.rows, self.cols) = (rows, cols);
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> Run {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn args(mut self, args: &[&str]) -> Run {
        self.args.extend(args.iter().map(|a| a.to_string()));
        self
    }

    pub fn profile(mut self, profile: Profile) -> Run {
        self.profile = profile;
        self
    }

    /// The window, with its messages in a log of its own and the file output.
    pub fn window(self) -> Run {
        self.args(&["--output", "file:capture"])
    }

    pub fn start(self) -> Session {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!("chiltuipa-pty-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let config_dir = root.join("config/chiltuipa");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("config"), "start = albums\n").unwrap();
        let (mut master, mut slave) = (0, 0);
        let size = libc::winsize { ws_row: self.rows, ws_col: self.cols, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: two integers and a size, all alive for the call.
        assert_eq!(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &size) }, 0, "openpty");
        // SAFETY: openpty made both and nobody else owns them.
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // SAFETY: a flag on a descriptor of ours.
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let before = termios_of(master.as_raw_fd());
        let mut command = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
        command.args(&self.args).env_clear().stdin(Stdio::from(slave.try_clone().unwrap())).stdout(Stdio::from(slave.try_clone().unwrap())).stderr(Stdio::from(slave.try_clone().unwrap()));
        let r = root.display().to_string();
        for (key, value) in [
            ("PATH", std::env::var("PATH").unwrap_or_default()), ("HOME", r.clone()), ("TERM", self.term.clone()),
            ("XDG_CONFIG_HOME", format!("{r}/config")), ("XDG_DATA_HOME", format!("{r}/data")), ("XDG_CACHE_HOME", format!("{r}/cache")),
            ("XDG_STATE_HOME", format!("{r}/state")), ("TMPDIR", r.clone()),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null".into()), ("CHILPA_DEV", "1".into()), ("CHILPA_CAPTURE_REALTIME", "1".into()),
        ] {
            command.env(key, value);
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        if !self.args.iter().any(|a| a == "--log") {
            command.args(["--log", &format!("{r}/log")]);
        }
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().expect("the program starts");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        // SAFETY: duplicates of a descriptor that is open.
        let (reader, writer) = unsafe { (File::from_raw_fd(libc::dup(master.as_raw_fd())), File::from_raw_fd(libc::dup(master.as_raw_fd()))) };
        let pump = {
            let (seen, stop, profile) = (seen.clone(), stop.clone(), self.profile);
            std::thread::spawn(move || pump(reader, writer, &seen, &stop, profile))
        };
        Session { rows: self.rows as usize, cols: self.cols as usize, master, slave, child, seen, stop, pump: Some(pump), root, before }
    }
}

/// A slave kept open here holds the terminal's settings after the program is
/// gone: the last close of a pseudo-terminal resets them, which would hide a
/// terminal left in raw mode.
pub struct Session {
    rows: usize,
    cols: usize,
    master: OwnedFd,
    slave: OwnedFd,
    pub child: Child,
    seen: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
    pub root: PathBuf,
    pub before: Termios,
}

impl Session {
    pub fn pid(&self) -> i32 {
        self.child.id() as i32
    }

    pub fn send(&self, bytes: &[u8]) {
        let mut master = File::from(self.master.try_clone().unwrap());
        master.write_all(bytes).unwrap();
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: a size, alive for the call, for a terminal we own.
        assert_eq!(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size) }, 0);
    }

    pub fn signal(&self, signal: i32) {
        // SAFETY: a signal to a child of ours.
        assert_eq!(unsafe { libc::kill(self.pid(), signal) }, 0);
    }

    pub fn stream(&self) -> Vec<u8> {
        self.seen.lock().unwrap().clone()
    }

    /// What is on the screen now.
    pub fn screen(&self) -> String {
        screen(&self.stream(), self.rows, self.cols)
    }

    /// Waits until the screen shows `needle`.
    pub fn wait_screen(&mut self, needle: &str, secs: u64) {
        assert!(self.until(secs, |s| s.screen().contains(needle)), "{needle:?} is not on the screen:\n{}\n--- log:\n{}", self.screen(), self.log());
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stream()).into_owned()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }

    pub fn termios(&self) -> Termios {
        termios_of(self.slave.as_raw_fd())
    }

    fn until(&mut self, secs: u64, mut done: impl FnMut(&mut Session) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while !done(self) {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        true
    }

    /// Fails with what the program wrote and logged.
    pub fn wait_text(&mut self, needle: &str, secs: u64) {
        assert!(self.until(secs, |s| s.text().contains(needle)), "{needle:?} never came:\n{}\n--- log:\n{}", self.text().escape_debug(), self.log());
    }

    pub fn wait_log(&mut self, needle: &str, secs: u64) {
        assert!(self.until(secs, |s| s.log().contains(needle)), "{needle:?} is not in the log:\n{}\n--- output:\n{}", self.log(), self.text().escape_debug());
    }

    /// Waits for the program to end, and for the last of its output.
    pub fn wait_exit(&mut self, secs: u64) -> ExitStatus {
        let mut status = None;
        let ended = self.until(secs, |s| {
            status = s.child.try_wait().unwrap();
            status.is_some()
        });
        assert!(ended, "still running {secs} s after it was told to end:\n{}\n--- log:\n{}", self.text().escape_debug(), self.log());
        self.drain();
        status.unwrap()
    }

    /// Until nothing more has come for a moment.
    pub fn drain(&self) {
        let mut size = 0;
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let now = self.seen.lock().unwrap().len();
            if now == size {
                return;
            }
            size = now;
        }
    }

    /// Waits until the process is stopped by a signal, as a shell sees it.
    pub fn wait_stopped(&mut self, secs: u64) -> bool {
        let pid = self.pid();
        self.until(secs, |_| {
            let mut status = 0;
            // SAFETY: a child of ours; a status to write to.
            let found = unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED | libc::WNOHANG) };
            found == pid && libc::WIFSTOPPED(status)
        })
    }

    pub fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// The program is not running, or it is told once to leave.
    pub fn quit(&mut self) -> ExitStatus {
        self.send(&[0x11]);
        self.wait_exit(20)
    }

    /// The terminal as it was found: the modes the escape sequences left and
    /// the termios the kernel holds.
    /// For a run that may have ended before it drew: the same, but the alternate
    /// screen need not have been entered.
    pub fn assert_restored_if_entered(&self) {
        if modes(&self.stream()).entered {
            self.assert_restored();
        } else {
            assert_eq!(self.termios(), self.before, "termios differs from the one found (raw mode left on?)");
        }
    }

    pub fn assert_restored(&self) {
        let modes = modes(&self.stream());
        let context = || format!("{modes:?}\n{}\n--- log:\n{}", self.text().escape_debug(), self.log());
        assert!(modes.entered, "the program never entered the alternate screen, there is nothing to test:\n{}", context());
        assert!(!modes.alternate, "alternate screen left on:\n{}", context());
        assert!(!modes.cursor_hidden, "cursor left hidden:\n{}", context());
        assert!(!modes.paste, "bracketed paste left on:\n{}", context());
        assert!(modes.mouse.is_empty(), "mouse reporting left on:\n{}", context());
        assert_eq!(modes.keyboard, 0, "keyboard enhancement not popped:\n{}", context());
        assert_eq!(self.termios(), self.before, "termios differs from the one found (raw mode left on?)");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Termios {
    input: u32,
    output: u32,
    control: u32,
    local: u32,
    chars: Vec<u8>,
}

fn termios_of(fd: i32) -> Termios {
    // SAFETY: a zeroed termios is a valid value to be filled in.
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: a terminal descriptor and a termios to write to.
    assert_eq!(unsafe { libc::tcgetattr(fd, &mut t) }, 0, "tcgetattr");
    Termios { input: t.c_iflag, output: t.c_oflag, control: t.c_cflag, local: t.c_lflag, chars: t.c_cc.to_vec() }
}

fn pump(mut reader: File, mut writer: File, seen: &Mutex<Vec<u8>>, stop: &AtomicBool, profile: Profile) {
    let mut answered = HashSet::new();
    let mut buffer = [0u8; 8192];
    while !stop.load(Ordering::Relaxed) {
        let mut wait = libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd, alive for the call.
        if unsafe { libc::poll(&mut wait, 1, 50) } <= 0 {
            continue;
        }
        let Ok(read @ 1..) = reader.read(&mut buffer) else { continue };
        let replies = {
            let mut all = seen.lock().unwrap();
            all.extend_from_slice(&buffer[..read]);
            answers(&all, &mut answered, profile)
        };
        if !replies.is_empty() {
            let _ = writer.write_all(&replies);
        }
    }
}

/// What the terminal says to the questions in `asked`, in the order they were
/// asked, each once.
fn answers(asked: &[u8], answered: &mut HashSet<usize>, profile: Profile) -> Vec<u8> {
    let da = if profile.sixel { "\x1b[?64;1;2;4;6;9;15;22c" } else if profile.pixels { "\x1b[?62;22c" } else { "\x1b[?1;2c" };
    let name = format!("\x1bP>|{}\x1b\\", profile.name);
    let background = "\x1b]11;rgb:1e1e/1e1e/2020\x1b\\";
    let kitty = "\x1b_Gi=31;OK\x1b\\";
    let questions: [(&str, Option<&str>); 11] = [
        ("\x1b[>0q", (!profile.name.is_empty()).then_some(&name)),
        ("\x1b]11;?\x1b\\", profile.pixels.then_some(background)),
        ("\x1b]11;?\x07", profile.pixels.then_some(background)),
        ("\x1b[14t", profile.pixels.then_some("\x1b[4;480;800t")),
        ("\x1b[18t", profile.pixels.then_some("\x1b[8;24;80t")),
        ("\x1b[16t", profile.pixels.then_some("\x1b[6;20;10t")),
        ("\x1b[?u", profile.keyboard.then_some("\x1b[?0u")),
        ("\x1b[c", Some(da)),
        ("\x1b[5n", Some("\x1b[0n")),
        ("\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\", profile.kitty.then_some(kitty)),
        ("\x1b[6n", Some("\x1b[1;1R")),
    ];
    let mut found = Vec::new();
    for (question, reply) in questions {
        let mut from = 0;
        while let Some(at) = find(&asked[from..], question.as_bytes()) {
            let at = from + at;
            from = at + question.len();
            if answered.insert(at) {
                if let Some(reply) = reply {
                    found.push((at, reply.to_string()));
                }
            }
        }
    }
    found.sort();
    found.into_iter().flat_map(|(_, reply)| reply.into_bytes()).collect()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The terminal's modes as the escape sequences in a stream leave them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// Whether the alternate screen was entered at all.
    pub entered: bool,
    pub alternate: bool,
    pub cursor_hidden: bool,
    pub paste: bool,
    pub mouse: BTreeSet<u32>,
    /// The depth of the keyboard protocol's stack.
    pub keyboard: u32,
    pub pushes: u32,
}

pub fn modes(stream: &[u8]) -> Modes {
    let mut modes = Modes::default();
    for (body, last) in csi(stream) {
        let numbers = |skip: usize| body[skip..].split(|b| *b == b';').map(|n| std::str::from_utf8(n).ok().and_then(|n| n.parse::<u32>().ok()));
        match (body.first(), last) {
            (Some(b'?'), b'h' | b'l') => {
                let on = last == b'h';
                for mode in numbers(1).flatten() {
                    match mode {
                        47 | 1047 | 1049 => {
                            modes.alternate = on;
                            modes.entered |= on;
                        }
                        25 => modes.cursor_hidden = !on,
                        2004 => modes.paste = on,
                        9 | 1000..=1006 | 1015 | 1016 => {
                            if on { modes.mouse.insert(mode); } else { modes.mouse.remove(&mode); }
                        }
                        _ => {}
                    }
                }
            }
            (Some(b'>'), b'u') => {
                modes.keyboard += 1;
                modes.pushes += 1;
            }
            (Some(b'<'), b'u') => modes.keyboard = modes.keyboard.saturating_sub(numbers(1).flatten().next().unwrap_or(1)),
            _ => {}
        }
    }
    modes
}

/// Every CSI sequence of a stream: what is between the introducer and the
/// final byte, and the final byte.
pub fn csi(stream: &[u8]) -> Vec<(&[u8], u8)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < stream.len() {
        if stream[at] == 0x1b && stream[at + 1] == b'[' {
            let mut end = at + 2;
            while end < stream.len() && !(0x40..=0x7e).contains(&stream[end]) {
                end += 1;
            }
            if end >= stream.len() {
                break;
            }
            found.push((&stream[at + 2..end], stream[end]));
            at = end;
        }
        at += 1;
    }
    found
}

/// Whether any text is drawn in a color: the foreground or background set to
/// something. Bold, reverse and the default colors are not.
pub fn colored(stream: &[u8]) -> bool {
    csi(stream).iter().any(|(body, last)| {
        *last == b'm' && std::str::from_utf8(body).is_ok_and(|body| body.split([';', ':']).filter_map(|n| n.parse::<u32>().ok()).any(|n| matches!(n, 30..=38 | 40..=48 | 90..=97 | 100..=107)))
    })
}

/// What in a stream is neither an ordinary CSI sequence nor the program's one
/// question in the form of OSC 11: operating system commands, device control
/// strings, application commands and every other escape.
pub fn foreign(stream: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < stream.len() {
        if stream[at] != 0x1b {
            at += 1;
            continue;
        }
        let next = stream.get(at + 1).copied();
        match next {
            Some(b'[') => at += 2,
            Some(introducer @ (b']' | b'P' | b'_' | b'^' | b'X')) => {
                let start = at;
                at += 2;
                while at < stream.len() && stream[at] != 0x07 && !(stream[at] == 0x1b && stream.get(at + 1) == Some(&b'\\')) {
                    at += 1;
                }
                let body = &stream[start + 2..at.min(stream.len())];
                at += if stream.get(at) == Some(&0x1b) { 2 } else { 1 };
                // The program's own: the question for the background, and kitty's query and its goodbye.
                let own = (introducer == b']' && body == b"11;?") || (introducer == b'_' && body.starts_with(b"G") && (find(body, b"a=q").is_some() || find(body, b"a=d").is_some()));
                if !own {
                    found.push(format!("ESC {} {:?}", introducer as char, String::from_utf8_lossy(body)));
                }
            }
            other => {
                found.push(format!("ESC {:?}", other.map(char::from)));
                at += 2;
            }
        }
    }
    found
}

pub fn root_of(path: &Path) -> String {
    path.display().to_string()
}

/// tmux is a terminal with a terminal inside: the pseudo-terminal of a pane.
pub struct Pane {
    pub socket: PathBuf,
}

impl Pane {
    pub fn tmux(&self, args: &[&str]) -> std::process::Output {
        Command::new("tmux").arg("-S").arg(&self.socket).args(args).output().expect("tmux is needed for this test")
    }

    pub fn keys(&self, keys: &[&str]) {
        let mut args = vec!["send-keys", "-t", "chilpa"];
        args.extend(keys);
        assert!(self.tmux(&args).status.success());
    }

    pub fn screen(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned()
    }

    pub fn wait(&self, word: &str) -> String {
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

    /// What tmux has of the pane: the alternate screen, the cursor, mouse
    /// reporting, as 1 or 0 (tmux 3.4 has no format for bracketed paste).
    pub fn flags(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["display-message", "-p", "-t", "chilpa", "#{alternate_on}|#{cursor_flag}|#{mouse_any_flag}"]).stdout).trim().to_string()
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = Command::new("tmux").arg("-S").arg(&self.socket).arg("kill-server").output();
    }
}

/// The text on a screen of a given size after a stream: cursor addressing,
/// erasing and printing, enough for a program that redraws only what changed.
/// Colors, modes and everything else are skipped.
pub fn screen(stream: &[u8], rows: usize, cols: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    let mut grid = vec![vec![' '; cols.max(1)]; rows.max(1)];
    let (mut row, mut col) = (0usize, 0usize);
    let text = String::from_utf8_lossy(stream);
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '\x1b' if chars.get(at + 1) == Some(&'[') => {
                let mut end = at + 2;
                while end < chars.len() && !('\u{40}'..='\u{7e}').contains(&chars[end]) {
                    end += 1;
                }
                let Some(&last) = chars.get(end) else { break };
                let body: String = chars[at + 2..end].iter().collect();
                let numbers: Vec<usize> = body.split(';').map(|n| n.parse().unwrap_or(0)).collect();
                let first = |default: usize| numbers.first().copied().filter(|n| *n > 0).unwrap_or(default);
                if !body.starts_with(['?', '>', '<', '=']) {
                    match last {
                        'H' | 'f' => {
                            row = first(1).saturating_sub(1).min(grid.len() - 1);
                            col = numbers.get(1).copied().filter(|n| *n > 0).unwrap_or(1).saturating_sub(1).min(grid[0].len() - 1);
                        }
                        'A' => row = row.saturating_sub(first(1)),
                        'B' => row = (row + first(1)).min(grid.len() - 1),
                        'C' => col = (col + first(1)).min(grid[0].len() - 1),
                        'D' => col = col.saturating_sub(first(1)),
                        'G' => col = first(1).saturating_sub(1).min(grid[0].len() - 1),
                        'K' => {
                            let (from, to) = match numbers[0] { 1 => (0, col + 1), 2 => (0, grid[0].len()), _ => (col, grid[0].len()) };
                            let width = grid[0].len();
                            grid[row][from..to.min(width)].fill(' ');
                        }
                        'J' => {
                            if numbers[0] == 2 || numbers[0] == 3 {
                                grid.iter_mut().for_each(|line| line.fill(' '));
                            } else {
                                grid[row][col..].fill(' ');
                                grid.iter_mut().skip(row + 1).for_each(|line| line.fill(' '));
                            }
                        }
                        _ => {}
                    }
                }
                at = end;
            }
            // Other escapes (OSC, DCS, APC) are skipped to their end.
            '\x1b' => {
                at += 1;
                if matches!(chars.get(at), Some(']' | 'P' | '_' | '^' | 'X')) {
                    while at < chars.len() && chars[at] != '\x07' && !(chars[at] == '\x1b' && chars.get(at + 1) == Some(&'\\')) {
                        at += 1;
                    }
                    if chars.get(at) == Some(&'\x1b') {
                        at += 1;
                    }
                }
            }
            '\r' => col = 0,
            '\n' => row = (row + 1).min(grid.len() - 1),
            c if c.is_control() => {}
            c => {
                let width = c.width().unwrap_or(0);
                if width > 0 && col + width <= grid[0].len() {
                    grid[row][col] = c;
                    for blank in 1..width {
                        grid[row][col + blank] = '\0';
                    }
                    col += width;
                }
            }
        }
        at += 1;
    }
    grid.iter().map(|line| line.iter().filter(|c| **c != '\0').collect::<String>().trim_end().to_string()).collect::<Vec<_>>().join("\n")
}

impl Session {
    /// Waits until the screen no longer shows `needle`.
    pub fn wait_gone(&mut self, needle: &str, secs: u64) {
        assert!(self.until(secs, |s| !s.screen().contains(needle)), "{needle:?} is still on the screen:\n{}", self.screen());
    }
}

impl Pane {
    pub fn wait_gone(&self, word: &str) {
        let until = Instant::now() + Duration::from_secs(40);
        while self.screen().contains(word) {
            assert!(Instant::now() < until, "{word:?} never went:\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
