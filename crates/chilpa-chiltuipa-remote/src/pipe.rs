//! The named-pipe transport on Windows: where the pipe lives, who may open it, and how a
//! connection is accepted so that only the same user is taken.
//!
//! # Layout
//!
//! `\\.\pipe\chiltuipa-<sid>-<profile>`. The pipe's security descriptor allows that user only,
//! remote clients are rejected, and the first instance is created with
//! `FILE_FLAG_FIRST_PIPE_INSTANCE` so a squatter cannot take the name first. There is no
//! network port.
//!
//! # Peer check
//!
//! On accept the client's process id is read and that process's user SID must match. After the
//! first bytes the server impersonates the client and checks the thread SID, which does not
//! depend on a process id that could be reused. The client checks the server's process SID
//! the same way.
//!
//! Errors carry no path.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, RevertToSelf, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    ImpersonateNamedPipeClient, SetNamedPipeHandleState, WaitNamedPipeW, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, OpenThreadToken, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Name of the directory below the runtime directory (kept for the same API as Unix).
pub const APP_DIR: &str = "chiltuipa";
/// Name of the socket (the last part of the pipe name).
pub const SOCKET_NAME: &str = "player.sock";
/// Longest profile name, in bytes.
pub const MAX_PROFILE: usize = 64;

const PIPE_BUF: u32 = 64 * 1024;

/// What went wrong in the transport. The window turns each into a line through `t()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    NoRuntimeDir,
    BadProfile,
    PathTooLong,
    Dir(DirProblem),
    NotOurSocket,
    WrongPeer,
    NoPlayer,
    Io(io::ErrorKind),
}

/// Why a directory is refused. Named pipes have no directory; the variants stay so the
/// window's sentences stay the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirProblem {
    Symlink,
    NotDirectory,
    ForeignOwner,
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

pub type Result<T> = std::result::Result<T, TransportError>;

/// Whose connections are accepted. The uid is unused on Windows; the SID of this user is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub uid: u32,
}

impl Policy {
    pub fn current() -> Self {
        Policy { uid: 0 }
    }
}

pub trait HoldsProfileLock {}

/// Where the pipe of one profile lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketPaths {
    name: String,
    profile: String,
    /// Tests pass a runtime folder so two tests do not share a pipe name.
    tag: String,
}

impl SocketPaths {
    pub fn from_env(profile: &str) -> Result<Self> {
        Self::new(None, profile)
    }

    /// `runtime` is unused as a folder: it only keeps test pipes apart when it is given.
    pub fn new(runtime: Option<&Path>, profile: &str) -> Result<Self> {
        check_profile(profile)?;
        let sid = current_sid_string().map_err(|_| TransportError::NoRuntimeDir)?;
        let tag = runtime.map(|p| format!("-{:x}", hash_path(p))).unwrap_or_default();
        let name = format!(r"\\.\pipe\chiltuipa-{sid}-{profile}{tag}");
        if name.len() > 240 {
            return Err(TransportError::PathTooLong);
        }
        Ok(SocketPaths { name, profile: profile.to_string(), tag })
    }

    pub fn socket(&self) -> &Path {
        Path::new(&self.name)
    }

    pub fn dir(&self) -> &Path {
        Path::new(&self.name)
    }

    pub fn runtime(&self) -> &Path {
        Path::new(&self.name)
    }

    pub fn prepare(&self, _policy: Policy) -> Result<()> {
        Ok(())
    }

    pub fn check(&self, _policy: Policy) -> Result<()> {
        Ok(())
    }

