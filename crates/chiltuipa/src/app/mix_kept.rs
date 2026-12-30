//! The lists a Song Swarm drew, kept as they were drawn (#473).
//!
//! A list that is on screen, or that one can go back to, keeps its songs and their order until the listener asks for
//! another one. A second draw would not give the same list: the first one has told `mix_recent.rs` what it had, and
//! those songs step back.
//! Invariants: what was drawn is never changed; the songs that are gone from the library or blocked are only noted
//! beside it and left out where the list is shown, so a block that is undone brings a song back to its place; the
//! number of lists has a limit, and a list that a tab shows is never the one that goes.

use super::{Item, Page, Rows};
use chilpa_chiltuipa_mix::Mix;
use std::collections::{HashMap, HashSet, VecDeque};

/// The seed, the length and the number of the draw.
pub(super) type Key = (i64, usize, u64);

/// So many lists are kept for pages that are visited again.
const MOST: usize = 200;

/// The song under the cursor, and how many lines below the top of the list it stands.
type Place = (i64, usize);

pub(super) struct Kept {
    pub(super) mix: Mix,
    /// The songs of it that are not shown: gone from the library, or blocked.
    pub(super) out: HashSet<i64>,
    /// The visit it was shown on last, and where the cursor was then.
    pub(super) visit: u64,
    pub(super) place: Option<Place>,
}

impl Kept {
    /// The song the cursor goes to: the one it was on, or when that is left out the next one that is shown, or the one before.
    pub(super) fn landing(&self, was: i64) -> Option<i64> {
        let ids: Vec<i64> = self.mix.picks.iter().map(|p| p.id).collect();
        let at = ids.iter().position(|id| *id == was)?;
        ids[at..].iter().chain(ids[..at].iter().rev()).find(|id| !self.out.contains(id)).copied()
    }
}

#[derive(Default)]
pub(super) struct Lists {
    made: HashMap<Key, Kept>,
    /// The keys, the oldest first.
    order: VecDeque<Key>,
}

impl Lists {
    pub(super) fn has(&self, key: &Key) -> bool {
        self.made.contains_key(key)
    }

    pub(super) fn get(&self, key: &Key) -> Option<&Kept> {
        self.made.get(key)
    }

    pub(super) fn get_mut(&mut self, key: &Key) -> Option<&mut Kept> {
        self.made.get_mut(key)
    }

    pub(super) fn all_mut(&mut self) -> impl Iterator<Item = &mut Kept> {
        self.made.values_mut()
    }

    /// Keeps a new list. The oldest one that no tab shows (`open`) goes when there are too many.
    pub(super) fn add(&mut self, key: Key, mix: Mix, open: &[Key]) {
        if self.made.insert(key, Kept { mix, out: HashSet::new(), visit: 0, place: None }).is_none() {
            self.order.push_back(key);
        }
        if self.order.len() > MOST {
            if let Some(at) = self.order.iter().position(|k| *k != key && !open.contains(k)) {
                if let Some(old) = self.order.remove(at) {
                    self.made.remove(&old);
                }
            }
        }
    }
}

/// Where the cursor of a page that shows a list is; `None` when it is on no song of one.
pub(super) fn place_of(page: &Page) -> Option<Place> {
    let Rows::Mixed(items) = &page.rows else { return None };
    match items.get(page.cursor) {
        Some(Item::Pick { row, .. }) => Some((row.id, page.cursor.saturating_sub(page.top))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_chiltuipa_mix::{Pick, Shortage};

    fn mix(ids: &[i64]) -> Mix {
        let picks = ids.iter().map(|&id| Pick { id, score: 1, why: Vec::new(), reason: String::new() }).collect();
        Mix { picks, considered: ids.len(), widened: None, shortage: Shortage::default() }
    }

    #[test]
    fn the_cursor_stays_on_its_song_or_goes_to_the_next_one_that_is_shown() {
        let mut kept = Kept { mix: mix(&[1, 2, 3, 4]), out: HashSet::new(), visit: 0, place: None };
        assert_eq!(kept.landing(3), Some(3));
        kept.out = HashSet::from([1, 3]);
        assert_eq!(kept.landing(3), Some(4), "the one after it");
        kept.out = HashSet::from([3, 4]);
        assert_eq!(kept.landing(3), Some(2), "nothing after it: the one before");
        kept.out = HashSet::from([1, 2, 3, 4]);
        assert_eq!(kept.landing(3), None);
        assert_eq!(kept.landing(9), None, "not of this list");
    }

    #[test]
    fn many_lists_push_out_the_oldest_but_never_one_that_is_open() {
        let mut lists = Lists::default();
        for n in 0..MOST as u64 + 2 {
            lists.add((1, 25, n), mix(&[1]), &[(1, 25, 0)]);
        }
        assert_eq!((lists.made.len(), lists.order.len()), (MOST, MOST));
        assert!(lists.has(&(1, 25, 0)), "a tab shows it");
        assert!(!lists.has(&(1, 25, 1)) && !lists.has(&(1, 25, 2)), "the oldest of the others are gone");
        assert!(lists.has(&(1, 25, 3)) && lists.has(&(1, 25, MOST as u64 + 1)));
    }
}
