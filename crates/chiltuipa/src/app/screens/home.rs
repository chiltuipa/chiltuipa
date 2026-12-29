//! The home page: what you listened to and what came in, as the first page.
//!
//! The sections, their order and their size are the choice Chilpa keeps under
//! `ui.home.sections` (read through `chilpa-chiltuipa-home`, never written here). The
//! rows come from `Chilpa::home_section`, which answers from its cache at once
//! and delivers a fresh answer later from its own reader, so a key press is
//! never held up. The page is a `Rows::Mixed` list: a heading for each
//! section and the rows under it, so the cursor, the keys and a screen reader
//! work as they do on every other list.
//!
//! Invariants: nothing is written into Chilpa's data; the page is rebuilt
//! only when an answer arrived or the choice or the history changed, so an
//! idle page is not redrawn; the cursor stays on the row it was on by
//! identity, or on the nearest row; a section with no rows has no heading.
//! This slice shows the library's own sections (recently played, recently
//! added, most played, recently played playlists); sections of a source are a later slice.
//! Discover (`discover.rs`) is ours, not one of Chilpa's sections: it comes first.

use super::super::{state::Anchor, App, Item, Page, Rows};
use chilpa_api::navigation::Screen;
use chilpa_api::HomeRows;
use chilpa_chiltuipa_home::{Request, Section};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Rows of a section when the choice names no size.
const ROWS: usize = 10;

/// Which sections the page shows, and what has arrived for each.
pub struct Home {
    sections: Vec<Section>,
    shelves: Vec<Option<HomeRows>>,
    /// What each section showed before it was asked again: it stays on the page until the new answer comes.
    held: Vec<(&'static str, HomeRows)>,
    /// Counts each time the sections are asked for again; an answer of an
    /// earlier count is dropped.
    round: u64,
    revision: i32,
    seen: i32,
    /// Answers arrived that the page does not show yet.
    pub(in crate::app) dirty: bool,
    /// The four ways were left out because a scan was reading; they come back when it stops and the library is still empty.
    scan_held: bool,
    /// Whether the rows were made for the screen reader mode (the place of a shelf is kept only in the other).
    built_for_reader: bool,
    /// When the sections were asked for.
    asked: std::time::Instant,
    tell: Sender<(u64, usize, HomeRows)>,
    told: Receiver<(u64, usize, HomeRows)>,
}

impl Default for Home {
    fn default() -> Home {
        let (tell, told) = channel();
        Home { sections: Vec::new(), shelves: Vec::new(), held: Vec::new(), round: 0, revision: 0, seen: 0, dirty: false, scan_held: false, built_for_reader: false, asked: std::time::Instant::now(), tell, told }
    }
}

/// The sections this slice draws, from the choice as it is kept.
pub fn shown(kept: &str) -> Vec<Section> {
    chilpa_chiltuipa_home::order(&chilpa_chiltuipa_home::parse(kept)).into_iter()
        .filter(|s| s.enabled && s.spec.id.starts_with("library."))
        .collect()
}

/// The rows of one shelf under its heading; none when there are none.
pub fn items(title: &str, rows: &HomeRows) -> Vec<Item> {
    let rows: Vec<Item> = match rows {
        HomeRows::Albums(albums) => albums.iter().cloned().map(Item::Album).collect(),
        HomeRows::Tracks(tracks) => tracks.iter().cloned().map(|row| Item::Track { row, key: String::new() }).collect(),
        HomeRows::Json(_) => Vec::new(),
    };
    if rows.is_empty() {
        return rows;
    }
    std::iter::once(Item::Heading(title.to_string())).chain(rows).collect()
}

/// Which row is the same row: a record by its id, a track by its id.
fn same(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Album(a), Item::Album(b)) | (Item::Found { album: a, .. }, Item::Found { album: b, .. }) => a.id == b.id,
        (Item::Track { row: a, .. }, Item::Track { row: b, .. }) => a.id == b.id,
        (Item::Begin { key: a, .. }, Item::Begin { key: b, .. }) => a == b,
        _ => false,
    }
}