    pub fn probe(&self, policy: Policy) -> Result<Probe> {
        match connect(self, policy) {
            Ok(_) => Ok(Probe::Live),
            Err(TransportError::NoPlayer) => Ok(Probe::Absent),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Live,
    Stale,
    Absent,
}

fn check_profile(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_PROFILE
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok { Ok(()) } else { Err(TransportError::BadProfile) }
}

/// A stable hash of a test runtime path, so two processes of one test share a pipe name.
/// `DefaultHasher` is seeded per process and would give each side a different name.
fn hash_path(p: &Path) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in p.as_os_str().to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn last_error() -> io::Error {
    io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
}

/// A connected named pipe. Clone shares the handle the way a Unix socket clone does: one
/// side reads, the other writes.
#[derive(Debug)]
pub struct Stream {
    handle: Arc<OwnedHandle>,
    read_timeout_ms: Arc<AtomicU64>,
    write_timeout_ms: Arc<AtomicU64>,
    /// True on the listening side: the first bytes must pass the impersonation check.
    server: bool,
    peer_checked: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    /// Manual-reset event signaled by `shutdown` so pending overlapped I/O cancels cleanly
    /// without calling `DisconnectNamedPipe` (which would drop unread buffered bytes).
    cancel_event: Arc<OwnedHandle>,
}

impl Stream {
    fn from_handle(handle: HANDLE, server: bool) -> io::Result<Stream> {
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(last_error());
        }
        let cancel_raw = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if cancel_raw.is_null() {
            let err = last_error();
            unsafe { CloseHandle(handle) };
            return Err(err);
        }
        // SAFETY: both handles are live and owned by this process.
        let owned = unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) };
        let cancel_event = unsafe { OwnedHandle::from_raw_handle(cancel_raw as RawHandle) };
        Ok(Stream {
            handle: Arc::new(owned),
            read_timeout_ms: Arc::new(AtomicU64::new(0)),
            write_timeout_ms: Arc::new(AtomicU64::new(0)),
            server,
            peer_checked: Arc::new(AtomicBool::new(!server)),
            closed: Arc::new(AtomicBool::new(false)),
            cancel_event: Arc::new(cancel_event),
        })
    }

    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle() as HANDLE
    }

    fn cancel_handle(&self) -> HANDLE {
        self.cancel_event.as_raw_handle() as HANDLE
    }

    pub fn try_clone(&self) -> io::Result<Stream> {
        Ok(Stream {
            handle: Arc::clone(&self.handle),
            read_timeout_ms: Arc::clone(&self.read_timeout_ms),
            write_timeout_ms: Arc::clone(&self.write_timeout_ms),
            server: self.server,
            peer_checked: Arc::clone(&self.peer_checked),
            closed: Arc::clone(&self.closed),
            cancel_event: Arc::clone(&self.cancel_event),
        })
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout_ms.store(timeout.map(|d| d.as_millis() as u64).unwrap_or(0), Ordering::Relaxed);
        Ok(())
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout_ms.store(timeout.map(|d| d.as_millis() as u64).unwrap_or(0), Ordering::Relaxed);
        Ok(())
    }

    pub fn shutdown(&self, _: std::net::Shutdown) -> io::Result<()> {
        self.closed.store(true, Ordering::Release);
        // SAFETY: `cancel_event` is a live manual-reset event owned by this `Stream`.
        unsafe { SetEvent(self.cancel_handle()) };
        // SAFETY: the handle is ours; cancelling ends a blocking read or write on this side.
        // Do NOT call DisconnectNamedPipe here: it immediately discards unread bytes sitting in
        // the server-to-client pipe buffer before the client reads them (breaking writer drain).
        unsafe { windows_sys::Win32::System::IO::CancelIoEx(self.raw(), ptr::null()) };
        Ok(())
    }

    fn ensure_peer(&self) -> io::Result<()> {
        if self.peer_checked.load(Ordering::Acquire) {
            return Ok(());
        }
        match check_client_impersonation(self.raw()) {
            Ok(()) => {
                self.peer_checked.store(true, Ordering::Release);
                Ok(())
            }
            Err(_) => Err(io::ErrorKind::PermissionDenied.into()),
        }
    }

    fn read_inner(&self, buf: &mut [u8]) -> io::Result<usize> {
        let n = pipe_io(
            self.raw(),
            buf.as_mut_ptr(),
            buf.len(),
            true,
            self.read_timeout_ms.load(Ordering::Relaxed),
            &self.closed,
            self.cancel_handle(),
        )?;
        if n > 0 {
            self.ensure_peer()?;
        }
        Ok(n)
    }

    fn write_inner(&self, buf: &[u8]) -> io::Result<usize> {
        pipe_io(
            self.raw(),
            buf.as_ptr() as *mut u8,
            buf.len(),
            false,
            self.write_timeout_ms.load(Ordering::Relaxed),
            &self.closed,
            self.cancel_handle(),
        )
    }

    /// After the client has written, the thread token of the impersonated client must be this user.
    pub fn check_impersonated_peer(&self) -> Result<()> {
        check_client_impersonation(self.raw())
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_inner(buf)
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_inner(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_inner(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_inner(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AsRawHandle for Stream {
    fn as_raw_handle(&self) -> RawHandle {
        self.handle.as_raw_handle()
    }
}

fn pipe_io(
    handle: HANDLE,
    buf: *mut u8,
    len: usize,
    read: bool,
    timeout_ms: u64,
    closed: &AtomicBool,
    cancel_event: HANDLE,
) -> io::Result<usize> {
    if len == 0 {
        return Ok(0);
    }
    if closed.load(Ordering::Acquire) {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(last_error());
    }
    let io_len = len.min(u32::MAX as usize) as u32;
    let mut overlapped = unsafe { std::mem::zeroed::<windows_sys::Win32::System::IO::OVERLAPPED>() };
    overlapped.hEvent = event;
    let mut done = 0u32;
    // SAFETY: `buf` is valid for `io_len` bytes, `overlapped` and `event` stay live until the
    // operation completes (synchronously, via `WaitForMultipleObjects`, or after `CancelIoEx`).
    let ok = unsafe {
        if read {
            ReadFile(handle, buf, io_len, &mut done, &mut overlapped)
        } else {
            WriteFile(handle, buf, io_len, &mut done, &mut overlapped)
        }
    };
    let result = if ok != 0 {
        Ok(done as usize)
    } else {
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            Err(io::Error::from_raw_os_error(err as i32))
        } else {
            let wait = if timeout_ms == 0 { INFINITE } else { timeout_ms.min(u32::MAX as u64) as u32 };
            let handles = [event, cancel_event];
            let w = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, wait) };
            if w == WAIT_TIMEOUT {
                unsafe { windows_sys::Win32::System::IO::CancelIoEx(handle, &overlapped) };
                unsafe { WaitForSingleObject(event, INFINITE) };
                Err(io::ErrorKind::TimedOut.into())
            } else if w == WAIT_OBJECT_0 + 1 {
                // SAFETY: `overlapped` and `event` remain live on this frame until
                // `WaitForSingleObject(event, INFINITE)` confirms cancellation completed.
                unsafe { windows_sys::Win32::System::IO::CancelIoEx(handle, &overlapped) };
                unsafe { WaitForSingleObject(event, INFINITE) };
                Err(io::ErrorKind::BrokenPipe.into())
            } else if w != WAIT_OBJECT_0 {
                Err(last_error())
            } else {
                let mut n = 0u32;
                let g = unsafe { windows_sys::Win32::System::IO::GetOverlappedResult(handle, &overlapped, &mut n, 0) };
                if g == 0 { Err(last_error()) } else { Ok(n as usize) }
            }
        }
    };
    unsafe { CloseHandle(event) };
    result
}

/// Connects to the player of a profile. `NoPlayer` means nobody is listening.
pub fn connect(paths: &SocketPaths, _policy: Policy) -> Result<Stream> {
    let name = wide(&paths.name);
    let handle = unsafe {
        CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, ptr::null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, ptr::null_mut())
    };
    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Err(TransportError::WrongPeer);
        }
        if err == ERROR_PIPE_BUSY {
            unsafe { WaitNamedPipeW(name.as_ptr(), 200) };
            return Err(TransportError::NoPlayer);
        }
        return Err(TransportError::NoPlayer);
    }
    let mode: NAMED_PIPE_MODE = PIPE_READMODE_BYTE;
    unsafe { SetNamedPipeHandleState(handle, &mode, ptr::null_mut(), ptr::null_mut()) };
    check_server_sid(handle)?;
    Stream::from_handle(handle, false).map_err(Into::into)
}

