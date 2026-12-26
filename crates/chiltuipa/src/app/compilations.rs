//! A compilation a server tore into one album for each artist, as one entry.
//!
//! One rule for the list, a search, the page, play and queue: the groups are
//! those of the whole library (read once, until it changes, in small slices between ticks), and a
//! list shows a group as one entry only when every part of it is on that list. The entry then opens as "comp" and the page, play and
//! queue follow that entry; anywhere else the parts are albums as before.

use super::{App, Item, Page, Rows};
use crate::torn::Hunt;
use chilpa_api::{Album, Filter, TrackRow};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Joining long lists again costs more than finding a compilation, so what is found within this time is joined at once.
const REJOIN: Duration = Duration::from_millis(250);

impl App {
    /// Every album of the library, read once and kept until the library changes.
    pub(super) fn every(&mut self) -> &[Album] {
        if self.every_album.is_none() {
            let order = self.api.album_order();
            let ids = self.api.reader().map(|reader| reader.albums_view(&order, "", "", &Filter::default()).ids).unwrap_or_default();
            self.every_album = Some(crate::copies::read_in_chunks(&ids, |chunk| self.api.albums_by_ids(chunk)));
        }
        self.every_album.as_deref().unwrap_or_default()
    }

    /// The compilations of the library found so far, as lists of part ids. The first call starts the
    /// reading that finds them, a slice for each tick (`hunt_tick`), so that nothing waits for it. After a
    /// change of the library the groups of the last reading stay until the new one is done.
    fn groups(&mut self) -> &[Vec<i64>] {
        if self.torn.is_none() || std::mem::take(&mut self.torn_old) {
            self.torn.get_or_insert_with(Vec::new);
            self.torn_old = false;
            self.fresh.clear();
            self.hunt = Some(match self.every_album.as_deref() {
                Some(albums) => Hunt::of(albums),
                None => {
                    let order = self.api.album_order();
                    let ids = self.api.reader().map(|reader| reader.albums_view(&order, "", "", &Filter::default()).ids).unwrap_or_default();
                    Hunt::reading(ids)
                }
            });
        }
        self.torn.as_deref().unwrap_or_default()
    }

    /// One slice of the reading that finds compilations. A compilation found is joined into every
    /// list that is on show, in place. True when a list changed.
    pub(super) fn hunt_tick(&mut self) -> bool {
        let Some(mut hunt) = self.hunt.take() else { return false };
        // Two readers of one facade, one after the other.
        let api = std::cell::RefCell::new(&mut self.api);
        let found = hunt.step(&mut |ids| api.borrow_mut().albums_by_ids(ids), &mut |id| api.borrow_mut().album_track_rows(id), self.hunt_slice);
        if found.is_empty() && !hunt.finished() && !self.unjoined {
            self.hunt = Some(hunt);
            return false;
        }
        let known = self.torn.get_or_insert_with(Vec::new);
        let before = known.clone();
        crate::torn::merge(&mut self.fresh, found.clone());
        crate::torn::merge(known, found);
        let done = hunt.finished();
        if done {
            // What only the last reading knew is no compilation any more.
            *known = std::mem::take(&mut self.fresh);
            if self.every_album.is_none() {
                self.every_album = Some(hunt.into_albums());
            }
        } else {
            self.hunt = Some(hunt);
        }
        self.unjoined |= self.torn.as_ref() != Some(&before);
        if !self.unjoined || (!done && self.rejoined.is_some_and(|at| at.elapsed() < REJOIN)) {
            return false;
        }
        self.unjoined = false;
        self.rejoin();
        self.rejoined = Some(Instant::now());
        true
    }

    /// Whether the compilations are still being looked for.
    pub fn hunting(&self) -> bool {
        self.hunt.is_some()
    }

    /// Joins the compilations known now into the lists that are on show. The row under the cursor stays
    /// under it: the cursor follows the album by its id (a part that joined is followed to its entry),
    /// and the first row on screen moves with it.
    fn rejoin(&mut self) {
        let visits: Vec<u64> = self.pages.iter().filter(|(_, page)| page.raw.is_some()).map(|(visit, _)| *visit).collect();
        for visit in visits {
            let Some(page) = self.pages.get_mut(&visit) else { continue };
            let Some((ids, songs, keys)) = page.raw.take() else { continue };
            let (cursor, top) = (page.cursor, page.top);
            let selected = match &page.rows {
                Rows::Albums(kept) => kept.get(cursor).copied(),
                _ => None,
            };
            let (rows, various) = self.join_list(&ids, &songs, &keys);
            let Some(page) = self.pages.get_mut(&visit) else { continue };
            let Rows::Albums(kept) = &rows else { continue };
            let (at, first_on_screen) = crate::torn::follow(kept, selected, self.torn.as_deref().unwrap_or_default(), cursor, top);
            page.top = first_on_screen;
            page.cursor = at;
            page.rows = rows;
            page.various = various;
            page.albums.clear();
            page.raw = Some((ids, songs, keys));
        }
        // The page of a compilation lists the songs of the parts known when it was read.
        let (visit, at) = (self.tabs.visit(), self.tabs.current());
        if at.screen == chilpa_api::navigation::Screen::Album && at.key == "comp" {
            let songs = self.compilation_rows(at.id).len();
            if songs != 0 && self.pages.get(&visit).is_some_and(|page| page.rows.len() != songs) {
                self.read_page(visit, at);
            }
        }
    }