impl App {
    /// The four ways of a first start, each with its key. Literals, so that the extractor sees them.
    fn begin_rows(&mut self) -> Vec<Item> {
        vec![
            Item::Heading(self.api.t("No music yet. Choose a way to begin.")),
            Item::Begin { key: 'a', label: self.api.t("Add a folder of music") },
            Item::Begin { key: 's', label: self.api.t("Connect a music server") },
            Item::Begin { key: 'p', label: self.api.t("Add a service or another plugin") },
            Item::Begin { key: 'r', label: self.api.t("Play a radio") },
        ]
    }
}

impl App {
    /// Asks for every section of the page; what is cached is shown at once.
    pub(in crate::app) fn read_home(&mut self, visit: u64) {
        let kept = self.api.preference(chilpa_chiltuipa_home::PREFERENCE).unwrap_or_default();
        let sections = shown(&kept);
        self.home.round += 1;
        self.home.revision = self.home.revision.wrapping_add(1);
        self.home.seen = self.api.listening_revision();
        let (round, revision) = (self.home.round, self.home.revision);
        let mut shelves = Vec::with_capacity(sections.len());
        for (at, section) in sections.iter().enumerate() {
            let (kind, limit) = match section.request(ROWS) {
                Request::Albums { kind, limit } => (kind, limit),
                Request::Tracks { limit } => (section.spec.source, limit),
                Request::Playlists { .. } | Request::Weekly => ("", 0),
            };
            if matches!(section.request(ROWS), Request::Weekly) {
                // Chilpa's lists of the week are made by its query thread, so they come with a tick.
                shelves.push(None);
                self.weekly_ask(round, at);
                continue;
            }
            if matches!(section.request(ROWS), Request::Playlists { .. }) {
                // The facade answers at once from its own list; there is no second answer to wait for.
                let limit = section.limit(ROWS);
                shelves.push(Some(HomeRows::Json(self.api.recently_listened_playlists(false, limit))));
                continue;
            }
            let tell = self.home.tell.clone();
            shelves.push(self.api.home_section(kind, limit, revision, move |rows| {
                let _ = tell.send((round, at, rows));
            }));
        }
        let before: Vec<(&'static str, HomeRows)> = std::mem::take(&mut self.home.held);
        self.home.held = sections.iter().zip(&shelves).filter_map(|(s, new)| new.clone().or_else(|| before.iter().find(|(id, _)| *id == s.spec.id).map(|(_, rows)| rows.clone())).map(|rows| (s.spec.id, rows))).collect();
        self.home.sections = sections;
        self.home.shelves = shelves;
        self.home.asked = std::time::Instant::now();
        self.discover_want(false);
        self.build_home(visit);
    }

    /// Whether a section was asked for and has not answered yet (for five seconds at most), so that the page is
    /// not called ready, and its screen not read, before the shelves are in.
    pub fn home_waiting(&self) -> bool {
        self.home.shelves.iter().any(Option::is_none) && self.home.asked.elapsed().as_secs() < 5
    }

    /// Puts the answers that arrived into the page; true when it changed.
    pub fn home_tick(&mut self) -> bool {
        while let Ok((round, at, rows)) = self.home.told.try_recv() {
            if round == self.home.round && at < self.home.shelves.len() {
                self.home.shelves[at] = Some(rows);
                self.home.dirty = true;
            }
        }
        // A play was written: the page is asked again, as long as it is the page in view.
        let on_home = self.tabs.current().screen == Screen::Home && self.queue.is_none();
        if on_home && self.api.listening_revision() != self.home.seen {
            self.read_home(self.tabs.visit());
            return true;
        }
        // The screen reader mode came on after the rows were made: the page is made again without the waiting place.
        if on_home && self.home.built_for_reader != self.reader.on {
            self.home.dirty = true;
        }
        // A scan that ends with no music leaves the four ways off until the page is made again.
        let scanning = self.api.scan_status().running;
        if on_home && self.home.scan_held && !scanning && self.library_empty() {
            self.home.dirty = true;
        }
        if on_home {
            self.home.scan_held = scanning && self.library_empty();
        }
        // Answers that came while another page was in view wait for the visit.
        if on_home && self.home.dirty {
            self.home.dirty = false;
            self.build_home(self.tabs.visit());
            return true;
        }
        false
    }

    /// The heading of a section, from the catalog; literals, so that the extractor sees them.
    fn title(&self, section: &Section) -> String {
        match section.spec.id {
            "library.recentlyPlayed" => self.api.t("Recently played"),
            "library.recentlyAdded" => self.api.t("Recently added"),
            "library.mostPlayed" => self.api.t("Most played tracks"),
            "library.weekly" => self.api.t("Playlists of the week"),
            "library.recentPlaylists" => self.api.t("Recently played playlists"),
            _ => String::new(),
        }
    }

    /// True when every section is turned off, so an empty page is the choice and not an empty library.
    pub fn home_all_off(&self) -> bool {
        self.home.sections.is_empty() && !self.config.home_discover
    }

    /// True when the library holds no record, so the home page offers the four ways to begin.
    pub fn library_empty(&mut self) -> bool {
        self.api.albums_sorted(chilpa_api::AlbumSort::Title, 1, 0).is_empty()
    }

    /// True when the home page is showing the four ways of a first start.
    pub fn home_begin(&self) -> bool {
        self.tabs.current().screen == Screen::Home && self.queue.is_none() && !self.page_over()
            && self.sheet.is_none() && self.menu.is_none() && !self.immersive && !self.finding && !self.playlist_asks()
            && matches!(self.pages.get(&self.tabs.visit()).map(|page| &page.rows), Some(Rows::Mixed(items)) if items.iter().any(|item| matches!(item, Item::Begin { .. })))
    }

    /// A letter of the four ways, only while they are on the home page.
    pub(in crate::app) fn begin_key(&mut self, event: &crossterm::event::KeyEvent) -> bool {
        if !self.home_begin() || !event.modifiers.is_empty() {
            return false;
        }
        let crossterm::event::KeyCode::Char(key) = event.code else { return false };
        if !matches!(key, 'a' | 's' | 'p' | 'r') {
            return false;
        }
        self.begin_go(key);
        true
    }

    /// Opens the page of one way. Plugin and radio run only when this window has their command.
    pub(in crate::app) fn begin_go(&mut self, key: char) {
        let word = match key {
            'a' => "folders",
            's' => "servers",
            'p' => "plugins",
            'r' => "radio",
            _ => return,
        };
        if self.open_way(word) {
            return;
        }
        // Literals, so that the extractor sees them.
        self.notice = match key {
            'p' => self.api.t("Plugins are not in this build yet."),
            'r' => self.api.t("Radio is not in this build yet."),
            _ => return,
        };
    }

    /// The lists of the week, asked of Chilpa on its query thread; the answer is a shelf with a tick.
    fn weekly_ask(&mut self, round: u64, at: usize) {
        if self.worker.is_none() {
            self.worker = self.api.query_worker();
        }
        let tell = self.home.tell.clone();
        let sent = self.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                if let Ok(reader) = reader {
                    let _ = tell.send((round, at, HomeRows::Json(reader.weekly_lists())));
                }
            })
        });
        if !sent {
            self.worker = None;
        }
    }

    /// The tiles of the shelf of the week: name, how many songs, the first cover.
    fn weekly_tiles(&mut self, text: &str) -> Vec<Item> {
        chilpa_chiltuipa_home::weekly(text).into_iter().map(|card| {
            let detail = self.api.tf("{} song", "{} songs", card.count as i64, &[&card.count.to_string()]);
            Item::Weekly { id: card.id, name: card.name, detail, cover: card.artwork_path }
        }).collect()
    }

    /// The playlists of a shelf as the list of playlists draws them (the count under the name).
    fn playlist_tiles(&mut self, text: &str) -> Vec<Item> {
        let names = self.origin_names();
        let lists = self.api.cached_playlists();
        chilpa_chiltuipa_home::playlists(text).iter().filter_map(|card| {
            let id: i64 = card.id.parse().ok()?;
            lists.iter().find(|p| p.id == id).cloned()
        }).collect::<Vec<_>>().into_iter().map(|p| self.playlist_row(p, &names)).collect()
    }

    /// The page's rows from the shelves as they are now.
    fn build_home(&mut self, visit: u64) {
        // An empty library is the first start: four ways, unless a scan is reading music in.
        if self.library_empty() {
            self.home.built_for_reader = self.reader.on;
            let scanning = self.api.scan_status().running;
            self.home.scan_held = scanning;
            let rows = if scanning { Vec::new() } else { self.begin_rows() };
            if let Some(page) = self.pages.get_mut(&visit) {
                keep_cursor(page, rows);
            }
            return;
        }
        self.home.scan_held = false;
        // Until the first answer the page says it is reading, as every page does.
        if !self.home.shelves.is_empty() && self.home.held.is_empty() && self.home.shelves.iter().all(Option::is_none) {
            return;
        }
        self.home.built_for_reader = self.reader.on;
        // Ours, and first (owner, 25 Dec): Discover is not one of the sections Chilpa's choice names.
        let mut rows: Vec<Item> = self.discover_items();
        let shown: Vec<(Section, Option<HomeRows>)> = self.home.sections.iter().cloned().zip(self.home.shelves.iter().cloned()).map(|(s, shelf)| { let held = self.home.held.iter().find(|(id, _)| *id == s.spec.id).map(|(_, rows)| rows.clone()); (s, shelf.or(held)) }).collect();
        for (section, shelf) in &shown {
            match shelf {
                Some(HomeRows::Json(text)) => {
                    let title = self.title(section);
                    let found = if section.spec.kind == chilpa_chiltuipa_home::Kind::Weekly { self.weekly_tiles(text) } else { self.playlist_tiles(text) };
                    if !found.is_empty() {
                        rows.push(Item::Heading(title));
                        rows.extend(found);
                    }
                }
                Some(shelf) => rows.extend(items(&self.title(section), shelf)),
                None => {}
            }
        }
        let Some(page) = self.pages.get_mut(&visit) else { return };
        if !matches!(&page.rows, Rows::Mixed(old) if old.len() == rows.len() && old.iter().zip(&rows).all(|(a, b)| same(a, b) || (matches!(a, Item::Heading(_)) && matches!(b, Item::Heading(_))))) {
            self.shelf.stale = true;
        }
        let untouched = !page.moved;
        let (old_titles, new_titles) = (shelf_titles(&page.rows), shelf_titles_of(&rows));
        let chosen = |page: &Page| match &page.rows { Rows::Mixed(items) => items.get(page.cursor).filter(|i| !matches!(i, Item::Heading(_) | Item::Waiting(_))).map(|i| (shelf_of(items, page.cursor).1, super::super::found::identity(i))), _ => None };
        let was = chosen(page);
        keep_cursor(page, rows);
        // The shelves come one after the other, and with them the choice of a listener who has not moved goes to the top
        // one: a screen reader says it, else it speaks of a tile that is no longer the chosen one.
        if untouched && self.reader.on && was.is_some() && chosen(page) != was {
            self.reader.say_row();
        }
        // The screen follows the shelves: what stood on top stays on top, and each shelf keeps its place along it.
        let scroll = &mut self.shelf.scroll;
        let offsets: Vec<usize> = new_titles.iter().map(|t| if untouched { 0 } else { old_titles.iter().position(|o| o == t).and_then(|n| scroll.offsets.get(n).copied()).unwrap_or(0) }).collect();
        scroll.top = if untouched { 0 } else { old_titles.get(scroll.top).and_then(|t| new_titles.iter().position(|n| n == t)).unwrap_or(0) };
        scroll.offsets = offsets;
    }
}

