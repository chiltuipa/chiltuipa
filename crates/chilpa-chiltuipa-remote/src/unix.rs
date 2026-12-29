//! The Unix socket transport: where the socket lives, who may reach it, and how it comes into
//! being so that no client ever sees it half made.
//!
//! # Layout
//!
//! `$XDG_RUNTIME_DIR/chiltuipa/<profile>/player.sock`. Both directories are 0700 and owned by the
//! user, the socket is 0600, and every accepted connection is checked against the user's uid
//! (`SO_PEERCRED` on Linux, `getpeereid` elsewhere). There is no network port. Without
//! `XDG_RUNTIME_DIR`, or when the path would pass the limit of `sockaddr_un`, there is no
//! transport and the caller runs as one process. On macOS, where `XDG_RUNTIME_DIR` is unset,
//! `TMPDIR` is used when the path still fits, otherwise `/tmp/chiltuipa-<uid>`.
//!
//! # Start order
//!
//! Lock first, socket second. The caller takes the profile lock without waiting (a type that
//! holds it implements [`HoldsProfileLock`]); only then does [`Listener::bind`] bind
//! `player.sock.<pid>`, set its mode and `rename` it over `player.sock`. A stale socket from a
//! crash is replaced by that rename and by nothing else, so only while the lock is held, and a
//! client sees either no socket, the old dead one, or the finished new one.
//!
//! # Refuse, never repair
//!
//! A directory that is a symlink, is not a directory, belongs to someone else or is open to
//! group or others is refused with [`TransportError::Dir`] and left as it is. Nothing here
//! changes the mode or owner of something it did not create.
//!
//! Errors carry no path (the player's log is the one place paths go).

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Name of the directory below the runtime directory.
pub const APP_DIR: &str = "chiltuipa";
/// Name of the socket.
pub const SOCKET_NAME: &str = "player.sock";
/// Longest profile name, in bytes.
pub const MAX_PROFILE: usize = 64;
/// Longest socket path `sockaddr_un` holds on this system, without the closing zero.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub const MAX_SOCKET_PATH: usize = 107;
/// Longest socket path `sockaddr_un` holds on this system, without the closing zero.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub const MAX_SOCKET_PATH: usize = 103;

/// Longest suffix of the temporary name: `.` and the 10 digits of a 32-bit pid.
const TEMP_SUFFIX: usize = 11;

/// What went wrong in the transport. The window turns each into a line through `t()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    /// `XDG_RUNTIME_DIR` is not set, empty or not an absolute path.
    NoRuntimeDir,
    /// The profile name is empty, too long or holds a character outside `A-Z a-z 0-9 . _ -`
    /// (or starts with a dot).
    BadProfile,
    /// The path, or the temporary name made from it, would not fit in `sockaddr_un`.
    PathTooLong,
    /// A directory on the way is not safe; it is left as it is.
    Dir(DirProblem),
    /// `player.sock` exists and is not a socket of this user.
    NotOurSocket,
    /// A connection came from another user, or the server is another user's.
    WrongPeer,
    /// Nothing is listening: the socket is missing or stale.
    NoPlayer,
    /// An I/O error (its kind only; the text may hold a path).
    Io(io::ErrorKind),
}

/// Why a directory is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirProblem {
    Symlink,
    NotDirectory,
    ForeignOwner,
    /// Open to group or others (mode has bits in 0o077).
    Mode,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportError::NoRuntimeDir => f.write_str("no runtime directory"),
            TransportError::BadProfile => f.write_str("profile name is not usable in a path"),
            TransportError::PathTooLong => f.write_str("socket path is too long"),
            TransportError::Dir(DirProblem::Symlink) => f.write_str("socket directory is a symlink"),
            TransportError::Dir(DirProblem::NotDirectory) => f.write_str("socket directory is not a directory"),
            TransportError::Dir(DirProblem::ForeignOwner) => f.write_str("socket directory belongs to another user"),
            TransportError::Dir(DirProblem::Mode) => f.write_str("socket directory is open to other users"),
            TransportError::NotOurSocket => f.write_str("the socket path holds something that is not our socket"),
            TransportError::WrongPeer => f.write_str("peer is another user"),
            TransportError::NoPlayer => f.write_str("no player is listening"),
            TransportError::Io(kind) => write!(f, "i/o error: {kind}"),
        }
    }
}

