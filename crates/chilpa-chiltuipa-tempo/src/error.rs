//! What this crate refuses. The caller words it for the listener; `Display` is plain English for a log.
use crate::{CHANNELS_MOST, MEET_MOST, RATES, SEMITONES_MOST, SPEED_LEAST, SPEED_MOST};
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    /// A sample rate outside [`RATES`].
    Rate(u32),
    /// No channel, or more than [`CHANNELS_MOST`]; for a voice more than two.
    Channels(usize),
    /// A speed outside [`SPEED_LEAST`] to [`SPEED_MOST`].
    Speed(f64),
    /// The time of the point with this number is no number, below 0 or not behind the one before it.
    Time(usize),
    /// The two lists of beats do not go together. [`crate::Speeds::beats`] needs as many of each and at least two,
    /// [`crate::meet()`] at least four that meet.
    Beats { heard: usize, song: usize },
    /// The song would have to be played at this speed to meet the other one: further from its own than [`MEET_MOST`].
    TempoApart(f64),
    /// The beats of the two songs move too much against each other, or too many of them are wrong.
    Unsteady,
    /// More semitones than [`SEMITONES_MOST`] up or down.
    Semitones(f64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Rate(rate) => write!(f, "a sample rate of {rate} Hz is not between {} and {} Hz", RATES.start(), RATES.end()),
            Error::Channels(count) => write!(f, "{count} channels: one to {CHANNELS_MOST} can be played at another speed, and a voice of one or two can be shifted"),
            Error::Speed(speed) => write!(f, "a speed of {speed} is not between {SPEED_LEAST} and {SPEED_MOST}"),
            Error::Time(n) => write!(f, "the time with number {n} is not behind the one before it"),
            Error::Beats { heard, song } => write!(f, "{song} beats of the song cannot be put on {heard} beats: too few of them, or not one for each"),
            Error::TempoApart(speed) => write!(f, "the tempos are too far apart: a speed of {speed:.3} is more than {} % away from the song's own", MEET_MOST * 100.0),
            Error::Unsteady => f.write_str("the beats of the two songs move too much to be held together"),
            Error::Semitones(by) => write!(f, "{by} semitones are more than {SEMITONES_MOST} up or down"),
        }
    }
}

impl core::error::Error for Error {}
