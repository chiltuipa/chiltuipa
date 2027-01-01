//! The cross-user socket refusal test, kept in its own binary so its `Command::new("sudo")`
//! calls cannot share a listening descriptor across `fork()`/`clone(CLONE_VM)` with the
//! stale-socket probe test in `tests/unix.rs`.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};

/// A private directory standing in for `XDG_RUNTIME_DIR`, removed afterwards.
struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("cr-peer-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        Runtime(p)
    }
    fn paths(&self, profile: &str) -> SocketPaths {
        SocketPaths::new(Some(&self.0), profile).unwrap()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Stands in for the lock where a test is about something else.
struct Held;
impl HoldsProfileLock for Held {}

/// A second user must not open the socket. `getpeereid` is the check off Linux; `SO_PEERCRED` on
/// Linux. Skipped when this machine cannot run a command as `nobody`.
#[test]
fn a_second_user_cannot_open_the_socket() {
    let can = std::process::Command::new("sudo")
        .args(["-n", "-u", "nobody", "true"])
        .stderr(std::process::Stdio::null())
        .status();
    if !matches!(can, Ok(s) if s.success()) {
        return;
    }
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let listener = Listener::bind(&paths, Policy::current(), Held).unwrap();
    let path = paths.socket().to_string_lossy().into_owned();
    let script = format!("import socket; s=socket.socket(socket.AF_UNIX); s.connect({path:?})");
    let out = std::process::Command::new("sudo").args(["-n", "-u", "nobody", "python3", "-c", &script]).output().unwrap();
    assert!(!out.status.success(), "nobody opened the socket");
    // The owner still can, and the listener takes that connection.
    let _ours = UnixStream::connect(paths.socket()).unwrap();
    assert!(listener.accept().is_ok());
}
