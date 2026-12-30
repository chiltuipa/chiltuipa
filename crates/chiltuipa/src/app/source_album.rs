//! The page of a record or playlist that a source found. Chilpa takes the record into its catalog at
//! once, but asks the source for the songs afterwards; the page says that it waits, shows the songs when
//! they come, and says in words when the source failed, has none or did not answer in time.
//!
//! Invariants: only the page (visit) that asked is filled, so a listener who has gone elsewhere is not
//! disturbed; the open pages are told to Chilpa as its own window tells it (`protect_tabs`), which keeps
//! the record and wakes its source (`set_browse_route` is not called: it would stamp the record as the
//! origin of later queues); a wait is read again only when
//! Chilpa's revisions moved (or once a second), never faster than four times a second, and ends after
//! `source_patience`; the cursor ends on the first song.

use super::{App, Item, Rows};
use std::time::{Duration, Instant};

/// How long a page waits for a source: longer than the 30 seconds Chilpa itself waits for an answer.
pub(super) const PATIENCE: Duration = Duration::from_secs(45);
const FLOOR: Duration = Duration::from_millis(250);
const AT_LEAST: Duration = Duration::from_secs(1);
/// How long an empty record is still said to be read: the source has not answered before that.
const YOUNG: Duration = Duration::from_millis(1500);
/// The least time between two redraws for pictures that keep arriving: four a second.
pub(super) const PICTURES_EVERY: Duration = Duration::from_millis(250);

/// A page that waits for the songs of a record.
#[derive(Clone, Copy)]
pub(super) struct Wait {
    visit: u64,
    id: i64,
    since: Instant,
}

impl App {
    /// Reads the page of the source record `id` for `visit`, when the listener opens it.
    pub(super) fn read_source_album(&mut self, visit: u64, id: i64) {
        // The record is kept and its source woken as when Chilpa's window shows a page.
        self.api.protect_tabs(&self.tabs);
        self.read_source(Wait { visit, id, since: Instant::now() }, false);
    }

    /// `came` is true when the songs may be arriving after a wait.
    fn read_source(&mut self, wait: Wait, came: bool) {
        self.source_waits.retain(|w| (w.visit, w.id) != (wait.visit, wait.id));
        let items = self.album_items(wait.id, "");
        if !items.is_empty() {
            let songs: usize = items.iter().map(|item| match item { Item::Track { .. } => 1, Item::Silent(rows) => rows.len(), _ => 0 }).sum();
            self.fill(wait.visit, Rows::Mixed(items));
            // Said once, for a listener who hears the screen: the page the songs came to is the one in use.
            if came && self.reader.on && wait.visit == self.tabs.visit() {
                self.notice = self.api.tf("{} song", "{} songs", songs as i64, &[&songs.to_string()]);
            }
            return;
        }
        let late = wait.since.elapsed() >= self.source_patience;
        let young = wait.since.elapsed() < YOUNG;
        let (said, over) = self.source_words(wait.id, late, young);
        if !over {
            self.source_waits.push(wait);
        }
        self.fill(wait.visit, Rows::Failed(said));
    }

    /// What to say of a record whose songs are not there, and whether that is final.
    fn source_words(&mut self, id: i64, late: bool, young: bool) -> (String, bool) {
        let Some(page) = self.api.cached_album_page_with_credits(id, false) else {
            return (self.api.t("No tracks in this selection"), true);
        };
        let name = match page.versions.first() {
            Some(v) => match self.server_origin(crate::source_sign::Origin::Named { name: v.source.label.clone(), id: v.source.key.clone(), icon: v.source.icon.clone() }) { crate::source_sign::Origin::Named { name, .. } => name, _ => v.source.label.clone() },
            None => String::new(),
        };
        let info = page.heading.info;
        if info.is_empty() {
            // Chilpa has not begun to read it, or the card is not to be seen for a moment: no answer yet is not "empty".
            if young {
                return (chilpa_i18n::t_args("Reading it from {}…", &[&name]), false);
            }
            // Songs that exist but are not listed (hidden) are not "no songs".
            if !self.api.album_track_rows(id).is_empty() {
                return (self.api.t("No tracks in this selection"), true);
            }
            return (format!("{name}: {}", self.api.t("No songs in it: it is empty")), true);
        }
        if info == chilpa_i18n::t_args("Reading it from {}…", &[&name]) {
            if late {
                return (format!("{name}: {}", self.api.t("It does not answer now; try again when it is back")), true);
            }
            return (info, false);
        }
        (format!("{name}: {info}"), true)
    }

    /// Fills the pages that wait for a source. True when one of them changed.
    pub(super) fn source_albums_tick(&mut self) -> bool {
        if self.source_waits.is_empty() {
            return false;
        }
        let late = self.source_waits.iter().any(|w| w.since.elapsed() >= self.source_patience);
        let revisions = self.api.source_revisions();
        let moved = revisions != self.source_seen || self.source_polled.elapsed() >= AT_LEAST;
        if !late && (!moved || self.source_polled.elapsed() < FLOOR) {
            return false;
        }
        self.source_seen = revisions;
        self.source_polled = Instant::now();
        let mut changed = false;
        for wait in std::mem::take(&mut self.source_waits) {
            if !self.pages.contains_key(&wait.visit) {
                continue;
            }
            self.read_source(wait, true);
            changed |= !self.source_waits.iter().any(|w| (w.visit, w.id) == (wait.visit, wait.id));
        }
        changed
    }

    /// A picture of a source arrived (Chilpa moved the revision of its pictures): the window is drawn again,
    /// whichever page shows it, at most four times a second however many arrive. Nothing here keeps the fast
    /// tick on; a revision held back is noticed by the next ordinary tick.
    pub fn pictures_tick(&mut self) -> bool {
        let revision = self.api.source_revisions().1;
        if revision == self.pictures_seen || self.pictures_drawn.elapsed() < self.pictures_every {
            return false;
        }
        self.pictures_seen = revision;
        self.pictures_drawn = Instant::now();
        // A late source picture may now be on disk at a path that failed to decode earlier (#249).
        self.gallery.forget_missing();
        true
    }
}