impl std::error::Error for TransportError {}

impl From<io::Error> for TransportError {
    fn from(e: io::Error) -> Self {
        TransportError::Io(e.kind())
    }
}

/// `Result` of the transport.
pub type Result<T> = std::result::Result<T, TransportError>;

/// Whose connections are accepted. The uid is a field so that a test can stand in for a
/// foreign user; the program uses [`Policy::current`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub uid: u32,
}

impl Policy {
    /// The effective user of this process.
    pub fn current() -> Self {
        // SAFETY: geteuid has no arguments and cannot fail.
        Policy { uid: unsafe { libc::geteuid() } }
    }
}

/// Marker for a guard that holds the profile lock of the player (the `fs4` file lock of the
/// profile, taken without waiting). [`Listener::bind`] asks for one, so the order "lock, then
/// socket" cannot be skipped by accident, and the listener keeps it until the socket is gone.
/// Implement it only for a value that releases the lock
/// when dropped.
pub trait HoldsProfileLock {}

/// Where the socket of one profile lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketPaths {
    app_dir: PathBuf,
    profile_dir: PathBuf,
    socket: PathBuf,
    runtime: PathBuf,
}

impl SocketPaths {
    /// From the environment: `XDG_RUNTIME_DIR` and the profile name. On macOS, where that
    /// variable is unset, a private directory short enough for `sockaddr_un` (see [`macos_runtime_choice`]).
    pub fn from_env(profile: &str) -> Result<Self> {
        match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(runtime) => Self::new(Some(Path::new(&runtime)), profile),
            None => {
                #[cfg(target_os = "macos")]
                {
                    let runtime = macos_runtime()?;
                    Self::new(Some(&runtime), profile)
                }
                #[cfg(not(target_os = "macos"))]
                Self::new(None, profile)
            }
        }
    }

    /// The paths below `runtime` for `profile`; nothing is touched on disk.
    pub fn new(runtime: Option<&Path>, profile: &str) -> Result<Self> {
        let runtime = match runtime {
            Some(p) if p.is_absolute() && !p.as_os_str().is_empty() => p,
            _ => return Err(TransportError::NoRuntimeDir),
        };
        check_profile(profile)?;
        let app_dir = runtime.join(APP_DIR);
        let profile_dir = app_dir.join(profile);
        let socket = profile_dir.join(SOCKET_NAME);
        // The temporary name is the longest thing bound; it must fit as well.
        if socket.as_os_str().len() + TEMP_SUFFIX > MAX_SOCKET_PATH {
            return Err(TransportError::PathTooLong);
        }
        Ok(SocketPaths { app_dir, profile_dir, socket, runtime: runtime.to_path_buf() })
    }

    /// The path of `player.sock`.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The directory of the profile (`.../chiltuipa/<profile>`).
    pub fn dir(&self) -> &Path {
        &self.profile_dir
    }

    /// The runtime directory the paths are below.
    pub fn runtime(&self) -> &Path {
        &self.runtime
    }

    fn temp(&self) -> PathBuf {
        self.profile_dir.join(format!("{SOCKET_NAME}.{}", std::process::id()))
    }

    /// Creates the two directories with mode 0700 where they are missing, then checks all three
    /// (runtime, app, profile). A directory that is wrong is refused, never changed.
    pub fn prepare(&self, policy: Policy) -> Result<()> {
        check_dir(&self.runtime, policy)?;
        for dir in [&self.app_dir, &self.profile_dir] {
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            check_dir(dir, policy)?;
        }
        Ok(())
    }

    /// The same checks as [`SocketPaths::prepare`] without creating anything, for a client.
    /// A missing directory means no player.
    pub fn check(&self, policy: Policy) -> Result<()> {
        for dir in [&self.runtime, &self.app_dir, &self.profile_dir] {
            check_dir(dir, policy)?;
        }
        Ok(())
    }

    /// Whether something answers on the socket.
    pub fn probe(&self, policy: Policy) -> Result<Probe> {
        self.check(policy).or_else(|e| match e {
            TransportError::Io(io::ErrorKind::NotFound) => Ok(()),
            e => Err(e),
        })?;
        match UnixStream::connect(&self.socket) {
            Ok(s) => {
                check_peer(&s, policy)?;
                Ok(Probe::Live)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Probe::Absent),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(Probe::Stale),
            Err(e) => Err(e.into()),
        }
    }
}

