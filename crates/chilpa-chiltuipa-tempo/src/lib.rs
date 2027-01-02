//! The speed of a song without its pitch, and a voice a semitone higher or lower with its own colour.
//!
//! DJ mode plays two songs together only when their beats fall together. [`Speeds`] says how fast a song is played at
//! each moment, also beat by beat after a drummer who moves; [`meet()`] finds the calmest speeds that keep the beats of two
//! songs together; [`Stretch`] plays it like that; [`shift`] moves the pitch of a short voice.
//!
//! The same samples and the same speeds give the same samples, whatever the size of the blocks they come in. A song at
//! its own speed comes out bit by bit as it went in.
#![forbid(unsafe_code)]

mod error;
mod hits;
mod meet;
mod speeds;
mod splice;
mod stretch;
mod voice;

pub use error::{Error, Result};
pub use meet::{meet, Meeting, BEND_MOST, MEET_MOST};
pub use speeds::{Point, Speeds};
pub use stretch::Stretch;
pub use voice::shift;

use core::ops::RangeInclusive;

/// The sample rates this crate takes, in Hz.
pub const RATES: RangeInclusive<u32> = 8_000..=768_000;
/// The most channels [`Stretch`] takes. [`shift`] is for a voice, in one or two.
pub const CHANNELS_MOST: usize = 8;
/// The slowest and the fastest a song can be played, the same as in a mix sheet. What a listener should be given is
/// much less: see the README for the measured limit.
pub const SPEED_LEAST: f64 = 0.5;
pub const SPEED_MOST: f64 = 2.0;
/// The most a voice is moved up or down.
pub const SEMITONES_MOST: f64 = 2.0;
