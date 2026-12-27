//! The data of the home page.
//!
//! Which sections Home has, in which order and how many rows each shows (the
//! choice Chilpa keeps under `ui.home.sections`, read in its form), what to ask
//! `chilpa-api` for each, and which page the program opens on.
//!
//! No terminal code, no I/O, no Chilpa crate. The caller (the terminal part)
//! reads the preference with `Chilpa::preference`, calls [`parse`] and
//! [`order`], and asks `chilpa-api` for each [`Request`]. Titles are English
//! msgids Chilpa's catalogs hold; pass them through `chilpa_i18n::t`.
//!
//! What it does not cover: see the README.

mod choice;
mod rows;
mod start;

pub use choice::{order, parse, Choice, Kind, Request, Section, Spec, AVAILABLE, PREFERENCE};
pub use rows::{
    compose, playlists, weekly, AlbumCard, PlaylistCard, Rows, SectionRows, TrackCard, WeeklyCard,
};
pub use start::Start;