pub fn connect_retry(paths: &SocketPaths, policy: Policy, total: Duration, mut between: impl FnMut()) -> Result<Stream> {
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

/// The listening pipe of the player.
pub struct Listener {
    paths: SocketPaths,
    policy: Policy,
    /// The instance waiting for the next client.
    pending: Mutex<HANDLE>,
    _lock: Box<dyn HoldsProfileLock + Send + Sync>,
}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").field("paths", &self.paths).finish_non_exhaustive()
    }
}

unsafe impl Send for Listener {}
unsafe impl Sync for Listener {}

impl Listener {
    pub fn bind<L: HoldsProfileLock + Send + Sync + 'static>(paths: &SocketPaths, policy: Policy, lock: L) -> Result<Listener> {
        let pending = create_instance(&paths.name, true)?;
        Ok(Listener { paths: paths.clone(), policy, pending: Mutex::new(pending), _lock: Box::new(lock) })
    }

    pub fn accept(&self) -> Result<Stream> {
        self.accept_as(self.policy.uid)
    }

    #[doc(hidden)]
    pub fn accept_as(&self, _uid: u32) -> Result<Stream> {
        self.accept_wait(None)
    }

    pub fn set_nonblocking(&self, _on: bool) -> Result<()> {
        Ok(())
    }

    pub fn paths(&self) -> &SocketPaths {
        &self.paths
    }

    pub fn close(self) {}

    fn accept_wait(&self, waker: Option<&Waker>) -> Result<Stream> {
        loop {
            let pending = *self.pending.lock().unwrap_or_else(|p| p.into_inner());
            if connect_pending(pending, waker)?.is_none() {
                return Err(TransportError::Io(io::ErrorKind::WouldBlock));
            }
            if check_client_pid(pending).is_err() {
                unsafe { DisconnectNamedPipe(pending) };
                continue;
            }
            let next = create_instance(&self.paths.name, false)?;
            *self.pending.lock().unwrap_or_else(|p| p.into_inner()) = next;
            return Stream::from_handle(pending, true).map_err(TransportError::from);
        }
    }
}

