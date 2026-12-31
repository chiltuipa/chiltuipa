//! What [`crate::look`] refuses. The caller words it for the listener; `Display` is plain English for a log.
use crate::RATES;
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// A sample rate outside [`RATES`].
    Rate(u32),
    /// A piece that begins before the song, or at no number.
    Begin(f64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Rate(rate) => write!(f, "a sample rate of {rate} Hz is not between {} and {} Hz", RATES.start(), RATES.end()),
            Error::Begin(at) => write!(f, "a piece cannot begin at second {at} of a song"),
        }
    }
}

impl core::error::Error for Error {}