/// The headings of the shelves a list of rows makes (a shelf with no tile is none).
fn shelf_titles_of(rows: &[Item]) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        match row {
            Item::Heading(t) if rows.get(n + 1).is_some_and(|next| !matches!(next, Item::Heading(_))) => out.push(Some(t.clone())),
            Item::Heading(_) => {}
            _ if n == 0 => out.push(None),
            _ => {}
        }
    }
    out
}

fn shelf_titles(rows: &Rows) -> Vec<Option<String>> {
    match rows {
        Rows::Mixed(items) => shelf_titles_of(items),
        _ => Vec::new(),
    }
}

/// Replaces the rows. A listener who has not moved (no key or click moved the choice) is on the first tile
/// of the topmost shelf every time, whatever shelf came in. One who has moved keeps the same tile: the same
/// shelf (by its heading) and the same record in it; gone, its nearest neighbour in that shelf, or in the
/// nearest shelf when the shelf is gone. A record in two shelves is never taken from the shelf it was chosen in.
fn keep_cursor(page: &mut Page, rows: Vec<Item>) {
    let tile = |rows: &[Item], from: usize| (from..rows.len()).find(|&n| !matches!(rows[n], Item::Heading(_) | Item::Waiting(_)));
    if page.moved && page.anchor.is_none() {
        page.anchor = anchor_at(&page.rows, page.cursor);
    }
    let titles = shelf_titles_of(&rows);
    let at = match page.anchor.as_mut().filter(|_| page.moved) {
        Some(anchor) => match shelf_range(&rows, &anchor.shelf) {
            Some((first, end)) => {
                let found = (first..end).filter(|&n| super::super::found::identity(&rows[n]) == anchor.id).min_by_key(|n| (n - first).abs_diff(anchor.place));
                if let Some(n) = found {
                    anchor.place = n - first;
                }
                anchor.order = titles;
                found.unwrap_or_else(|| (first + anchor.place).min(end - 1))
            }
            // The shelf is gone (or read again): the first tile of the nearest shelf that stands, the one before it in the
            // order it had, else the one after it; its place and its tile wait for it to come back.
            None => {
                let at = anchor.order.iter().position(|t| *t == anchor.shelf);
                let standing = |t: &&Option<String>| titles.contains(t);
                let near = at.and_then(|p| anchor.order[..p].iter().rev().find(standing).or_else(|| anchor.order[p + 1..].iter().find(standing)));
                near.and_then(|t| shelf_range(&rows, t)).map(|(first, _)| first).or_else(|| tile(&rows, 0)).unwrap_or(0)
            }
        },
        None => tile(&rows, 0).unwrap_or(0),
    };
    page.rows = Rows::Mixed(rows);
    page.cursor = at.min(page.rows.len().saturating_sub(1));
    page.settle(1);
}

