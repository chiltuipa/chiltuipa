//! The local connection a window and a player use on this system: a Unix socket, or a named
//! pipe on Windows. The names below are the same on both, so the host and the window do not
//! branch on the transport.

#[cfg(unix)]
pub use crate::unix::{
    connect, connect_retry, HoldsProfileLock, Listener, Policy, Probe, SocketPaths, TransportError, Waker, APP_DIR,
    MAX_PROFILE, MAX_SOCKET_PATH, SOCKET_NAME,
};
#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;
#[cfg(unix)]
pub use crate::unix::peer_uid;

/// A connected pair, as `UnixStream::pair` gives on Unix. Tests use it in place of a real socket.
pub fn pair() -> std::io::Result<(Stream, Stream)> {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::pair()
    }
    #[cfg(windows)]
    {
        crate::pipe::pair()
    }
}

#[cfg(windows)]
pub use crate::pipe::{
    connect, connect_retry, HoldsProfileLock, Listener, Policy, Probe, SocketPaths, Stream, TransportError, Waker, APP_DIR,
    MAX_PROFILE, SOCKET_NAME,
};
