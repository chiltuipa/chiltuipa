//! After `:detach` the player lets go of the terminal, as an ssh session needs (#38).
//!
//! A pty is opened the way sshd opens one: a shell on the slave, the master read here. The window
//! starts, `:detach` leaves the music on, the shell exits, and reading the master must end while the
//! player is still alive. The player is then ended by the PID of its socket.
#![cfg(target_os = "linux")]

use chilpa_chiltuipa_remote::unix::SocketPaths;
use chiltuipa::player::process::PROFILE;
use chiltuipa::player::start::{peer_pid, player_runs};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Home(PathBuf);

fn home() -> Home {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("cdt-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["config", "data", "cache", "runtime", "state"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir.join("runtime"), std::fs::Permissions::from_mode(0o700)).unwrap();
    Home(dir)
}

impl Home {
    fn paths(&self) -> SocketPaths {
        SocketPaths::new(Some(&self.0.join("runtime")), PROFILE).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Ok(pid) = peer_pid(&self.paths()) {
            // SAFETY: the PID the kernel names for this test's own socket.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Master and slave of a new pty, with a size a window can draw in.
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
        let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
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
    /// A shell on the slave, as sshd starts one: its own session, the slave as the controlling terminal.
    fn start(home: &Home) -> Session {
        let (master, slave) = open_pty();
        let slave_in = slave.try_clone().unwrap();
        let slave_out = slave.try_clone().unwrap();
        let slave_err = slave.try_clone().unwrap();
        drop(slave);
        let mut command = Command::new("bash");
        command.args(["--norc", "--noprofile"]).env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LD_LIBRARY_PATH", std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default())
            .env("HOME", &home.0)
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
        String::from_utf8_lossy(&self.seen).into_owned()
    }

    fn wait_for(&mut self, word: &str) {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            self.drain();
            if self.text().contains(word) {
                return;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{}", self.text());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
        self.master.flush().unwrap();
    }

    /// True when the master ends (every holder of the slave has let go) within `wait`.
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
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.shell.kill();
        let _ = self.shell.wait();
    }
}

fn start_window(session: &mut Session, home: &Home, extra: &str) {
    let bin = env!("CARGO_BIN_EXE_chiltuipa");
    let root = home.0.display();
    let line = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 HOME={root} XDG_CONFIG_HOME={root}/config XDG_DATA_HOME={root}/data XDG_CACHE_HOME={root}/cache XDG_STATE_HOME={root}/state XDG_RUNTIME_DIR={root}/runtime TMPDIR={root} {bin} --log {root}/log {extra}\n"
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
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn still_alive(pid: i32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn end_player(pid: i32) {
    // SAFETY: the PID this test read from its own player socket.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    let until = Instant::now() + Duration::from_secs(5);
    while still_alive(pid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    if still_alive(pid) {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// PIDs of the children of `pid`, from `/proc`.
fn children_of(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    std::fs::read_to_string(path).unwrap_or_default().split_whitespace().filter_map(|p| p.parse().ok()).collect()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < until, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn leave_and_let_the_shell_go(extra: &str, ready: &str) {
    let home = home();
    let mut session = Session::start(&home);
    start_window(&mut session, &home, extra);
    session.wait_for(ready);
    session.send(b":detach\r");
    let shell = session.shell.id();
    wait_until("the shell has the prompt back", || {
        session.drain();
        children_of(shell).is_empty()
    });
    let pid = player_pid(&home);
    session.send(b"exit\r");
    let ended = session.ended_within(Duration::from_secs(5));
    let alive = still_alive(pid);
    end_player(pid);
    assert!(alive, "the player ended before the terminal was checked");
    assert!(ended, "the pty stayed open after the shell left; the player or a program it started still holds the terminal:\n{}", session.text());
}

#[test]
fn after_detach_the_pty_ends_while_the_player_lives() {
    leave_and_let_the_shell_go("--output file:", "No music yet");
}

#[test]
fn after_detach_from_keep_playing_the_pty_ends_while_the_player_lives() {
    // `--output` cannot go with music in the background: the player has its own output.
    // An empty profile shows this page when the window is ready for `:detach`.
    leave_and_let_the_shell_go("--keep-playing", "No music yet");
}