fn create_instance(name: &str, first: bool) -> Result<HANDLE> {
    let sd = user_only_sd()?;
    let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
    let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let handle = unsafe {
        CreateNamedPipeW(wide(name).as_ptr(), open, mode, PIPE_UNLIMITED_INSTANCES, PIPE_BUF, PIPE_BUF, 0, &sa)
    };
    unsafe { LocalFree(sd as _) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(TransportError::NotOurSocket);
    }
    Ok(handle)
}

fn connect_pending(handle: HANDLE, waker: Option<&Waker>) -> Result<Option<()>> {
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(last_error().into());
    }
    let mut overlapped = unsafe { std::mem::zeroed::<windows_sys::Win32::System::IO::OVERLAPPED>() };
    overlapped.hEvent = event;
    let ok = unsafe { ConnectNamedPipe(handle, &mut overlapped) };
    let err = unsafe { GetLastError() };
    let connected = if ok != 0 || err == ERROR_PIPE_CONNECTED {
        true
    } else if err != ERROR_IO_PENDING {
        unsafe { CloseHandle(event) };
        return Err(io::Error::from_raw_os_error(err as i32).into());
    } else if let Some(waker) = waker {
        let handles = [event, waker.event()];
        let w = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if w == WAIT_OBJECT_0 + 1 {
            // SAFETY: `overlapped` and `event` live on this frame and remain valid until
            // `GetOverlappedResult(..., 1)` confirms the cancelled I/O has finished.
            let mut transferred = 0u32;
            let completed = unsafe {
                windows_sys::Win32::System::IO::CancelIoEx(handle, &overlapped);
                let c = windows_sys::Win32::System::IO::GetOverlappedResult(handle, &overlapped, &mut transferred, 1);
                CloseHandle(event);
                c
            };
            return if completed != 0 { Ok(Some(())) } else { Ok(None) };
        }
        w == WAIT_OBJECT_0
    } else {
        unsafe { WaitForSingleObject(event, INFINITE) };
        true
    };
    unsafe { CloseHandle(event) };
    if connected { Ok(Some(())) } else { Err(last_error().into()) }
}

