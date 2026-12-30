//! The data of the window and nothing that does anything: what a page lists,
//! the open command line, menu and sheet, and the transport as drawn.
//!
//! Invariants: no I/O and no facade here. A page's cursor is on a row that
//! exists, and in a `Mixed` list never on a heading unless the list is only
//! headings (`Page::settle`). Fields the rest of `app` reads and writes are
//! `pub(super)`; everything else about them is `app`'s business.

use chilpa_api::{Album, Artist, TrackRow};
use std::collections::HashMap;

/// The ids of a list as the library gave them, the songs each album holds and its key as a record.
pub(super) type RawList = (Vec<i64>, HashMap<i64, usize>, HashMap<i64, String>);

/// What a page of the window lists. Long lists hold ids and read their rows
/// as they are shown.
#[derive(Default)]
pub enum Rows {
    #[default]
    Loading,
    Albums(Vec<i64>),
    Artists(Vec<Artist>),
    Tracks(Vec<i64>),
    /// A record, a search or a queue: rows with headings, and a key each
    /// where the facade gave one.
    Mixed(Vec<Item>),
    Failed(String),
}

// Made a screenful at a time and dropped with the frame.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Item {
    Heading(String),
    Album(Album),
    /// A record of Discover and why it is there (already in the listener's words).
    Found { album: Album, why: String },
    Artist(Artist),
    /// One of the listener's playlists, on the list of playlists.
    Playlist { id: i64, name: String, detail: String, from: Option<(String, String)> },
    /// One of Chilpa's smart playlists, on the list of playlists: its rules are run when it is opened.
    Smart { id: i64, name: String, detail: String },
    /// One of the four lists of the week (Chilpa's own, below zero as its ids go), with the first of its covers.
    Weekly { id: i64, name: String, detail: String, cover: String },
    Track { row: TrackRow, key: String },
    /// A song of a mix, and why it is there (already in the listener's words and cleaned).
    Pick { row: TrackRow, why: String },
    /// A result of a source, by its place among the results.
    Hit { at: usize, title: String, detail: String, source: String, id: String, icon: String, playable: bool },
    /// A result of a source that speaks the native protocol, as the window of
    /// Chilpa takes it: by its found row, and acted on through that.
    Source { row: chilpa_api::FoundRow, title: String, detail: String, source: String, id: String, icon: String, playable: bool },
    /// "All songs (43)": opens the rest of a group of a search in place (`group` counts artists, songs, records, playlists from 0).
    More { group: usize, label: String, hidden: usize },
    /// The place of a shelf that is being put together, so that nothing moves when it is ready (Discover).
    Waiting(String),
    /// A row of silent filler tracks before a hidden song, folded into one line.
    Silent(Vec<TrackRow>),
    /// One edition of a record, when it has several: opens that edition alone.
    Edition { album_id: i64, part: usize, label: String, detail: String },
    /// A way to begin when the library has no music: the key and the words of the row.
    Begin { key: char, label: String },
}

impl Rows {
    pub fn len(&self) -> usize {
        match self {
            Rows::Loading | Rows::Failed(_) => 0,
            Rows::Albums(ids) | Rows::Tracks(ids) => ids.len(),
            Rows::Artists(artists) => artists.len(),
            Rows::Mixed(items) => items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Default)]
pub struct Page {
    pub rows: Rows,
    pub cursor: usize,
    /// The first row on screen.
    pub top: usize,
    pub(super) albums: HashMap<usize, Vec<Album>>,
    pub(super) tracks: HashMap<usize, Vec<Option<TrackRow>>>,
    /// The entries that stand for a whole compilation (see `compilations`), with their song count.
    pub(super) various: HashMap<i64, usize>,
    /// The albums of a list as the library gave them, before compilations were joined in; a compilation
    /// found later is joined into the list again from these.
    pub(super) raw: Option<RawList>,
    /// The last cover (path, title, artist) a streaming record's page had; it stays while the source has none.
    pub(super) cover: Option<(String, String, String)>,
    /// Counts the reads made because the library changed underneath: the rows of each keep the row under the cursor. Never for a list the
    /// listener opened, sorted or narrowed.
    pub(super) keep_row: u8,
    /// A key or a click moved the choice on the home page: until then it is the first tile of the topmost shelf.
    pub(super) moved: bool,
    /// What the choice stands on, set only by a key or a click: every rebuild of the home page looks from it, never from the last cursor.
    pub(super) anchor: Option<Anchor>,
}

/// A chosen tile of the home page: its shelf (none before any heading), its identity, its place in the shelf, and the shelves' order.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Anchor {
    pub(super) shelf: Option<String>,
    pub(super) id: String,
    pub(super) place: usize,
    pub(super) order: Vec<Option<String>>,
}

/// The line at the bottom while a command is typed.
#[derive(Default)]
pub struct CommandLine {
    pub text: String,
    pub at: usize,
    pub error: String,
    /// The commands that begin as typed, when several do and Enter ran none of them.
    pub hint: String,
    pub choices: Vec<String>,
    pub choice: Option<usize>,
    pub(super) history: Vec<String>,
    pub(super) history_at: usize,
    pub(super) draft: String,
}

pub struct Menu {
    pub entries: Vec<(String, String)>,
    /// The key of each entry, shown beside it (empty for none): the menu teaches the keys.
    pub keys: Vec<String>,
    pub cursor: usize,
    /// The row's key in a queue; empty on every other list.
    pub(super) key: String,
    pub(super) row: Option<TrackRow>,
    /// The row the menu is of when it is no song: a record, an artist, a playlist, a result of a service.
    pub(super) item: Option<Item>,
    /// Pointer position when opened with the right mouse button; `None` centers it (or anchors left for screen readers).
    pub at: Option<(u16, u16)>,
}

/// A text over the page: the keys, or the help of the command line.
pub struct Sheet {
    pub title: String,
    pub lines: Vec<(String, String)>,
    pub top: usize,
    /// The row the terminal cursor sits on, when the page follows something (the sung line).
    pub mark: Option<usize>,
}

/// The transport as it is drawn, copied from the facade on each tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork: String,
    pub playing: bool,
    pub paused: bool,
    /// A track the listener asked for has not sounded yet.
    pub loading: bool,
    pub live: bool,
    pub seconds: f64,
    pub total: f64,
    /// The file's format, and what the device was opened with.
    pub source: String,
    pub output: String,
    pub bit_perfect: bool,
    pub index: usize,
    pub count: usize,
    pub error: String,
}

/// What the output did to the samples, in the facade's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    pub status: String,
    pub summary: String,
    pub processing: String,
}

impl Page {
    pub(super) fn move_to(&mut self, to: usize, direction: isize) {
        self.moved = true;
        self.cursor = to.min(self.rows.len().saturating_sub(1));
        self.settle(direction);
        self.anchor = super::screens::anchor_at(&self.rows, self.cursor);
    }

    /// Off a heading: on in that direction, or back when there is nothing.
    pub(super) fn settle(&mut self, direction: isize) {
        let Rows::Mixed(items) = &self.rows else { return };
        let stands = |at: usize| items.get(at).is_some_and(|item| !matches!(item, Item::Heading(_) | Item::Waiting(_)));
        for direction in [direction, -direction] {
            let mut at = self.cursor as isize;
            while at >= 0 && (at as usize) < items.len() {
                if stands(at as usize) {
                    self.cursor = at as usize;
                    return;
                }
                at += direction;
            }
        }
    }
}

