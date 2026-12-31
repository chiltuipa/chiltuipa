//! The pages of the window: which page is open for each visit, how its rows
//! are read (on the facade's query thread, or at once), the cursor's row,
//! the queue page and the cover beside the list.
//!
//! Invariants: a page exists for a visit as soon as it is asked for, and its
//! rows are `Loading` until they arrive; rows come back by visit, so a late
//! answer for a page that was left fills that page and no other; long lists
//! hold ids and read their rows `PAGE` at a time.

use super::{App, Item, Page, Rows, PAGE};
use chilpa_api::navigation::{Route, Screen};

impl App {
    /// The list the cursor is in: the queue while it is open, or the page.
    pub fn page(&mut self) -> &mut Page {
        if let Some(queue) = &mut self.queue {
            return queue;
        }
        self.pages.entry(self.tabs.visit()).or_default()
    }

    /// Reads the page the active tab is on, unless it is there already.
    pub(super) fn load(&mut self) {
        let visit = self.tabs.visit();
        if self.pages.contains_key(&visit) {
            return;
        }
        self.pages.insert(visit, Page::default());
        self.blocked_read();
        self.read_page(visit, self.tabs.current());
    }

    pub(super) fn read_page(&mut self, visit: u64, at: Route) {
        self.read_page_as(visit, at, false);
    }

    /// `again`: the library changed under a page that is open; a search keeps its place and what the sources said.
    pub(super) fn read_page_as(&mut self, visit: u64, at: Route, again: bool) {
        if again && at.screen == Screen::Search {
            if let Some(view) = self.searched.get(&visit).filter(|view| view.library.is_some()) {
                // Only the library's part is read again; the sources are not asked, the page is made from its old rows
                // until the new answer arrives (`take_library`).
                let (parsed, mended) = (view.parsed.clone(), view.mended.clone());
                self.ask(visit, move |reader| super::found::library_rows(reader, &parsed, &mended));
                return;
            }
        }
        let filter = self.filter.clone();
        match at.screen {
            Screen::Albums | Screen::Library => {
                let order = self.api.album_order();
                // A filter is a query over tracks; its records are what is
                // left of the grid.
                self.ask(visit, move |reader| {
                    if filter.query.is_some() {
                        Rows::Albums(reader.snapshot(&filter, chilpa_api::TrackOrder::Album).album_ids)
                    } else {
                        Rows::Albums(reader.albums_view(&order, "", "", &filter).ids)
                    }
                });
            }
            Screen::Home => self.read_home(visit),
            Screen::Artists => self.ask(visit, |reader| Rows::Artists(reader.artists("album"))),
            Screen::Tracks => self.ask(visit, move |reader| Rows::Tracks(reader.snapshot(&filter, chilpa_api::TrackOrder::Title).ids)),
            Screen::Artist => {
                // Their own records, then the ones they appear on (compilations, guests): the search counts both (#308).
                let mut ids: Vec<i64> = self.api.artist_albums(&at.key).iter().map(|a| a.id).collect();
                if !self.api.blacklist_artist_blocked(&at.key) {
                    let own: std::collections::HashSet<i64> = ids.iter().copied().collect();
                    ids.extend(self.api.artist_appearances(&at.key).iter().map(|a| a.id).filter(|id| !own.contains(id)));
                }
                self.fill(visit, Rows::Albums(ids));
            }
            Screen::Album if at.id < 0 && at.key.is_empty() => self.read_source_album(visit, at.id),
            Screen::Album => {
                let items = self.album_items(at.id, &at.key);
                self.fill(visit, Rows::Mixed(items));
            }
            Screen::OpenMedia => {
                let rows = self.media_items();
                self.fill(visit, rows);
            }
            Screen::Search => {
                let (target, line) = at.key.split_once(' ').unwrap_or(("all", &at.key));
                // Words before the text (`artist mountain`, `song: mississippi queen`) narrow the search; what is sent
                // to the sources is the text without them (#266).
                let names: Vec<(String, String)> = self.api.source_panels().into_iter().filter(|p| !p.name.is_empty()).map(|p| (p.name.split_whitespace().next().unwrap_or_default().to_lowercase(), p.id)).collect();
                let known: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
                let parsed = chilpa_chiltuipa_rank::parse(line, &known);
                let target = parsed.source().and_then(|s| names.iter().find(|(name, _)| name == s)).map_or(target.to_string(), |(_, id)| id.clone());
                // Asks the plugins too; what they find arrives with a tick.
                self.api.search_in(&parsed.text(), 200, &target);
                let library = target == "all" || target == "local";
                let mended = std::sync::Arc::new(std::sync::Mutex::new(None));
                self.begin_search(visit, parsed.clone(), &target, mended.clone(), library);
                if library {
                    // Without headings: the page puts them where its order says (`found.rs`).
                    self.ask(visit, move |reader| super::found::library_rows(reader, &parsed, &mended));
                } else {
                    self.fill(visit, Rows::Mixed(Vec::new()));
                }
            }
            Screen::Source if at.key.starts_with("mix:") => self.mix_page(visit, at),
            Screen::PlaylistManager => {
                let items = self.playlist_list_items();
                self.fill(visit, Rows::Mixed(items));
            }
            // One of the lists of the week: Chilpa makes it (the same until Monday); a song plays it as the queue.
            Screen::SmartPlaylist if at.id < 0 => {
                let id = at.id;
                self.ask(visit, move |reader| Rows::Mixed(reader.smart_list_page(id).1.into_iter().map(|row| Item::Track { row, key: String::new() }).collect()));
            }
            Screen::SmartPlaylist => self.smart_page(visit, at.id),
            Screen::Playlist => {
                let rows = self.playlist_track_items(at.id);
                self.fill(visit, rows);
            }
            other => self.fill(visit, Rows::Failed(format!("The {} page is not in the console version", other.name()))),
        }
    }

