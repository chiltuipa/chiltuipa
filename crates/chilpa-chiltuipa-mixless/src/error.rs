//! Errors returned when translating between chiltuipa DJ types and mixless types.
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// A song identifier exceeds the signed 64-bit range used by `mixless_protocol::TrackId`.
    InvalidSongId(u64),
    /// Song length is not finite or not positive.
    InvalidDuration(f64),
    /// Caller supplied a zero sample rate.
    InvalidSampleRate,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidSongId(id) => write!(f, "song id {id} does not fit in i64"),
            Error::InvalidDuration(len) => write!(f, "song duration {len} is not finite and positive"),
            Error::InvalidSampleRate => f.write_str("sample rate must be greater than zero"),
        }
    }
}

impl std::error::Error for Error {}