/// What [`SocketPaths::probe`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// A player of this user answers.
    Live,
    /// A socket file nobody listens on (a crash left it).
    Stale,
    /// No socket file.
    Absent,
}

fn check_profile(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_PROFILE
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok { Ok(()) } else { Err(TransportError::BadProfile) }
}

fn check_dir(dir: &Path, policy: Policy) -> Result<()> {
    let m = fs::symlink_metadata(dir)?;
    if m.file_type().is_symlink() {
        return Err(TransportError::Dir(DirProblem::Symlink));
    }
    if !m.is_dir() {
        return Err(TransportError::Dir(DirProblem::NotDirectory));
    }
    if m.uid() != policy.uid {
        return Err(TransportError::Dir(DirProblem::ForeignOwner));
    }
    if m.mode() & 0o077 != 0 {
        return Err(TransportError::Dir(DirProblem::Mode));
    }
    Ok(())
}

/// The uid of the process at the other end of a connection.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    peer_uid_fd(stream.as_raw_fd())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn peer_uid_fd(fd: std::os::unix::io::RawFd) -> io::Result<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for the call and `len` is the size of `cred`.
    let r = unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if r == 0 { Ok(cred.uid) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn peer_uid_fd(fd: std::os::unix::io::RawFd) -> io::Result<u32> {
    let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
    // SAFETY: both out pointers are valid for the call.
    let r = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
    if r == 0 { Ok(uid) } else { Err(io::Error::last_os_error()) }
}

fn check_peer(stream: &UnixStream, policy: Policy) -> Result<()> {
    if peer_uid(stream)? == policy.uid { Ok(()) } else { Err(TransportError::WrongPeer) }
}

/// Connects to the player of a profile. The directories are checked first, and the server has
/// to be the same user. `NoPlayer` means no socket or a stale one: the caller starts a player.
pub fn connect(paths: &SocketPaths, policy: Policy) -> Result<UnixStream> {
    match paths.check(policy) {
        Err(TransportError::Io(io::ErrorKind::NotFound)) => return Err(TransportError::NoPlayer),
        r => r?,
    }
    match UnixStream::connect(paths.socket()) {
        Ok(s) => {
            check_peer(&s, policy)?;
            Ok(s)
        }
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => {
            Err(TransportError::NoPlayer)
        }
        Err(e) => Err(e.into()),
    }
}

/// [`connect`] again and again with a growing pause (10 ms, doubling to 200 ms) for up to
/// `total`, for a window that has just started a player. `between` runs before every pause
/// (a test counts attempts with it). Any error but `NoPlayer` ends it at once.
pub fn connect_retry(
    paths: &SocketPaths,
    policy: Policy,
    total: Duration,
    mut between: impl FnMut(),
) -> Result<UnixStream> {
    let start = Instant::now();
    let mut pause = Duration::from_millis(10);
    loop {
        match connect(paths, policy) {
            Err(TransportError::NoPlayer) if start.elapsed() < total => {
                between();
                std::thread::sleep(pause.min(total.saturating_sub(start.elapsed())));
                pause = (pause * 2).min(Duration::from_millis(200));
            }
            r => return r,
        }
    }
}

/// The listening socket of the player, in place under `player.sock`. It owns the profile lock it
/// was bound under: dropping it removes the socket file first and releases the lock after, so a
/// successor that takes the lock never has its own socket removed by this one.
pub struct Listener {
    inner: UnixListener,
    paths: SocketPaths,
    policy: Policy,
    ino: (u64, u64),
    // Last field: fields drop in order, after `Drop::drop` has removed the socket.
    _lock: Box<dyn HoldsProfileLock + Send + Sync>,
}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").field("paths", &self.paths).finish_non_exhaustive()
    }
}

