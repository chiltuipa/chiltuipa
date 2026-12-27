//! Errors of the protocol layer. None of them carries text a person reads: the window turns a
//! code into words through `t()`, and nothing here holds a path.

use std::fmt;

/// Why a frame or a message was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The length prefix is above [`crate::MAX_FRAME`]; nothing was allocated for it.
    FrameTooLarge(u64),
    /// A frame of length 0 (a message is never empty).
    EmptyFrame,
    /// The stream ended inside a frame.
    Truncated,
    /// The bytes are not UTF-8 JSON of a known shape.
    Malformed,
    /// Nested deeper than [`crate::MAX_DEPTH`].
    TooDeep,
    /// A string longer than its limit.
    StringTooLong,
    /// A list longer than its limit.
    ListTooLong,
    /// A value outside its range, or a part that does not fit the whole (named by a fixed word).
    Invalid(&'static str),
    /// The reader or writer failed (its kind only; the text may hold a path).
    Io(std::io::ErrorKind),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::FrameTooLarge(n) => write!(f, "frame of {n} bytes is above the limit"),
            Error::EmptyFrame => f.write_str("empty frame"),
            Error::Truncated => f.write_str("stream ended inside a frame"),
            Error::Malformed => f.write_str("message is not valid"),
            Error::TooDeep => f.write_str("message is nested too deep"),
            Error::StringTooLong => f.write_str("a string is above the limit"),
            Error::ListTooLong => f.write_str("a list is above the limit"),
            Error::Invalid(what) => write!(f, "invalid value: {what}"),
            Error::Io(kind) => write!(f, "i/o error: {kind}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.kind())
    }
}

/// `Result` of this crate.
pub type Result<T> = std::result::Result<T, Error>;