    /// Reads on the facade's query thread; the rows come back with a tick.
    pub(super) fn ask(&mut self, visit: u64, read: impl FnOnce(&chilpa_api::Reader) -> Rows + Send + 'static) {
        if self.worker.is_none() {
            self.worker = self.api.query_worker();
        }
        let tell = self.tell.clone();
        let sent = self.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                let _ = tell.send((visit, match reader {
                    Ok(reader) => read(reader),
                    Err(why) => Rows::Failed(why.to_string()),
                }));
            })
        });
        if !sent {
            self.worker = None;
            let why = self.api.now_playing().error.clone();
            self.fill(visit, Rows::Failed(why));
        }
    }

    pub(super) fn fill(&mut self, visit: u64, rows: Rows) {
        let (rows, various, raw) = self.join_rows(rows);
        let Some(page) = self.pages.get_mut(&visit) else { return };
        // A list read again keeps its row under the cursor, on the same line of the screen, when rows came above it.
        let again = page.keep_row > 0;
        page.keep_row = page.keep_row.saturating_sub(1);
        let kept = again.then(|| row_key(&page.rows, page.cursor).and_then(|key| row_at(&rows, page.cursor, &key)).map(|at| (at, at.saturating_sub(page.cursor.saturating_sub(page.top))))).flatten();
        page.rows = rows;
        page.various = various;
        page.raw = raw;
        page.albums.clear();
        page.tracks.clear();
        if let Some((cursor, top)) = kept {
            (page.cursor, page.top) = (cursor, top);
        }
        page.cursor = page.cursor.min(page.rows.len().saturating_sub(1));
        page.settle(1);
    }

    /// The library changed underneath: every page is read again, in place.
    pub(super) fn reload(&mut self) {
        self.reload_as(false);
    }

    /// `keep`: the library changed by itself (a sync, a scan), not by something the listener did to the list: the
    /// row under the cursor stays under it. A narrowed, sorted or banned list is drawn as it was always.
    pub(super) fn reload_as(&mut self, keep: bool) {
        self.discover_library_changed();
        self.every_album = None;
        self.torn_old = true;
        self.hunt = None;
        self.marks = None;
        self.mix_forget_for(keep);
        let active = self.tabs.visit();
        self.mix_note_places();
        self.pages.retain(|visit, _| *visit == active);
        super::found::forget_closed(&mut self.searched, |visit| visit == active);
        // Only the pages whose read always ends in `fill` keep their row, or the count would wait for an answer that never comes.
        let at = self.tabs.current();
        let fills = keep && matches!(at.screen, Screen::Albums | Screen::Library | Screen::Artists | Screen::Tracks | Screen::Artist | Screen::OpenMedia | Screen::PlaylistManager | Screen::Playlist) || (at.screen == Screen::Album && !(at.id < 0 && at.key.is_empty()));
        let page = self.pages.entry(active).or_default();
        page.keep_row = if fills { page.keep_row.saturating_add(1) } else { 0 };
        self.read_page_as(active, self.tabs.current(), keep);
    }

    /// The row at `at`, read from the library when it is not at hand. A song whose title tag is blank has the name of its file.
    pub fn item(&mut self, at: usize) -> Option<Item> {
        self.item_as_read(at).map(crate::untitled::named)
    }

    // A page of rows is only put in once it was read, which an entry cannot say.
    #[allow(clippy::map_entry)]
    fn item_as_read(&mut self, at: usize) -> Option<Item> {
        let App { api, queue, pages, tabs, .. } = self;
        let page = match queue {
            Some(queue) => queue,
            None => pages.get_mut(&tabs.visit())?,
        };
        match &page.rows {
            Rows::Loading | Rows::Failed(_) => None,
            Rows::Artists(artists) => artists.get(at).cloned().map(Item::Artist),
            Rows::Mixed(items) => items.get(at).cloned(),
            Rows::Albums(ids) => {
                let (slot, from) = (at / PAGE, at / PAGE * PAGE);
                if !page.albums.contains_key(&slot) {
                    let wanted = ids.get(from..(from + PAGE).min(ids.len()))?;
                    page.albums.insert(slot, api.albums_by_ids(wanted));
                }
                let id = ids.get(at)?;
                let mut album = page.albums[&slot].iter().find(|album| album.id == *id).cloned()?;
                if let Some(songs) = page.various.get(id) {
                    album.artist = crate::torn::VARIOUS_ARTISTS.to_string();
                    album.track_count = *songs;
                } else if let Some(rows) = self.joined.get(id) {
                    // Said on the row: the page shows each of them.
                    album.artist = crate::copies::with_count(&album.artist, *rows);
                }
                Some(Item::Album(album))
            }
            Rows::Tracks(ids) => {
                let (slot, from) = (at / PAGE, at / PAGE * PAGE);
                if !page.tracks.contains_key(&slot) {
                    let wanted = ids.get(from..(from + PAGE).min(ids.len()))?;
                    page.tracks.insert(slot, api.track_rows(wanted));
                }
                page.tracks[&slot].get(at - from)?.clone().map(|row| Item::Track { row, key: String::new() })
            }
        }
    }

    pub(super) fn go(&mut self, to: Route) {
        self.leave_page();
        if let Some(page) = self.pages.get_mut(&self.tabs.visit()) {
            page.keep_row = 0;
        }
        // The words that narrow the list of playlists travel in the key of its route (`:playlists WORDS`).
        self.playlist_find = if to.screen == Screen::PlaylistManager { to.key.clone() } else { String::new() };
        self.finding = false;
        self.queue = None;
        self.tabs.go(to);
        self.load();
    }

    /// The cover beside the list: of the row under the cursor, of the page's
    /// record or artist, or of what plays when the queue is open.
    pub fn beside(&mut self) -> (String, String, String) {
        if self.queue.is_some() || self.lyrics {
            return (self.now.artwork.clone(), self.now.album.clone(), self.now.artist.clone());
        }
        let at = self.tabs.current();
        if at.screen == Screen::Album {
            if let Some(album) = self.api.album(at.id) {
                if at.id < 0 {
                    // A streaming record: the card's own path is stale, the catalog asks for the cover and
                    // has it later. What was shown stays; the cursor's song never stands in for it.
                    let art = self.api.source_album_artwork(at.id, true);
                    let page = self.page();
                    return keep_cover(&mut page.cover, (art, album.title, album.artist));
                }
                let art = self.standin(album.id, album.artwork_path);
                return (art, album.title, album.artist);
            }
        }
        let cursor = self.page().cursor;
        match self.item(cursor) {
            // A record of a source: its card's path is stale, the catalog has the cover when it arrives.
            Some(Item::Album(album) | Item::Found { album, .. }) if album.id < 0 => {
                let art = self.api.source_album_artwork(album.id, true);
                let candidate = if art.is_empty() { album.artwork_path.as_str() } else { art.as_str() };
                (self.album_covers.source_cover(album.id, candidate), album.title, album.artist)
            }
            Some(Item::Album(album) | Item::Found { album, .. }) => {
                if !album.artwork_path.is_empty() {
                    self.album_covers.forget(album.id);
                }
                (self.standin(album.id, album.artwork_path), album.title, album.artist)
            }
            Some(Item::Artist(artist)) => (self.artist_picture(&artist.name, &artist.artwork_path), artist.name, String::new()),
            // A song of a source (in a search or a playlist): the record's cover as the catalog has it now.
            Some(Item::Track { row, .. } | Item::Pick { row, .. }) if row.album_id < 0 => {
                let art = self.api.source_album_artwork(row.album_id, true);
                let candidate = if art.is_empty() { row.artwork_path.as_str() } else { art.as_str() };
                (self.album_covers.source_cover(row.album_id, candidate), row.album, row.artist)
            }
            Some(Item::Track { row, .. } | Item::Pick { row, .. }) => (self.standin(row.album_id, row.artwork_path), row.album, row.artist),
            _ => Default::default(),
        }
    }

    pub fn favorite(&mut self, id: i64) -> bool {
        if let super::Playback::Remote(r) = &self.playback {
            if let Some(&pending) = r.pending_favorites.get(&id) {
                return pending;
            }
        }
        self.marks_now();
        self.marks.as_ref().is_some_and(|marks| marks.favorite("track", &id.to_string()))
    }

}


