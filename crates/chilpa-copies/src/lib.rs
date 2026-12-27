//! The copies of an album, as one entry.
//!
//! The same record often sits in the library more than once: a CD rip, a
//! 24/96 download, an SACD image with its extracted files. A list that shows
//! every track shows the songs twice. This crate takes plain rows (what the
//! library says of each track) and returns one [`Album`] per record, with
//! its [`Copy`](struct@Copy)s ranked best first by a rule written down in [`compare`].
//! Which copy the listener chose is kept by the caller; [`pick`] applies it.
//!
//! No terminal code, no I/O, no clock, no Chilpa crate: the caller turns its
//! rows into [`Track`] (the terminal part reads `chilpa_api::TrackRow`) and
//! draws the answer. Nothing here changes a file, a library or a setting.
//!
//! What counts as one album, what as one copy, what is out of scope: see the
//! README.

mod fit;
mod group;
mod join;
mod key;
mod rank;

pub use group::{group, pick};
pub use join::{compilations, Part, Place, LEAST_PARTS};
pub use key::{credit_key, title_key};
pub use rank::{compare, Grade, Quality, Tier, FULL_SHARE};

/// What of a track the grouping reads. Ids must be unique among the rows
/// given; they are the library's own and are what the answer names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    /// The album tag, as written.
    pub album: String,
    /// The album artist tag; empty when the file has none.
    pub album_artist: String,
    /// The track's artist tag.
    pub artist: String,
    /// Zero when the file does not say.
    pub disc: u16,
    /// Zero when the file does not say.
    pub number: u16,
    pub title: String,
    /// Where the file is. For a track of an SACD image, where the image file is.
    pub path: String,
    pub quality: Quality,
    /// The track is read out of an SACD image, not from a file of its own.
    pub image: bool,
}

/// One record: every copy of it the rows hold. `title`, `artist` and the
/// `id` and `places` of its copies are tag text and paths as the files wrote
/// them: whoever draws them must strip control characters and cut them to
/// the width first (chiltuipa's `ui::fit`); this crate does not. So are
/// `Copy::quality` and `Copy::discs` `format` (a tag-derived name). `key` is
/// among them: for tracks with no album tag it holds the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    /// The same for the same record, in any order of rows: credit and title
    /// in one spelling ("miles davis / kind of blue"); "credit / \[untagged\]
    /// folder" for tracks with no album tag. Unique among the albums returned.
    pub key: String,
    /// The title as most of its tracks write it.
    pub title: String,
    /// The artist as most of its tracks write it; "Various Artists" for a compilation.
    pub artist: String,
    /// Best first (see [`compare`]); never empty.
    pub copies: Vec<Copy>,
}

/// One way to have the record: one folder (or the folders of the discs of a
/// set) in one format, or an SACD image with its extracted files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// Names the copy again after a rescan: the folder and the format. What
    /// the caller remembers as the listener's choice. Opaque: compare it, do
    /// not parse it.
    pub id: String,
    /// The folders it is in; more than one for a set whose discs are apart.
    pub places: Vec<String>,
    /// The weakest of its tracks: what the whole copy can promise.
    pub quality: Quality,
    /// The weakest quality of each disc, in disc order. More than one
    /// distinct value is a set whose discs differ in format.
    pub discs: Vec<(u16, Quality)>,
    /// One track for each place in the record (disc, number), in play order.
    /// Of an SACD image and its extracted files the extracted file is here.
    pub tracks: Vec<i64>,
    /// Tracks that are the same song as one in `tracks` inside this copy
    /// (the image's track of a file that is also extracted).
    pub also: Vec<i64>,
    /// An SACD image is part of this copy.
    pub image: bool,
    /// How many places of the record (disc, number) it holds.
    pub coverage: usize,
    /// Fewer than [`FULL_SHARE`] of the tracks of the fullest copy.
    pub partial: bool,
}
