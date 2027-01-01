//! What is refused. `Display` is plain English for a log or a console program; a window words it through the catalogs.
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Not the model file this crate knows: another checksum.
    OtherModel,
    /// The checksum is right and the inside is not what it should be. A mistake of this crate.
    BrokenModel,
    /// Frames a second outside [`crate::RATE_LEAST`] to [`crate::RATE_MOST`].
    Rate(u32),
    /// No channel, or samples that do not come out even.
    Channels { samples: usize, channels: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::OtherModel => f.write_str("this is not the model file that is expected here, its checksum is another one"),
            Error::BrokenModel => f.write_str("the model file does not hold what it should"),
            Error::Rate(rate) => write!(f, "{rate} Hz is not between {} and {} Hz", crate::RATE_LEAST, crate::RATE_MOST),
            Error::Channels { samples, channels } => write!(f, "{samples} samples are no whole number of frames of {channels} channels"),
        }
    }
}

impl core::error::Error for Error {}