    /// The groups whose every part is among `ids`.
    fn groups_within(&mut self, ids: &[i64]) -> Vec<Vec<i64>> {
        // A list of fewer albums than a group has parts cannot hold one: nothing is read for it.
        if !crate::torn::could_hold_group(ids.len()) {
            return Vec::new();
        }
        let present: HashSet<i64> = ids.iter().copied().collect();
        crate::torn::whole_groups(self.groups(), &present)
    }

    /// The albums `ids` of a list, as the listener sees them: compilations known now joined, records
    /// in several folders as one. Says which entries are compilations, with their song count.
    fn join_list(&mut self, ids: &[i64], songs: &HashMap<i64, usize>, keys: &HashMap<i64, String>) -> (Rows, HashMap<i64, usize>) {
        let groups = self.groups_within(ids);
        let (listed, various) = crate::torn::join_compilations(ids, &groups, songs);
        let (kept, counts) = crate::copies::join_ids_keyed(&listed, keys);
        // What this read says replaces what an earlier one said of these ids.
        let these: HashSet<i64> = ids.iter().copied().collect();
        self.joined.retain(|id, _| !these.contains(id));
        self.joined.extend(counts);
        (Rows::Albums(kept), various)
    }

    /// The rows of a list as the listener sees them: one entry for each record, however many
    /// folders hold it, and one for each compilation of which the list has every part (those found
    /// so far; `rejoin` adds the rest as they are found). Says which entries are compilations, with
    /// their song count, and gives the list as the library gave it for that.
    pub(super) fn join_rows(&mut self, rows: Rows) -> (Rows, HashMap<i64, usize>, Option<super::state::RawList>) {
        match rows {
            Rows::Albums(ids) if ids.len() > 1 => {
                // In chunks, as the library asks for a few hundred at a time.
                let albums = crate::copies::read_in_chunks(&ids, |chunk| self.api.albums_by_ids(chunk));
                let keys = crate::copies::keys(&albums);
                let songs = crate::torn::song_counts(&albums);
                let (rows, various) = self.join_list(&ids, &songs, &keys);
                let raw = crate::torn::could_hold_group(ids.len()).then_some((ids, songs, keys));
                (rows, various, raw)
            }
            // A search: its albums are one run of rows, built once and put back in its place.
            Rows::Mixed(mut items) if items.iter().filter(|i| matches!(i, Item::Album(_))).count() > 2 => {
                let first = items.iter().position(|i| matches!(i, Item::Album(_))).unwrap_or(0);
                let found: Vec<Album> = items.iter().filter_map(|i| if let Item::Album(a) = i { Some(a.clone()) } else { None }).collect();
                let ids: Vec<i64> = found.iter().map(|a| a.id).collect();
                let groups = self.groups_within(&ids);
                let (albums, various) = crate::torn::join_albums(found, &groups);
                items.retain(|i| !matches!(i, Item::Album(_)));
                items.splice(first..first, albums.into_iter().map(Item::Album));
                (Rows::Mixed(items), various, None)
            }
            other => (other, HashMap::new(), None),
        }
    }

    /// The songs of the compilation whose first part is `album`, in the order of the record;
    /// none when it is not one.
    pub(super) fn compilation_rows(&mut self, album: i64) -> Vec<TrackRow> {
        let parts = crate::torn::parts_with(self.groups(), album);
        let mut rows: Vec<TrackRow> = parts.into_iter().flat_map(|id| self.api.album_track_rows(id)).collect();
        crate::torn::in_record_order(&mut rows);
        rows
    }

    /// Whether the entry for `album` on the page in front is a whole compilation.
    pub(super) fn is_compilation(&mut self, album: i64) -> bool {
        self.page().is_whole(album)
    }
}

impl Page {
    /// Whether the entry for `album` on this page stands for a whole compilation.
    pub(super) fn is_whole(&self, album: i64) -> bool {
        self.various.contains_key(&album)
    }

    /// The key a page of `album` is opened with from this page: "comp" for a whole compilation.
    pub(super) fn entry_key(&self, album: i64) -> &'static str {
        if self.is_whole(album) { "comp" } else { "" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_entries_a_page_joined_open_as_a_compilation_and_a_new_page_knows_none() {
        let mut page = Page::default();
        page.various.insert(7, 14);
        assert!(page.is_whole(7) && !page.is_whole(8));
        assert_eq!((page.entry_key(7), page.entry_key(8)), ("comp", ""));
        assert_eq!(Page::default().entry_key(7), "", "what one page joined is not known to another");
    }
}
