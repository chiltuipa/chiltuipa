//! A media control server (MPRIS) under a name of its own.
//!
//! Chilpa's `chilpa-mpris` registers one fixed name and identity, "Chilpa", so a program on top of
//! `chilpa-api` shows up as Chilpa in the desktop's lock screen and media widget. This crate is the
//! same interface with the name, the identity and the desktop entry given by the caller, and it
//! carries no sleep inhibitor, tray or window code. It takes plain data in (`Track`, `Status`) and
//! gives plain data out (`Command`), so it knows nothing of Chilpa.
//!
//! Only Linux has MPRIS; elsewhere `start` answers `None`.

use std::time::Duration;

/// Who the program is to the desktop.
#[derive(Clone, Debug)]
pub struct Identity {
    /// The last part of the bus name: `org.mpris.MediaPlayer2.<name>`. Letters, digits and `_`.
    pub name: String,
    /// What the lock screen and the media widget call the program.
    pub identity: String,
    /// The desktop file, without `.desktop`: the shell finds the icon through it.
    pub desktop_entry: String,
}

/// What the desktop asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    /// Microseconds from now, negative for back.
    SeekBy(i64),
    /// Microseconds from the start of the track.
    SetPosition(i64),
    /// 0.0 to 1.0.
    SetVolume(f64),
}

/// What plays now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length: Option<Duration>,
    /// A `file://` or `https://` address of the cover.
    pub art_url: Option<String>,
}

/// Whether it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

#[cfg(target_os = "linux")]
mod logind;
#[cfg(target_os = "linux")]
pub use logind::{decide, ends_with_login, my_uid, presence, when_login_ends, Presence, Session};
#[cfg(target_os = "linux")]
mod reader;
#[cfg(target_os = "linux")]
mod server;
#[cfg(target_os = "linux")]
pub use reader::when_screen_reader;
#[cfg(target_os = "linux")]
pub use server::{start, Handle};

/// Nobody to ask off Linux.
#[cfg(not(target_os = "linux"))]
pub fn when_screen_reader(
    _: impl Fn() -> bool + Send + 'static,
    _: impl FnOnce() + Send + 'static,
) {
}

/// No media controls where there is no MPRIS.
#[cfg(not(target_os = "linux"))]
pub fn start(_: Identity, _: impl Fn(Command) + Send + Sync + 'static) -> Option<Handle> {
    None
}

/// The handle of a server that does not exist off Linux.
#[cfg(not(target_os = "linux"))]
pub struct Handle;

#[cfg(not(target_os = "linux"))]
impl Handle {
    /// Nothing to tell.
    pub fn set_track(&self, _: &Track) {}
    /// Nothing to tell.
    pub fn set_status(&self, _: Status, _: Option<Duration>) {}
    /// Nothing to tell.
    pub fn set_volume(&self, _: f64) {}
    /// Nothing to tell.
    pub fn seeked(&self, _: Duration) {}
}

/// No logind off Linux: the music ends only when its owner says so.
#[cfg(not(target_os = "linux"))]
pub fn my_uid() -> Option<u32> {
    None
}

/// No logind off Linux.
#[cfg(not(target_os = "linux"))]
pub fn ends_with_login() -> bool {
    false
}

/// No logind off Linux: never calls `ended`.
#[cfg(not(target_os = "linux"))]
pub fn when_login_ends(
    _: u32,
    _: Duration,
    _: impl Fn() -> bool + Send + 'static,
    _: impl FnOnce() + Send + 'static,
) {
}