impl Listener {
    /// Binds the socket of a profile. `lock` is the held profile lock (see the module
    /// docs). The directories are made or checked, leftovers of a crash (`player.sock.<pid>`
    /// sockets of this user) are removed, and the socket is bound under a temporary name,
    /// set to 0600 and renamed into place. The listener takes the lock over and releases it only
    /// after its socket file is removed (on drop). When `bind` fails, the lock is dropped with
    /// the error: a caller that must go on holding it binds only after it has no other use for it.
    pub fn bind<L: HoldsProfileLock + Send + Sync + 'static>(paths: &SocketPaths, policy: Policy, lock: L) -> Result<Listener> {
        paths.prepare(policy)?;
        sweep_temps(paths, policy)?;
        // What stands at the final name must be a socket of this user (a stale one) or nothing.
        match fs::symlink_metadata(paths.socket()) {
            Ok(m) if m.file_type().is_socket() && m.uid() == policy.uid => {}
            Ok(_) => return Err(TransportError::NotOurSocket),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let temp = paths.temp();
        let inner = UnixListener::bind(&temp)?;
        let finish = || -> Result<(u64, u64)> {
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
            let m = fs::symlink_metadata(&temp)?;
            fs::rename(&temp, paths.socket())?;
            Ok((m.dev(), m.ino()))
        };
        match finish() {
            Ok(ino) => Ok(Listener { inner, paths: paths.clone(), policy, ino, _lock: Box::new(lock) }),
            Err(e) => {
                let _ = fs::remove_file(&temp);
                Err(e)
            }
        }
    }

    /// Waits for a connection from the same user. A connection from another user is closed and
    /// `WrongPeer` returned; the caller carries on accepting.
    ///
    /// This is one accept and nothing more. What a loop around it must do is owned by the player
    /// host (`chilpa-chiltuipa-tui-player`, `host.rs` and `clients.rs`), not by this crate: at most 16
    /// windows at once (`MAX_CLIENTS`, the next is sent `Refused` and closed); a window must say
    /// `Hello` within 5 s (`HELLO_TIMEOUT`) or is closed, since a stream accepted here has no read
    /// timeout of its own; on an error other than `WrongPeer`, `Interrupted` or `ConnectionAborted`
    /// (no descriptors, no memory) log it once, wait 100 ms doubling to 5 s, reset on a success,
    /// and never end the host. A loop that skips this spins on `EMFILE`.
    pub fn accept(&self) -> Result<UnixStream> {
        self.accept_as(self.policy.uid)
    }

    /// [`Listener::accept`] for peers of the given uid (a test stands in for a stranger with it).
    #[doc(hidden)]
    pub fn accept_as(&self, uid: u32) -> Result<UnixStream> {
        let (stream, _) = self.inner.accept()?;
        // Accepted sockets are blocking whatever the listener is.
        stream.set_nonblocking(false)?;
        check_peer(&stream, Policy { uid })?;
        Ok(stream)
    }

    /// Makes `accept` return `Io(WouldBlock)` instead of waiting.
    pub fn set_nonblocking(&self, on: bool) -> Result<()> {
        self.inner.set_nonblocking(on).map_err(Into::into)
    }

    /// Where the socket is.
    pub fn paths(&self) -> &SocketPaths {
        &self.paths
    }

    /// Removes the socket file now (a clean exit). Dropping does the same.
    pub fn close(self) {}
}


/// A way to wake a thread that waits in [`Listener::accept_or_wake`], without touching the
/// socket path (which may be gone). It is a pipe: portable, and `poll` waits on it together with
/// the listener. Cheap to share behind an `Arc`.
#[derive(Debug)]
pub struct Waker {
    read: std::os::unix::io::OwnedFd,
    write: std::os::unix::io::OwnedFd,
}

