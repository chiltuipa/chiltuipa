//! Where DJ mode leaves a song, where the next one comes in, and which kind of change fits.
//!
//! In: a [`Song`] with what was found out about it ([`SongNotes`]), for the song that plays and the next ones. Out: a
//! [`MixSheet`], or change by change a [`Plan`], each with its reason in plain words.
//!
//! [`plan()`] plans a whole queue at once. [`Desk`] is the same while music plays: songs are skipped, the queue changes,
//! notes come late or never. There is always a change ready, first a plain one, and a better one takes its place when
//! more is known. The desk also says what is worth looking at in the time that is left ([`Desk::look`]).
//!
//! The rules are arithmetic on the notes. The same songs, notes and history give the same plan. This crate opens no
//! file, makes no sound, has no clock and starts no thread.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]

mod desk;
mod format;
mod kinds;
mod looks;
mod plan;
mod reason;
mod rub;
mod song;

pub use desk::{Desk, PREPARE, SOONEST, TRIES};
pub use format::{
    Beat, Change, Chroma, Ending, EndingKind, Enter, Kind, Leave, Mark, Marks, MixSheet, Point, Repeat, SheetSong, SongNotes, Stretch,
    Voice, LEVEL_SECONDS,
};
pub use kinds::{BEATS_APART, BREATH, LOST_MOST, NOTES_CLASH, NOTES_FIT, NOTES_RUB, SHORTEST, STRETCH_MOST};
pub use looks::{Look, What, BUDGET, LOOK_END, LOOK_START};
pub use plan::{plan, Fault, Plan, Set, LOUDNESS};
pub use reason::Reason;
pub use rub::rub;
pub use song::{Place, Song};
