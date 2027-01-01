//! Tidying up a playlist: which songs stand in it twice, which songs of
//! another playlist it does not have yet, and how it comes into the order that
//! is shown.
//!
//! Two songs are the same when the library has them under one number; a song
//! that the library does not hold is known by its path. Two files of one
//! recording are two songs: only the listener knows which of them may go.
//!
//! Invariants: the first of several same songs is never a double; an order is
//! given only when both lists hold the same songs, each as often.

use crate::Song;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// The songs that were met so far.
#[derive(Default)]
struct Met<'a> {
    ids: HashSet<i64>,
    paths: HashSet<&'a str>,
    /// Of the songs without a number: one with a number is the same only as these.
    loose: HashSet<&'a str>,
}

impl<'a> Met<'a> {
    fn with(songs: &'a [Song]) -> Self {
        let mut met = Met::default();
        for song in songs {
            met.is_new(song);
        }
        met
    }

    /// Takes the song in. False when the same one was there before.
    fn is_new(&mut self, song: &'a Song) -> bool {
        let there = if song.id == 0 { self.paths.contains(song.path.as_str()) } else { self.ids.contains(&song.id) || self.loose.contains(song.path.as_str()) };
        self.paths.insert(&song.path);
        if song.id == 0 {
            self.loose.insert(&song.path);
        } else {
            self.ids.insert(song.id);
        }
        !there
    }
}

/// The places of the songs that stand in the list before already.
pub fn doubles(songs: &[Song]) -> BTreeSet<usize> {
    let mut met = Met::default();
    songs.iter().enumerate().filter(|&(_, song)| !met.is_new(song)).map(|(place, _)| place).collect()
}

/// The songs of `more` that `there` does not have, each once, in their order.
pub fn new_songs(there: &[Song], more: &[Song]) -> Vec<Song> {
    let mut met = Met::with(there);
    more.iter().filter(|&song| met.is_new(song)).cloned().collect()
}

/// The order that turns `own` into `shown`: for each place the one where its song stood before. `None` when they do
/// not hold the same songs.
pub fn order_of(own: &[Song], shown: &[Song]) -> Option<Vec<usize>> {
    if own.len() != shown.len() {
        return None;
    }
    let mut places: HashMap<(i64, &str), VecDeque<usize>> = HashMap::new();
    for (place, song) in own.iter().enumerate() {
        places.entry((song.id, song.path.as_str())).or_default().push_back(place);
    }
    shown.iter().map(|song| places.get_mut(&(song.id, song.path.as_str()))?.pop_front()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: i64, path: &str) -> Song {
        Song { id, path: path.into() }
    }

    #[test]
    fn a_double_is_the_same_song_further_down() {
        let list = [song(1, "/a"), song(2, "/b"), song(1, "/a"), song(0, "/c"), song(3, "/d"), song(1, "/a"), song(0, "/c")];
        assert_eq!(doubles(&list), BTreeSet::from([2, 5, 6]));
        assert!(doubles(&list[..2]).is_empty());
        assert!(doubles(&[]).is_empty());
    }

    #[test]
    fn songs_without_a_number_are_known_by_their_path_only() {
        assert!(doubles(&[song(0, "/a"), song(0, "/b")]).is_empty());
        assert_eq!(doubles(&[song(0, "/a"), song(4, "/a")]), BTreeSet::from([1]), "the library took the file in since");
        assert_eq!(doubles(&[song(4, "/a"), song(0, "/a")]), BTreeSet::from([1]));
        // Two numbers are two songs, whatever file they are cut from.
        assert!(doubles(&[song(4, "/disc"), song(5, "/disc")]).is_empty());
    }

    #[test]
    fn only_what_is_not_there_comes_in_and_only_once() {
        let there = [song(1, "/a"), song(0, "/x")];
        let more = [song(2, "/b"), song(1, "/a"), song(0, "/x"), song(2, "/b"), song(3, "/c")];
        assert_eq!(new_songs(&there, &more), [song(2, "/b"), song(3, "/c")]);
        assert!(new_songs(&there, &there).is_empty());
    }

    #[test]
    fn the_order_shown_as_places_of_the_own_order() {
        let own = [song(3, "/c"), song(1, "/a"), song(3, "/c"), song(2, "/b")];
        let shown = [song(1, "/a"), song(2, "/b"), song(3, "/c"), song(3, "/c")];
        assert_eq!(order_of(&own, &shown), Some(vec![1, 3, 0, 2]), "same songs keep their order, so no move is wasted");
        assert_eq!(order_of(&own, &own), Some(vec![0, 1, 2, 3]));
        assert_eq!(order_of(&own, &shown[..3]), None);
        assert_eq!(order_of(&own, &[song(1, "/a"), song(1, "/a"), song(3, "/c"), song(2, "/b")]), None);
    }
}
