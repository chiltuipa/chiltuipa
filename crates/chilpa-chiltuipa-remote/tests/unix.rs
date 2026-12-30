//! The Unix socket transport: paths, modes, refusals, rename into place, stale sockets, the
//! peer check and the start race of many windows at once.
#![cfg(unix)]

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use chilpa_chiltuipa_remote::unix::*;
use chilpa_chiltuipa_remote::*;
use proptest::prelude::*;

/// A private directory standing in for `XDG_RUNTIME_DIR`, removed afterwards.
struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("cr-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

/// The profile lock of a test: `flock` on a file, without waiting, as the `fs4` lock does.
// The file is held only so the lock lasts until the value is dropped.
#[allow(dead_code)]
struct FileLock(fs::File);

impl FileLock {
    fn try_take(path: &Path) -> Option<FileLock> {
        let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).unwrap();
        // SAFETY: the descriptor is open for the whole call.
        let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        (r == 0).then_some(FileLock(f))
    }
}

impl HoldsProfileLock for FileLock {}

/// Stands in for the lock where a test is about something else.
struct Held;
impl HoldsProfileLock for Held {}

fn mode(p: &Path) -> u32 {
    fs::symlink_metadata(p).unwrap().mode() & 0o7777
}

#[test]
fn a_long_macos_tmpdir_falls_back_to_a_short_private_place() {
    use chilpa_chiltuipa_remote::unix::macos_runtime_choice;
    let short = Path::new("/tmp/ct");
    assert_eq!(macos_runtime_choice(Some(short), 501), short);
    let long = format!("/var/folders/xx/{}/T", "a".repeat(80));
    let chosen = macos_runtime_choice(Some(Path::new(&long)), 501);
    assert_eq!(chosen, Path::new("/tmp/chiltuipa-501"));
    let socket = chosen.join("chiltuipa/default/player.sock");
    assert!(socket.as_os_str().len() + 11 <= chilpa_chiltuipa_remote::unix::MAX_SOCKET_PATH, "{}", socket.display());
    assert_eq!(macos_runtime_choice(None, 42), Path::new("/tmp/chiltuipa-42"));
}

#[test]
fn no_runtime_dir_and_bad_profiles_are_refused() {
    assert_eq!(SocketPaths::new(None, "default"), Err(TransportError::NoRuntimeDir));
    assert_eq!(SocketPaths::new(Some(Path::new("")), "default"), Err(TransportError::NoRuntimeDir));
    assert_eq!(SocketPaths::new(Some(Path::new("run/user/1")), "default"), Err(TransportError::NoRuntimeDir));
    for bad in ["", ".", "..", ".hidden", "a/b", "a b", "a\0b", "../x", "tab\t", "é", &"x".repeat(MAX_PROFILE + 1)] {
        assert_eq!(SocketPaths::new(Some(Path::new("/run/user/1000")), bad), Err(TransportError::BadProfile), "{bad:?}");
    }
    for good in ["default", "work-2", "a.b_c", &"x".repeat(MAX_PROFILE)] {
        assert!(SocketPaths::new(Some(Path::new("/r")), good).is_ok(), "{good}");
    }
}

#[test]
fn a_path_over_the_limit_is_refused_with_room_for_the_temporary_name() {
    // The longest runtime directory that still fits, then one byte more.
    let tail = format!("/{APP_DIR}/p/{SOCKET_NAME}").len();
    let fits = MAX_SOCKET_PATH - TEMP_SUFFIX_FOR_TESTS - tail;
    let ok = format!("/{}", "a".repeat(fits - 1));
    assert_eq!(ok.len(), fits);
    assert!(SocketPaths::new(Some(Path::new(&ok)), "p").is_ok());
    let too = format!("{ok}a");
    assert_eq!(SocketPaths::new(Some(Path::new(&too)), "p"), Err(TransportError::PathTooLong));
}

const TEMP_SUFFIX_FOR_TESTS: usize = 11;