/// A way to wake a thread that waits in [`Listener::accept_or_wake`].
#[derive(Debug)]
pub struct Waker {
    event: HANDLE,
}

unsafe impl Send for Waker {}
unsafe impl Sync for Waker {}

impl Waker {
    pub fn new() -> io::Result<Waker> {
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() { Err(last_error()) } else { Ok(Waker { event }) }
    }

    pub fn wake(&self) {
        unsafe { SetEvent(self.event) };
    }

    fn event(&self) -> HANDLE {
        self.event
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.event) };
    }
}

impl Listener {
    pub fn accept_or_wake(&self, waker: &Waker) -> Result<Option<Stream>> {
        match self.accept_wait(Some(waker)) {
            Err(TransportError::Io(io::ErrorKind::WouldBlock)) => Ok(None),
            other => other.map(Some),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let pending = *self.pending.lock().unwrap_or_else(|p| p.into_inner());
        if !pending.is_null() && pending != INVALID_HANDLE_VALUE {
            unsafe {
                DisconnectNamedPipe(pending);
                CloseHandle(pending);
            }
        }
    }
}

fn user_only_sd() -> Result<*mut core::ffi::c_void> {
    let sid = current_sid_string().map_err(|_| TransportError::Dir(DirProblem::ForeignOwner))?;
    // Protected DACL: this user generic-all, nobody else.
    let sddl = wide(&format!("D:P(A;;GA;;;{sid})"));
    let mut sd = ptr::null_mut();
    let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, ptr::null_mut()) };
    if ok == 0 { Err(last_error().into()) } else { Ok(sd) }
}

fn current_sid_string() -> io::Result<String> {
    let sid = token_user_sid(unsafe { GetCurrentProcess() }, true)?;
    sid_to_string(&sid)
}

fn check_server_sid(pipe: HANDLE) -> Result<()> {
    let mut pid = 0u32;
    let ok = unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) };
    if ok == 0 || pid == 0 {
        return Err(TransportError::WrongPeer);
    }
    same_user_pid(pid)
}

fn check_client_pid(pipe: HANDLE) -> Result<()> {
    let mut pid = 0u32;
    let ok = unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) };
    if ok == 0 || pid == 0 {
        return Err(TransportError::WrongPeer);
    }
    same_user_pid(pid)
}

