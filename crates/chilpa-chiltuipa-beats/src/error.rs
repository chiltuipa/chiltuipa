//! What [`crate::look`] and [`crate::Model`] refuse. The caller words it for the listener; `Display` is plain English for a log.
use crate::RATES;
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// A sample rate outside [`RATES`].
    Rate(u32),
    /// Not the model file this crate knows: another checksum.
    OtherModel,
    /// The checksum is right and the inside is not what it should be. A mistake of this crate.
    BrokenModel,
    /// A piece that begins before the song, or at no number.
    Begin(f64),
    /// Could not start the worker threads needed to run the model.
    Threads,
    /// A matrix multiplication inside the model failed. A mistake of this crate.
    Multiply,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Rate(rate) => write!(f, "a sample rate of {rate} Hz is not between {} and {} Hz", RATES.start(), RATES.end()),
            Error::OtherModel => f.write_str("this is not the model file that is expected here, its checksum is another one"),
            Error::BrokenModel => f.write_str("the model file does not hold what it should"),
            Error::Begin(at) => write!(f, "a piece cannot begin at second {at} of a song"),
            Error::Threads => f.write_str("could not start the worker threads needed to run the model"),
            Error::Multiply => f.write_str("a matrix multiplication inside the model failed"),
        }
    }
}

impl core::error::Error for Error {}