/// Where the choice is kept: the shelf's heading, the tile's identity and its place in the shelf, and the order the shelves had.
pub(in crate::app) fn anchor_at(rows: &Rows, cursor: usize) -> Option<Anchor> {
    let Rows::Mixed(old) = rows else { return None };
    let item = old.get(cursor).filter(|i| !matches!(i, Item::Heading(_) | Item::Waiting(_)))?;
    let (first, shelf) = shelf_of(old, cursor);
    Some(Anchor { shelf, id: super::super::found::identity(item), place: cursor - first, order: shelf_titles_of(old) })
}

/// The tile rows of the shelf with this heading (none for tiles before any heading), if it stands with a tile.
fn shelf_range(rows: &[Item], title: &Option<String>) -> Option<(usize, usize)> {
    let first = match title {
        Some(t) => rows.iter().position(|i| matches!(i, Item::Heading(h) if h == t))? + 1,
        None => 0,
    };
    let end = rows[first.min(rows.len())..].iter().position(|i| matches!(i, Item::Heading(_))).map_or(rows.len(), |n| first + n);
    (first < end && !matches!(rows[first], Item::Waiting(_))).then_some((first, end))
}

/// The first tile row of the shelf row `at` is in, and the shelf's heading (none for tiles before any heading).
fn shelf_of(rows: &[Item], at: usize) -> (usize, Option<String>) {
    match (0..=at).rev().find_map(|n| match &rows[n] { Item::Heading(t) => Some((n, t.clone())), _ => None }) {
        Some((n, t)) => (n + 1, Some(t)),
        None => (0, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_api::Album;

    fn album(id: i64, title: &str) -> Album {
        Album { id, title: title.into(), artist: String::new(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, ai_generated: None, explicit: Some(false) }
    }

    #[test]
    fn a_new_profile_shows_the_library_sections_in_order() {
        let ids: Vec<&str> = shown("").iter().map(|s| s.spec.id).collect();
        assert_eq!(ids, ["library.recentlyPlayed", "library.recentPlaylists", "library.recentlyAdded", "library.mostPlayed", "library.weekly"]);
    }

    #[test]
    fn the_choice_of_chilpa_decides_which_sections_and_in_which_order() {
        let kept = r#"[{"id":"library.mostPlayed","enabled":true,"size":3,"mode":""},{"id":"library.recentlyPlayed","enabled":false,"size":0,"mode":""}]"#;
        let sections = shown(kept);
        let ids: Vec<&str> = sections.iter().map(|s| s.spec.id).collect();
        assert_eq!(ids, ["library.mostPlayed", "library.recentPlaylists", "library.recentlyAdded", "library.weekly"]);
        assert_eq!(sections[0].limit(ROWS), 3);
        assert_eq!(sections[2].limit(ROWS), ROWS);
        assert!(shown("not json").len() == 5, "a broken choice is a new profile");
    }

    #[test]
    fn a_shelf_is_a_heading_and_its_rows_and_an_empty_shelf_is_nothing() {
        let rows = items("Recently added albums", &HomeRows::Albums(vec![album(1, "A"), album(2, "B")]));
        assert_eq!(rows.len(), 3);
        assert!(matches!(&rows[0], Item::Heading(t) if t == "Recently added albums"));
        assert!(matches!(&rows[2], Item::Album(a) if a.id == 2));
        assert!(items("x", &HomeRows::Albums(Vec::new())).is_empty());
        assert!(items("x", &HomeRows::Tracks(Vec::new())).is_empty());
        assert!(items("x", &HomeRows::Json("[]".into())).is_empty());
    }

    #[test]
    fn an_album_in_two_shelves_keeps_the_cursor_in_the_shelf_it_was_in() {
        let two = |first: &[i64], second: &[i64]| -> Vec<Item> {
            let mut rows = items("First", &HomeRows::Albums(first.iter().map(|i| album(*i, "t")).collect()));
            rows.extend(items("Second", &HomeRows::Albums(second.iter().map(|i| album(*i, "t")).collect())));
            rows
        };
        // Album 5 is row 1 of the first shelf and row 6 of the second.
        let mut page = Page { rows: Rows::Mixed(two(&[5, 1], &[2, 3, 5])), cursor: 6, moved: true, ..Page::default() };
        keep_cursor(&mut page, two(&[5, 1], &[2, 3, 5]));
        assert_eq!(page.cursor, 6, "the same row, not the first shelf");
        keep_cursor(&mut page, two(&[5, 1], &[9, 2, 3, 5]));
        assert_eq!(page.cursor, 7, "the second shelf moved one down and the cursor with it");
        page.cursor = 1;
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, two(&[9, 5, 1], &[2, 5]));
        assert_eq!(page.cursor, 2, "in the first shelf it stays in the first shelf");
        // Another shelf comes in above: the cursor stays on its record, on the first tile as on any other.
        let mut more = items("Discover", &HomeRows::Albums(vec![album(20, "t"), album(21, "t")]));
        more.extend(two(&[9, 5, 1], &[2, 5]));
        page.rows = Rows::Mixed(two(&[9, 5, 1], &[2, 5]));
        page.cursor = 1;
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, more.clone());
        assert_eq!(page.cursor, 4, "record 9 was row 1 and is row 4 now: the listener has not moved");
        page.rows = Rows::Mixed(two(&[9, 5, 1], &[2, 5]));
        page.cursor = 2;
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, more);
        assert_eq!(page.cursor, 5, "any other row is kept the same way");
    }

    #[test]
    fn the_cursor_stays_on_its_row_when_the_rows_move_and_is_never_on_a_heading() {
        let shelf = |ids: &[i64]| -> Vec<Item> { items("H", &HomeRows::Albums(ids.iter().map(|i| album(*i, "t")).collect())) };
        let mut page = Page { rows: Rows::Mixed(shelf(&[1, 2, 3])), cursor: 2, moved: true, ..Page::default() };
        keep_cursor(&mut page, shelf(&[9, 1, 2, 3]));
        assert_eq!(page.cursor, 3, "record 2 moved down one place");
        keep_cursor(&mut page, shelf(&[7]));
        assert_eq!(page.cursor, 1, "gone: the nearest row, not the heading");
        keep_cursor(&mut page, Vec::new());
        assert_eq!(page.cursor, 0);
        assert!(page.rows.is_empty());
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;
    use chilpa_api::Album;

    fn album(id: i64) -> Album {
        Album { id, title: "t".into(), artist: String::new(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, ai_generated: None, explicit: Some(false) }
    }

    fn shelf(title: &str, ids: &[i64]) -> Vec<Item> {
        items(title, &HomeRows::Albums(ids.iter().map(|i| album(*i)).collect()))
    }

    fn id_at(page: &Page) -> i64 {
        match &page.rows {
            Rows::Mixed(rows) => match &rows[page.cursor] {
                Item::Album(a) => a.id,
                other => panic!("not a tile: {other:?}"),
            },
            _ => panic!("no rows"),
        }
    }

    fn title_at(page: &Page) -> String {
        match &page.rows {
            Rows::Mixed(rows) => (0..page.cursor).rev().find_map(|n| match &rows[n] { Item::Heading(t) => Some(t.clone()), _ => None }).unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn start(rows: Vec<Item>) -> Page {
        let mut page = Page::default();
        keep_cursor(&mut page, rows);
        page
    }

    #[test]
    fn at_the_start_discover_arriving_late_takes_the_choice_to_its_first_tile_even_with_a_record_in_both_shelves() {
        let added: Vec<i64> = (1..=5).collect();
        let mut page = start(shelf("Recently added", &added));
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 1));
        // Discover comes in above, with a record that is also in Recently added (the last tile of Discover).
        let mut rows = vec![Item::Heading("Discover".into()), Item::Waiting("wait".into())];
        rows.extend(shelf("Recently added", &added));
        keep_cursor(&mut page, rows);
        let mut rows = shelf("Discover", &(10..=29).chain(std::iter::once(1)).collect::<Vec<_>>());
        rows.extend(shelf("Recently added", &added));
        keep_cursor(&mut page, rows);
        assert_eq!((title_at(&page), id_at(&page)), ("Discover".into(), 10), "not moved: the first tile of the topmost shelf, whatever arrived");
    }

    #[test]
    fn the_first_shelf_to_arrive_does_not_keep_the_choice_when_a_shelf_comes_in_above_it() {
        let mut page = start(shelf("Playlists of the week", &[100, 101]));
        keep_cursor(&mut page, [shelf("Recently added", &[1, 2, 3]), shelf("Playlists of the week", &[100, 101])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 1), "not moved: the topmost shelf");
        page.cursor += 1; // moved
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, [shelf("Playlists of the week", &[100, 101]), shelf("Recently added", &[1, 2, 3])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 2), "moved: the same tile");
    }

    #[test]
    fn a_listener_who_moved_keeps_shelf_and_record_when_the_same_record_stands_in_two_shelves() {
        let added: Vec<i64> = (1..=5).collect();
        let mut page = start(shelf("Recently added", &added));
        page.cursor = 3; // moved: record 3
        page.moved = true;
        page.anchor = None;
        let mut rows = shelf("Discover", &[3, 20, 21]);
        rows.extend(shelf("Recently added", &added));
        keep_cursor(&mut page, rows);
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 3), "not the copy in Discover");
    }

    #[test]
    fn a_list_made_anew_or_a_sync_keeps_the_tile_or_its_nearest_neighbour_in_its_shelf() {
        let mut page = start([shelf("Discover", &[10, 11, 12, 13]), shelf("Recently added", &[1, 2, 3])].concat());
        page.cursor = 3; // Discover, record 12
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, [shelf("Discover", &[12, 40, 41, 42]), shelf("Recently added", &[1, 2, 3])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Discover".into(), 12), "the same record, wherever it moved to");
        keep_cursor(&mut page, [shelf("Discover", &[50, 51, 52, 53]), shelf("Recently added", &[1, 2, 3])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Discover".into(), 50), "gone: its neighbour in the same shelf, not another shelf");
        page.cursor = 7; // Recently added, record 2
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, [shelf("Discover", &[50]), shelf("Recently added", &[9, 2, 3])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 2));
        // A sync that makes the shelf shorter.
        page.cursor = 4; // Recently added, record 2
        page.moved = true;
        page.anchor = None;
        keep_cursor(&mut page, [shelf("Discover", &[50]), shelf("Recently added", &[9])].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 9));
    }

    fn tile_ids(page: &Page) -> Vec<(String, i64)> {
        let Rows::Mixed(rows) = &page.rows else { return Vec::new() };
        let mut title = String::new();
        rows.iter().filter_map(|r| match r {
            Item::Heading(t) => { title = t.clone(); None }
            Item::Album(a) => Some((title.clone(), a.id)),
            _ => None,
        }).collect()
    }

    #[test]
    fn the_choice_comes_back_to_its_tile_after_its_shelf_was_empty_and_discover_arrived_above_it() {
        let discover: Vec<i64> = (200..221).collect();
        let week = [100, 101, 102];
        let added = [1, 2, 3];
        let mut page = start([shelf("Recently added", &added), shelf("Playlists of the week", &week)].concat());
        page.move_to(6, 1); // "Playlists of the week", record 101
        assert_eq!((title_at(&page), id_at(&page)), ("Playlists of the week".into(), 101));
        // The shelf is asked again: gone for a moment. The choice goes to the shelf before it, not to a row number.
        keep_cursor(&mut page, shelf("Recently added", &added));
        assert_eq!((title_at(&page), id_at(&page)), ("Recently added".into(), 1));
        // Discover arrives above with 21 rows: the old row number lies in Discover now.
        keep_cursor(&mut page, [shelf("Discover", &discover), shelf("Recently added", &added)].concat());
        assert_eq!(title_at(&page), "Recently added", "never Discover's last tile");
        // The shelf comes back: the choice is back on its tile.
        keep_cursor(&mut page, [shelf("Discover", &discover), shelf("Recently added", &added), shelf("Playlists of the week", &week)].concat());
        assert_eq!((title_at(&page), id_at(&page)), ("Playlists of the week".into(), 101));
    }

    #[test]
    fn the_shelf_that_is_gone_sends_the_choice_to_the_one_after_it_when_none_stands_before() {
        let mut page = start([shelf("A", &[1, 2]), shelf("B", &[3, 4])].concat());
        page.move_to(0, 1);
        page.move_to(1, 1);
        keep_cursor(&mut page, shelf("B", &[3, 4]));
        assert_eq!((title_at(&page), id_at(&page)), ("B".into(), 3));
    }

    /// Small deterministic random numbers.
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *state >> 33
    }

    #[test]
    fn whatever_shelves_come_go_and_change_the_choice_is_on_its_anchor_when_that_exists_and_always_in_view() {
        use crate::shelf_layout::{layout, shelves, tile_for, RowKind, Scroll};
        let names = ["Discover", "Recently added", "Playlists of the week", "Most played", "Recently played"];
        for seed in 0..300u64 {
            let mut state = seed * 7919 + 1;
            let make = |state: &mut u64| -> Vec<Item> {
                let mut order: Vec<usize> = (0..names.len()).collect();
                for n in (1..order.len()).rev() { order.swap(n, next(state) as usize % (n + 1)); }
                let mut rows = Vec::new();
                for s in order.into_iter().take(next(state) as usize % (names.len() + 1)) {
                    let ids: Vec<i64> = (0..(next(state) % 24) as i64).filter(|_| !next(state).is_multiple_of(4)).map(|n| s as i64 * 100 + n).collect();
                    rows.extend(shelf(names[s], &ids));
                }
                rows
            };
            let mut page = start(make(&mut state));
            let mut scroll = Scroll::default();
            for step in 0..40 {
                if next(&mut state).is_multiple_of(3) {
                    let to = next(&mut state) as usize % 40;
                    page.move_to(to, if next(&mut state).is_multiple_of(2) { 1 } else { -1 });
                }
                let rows = make(&mut state);
                keep_cursor(&mut page, rows);
                let Rows::Mixed(rows) = &page.rows else { unreachable!() };
                if tile_ids(&page).is_empty() { continue; }
                assert!(matches!(rows[page.cursor], Item::Album(_)), "seed {seed} step {step}: a tile");
                if let Some(a) = page.anchor.as_ref().filter(|_| page.moved) {
                    if let Some(shelf) = &a.shelf {
                        let there = tile_ids(&page).into_iter().any(|(t, id)| &t == shelf && format!("album:{id}") == a.id);
                        if there {
                            assert_eq!((title_at(&page), crate::app::found::identity(&rows[page.cursor])), (shelf.clone(), a.id.clone()), "seed {seed} step {step}: on the anchor");
                        }
                    }
                }
                let kinds: Vec<RowKind> = rows.iter().map(|r| if matches!(r, Item::Heading(_)) { RowKind::Heading } else { RowKind::Tile }).collect();
                let tile = tile_for(129, 29, (10, 20), false).unwrap();
                let placed = layout(&shelves(&kinds), &tile, page.cursor, 129, 29, false, &mut scroll);
                assert!(placed.iter().any(|p| !p.heading && p.row == page.cursor), "seed {seed} step {step}: in view");
            }
        }
    }
}
