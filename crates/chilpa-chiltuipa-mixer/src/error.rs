//! What the mixer refuses. The caller words it for the listener; `Display` is plain English for a log.
use crate::{CHANNELS_MOST, GAIN_MOST, RATES, SHORTEST_SECONDS};
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// A sample rate outside [`RATES`].
    Rate(u32),
    /// No channel, or more than [`CHANNELS_MOST`].
    Channels(usize),
    /// The next song has another sample rate than the one that plays.
    RatesDiffer { playing: u32, next: u32 },
    /// The next song has another number of channels than the one that plays.
    ChannelsDiffer { playing: usize, next: usize },
    /// A gain that is not a number from 0 to [`GAIN_MOST`].
    Gain(f64),
    /// A fade shorter than [`SHORTEST_SECONDS`]: its frames, and the least at this rate.
    TooShort { frames: u64, least: u64 },
    /// A fade without a next song.
    NothingCued,
    /// There is a fade already.
    Fading,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Rate(rate) => write!(f, "a sample rate of {rate} Hz is not between {} and {} Hz", RATES.start(), RATES.end()),
            Error::Channels(n) => write!(f, "{n} channels: the mixer takes 1 to {CHANNELS_MOST}"),
            Error::RatesDiffer { playing, next } => {
                write!(f, "the next song has {next} Hz and the one that plays {playing} Hz: songs of different rates cannot be mixed yet")
            }
            Error::ChannelsDiffer { playing, next } => {
                write!(f, "the next song has {next} channels and the one that plays {playing}: they cannot be mixed")
            }
            Error::Gain(gain) => write!(f, "a gain of {gain} is not between 0 and {GAIN_MOST}"),
            Error::TooShort { frames, least } => {
                write!(f, "a crossfade of {frames} frames is too short: at least {least} ({SHORTEST_SECONDS} s)")
            }
            Error::NothingCued => f.write_str("no song is cued to fade to"),
            Error::Fading => f.write_str("a crossfade is already set"),
        }
    }
}

impl core::error::Error for Error {}
