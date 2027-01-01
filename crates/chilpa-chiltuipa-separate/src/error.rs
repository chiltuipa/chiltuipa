//! What is refused. `Display` is plain English for a log or console program; a window words it through the catalogs.
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// Not the model file this crate knows: another checksum.
    OtherModel,
    /// The checksum is right (or skipped in tests) and the contents are not valid.
    BrokenModel,
    /// Frames a second outside [`crate::RATE_LEAST`] to [`crate::RATE_MOST`].
    Rate(u32),
    /// Wrong channel count (expected stereo) or samples that do not form whole frames.
    Channels { samples: usize, channels: usize },
    /// Requested frame range lies outside the input sound.
    Range { start: usize, count: usize, frames: usize },
    /// Input duration exceeds [`crate::MAX_SECONDS`].
    TooLong { seconds: f64, limit: usize },
    /// Caller cancelled separation before it finished.
    Cancelled,
    /// Optional ONNX runner failed to load or execute the model.
    Runner,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::OtherModel => f.write_str("this is not the separator model file that is expected here, its checksum is another one"),
            Error::BrokenModel => f.write_str("the separator model file does not hold what it should"),
            Error::Rate(rate) => write!(f, "{rate} Hz is not between {} and {} Hz", crate::RATE_LEAST, crate::RATE_MOST),
            Error::Channels { samples, channels } => write!(f, "{samples} samples are no whole number of stereo frames with {channels} channels"),
            Error::Range { start, count, frames } => write!(f, "range {start}..+{count} lies outside {frames} frames"),
            Error::TooLong { seconds, limit } => write!(f, "{seconds:.1} s exceeds the {limit} s limit for one separation call"),
            Error::Cancelled => f.write_str("separation was cancelled"),
            Error::Runner => f.write_str("the separator runtime failed to load or run the model"),
        }
    }
}

impl core::error::Error for Error {}