/// The cover of a streaming record's page: a fresh one is kept; none yet (or one the source took away
/// for a moment) leaves the last one that was shown. The title and artist always follow the card.
pub(super) fn keep_cover(kept: &mut Option<(String, String, String)>, fresh: (String, String, String)) -> (String, String, String) {
    let (art, title, artist) = fresh;
    let art = if art.is_empty() { kept.as_ref().map(|k| k.0.clone()).unwrap_or_default() } else { art };
    *kept = (!art.is_empty()).then(|| (art.clone(), title.clone(), artist.clone()));
    (art, title, artist)
}

/// What the row at `at` is called while the list is read again.
fn row_key(rows: &Rows, at: usize) -> Option<String> {
    match rows {
        Rows::Albums(ids) => ids.get(at).map(|id| format!("album:{id}")),
        Rows::Tracks(ids) => ids.get(at).map(|id| format!("track:{id}")),
        Rows::Artists(artists) => artists.get(at).map(|a| format!("artist:{}", a.name)),
        Rows::Mixed(items) => items.get(at).map(super::found::identity),
        Rows::Loading | Rows::Failed(_) => None,
    }
}

/// Where the row called `key` stands in `rows`: the place it had, if it is still there, else where it moved to.
fn row_at(rows: &Rows, was: usize, key: &str) -> Option<usize> {
    let wanted = key.split_once(':').and_then(|(_, id)| id.parse::<i64>().ok());
    let same = |id: &i64, _: &str| Some(*id) == wanted;
    match rows {
        Rows::Albums(ids) => ids.get(was).filter(|id| same(id, "album")).map(|_| was).or_else(|| ids.iter().position(|id| same(id, "album"))),
        Rows::Tracks(ids) => ids.get(was).filter(|id| same(id, "track")).map(|_| was).or_else(|| ids.iter().position(|id| same(id, "track"))),
        Rows::Artists(artists) => artists.iter().position(|a| format!("artist:{}", a.name) == key),
        Rows::Mixed(items) => items.get(was).filter(|i| super::found::identity(i) == key).map(|_| was).or_else(|| items.iter().position(|i| super::found::identity(i) == key)),
        Rows::Loading | Rows::Failed(_) => None,
    }
}

#[cfg(test)]
mod cover_tests {
    use super::keep_cover;

    fn card(art: &str) -> (String, String, String) {
        (art.into(), "Record".into(), "Band".into())
    }

    #[test]
    fn a_cover_that_was_shown_stays_when_the_card_has_none_again() {
        let mut kept = None;
        assert_eq!(keep_cover(&mut kept, card("/c/a.jpg")).0, "/c/a.jpg");
        assert_eq!(keep_cover(&mut kept, card("")).0, "/c/a.jpg", "the cover went away");
        assert_eq!(keep_cover(&mut kept, card("")).0, "/c/a.jpg", "the cover went away at the next look");
    }

    #[test]
    fn a_late_cover_appears_and_a_new_one_replaces_the_old() {
        let mut kept = None;
        assert_eq!(keep_cover(&mut kept, card("")).0, "");
        assert_eq!(keep_cover(&mut kept, card("/c/a.jpg")).0, "/c/a.jpg");
        assert_eq!(keep_cover(&mut kept, card("/c/b.jpg")).0, "/c/b.jpg");
    }
}
