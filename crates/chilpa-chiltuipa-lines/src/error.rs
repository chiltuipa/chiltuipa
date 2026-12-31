//! Errors returned by `chilpa-chiltuipa-lines`.
use core::fmt;

/// A result from this crate.
pub type Result<T> = core::result::Result<T, Error>;

/// Why a stretch of audio could not be analysed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Sample rate outside the supported range (`8_000..=768_000` Hz).
    Rate(u32),
    /// A `begins_at` offset that is negative or not a finite number.
    Begin(f64_bits::F64Bits),
}

/// Wrapper keeping [`Error`] `Eq` without losing the rejected float bits.
pub mod f64_bits {
    /// Finite-or-not `f64` stored by its bit pattern so `Error` implements `Eq`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct F64Bits(pub u64);

    impl F64Bits {
        /// Stores `v` by its IEEE-754 bit pattern.
        pub fn new(v: f64) -> Self {
            Self(v.to_bits())
        }

        /// Returns the original `f64`.
        pub fn get(self) -> f64 {
            f64::from_bits(self.0)
        }
    }
}

impl Error {
    /// Builds [`Error::Begin`] from a rejected start time.
    pub fn begin(v: f64) -> Self {
        Self::Begin(f64_bits::F64Bits::new(v))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Rate(r) => write!(f, "sample rate {r} Hz is not supported"),
            Self::Begin(b) => write!(f, "start time {} is not valid", b.get()),
        }
    }
}

impl std::error::Error for Error {}
