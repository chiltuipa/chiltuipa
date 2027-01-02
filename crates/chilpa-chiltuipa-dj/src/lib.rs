//! The two texts the parts of DJ mode share.
//!
//! [`SongNotes`] is what was found out about one song: loudness, beats, phrases, voices, notes. Each part that
//! listens to a song fills in its own fields. [`MixSheet`] is what the mixer shall do: the songs, and between each
//! two of them one [`Change`]. The part that plans writes it, or a person does; the mixer needs nothing else.
//!
//! Both are JSON with a version. Reading refuses what it does not know (a field, a version) and what cannot be (a
//! time out of order or behind the end of the song) and says where, so that a mistake is found when the text is
//! read and not when the music plays. Writing checks the same things.
//!
//! This crate opens no file and makes no sound.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]

mod check;
mod error;
mod line;
mod notes;
mod sheet;

pub use check::LONGEST;
pub use error::{Error, Result};
pub use notes::{Beat, Chroma, Ending, EndingKind, Mark, Marks, SongNotes, Stretch, Voice, LEVEL_SECONDS, LOUDEST, NOTES_VERSION, SILENCE};
pub use sheet::{Change, Enter, Kind, Leave, MixSheet, Point, Repeat, Song, GAIN_MOST, PAUSE_MOST, REPEATS_MOST, SHEET_VERSION, SPEED_LEAST, SPEED_MOST};

use serde::de::DeserializeOwned;
use serde::Deserialize;

/// The version is read by itself first: a text of a later version is told as that, not as an unknown field.
#[derive(Deserialize)]
struct Head {
    version: Option<u64>,
}

fn read<T: DeserializeOwned>(text: &str, known: u32) -> Result<T> {
    let head: Head = serde_json::from_str(text).map_err(|e| Error::json(&e))?;
    let found = head.version.ok_or(Error::NoVersion)?;
    if found != u64::from(known) { return Err(Error::Version { found, known }); }
    serde_json::from_str(text).map_err(|e| Error::json(&e))
}