fn check_client_impersonation(pipe: HANDLE) -> Result<()> {
    let ok = unsafe { ImpersonateNamedPipeClient(pipe) };
    if ok == 0 {
        return Err(TransportError::WrongPeer);
    }
    let result = (|| {
        let mut token: HANDLE = ptr::null_mut();
        let t = unsafe { OpenThreadToken(windows_sys::Win32::System::Threading::GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
        if t == 0 {
            return Err(TransportError::WrongPeer);
        }
        let sid = token_sid_from_handle(token);
        unsafe { CloseHandle(token) };
        let sid = sid.map_err(|_| TransportError::WrongPeer)?;
        let ours = token_user_sid(unsafe { GetCurrentProcess() }, true).map_err(|_| TransportError::WrongPeer)?;
        if unsafe { EqualSid(sid.as_ptr() as _, ours.as_ptr() as _) } == 0 {
            Err(TransportError::WrongPeer)
        } else {
            Ok(())
        }
    })();
    // SAFETY: reverting thread impersonation started by `ImpersonateNamedPipeClient`.
    // If reverting fails we cannot safely continue running with a client token.
    if unsafe { RevertToSelf() } == 0 {
        std::process::abort();
    }
    result
}

fn same_user_pid(pid: u32) -> Result<()> {
    let proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc.is_null() {
        return Err(TransportError::WrongPeer);
    }
    let theirs = token_user_sid(proc, false);
    unsafe { CloseHandle(proc) };
    let theirs = theirs.map_err(|_| TransportError::WrongPeer)?;
    let ours = token_user_sid(unsafe { GetCurrentProcess() }, true).map_err(|_| TransportError::WrongPeer)?;
    if unsafe { EqualSid(theirs.as_ptr() as _, ours.as_ptr() as _) } == 0 {
        Err(TransportError::WrongPeer)
    } else {
        Ok(())
    }
}

fn token_user_sid(process: HANDLE, current: bool) -> io::Result<Vec<u8>> {
    let mut token: HANDLE = ptr::null_mut();
    let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return Err(last_error());
    }
    let sid = token_sid_from_handle(token);
    unsafe { CloseHandle(token) };
    let _ = current;
    sid
}

fn token_sid_from_handle(token: HANDLE) -> io::Result<Vec<u8>> {
    let mut needed = 0u32;
    // SAFETY: probing required buffer size with a null output pointer.
    unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed) };
    let needed_usize = needed as usize;
    if needed_usize < std::mem::size_of::<TOKEN_USER>() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "TOKEN_USER buffer too small"));
    }
    let words = needed_usize.div_ceil(std::mem::size_of::<usize>());
    let mut buf = vec![0usize; words];
    let buf_bytes = buf.len() * std::mem::size_of::<usize>();
    // SAFETY: `buf` is non-null, writable, pointer-aligned, and holds at least `needed` bytes.
    let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as _, needed, &mut needed) };
    if ok == 0 {
        return Err(last_error());
    }
    let filled = needed as usize;
    if filled < std::mem::size_of::<TOKEN_USER>() || filled > buf_bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid TOKEN_USER size"));
    }
    // SAFETY: `buf` is aligned to `usize` (>= align of `TOKEN_USER`) and holds at least
    // `size_of::<TOKEN_USER>()` initialized bytes.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let sid_ptr = user.User.Sid;
    if sid_ptr.is_null() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "null SID pointer"));
    }
    let base = buf.as_ptr() as usize;
    let sid_addr = sid_ptr as usize;
    let end = base.checked_add(filled).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "buffer overflow"))?;
    let offset = sid_addr.checked_sub(base).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "SID outside buffer"))?;
    if sid_addr >= end {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SID outside buffer"));
    }
    // SAFETY: `sid_ptr` is non-null and points inside `buf[..filled]`.
    let len = unsafe { windows_sys::Win32::Security::GetLengthSid(sid_ptr) } as usize;
    let sid_end = offset.checked_add(len).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "SID length overflow"))?;
    if len == 0 || sid_end > filled {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SID extends past TOKEN_USER buffer"));
    }
    let mut sid = vec![0u8; len];
    // SAFETY: `sid_ptr..sid_ptr+len` lies inside `buf[..filled]` and does not overlap `sid`.
    unsafe { ptr::copy_nonoverlapping(sid_ptr as *const u8, sid.as_mut_ptr(), len) };
    Ok(sid)
}

/// A connected pair of pipe ends, for tests that on Unix use `UnixStream::pair`.
pub fn pair() -> io::Result<(Stream, Stream)> {
    static N: AtomicU64 = AtomicU64::new(0);
    let tag = format!("pair-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let paths = SocketPaths::new(Some(Path::new(&tag)), "pair").map_err(|e| io::Error::other(format!("{e:?}")))?;
    struct Held;
    impl HoldsProfileLock for Held {}
    let listener = Listener::bind(&paths, Policy::current(), Held).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let paths2 = paths.clone();
    let client = std::thread::spawn(move || connect(&paths2, Policy::current()));
    let server = listener.accept().map_err(|e| io::Error::other(format!("{e:?}")))?;
    let client = client
        .join()
        .map_err(|_| io::Error::other("the connect thread panicked"))?
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    Ok((server, client))
}

fn sid_to_string(sid: &[u8]) -> io::Result<String> {
    let mut ptr_str = ptr::null_mut();
    let ok = unsafe { windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW(sid.as_ptr() as _, &mut ptr_str) };
    if ok == 0 {
        return Err(last_error());
    }
    let mut len = 0;
    while unsafe { *ptr_str.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr_str, len) };
    let s = String::from_utf16_lossy(slice);
    unsafe { LocalFree(ptr_str as _) };
    Ok(s)
}

