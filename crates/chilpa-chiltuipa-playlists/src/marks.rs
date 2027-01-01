//! The songs that are marked on an open playlist.
//!
//! A playlist addresses its songs by their place, and the same song may stand
//! in it twice, so a mark is a place together with the file that stood there.
//!
//! Invariant: when another program changed the playlist and a marked place
//! holds another file, no mark is trusted any more ([`Marks::places`] is
//! `None`), so an edit never takes a song that was not marked.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    playlist: i64,
    songs: BTreeMap<usize, String>,
    /// Where the last mark was set: a range starts there.
    last: Option<usize>,
}

impl Marks {
    /// No mark yet on this playlist.
    pub fn new(playlist: i64) -> Self {
        Marks { playlist, ..Marks::default() }
    }

    /// Marks on these places of a playlist, where each has the file given with it.
    pub fn on(playlist: i64, songs: impl IntoIterator<Item = (usize, String)>) -> Self {
        Marks { playlist, songs: songs.into_iter().collect(), last: None }
    }

    pub fn playlist(&self) -> i64 {
        self.playlist
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// Marks the song, or takes its mark away.
    pub fn turn(&mut self, place: usize, path: &str) {
        if self.holds(place, path) {
            self.songs.remove(&place);
            self.last = None;
        } else {
            self.songs.insert(place, path.to_string());
            self.last = Some(place);
        }
    }

    /// Marks every song from the last mark to `place`; without a last mark only that one.
    pub fn reach(&mut self, place: usize, paths: &[String]) {
        let from = self.last.unwrap_or(place);
        for at in from.min(place)..=from.max(place) {
            if let Some(path) = paths.get(at) {
                self.songs.insert(at, path.clone());
            }
        }
        self.last = Some(place);
    }

    pub fn holds(&self, place: usize, path: &str) -> bool {
        self.songs.get(&place).is_some_and(|marked| marked == path)
    }

    /// The marked places, when the playlist still has the marked files there.
    pub fn places<S: AsRef<str>>(&self, paths: &[S]) -> Option<BTreeSet<usize>> {
        self.songs.iter().map(|(at, path)| paths.get(*at).is_some_and(|there| there.as_ref() == path).then_some(*at)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &str) -> Vec<String> {
        names.chars().map(String::from).collect()
    }

    #[test]
    fn a_mark_is_set_taken_away_and_reached_from() {
        let list = paths("abcdef");
        let mut marks = Marks::new(7);
        marks.turn(1, "b");
        marks.reach(3, &list);
        assert_eq!(marks.places(&list), Some([1, 2, 3].into()));
        marks.turn(2, "c");
        assert_eq!(marks.places(&list), Some([1, 3].into()));
        marks.reach(5, &list);
        assert_eq!(marks.len(), 3, "after a mark was taken away a range starts anew");
        marks.reach(4, &list);
        assert!(marks.holds(4, "e") && marks.holds(5, "f"), "a range also goes up");
        marks.reach(99, &list);
        assert_eq!(marks.len(), 4, "a place that is not there is not marked");
    }

    #[test]
    fn marks_are_not_trusted_when_the_playlist_changed() {
        let marks = Marks::on(7, [(0, "a".to_string()), (2, "c".to_string())]);
        assert_eq!(marks.places(&paths("abc")), Some([0, 2].into()));
        assert_eq!(marks.places(&paths("abd")), None);
        assert_eq!(marks.places(&paths("ab")), None);
        assert_eq!(marks.places(&paths("abcd")), Some([0, 2].into()));
    }
}
