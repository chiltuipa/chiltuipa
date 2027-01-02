//! Why there is no verdict. `Display` is plain English for a console program.
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Not a WAV file this crate reads, and why.
    Wav(&'static str),
    /// A sample rate that is not from 8 to 384 kHz.
    Rate(u32),
    /// A sound that is too short or too long, with its seconds and the limits.
    Length { what: &'static str, seconds: f64, least: f64, most: f64 },
    /// The song cannot be found in the change.
    NotThere { song: &'static str, place: &'static str },
    /// A mix sheet that does not say where to look.
    Sheet(String),
    /// The speech recogniser did not do its work, and why.
    Speech(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Wav(why) => write!(f, "not a WAV file this program reads: {why}"),
            Error::Rate(rate) => write!(f, "a sample rate of {rate} Hz is not between 8000 and 384000 Hz"),
            Error::Length { what, seconds, least, most } => write!(f, "{what} is {seconds:.1} s long, not between {least} and {most} s"),
            Error::NotThere { song, place } => write!(f, "the {song} song is not heard at the {place} of the change"),
            Error::Sheet(why) => write!(f, "the mix sheet does not help: {why}"),
            Error::Speech(why) => write!(f, "the speech recogniser does not help: {why}"),
        }
    }
}

impl core::error::Error for Error {}
