//! The orders of the list of playlists and of the songs in one playlist.
//!
//! The keys are those of Chilpa's own sorters (`playlist_manager_entries` for the list: name,
//! last changed, number of songs, plays; `sort_playlist_rows` for the songs: the names Chilpa keeps
//! per playlist). Chilpa's list sorter hides a playlist that sits in a folder unless something is
//! typed, and this list shows every playlist, so the same keys are applied here to all of them.
//!
//! Invariants: one key goes round every order and comes back to the first; a name that is not one
//! of ours reads as the first order; a playlist without a date stands after those with one, and
//! `dated` says so, so that the row can say it.

use std::cmp::Ordering;

/// What the list of playlists is ordered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ListOrder {
    #[default]
    Name,
    /// Last changed, the newest first: Chilpa keeps no other date of a playlist.
    Newest,
    Songs,
    Plays,
    /// Where it comes from: the library's own first, then each server or plugin.
    Origin,
}

const LIST_ORDERS: [ListOrder; 5] = [
    ListOrder::Name,
    ListOrder::Newest,
    ListOrder::Songs,
    ListOrder::Plays,
    ListOrder::Origin,
];

/// What an order needs to know of a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    /// Seconds since 1970; zero or less when not known.
    pub changed: i64,
    pub songs: usize,
    pub plays: u64,
    /// Empty for the library's own.
    pub origin: String,
}

impl Facts {
    /// Whether a date of last change is known.
    pub fn dated(&self) -> bool {
        self.changed > 0
    }
}

impl ListOrder {
    pub fn next(self) -> ListOrder {
        let at = LIST_ORDERS
            .iter()
            .position(|order| *order == self)
            .unwrap_or(0);
        LIST_ORDERS[(at + 1) % LIST_ORDERS.len()]
    }

    /// The word that is kept.
    pub fn key(self) -> &'static str {
        match self {
            ListOrder::Name => "name",
            ListOrder::Newest => "recent",
            ListOrder::Songs => "tracks",
            ListOrder::Plays => "plays",
            ListOrder::Origin => "origin",
        }
    }

    pub fn from_key(key: &str) -> ListOrder {
        LIST_ORDERS
            .iter()
            .copied()
            .find(|order| order.key() == key.trim())
            .unwrap_or_default()
    }

    /// How two playlists stand to each other; ties go to the name.
    pub fn compare(self, a: &Facts, b: &Facts) -> Ordering {
        let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
        match self {
            ListOrder::Name => by_name(),
            ListOrder::Newest => b
                .dated()
                .cmp(&a.dated())
                .then_with(|| b.changed.cmp(&a.changed))
                .then_with(by_name),
            ListOrder::Songs => b.songs.cmp(&a.songs).then_with(by_name),
            ListOrder::Plays => b.plays.cmp(&a.plays).then_with(by_name),
            ListOrder::Origin => b
                .origin
                .is_empty()
                .cmp(&a.origin.is_empty())
                .then_with(|| a.origin.to_lowercase().cmp(&b.origin.to_lowercase()))
                .then_with(by_name),
        }
    }
}

/// What the songs of one playlist are ordered by: Chilpa's names, kept by Chilpa for each playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SongOrder {
    /// The playlist's own order, the only one that can be edited.
    #[default]
    Own,
    /// The newest added first.
    Added,
    Title,
    Artist,
    Album,
    Length,
    /// The most played first.
    Plays,
}

const SONG_ORDERS: [SongOrder; 7] = [
    SongOrder::Own,
    SongOrder::Added,
    SongOrder::Title,
    SongOrder::Artist,
    SongOrder::Album,
    SongOrder::Length,
    SongOrder::Plays,
];

impl SongOrder {
    pub fn next(self) -> SongOrder {
        let at = SONG_ORDERS
            .iter()
            .position(|order| *order == self)
            .unwrap_or(0);
        SONG_ORDERS[(at + 1) % SONG_ORDERS.len()]
    }

    /// Chilpa's name of the order.
    pub fn key(self) -> &'static str {
        match self {
            SongOrder::Own => "custom",
            SongOrder::Added => "added",
            SongOrder::Title => "title",
            SongOrder::Artist => "artist",
            SongOrder::Album => "album",
            SongOrder::Length => "duration",
            SongOrder::Plays => "plays",
        }
    }

    /// Reads what Chilpa kept ("title", "added-asc", "plays-desc"). An order that is not one of these
    /// reads as the playlist's own.
    pub fn from_kept(kept: &str) -> SongOrder {
        let named = kept
            .strip_suffix("-desc")
            .or_else(|| kept.strip_suffix("-asc"))
            .unwrap_or(kept);
        SONG_ORDERS
            .iter()
            .copied()
            .find(|order| order.key() == named)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(name: &str, changed: i64, songs: usize, plays: u64, origin: &str) -> Facts {
        Facts {
            name: name.into(),
            changed,
            songs,
            plays,
            origin: origin.into(),
        }
    }

    fn sorted(order: ListOrder, mut all: Vec<Facts>) -> Vec<String> {
        all.sort_by(|a, b| order.compare(a, b));
        all.into_iter().map(|f| f.name).collect()
    }

    #[test]
    fn one_key_goes_round_every_order() {
        let mut order = ListOrder::default();
        for _ in 0..LIST_ORDERS.len() {
            assert_eq!(ListOrder::from_key(order.key()), order);
            order = order.next();
        }
        assert_eq!(order, ListOrder::Name, "back at the first");
        assert_eq!(ListOrder::from_key("nonsense"), ListOrder::Name);
        let mut song = SongOrder::default();
        for _ in 0..SONG_ORDERS.len() {
            assert_eq!(SongOrder::from_kept(song.key()), song);
            song = song.next();
        }
        assert_eq!(song, SongOrder::Own);
    }

    #[test]
    fn newest_first_and_a_playlist_without_a_date_at_the_end() {
        let all = vec![
            facts("Old", 100, 1, 0, ""),
            facts("Nodate", 0, 1, 0, ""),
            facts("New", 900, 1, 0, ""),
            facts("Also nodate", 0, 1, 0, ""),
        ];
        assert_eq!(
            sorted(ListOrder::Newest, all),
            ["New", "Old", "Also nodate", "Nodate"]
        );
        assert!(!facts("x", 0, 0, 0, "").dated() && facts("x", 1, 0, 0, "").dated());
    }

    #[test]
    fn songs_plays_and_origin() {
        let all = vec![
            facts("b", 1, 3, 9, "Server"),
            facts("a", 1, 3, 2, ""),
            facts("c", 1, 8, 0, "Alpha"),
        ];
        assert_eq!(sorted(ListOrder::Songs, all.clone()), ["c", "a", "b"]);
        assert_eq!(sorted(ListOrder::Plays, all.clone()), ["b", "a", "c"]);
        assert_eq!(
            sorted(ListOrder::Origin, all),
            ["a", "c", "b"],
            "the library's own first"
        );
    }

    #[test]
    fn kept_orders_read_with_or_without_a_direction() {
        assert_eq!(SongOrder::from_kept("title-desc"), SongOrder::Title);
        assert_eq!(SongOrder::from_kept("added-asc"), SongOrder::Added);
        assert_eq!(
            SongOrder::from_kept("plays-desc"),
            SongOrder::Plays,
            "a played order is not read as the own order"
        );
        assert_eq!(SongOrder::from_kept("colour"), SongOrder::Own);
        assert_eq!(SongOrder::from_kept(""), SongOrder::Own);
    }
}