proptest! {
    /// Any text as a profile: an error or a path of three fixed parts below the runtime directory.
    #[test]
    fn any_profile_is_an_error_or_stays_below_the_runtime_dir(profile in ".{0,100}") {
        let rt = Path::new("/run/user/1000");
        match SocketPaths::new(Some(rt), &profile) {
            Ok(p) => {
                prop_assert_eq!(p.socket().parent().unwrap(), p.dir());
                prop_assert_eq!(p.dir().parent().unwrap(), rt.join(APP_DIR));
                prop_assert!(p.socket().as_os_str().len() + 11 <= MAX_SOCKET_PATH);
                prop_assert!(p.socket().components().all(|c| !matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir)));
            }
            Err(e) => prop_assert!(matches!(e, TransportError::BadProfile | TransportError::PathTooLong)),
        }
    }
}

#[test]
fn directories_are_0700_and_the_socket_0600_and_no_temporary_name_is_left() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let l = Listener::bind(&paths, Policy::current(), Held).unwrap();
    assert_eq!(mode(&rt.0.join(APP_DIR)), 0o700);
    assert_eq!(mode(paths.dir()), 0o700);
    assert_eq!(mode(paths.socket()), 0o600);
    assert!(fs::symlink_metadata(paths.socket()).unwrap().file_type().is_socket());
    let names: Vec<_> = fs::read_dir(paths.dir()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from(SOCKET_NAME)]);
    // Closing removes the socket.
    l.close();
    assert!(fs::symlink_metadata(paths.socket()).is_err());
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS refuses a read time on a socket whose other end has closed (a test's way, not the program's); the player is Linux only")]
fn the_socket_is_never_seen_half_made() {
    for _ in 0..30 {
        let rt = Runtime::new();
        let paths = rt.paths("default");
        let (stop, seen) = (Arc::new(std::sync::atomic::AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let watcher = {
            let (paths, stop, seen) = (paths.clone(), stop.clone(), seen.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    if let Ok(m) = fs::symlink_metadata(paths.socket()) {
                        assert!(m.file_type().is_socket());
                        assert_eq!(m.mode() & 0o7777, 0o600, "visible with the wrong mode");
                        // And it already answers.
                        assert!(UnixStream::connect(paths.socket()).is_ok(), "visible before it listens");
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
        };
        // The directories exist before the bind so the watcher is already looking.
        paths.prepare(Policy::current()).unwrap();
        let l = Listener::bind(&paths, Policy::current(), Held).unwrap();
        while seen.load(Ordering::Relaxed) < 3 {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::Relaxed);
        watcher.join().unwrap();
        drop(l);
    }
}

#[test]
fn a_symlinked_directory_is_refused_and_not_followed_or_repaired() {
    let rt = Runtime::new();
    let elsewhere = rt.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&elsewhere, rt.0.join(APP_DIR)).unwrap();
    let paths = rt.paths("default");
    let err = Listener::bind(&paths, Policy::current(), Held).unwrap_err();
    assert_eq!(err, TransportError::Dir(DirProblem::Symlink));
    assert_eq!(mode(&elsewhere), 0o755);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(matches!(connect(&paths, Policy::current()), Err(TransportError::Dir(DirProblem::Symlink))));

    // The profile directory as a symlink.
    fs::remove_file(rt.0.join(APP_DIR)).unwrap();
    fs::create_dir(rt.0.join(APP_DIR)).unwrap();
    fs::set_permissions(rt.0.join(APP_DIR), fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&elsewhere, rt.0.join(APP_DIR).join("default")).unwrap();
    assert_eq!(Listener::bind(&paths, Policy::current(), Held).unwrap_err(), TransportError::Dir(DirProblem::Symlink));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn a_directory_open_to_others_or_not_a_directory_is_refused_and_left_as_it_is() {
    let rt = Runtime::new();
    let app = rt.0.join(APP_DIR);
    fs::create_dir(&app).unwrap();
    for m in [0o755, 0o770, 0o701, 0o707] {
        fs::set_permissions(&app, fs::Permissions::from_mode(m)).unwrap();
        let err = Listener::bind(&rt.paths("default"), Policy::current(), Held).unwrap_err();
        assert_eq!(err, TransportError::Dir(DirProblem::Mode), "{m:o}");
        assert_eq!(mode(&app), m, "the mode was changed");
    }
    fs::remove_dir(&app).unwrap();
    fs::write(&app, b"x").unwrap();
    assert_eq!(
        Listener::bind(&rt.paths("default"), Policy::current(), Held).unwrap_err(),
        TransportError::Dir(DirProblem::NotDirectory)
    );
    assert_eq!(fs::read(&app).unwrap(), b"x");
}

#[test]
fn a_directory_of_another_user_is_refused() {
    let rt = Runtime::new();
    let me = Policy::current();
    // The same directory, seen by a policy of another uid.
    let other = Policy { uid: me.uid.wrapping_add(1) };
    assert_eq!(
        Listener::bind(&rt.paths("default"), other, Held).unwrap_err(),
        TransportError::Dir(DirProblem::ForeignOwner)
    );
    // Nothing was made below it.
    assert_eq!(fs::read_dir(&rt.0).unwrap().count(), 0);
    let paths = rt.paths("default");
    let l = Listener::bind(&paths, me, Held).unwrap();
    assert_eq!(connect(&paths, other).unwrap_err(), TransportError::Dir(DirProblem::ForeignOwner));
    drop(l);
}

#[test]
fn a_stale_socket_after_a_crash_is_replaced_and_leftover_temporary_names_are_swept() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    paths.prepare(Policy::current()).unwrap();
    // A player that died: its socket file stays, nobody listens.
    drop(UnixListener::bind(paths.socket()).unwrap());
    // And one that died between bind and rename (some other pid), plus things that are not ours to remove.
    drop(UnixListener::bind(paths.dir().join("player.sock.99999")).unwrap());
    fs::write(paths.dir().join("player.sock.notapid"), b"keep").unwrap();
    fs::write(paths.dir().join("player.sock.12345"), b"keep").unwrap();
    assert_eq!(paths.probe(Policy::current()), Ok(Probe::Stale));
    assert_eq!(connect(&paths, Policy::current()).unwrap_err(), TransportError::NoPlayer);

    let l = Listener::bind(&paths, Policy::current(), Held).unwrap();
    assert_eq!(paths.probe(Policy::current()), Ok(Probe::Live));
    assert_eq!(mode(paths.socket()), 0o600);
    assert!(fs::symlink_metadata(paths.dir().join("player.sock.99999")).is_err());
    assert_eq!(fs::read(paths.dir().join("player.sock.notapid")).unwrap(), b"keep");
    assert_eq!(fs::read(paths.dir().join("player.sock.12345")).unwrap(), b"keep", "a regular file is not swept");
    let _c = connect(&paths, Policy::current()).unwrap();
    assert!(l.accept().is_ok());
}

#[test]
fn something_that_is_not_a_socket_at_the_final_name_is_not_replaced() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    paths.prepare(Policy::current()).unwrap();
    fs::write(paths.socket(), b"mine").unwrap();
    assert_eq!(Listener::bind(&paths, Policy::current(), Held).unwrap_err(), TransportError::NotOurSocket);
    assert_eq!(fs::read(paths.socket()).unwrap(), b"mine");
    assert_eq!(fs::read_dir(paths.dir()).unwrap().count(), 1, "the temporary name was left behind");
}

#[test]
fn dropping_an_old_listener_does_not_remove_the_socket_of_its_successor() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let old = Listener::bind(&paths, Policy::current(), Held).unwrap();
    // A second bind takes the name over (the first player was stopped, the lock moved on).
    let new = Listener::bind(&paths, Policy::current(), Held).unwrap();
    drop(old);
    assert_eq!(paths.probe(Policy::current()), Ok(Probe::Live));
    drop(new);
    assert_eq!(paths.probe(Policy::current()), Ok(Probe::Absent));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS refuses a read time on a socket whose other end has closed (a test's way, not the program's); the player is Linux only")]
fn a_peer_of_another_user_is_closed_and_the_listener_carries_on() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let me = Policy::current();
    let l = Listener::bind(&paths, me, Held).unwrap();
    let mut stranger = UnixStream::connect(paths.socket()).unwrap();
    // The listener is asked to treat the next connection as one from another uid.
    assert_eq!(l.accept_as(me.uid.wrapping_add(1)).unwrap_err(), TransportError::WrongPeer);
    stranger.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut b = [0u8; 1];
    assert!(matches!(std::io::Read::read(&mut stranger, &mut b), Ok(0) | Err(_)), "the stranger was kept");
    // The right user is accepted by the same listener afterwards.
    let _ok = UnixStream::connect(paths.socket()).unwrap();
    assert!(l.accept().is_ok());
}

#[test]
fn the_peer_uid_is_the_uid_of_the_connecting_process() {
    let (a, b) = UnixStream::pair().unwrap();
    let me = Policy::current().uid;
    assert_eq!(peer_uid(&a).unwrap(), me);
    assert_eq!(peer_uid(&b).unwrap(), me);
}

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

#[test]
fn many_windows_at_once_end_with_one_player_and_every_window_attached() {
    let rounds: usize = std::env::var("CHILPA_REMOTE_RACE_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    for round in 0..rounds {
        let rt = Runtime::new();
        let paths = rt.paths("default");
        fs::create_dir_all(&rt.0).unwrap();
        // The profile lock file lives beside the socket directory, as #79's does in the profile.
        let lock_path = rt.0.join("profile.lock");
        const WINDOWS: usize = 8;
        let barrier = Arc::new(Barrier::new(WINDOWS));
        let players = Arc::new(AtomicUsize::new(0));
        let accepted = Arc::new(AtomicUsize::new(0));
        let attached = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(Barrier::new(WINDOWS));
        let handles: Vec<_> = (0..WINDOWS)
            .map(|_| {
                let (paths, lock_path) = (paths.clone(), lock_path.clone());
                let (barrier, players, accepted, attached, done) =
                    (barrier.clone(), players.clone(), accepted.clone(), attached.clone(), done.clone());
                std::thread::spawn(move || {
                    let policy = Policy::current();
                    barrier.wait();
                    // 1. try to attach. 2. no player: try for the lock without waiting.
                    // 3. holder binds; the others retry the connection with a backoff.
                    let mut server = None;
                    let stream = match connect(&paths, policy) {
                        Ok(s) => s,
                        Err(TransportError::NoPlayer) => {
                            if let Some(lock) = FileLock::try_take(&lock_path) {
                                let l = Listener::bind(&paths, policy, lock).unwrap();
                                players.fetch_add(1, Ordering::SeqCst);
                                let acc = accepted.clone();
                                server = Some(std::thread::spawn(move || {
                                    let mut held = Vec::new();
                                    for _ in 0..WINDOWS {
                                        held.push(l.accept().unwrap());
                                        acc.fetch_add(1, Ordering::SeqCst);
                                    }
                                    (l, held)
                                }));
                            }
                            connect_retry(&paths, policy, Duration::from_secs(5), || {}).unwrap()
                        }
                        Err(e) => panic!("round {round}: {e}"),
                    };
                    attached.fetch_add(1, Ordering::SeqCst);
                    done.wait();
                    drop(stream);
                    if let Some(s) = server {
                        s.join().unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(players.load(Ordering::SeqCst), 1, "round {round}: players");
        assert_eq!(attached.load(Ordering::SeqCst), WINDOWS, "round {round}: windows attached");
        assert_eq!(accepted.load(Ordering::SeqCst), WINDOWS, "round {round}: accepted");
    }
}

#[test]
fn connect_retry_gives_up_after_its_time_and_stops_at_once_on_a_real_error() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let mut tries = 0;
    let t = std::time::Instant::now();
    let e = connect_retry(&paths, Policy::current(), Duration::from_millis(150), || tries += 1).unwrap_err();
    assert_eq!(e, TransportError::NoPlayer);
    assert!(tries >= 2 && t.elapsed() < Duration::from_secs(2));
    fs::create_dir(rt.0.join(APP_DIR)).unwrap(); // mode follows the umask: not 0700 on most systems
    fs::set_permissions(rt.0.join(APP_DIR), fs::Permissions::from_mode(0o755)).unwrap();
    let mut tries = 0;
    let e = connect_retry(&paths, Policy::current(), Duration::from_secs(5), || tries += 1).unwrap_err();
    assert_eq!(e, TransportError::Dir(DirProblem::Mode));
    assert_eq!(tries, 0);
}

#[test]
fn a_frame_crosses_the_socket_whole() {
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let l = Listener::bind(&paths, Policy::current(), Held).unwrap();
    let mut c = connect(&paths, Policy::current()).unwrap();
    let mut s = l.accept().unwrap();
    let hello = Message::Hello { protocol: CURRENT, build: "t".into(), client: ClientKind::Window };
    write_frame(&mut c, &hello).unwrap();
    c.flush().unwrap();
    assert_eq!(read_frame(&mut s).unwrap(), Some(hello));
    drop(c);
    assert_eq!(read_frame(&mut s).unwrap(), None);
}

#[test]
fn a_waker_ends_a_wait_in_accept_without_the_socket_path() {
    let rt = Runtime::new();
    let paths = rt.paths("wake");
    let lock = FileLock::try_take(&rt.0.join("lock")).unwrap();
    let l = Listener::bind(&paths, Policy::current(), lock).unwrap();
    let w = Arc::new(Waker::new().unwrap());
    // A connection is still handed out, then the path is removed and the waker ends the wait.
    let c = UnixStream::connect(paths.socket()).unwrap();
    assert!(l.accept_or_wake(&w).unwrap().is_some());
    drop(c);
    fs::remove_file(paths.socket()).unwrap();
    let w2 = Arc::clone(&w);
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        w2.wake();
    });
    let start = std::time::Instant::now();
    assert!(l.accept_or_wake(&w).unwrap().is_none());
    assert!(start.elapsed() < Duration::from_secs(2));
    t.join().unwrap();
    // Woken once, woken for good: a later wait returns at once.
    assert!(l.accept_or_wake(&w).unwrap().is_none());
}

/// A lock that looks, when it is released, whether the socket file is still there.
struct Probing {
    socket: PathBuf,
    socket_gone_at_release: Arc<std::sync::atomic::AtomicBool>,
    released: Arc<std::sync::atomic::AtomicBool>,
}

impl HoldsProfileLock for Probing {}

impl Drop for Probing {
    fn drop(&mut self) {
        self.socket_gone_at_release.store(fs::symlink_metadata(&self.socket).is_err(), Ordering::SeqCst);
        self.released.store(true, Ordering::SeqCst);
    }
}

#[test]
fn the_listener_removes_its_socket_before_it_releases_the_profile_lock() {
    use std::sync::atomic::AtomicBool;
    let rt = Runtime::new();
    let paths = rt.paths("default");
    let (gone, released) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let lock = Probing { socket: paths.socket().to_path_buf(), socket_gone_at_release: gone.clone(), released: released.clone() };
    let l = Listener::bind(&paths, Policy::current(), lock).unwrap();
    // The lock lives as long as the listener does.
    assert!(!released.load(Ordering::SeqCst));
    assert!(fs::symlink_metadata(paths.socket()).is_ok());
    drop(l);
    assert!(released.load(Ordering::SeqCst), "the lock was never released");
    assert!(gone.load(Ordering::SeqCst), "the lock was released while the socket file still stood");
    assert_eq!(paths.probe(Policy::current()), Ok(Probe::Absent));
}