impl Waker {
    pub fn new() -> io::Result<Waker> {
        use std::os::unix::io::{FromRawFd, OwnedFd};
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` has room for the two descriptors pipe(2) writes.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: pipe(2) just made both descriptors and nothing else owns them.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        for fd in [&read, &write] {
            let raw = fd.as_raw_fd();
            // SAFETY: fcntl on a descriptor this function owns; flags only.
            let ok = unsafe {
                let fl = libc::fcntl(raw, libc::F_GETFL);
                libc::fcntl(raw, libc::F_SETFL, fl | libc::O_NONBLOCK) != -1
                    && libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) != -1
            };
            if !ok {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Waker { read, write })
    }

    /// Makes every wait on this waker return, now and from now on. Never blocks.
    pub fn wake(&self) {
        let byte = 1u8;
        // SAFETY: writes one byte from a valid buffer to a descriptor this value owns. A full
        // pipe (EAGAIN) already means "woken", so the result is not needed.
        let _ = unsafe { libc::write(self.write.as_raw_fd(), (&byte as *const u8).cast(), 1) };
    }
}

impl Listener {
    /// Waits for a connection from the same user, or for `waker`: `Ok(None)` means woken. The
    /// listener is made non-blocking by this call. Errors are as for [`Listener::accept`].
    pub fn accept_or_wake(&self, waker: &Waker) -> Result<Option<UnixStream>> {
        self.inner.set_nonblocking(true)?;
        loop {
            let mut fds = [
                libc::pollfd { fd: waker.read.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.inner.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: `fds` is a valid array of two pollfd for the length given.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e.into());
            }
            if fds[0].revents != 0 {
                return Ok(None);
            }
            if fds[1].revents != 0 {
                match self.accept_as(self.policy.uid) {
                    Err(TransportError::Io(io::ErrorKind::WouldBlock)) => {}
                    r => return r.map(Some),
                }
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Only the file this listener made: a newer player may already have renamed its own over it.
        if let Ok(m) = fs::symlink_metadata(self.paths.socket()) {
            if m.file_type().is_socket() && (m.dev(), m.ino()) == self.ino {
                let _ = fs::remove_file(self.paths.socket());
            }
        }
    }
}

/// Removes `player.sock.<digits>` sockets of this user: what a player that crashed between
/// bind and rename leaves. Safe because the profile lock is held, so no other player is
/// between those two steps.
fn sweep_temps(paths: &SocketPaths, policy: Policy) -> Result<()> {
    let prefix = format!("{SOCKET_NAME}.");
    for entry in fs::read_dir(paths.dir())? {
        let entry = entry?;
        let name = entry.file_name();
        if !is_temp_name(&name, &prefix) {
            continue;
        }
        let m = fs::symlink_metadata(entry.path())?;
        if m.file_type().is_socket() && m.uid() == policy.uid {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn is_temp_name(name: &OsStr, prefix: &str) -> bool {
    let Some(name) = name.to_str() else { return false };
    match name.strip_prefix(prefix) {
        Some(rest) => !rest.is_empty() && rest.len() <= 10 && rest.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

/// Picks the macOS runtime directory: `TMPDIR` when the socket path still fits, otherwise
/// `/tmp/chiltuipa-<uid>`. `TMPDIR` on macOS is already private (0700) but often long
/// (`/var/folders/.../T/`); a test that adds folders under it can pass `sockaddr_un`.
/// `/tmp` is world-writable, so the fallback is a directory of this user, 0700, never a symlink.
pub fn macos_runtime_choice(tmpdir: Option<&Path>, uid: u32) -> PathBuf {
    if let Some(tmp) = tmpdir.filter(|p| p.is_absolute() && !p.as_os_str().is_empty()) {
        if SocketPaths::new(Some(tmp), "default").is_ok() {
            return tmp.to_path_buf();
        }
    }
    PathBuf::from(format!("/tmp/chiltuipa-{uid}"))
}

/// The macOS runtime directory of this process, made if it is missing.
#[cfg(target_os = "macos")]
pub fn macos_runtime() -> Result<PathBuf> {
    // SAFETY: geteuid has no arguments.
    let uid = unsafe { libc::geteuid() };
    let tmp = std::env::var_os("TMPDIR");
    let dir = macos_runtime_choice(tmp.as_deref().map(Path::new), uid);
    if dir.starts_with("/tmp/chiltuipa-") {
        make_private_dir(&dir, uid)?;
    }
    Ok(dir)
}

#[cfg(target_os = "macos")]
fn make_private_dir(dir: &Path, uid: u32) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    check_dir(dir, Policy { uid })
}
