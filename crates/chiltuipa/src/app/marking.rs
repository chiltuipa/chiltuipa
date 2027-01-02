//! Several songs at once: marking them on an open playlist or on the queue page, moving the marked ones to the
//! cursor, and copying them from one of these pages into another.
//!
//! What a mark is, and where a block goes, is decided in `chilpa-chiltuipa-playlists`; the edits themselves are in
//! `playlist_edit.rs`, which takes the marked songs in place of the one under the cursor.
//!
//! Invariants: a mark on a playlist is a place with its file, a mark on the queue is the key of a row, so neither
//! moves on to another song; a copy is the songs themselves, so it stays when its page is left or changed; a paste
//! into the queue goes the way of every other song (`add_songs`), so a ban holds for it; songs that are left out
//! are counted on the notice line; the keys are taken only where the facade's keymap has no use for them.

use super::playlists::{counted, strs};
use super::start::Place;
use super::{App, Item, Rows};
use chilpa_api::TrackRow;
use chilpa_chiltuipa_playlists::block::Go;
use chilpa_chiltuipa_playlists::{Marks, Song};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The marked rows of the queue page, by their keys.
#[derive(Debug, Default)]
pub(super) struct QueueMarks {
    keys: HashSet<String>,
    /// The row marked last: a range starts there.
    last: Option<String>,
}

/// What the keys for several songs ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Mark,
    Reach,
    Here,
    Copy,
    Paste,
}

/// `x` marks, `v` marks up to here, `H` moves the marked songs here, `C` copies, `V` pastes.
fn asked(event: &KeyEvent) -> Option<Ask> {
    let none = event.modifiers.is_empty();
    let letter = !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match event.code {
        KeyCode::Char('x') if none => Some(Ask::Mark),
        KeyCode::Char('v') if none => Some(Ask::Reach),
        KeyCode::Char('H') if letter => Some(Ask::Here),
        KeyCode::Char('C') if letter => Some(Ask::Copy),
        KeyCode::Char('V') if letter => Some(Ask::Paste),
        _ => None,
    }
}

impl App {
    /// Handles a key for several songs on an open playlist or the queue page. True when it was one.
    pub(super) fn marking_key(&mut self, event: &KeyEvent) -> bool {
        if self.menu.is_some() || self.sheet.is_some() || self.immersive || !(self.queue.is_some() || self.on_open_playlist()) {
            return false;
        }
        let Some(ask) = asked(event) else { return false };
        self.notice.clear();
        match ask {
            Ask::Mark => self.mark_song(),
            Ask::Reach => self.mark_to_here(),
            Ask::Here => self.move_marked_here(),
            Ask::Copy => self.copy_songs(),
            Ask::Paste => self.paste_songs(),
        }
        true
    }

    /// The files of the songs on the page, in the order shown.
    fn page_paths(&mut self) -> Vec<String> {
        match &self.page().rows {
            Rows::Mixed(items) => super::playlist_edit::tracks(items).map(|row| row.path.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The marks of the open playlist, begun anew when they were those of another or the playlist changed.
    fn marks_here(&mut self) -> &mut Marks {
        let id = self.tabs.current().id;
        if self.marked.playlist() != id || self.marked_places().is_empty() {
            self.marked = Marks::new(id);
        }
        &mut self.marked
    }

    /// The marked places of the open playlist; empty when none is marked, or when the page shows other songs there now.
    pub(super) fn marked_places(&mut self) -> BTreeSet<usize> {
        if self.marked.is_empty() || !self.on_open_playlist() || self.marked.playlist() != self.tabs.current().id {
            return BTreeSet::new();
        }
        let Some(Rows::Mixed(items)) = self.pages.get(&self.tabs.visit()).map(|page| &page.rows) else { return BTreeSet::new() };
        let paths: Vec<&str> = super::playlist_edit::tracks(items).map(|row| row.path.as_str()).collect();
        self.marked.places(&paths).unwrap_or_default()
    }

    /// How many songs are marked on the page that is shown.
    pub(super) fn marked_count(&mut self) -> usize {
        let Some(page) = &self.queue else { return self.marked_places().len() };
        match &page.rows {
            Rows::Mixed(items) if !self.queue_marked.keys.is_empty() => items.iter().filter(|item| matches!(item, Item::Track { key, .. } if self.queue_marked.keys.contains(key))).count(),
            _ => 0,
        }
    }

    /// Which rows of the page are marked, by their number on it, headings counted. For drawing.
    pub fn marked_rows(&mut self) -> HashSet<usize> {
        let places = if self.queue.is_some() { BTreeSet::new() } else { self.marked_places() };
        if places.is_empty() && self.queue_marked.keys.is_empty() {
            return HashSet::new();
        }
        let page = self.queue.as_ref().or_else(|| self.pages.get(&self.tabs.visit()));
        let Some(Rows::Mixed(items)) = page.map(|page| &page.rows) else { return HashSet::new() };
        let songs = items.iter().enumerate().filter_map(|(at, item)| if let Item::Track { key, .. } = item { Some((at, key)) } else { None });
        if self.queue.is_some() {
            return songs.filter(|(_, key)| self.queue_marked.keys.contains(*key)).map(|(at, _)| at).collect();
        }
        songs.enumerate().filter(|(place, _)| places.contains(place)).map(|(_, (at, _))| at).collect()
    }

    /// Takes all marks of the page away (Escape). False when there was none.
    pub(super) fn drop_marks(&mut self) -> bool {
        if self.menu.is_some() || self.sheet.is_some() || self.immersive || self.marked_count() == 0 {
            return false;
        }
        self.forget_marks();
        self.notice = self.api.t("No song is marked now");
        true
    }

    fn forget_marks(&mut self) {
        if self.queue.is_some() {
            self.queue_marked = QueueMarks::default();
        } else {
            self.marked = Marks::default();
        }
    }

    fn say_marked(&mut self) {
        let count = self.marked_count();
        self.notice = match count {
            0 => crate::lang::t("No song is marked now"),
            _ => crate::lang::tf("{} song marked", "{} songs marked", count as i64, &strs(&counted(count, &[]))),
        };
    }

    /// The key of the queue row under the cursor.
    fn queue_key_here(&mut self) -> Option<String> {
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Track { key, .. }) if !key.is_empty() => Some(key),
            _ => None,
        }
    }

    /// Marks the song under the cursor, or takes its mark away, and goes on to the next.
    pub(super) fn mark_song(&mut self) {
        if self.queue.is_some() {
            let Some(key) = self.queue_key_here() else {
                self.notice = self.api.t("Put the cursor on a song to mark it");
                return;
            };
            if self.queue_marked.keys.remove(&key) {
                self.queue_marked.last = None;
            } else {
                self.queue_marked.keys.insert(key.clone());
                self.queue_marked.last = Some(key);
            }
        } else {
            let place = self.place_under_cursor();
            let paths = self.page_paths();
            let Some((place, path)) = place.and_then(|place| Some((place, paths.get(place)?))) else {
                self.notice = self.api.t("Put the cursor on a song to mark it");
                return;
            };
            self.marks_here().turn(place, path);
        }
        self.say_marked();
        let page = self.page();
        page.move_to(page.cursor + 1, 1);
    }

    /// Marks every song from the last mark to the one under the cursor.
    fn mark_to_here(&mut self) {
        if self.queue.is_some() {
            let Some(here) = self.queue_key_here() else {
                self.notice = self.api.t("Put the cursor on a song to mark it");
                return;
            };
            let keys: Vec<String> = match &self.page().rows {
                Rows::Mixed(items) => items.iter().filter_map(|item| if let Item::Track { key, .. } = item { Some(key.clone()) } else { None }).collect(),
                _ => Vec::new(),
            };
            let at = |wanted: &String| keys.iter().position(|key| key == wanted);
            let to = at(&here).unwrap_or(0);
            let from = self.queue_marked.last.as_ref().and_then(at).unwrap_or(to);
            self.queue_marked.keys.extend(keys.iter().take(from.max(to) + 1).skip(from.min(to)).cloned());
            self.queue_marked.last = Some(here);
        } else {
            let Some(place) = self.place_under_cursor() else {
                self.notice = self.api.t("Put the cursor on a song to mark it");
                return;
            };
            let paths = self.page_paths();
            self.marks_here().reach(place, &paths);
        }
        self.say_marked();
    }

    /// Moves the marked songs of the playlist right after the one under the cursor.
    pub(super) fn move_marked_here(&mut self) {
        if self.queue.is_some() {
            self.notice = self.marks_of_queue();
            return;
        }
        if self.marked_places().is_empty() {
            self.notice = self.api.t("Mark the songs first, with x");
            return;
        }
        match self.place_under_cursor() {
            Some(at) => self.playlist_move(Go::After(at)),
            None => self.notice = self.api.t("Select a song to edit the playlist"),
        }
    }

    /// Why an edit of the queue does nothing while songs are marked there: it would be taken for one of all of them.
    pub(super) fn marks_of_queue(&self) -> String {
        self.api.t("Marks in the queue are for copying (C); Esc takes them away")
    }

    /// The marked songs of the open playlist or the queue page, in the order shown, and how many more are marked that
    /// have no file to copy. Empty when none is marked there.
    pub(super) fn marked_songs(&mut self) -> (Vec<TrackRow>, usize) {
        if self.queue.is_some() {
            let keys = self.queue_marked.keys.clone();
            return self.queue_songs(&keys);
        }
        let places = self.marked_places();
        let rows = match &self.page().rows {
            Rows::Mixed(items) if !places.is_empty() => super::playlist_edit::tracks(items).enumerate().filter(|(at, _)| places.contains(at)).map(|(_, row)| row.clone()).collect(),
            _ => Vec::new(),
        };
        (rows, 0)
    }

    /// Copies the marked songs, or the one under the cursor.
    pub(super) fn copy_songs(&mut self) {
        let (rows, left_out) = if self.marked_count() > 0 {
            self.marked_songs()
        } else if self.queue.is_some() {
            let one = self.queue_key_here().into_iter().collect();
            self.queue_songs(&one)
        } else {
            let cursor = self.page().cursor;
            match self.item(cursor) {
                Some(Item::Track { row, .. }) => (vec![row], 0),
                _ => (Vec::new(), 0),
            }
        };
        let count = rows.len();
        let left = (left_out > 0).then(|| crate::lang::tf("{} song is not in the library and is left out", "{} songs are not in the library and are left out", left_out as i64, &strs(&counted(left_out, &[]))));
        if count == 0 {
            self.notice = left.unwrap_or_else(|| crate::lang::t("Put the cursor on a song to copy it"));
            return;
        }
        self.copied = rows;
        self.forget_marks();
        let said = crate::lang::tf("Copied {} song; V pastes it into a playlist or the queue", "Copied {} songs; V pastes them into a playlist or the queue", count as i64, &strs(&counted(count, &[])));
        self.notice = [Some(said), left].into_iter().flatten().collect::<Vec<_>>().join(". ");
    }

    /// The songs of these rows of the queue page, in order, and how many of them have no file to copy: what a
    /// background player plays from outside the library is known here by its name only.
    fn queue_songs(&mut self, keys: &HashSet<String>) -> (Vec<TrackRow>, usize) {
        let mut rows: Vec<(String, TrackRow)> = Vec::new();
        if let Some(Rows::Mixed(items)) = self.queue.as_ref().map(|page| &page.rows) {
            rows.extend(items.iter().filter_map(|item| match item {
                Item::Track { row, key } if keys.contains(key) => Some((key.clone(), row.clone())),
                _ => None,
            }));
        }
        let asked = rows.len();
        if self.is_remote() {
            // Far down a long queue of a background player the rows are not read yet.
            let ids = self.remote_tracks_of(keys);
            let unread: Vec<i64> = rows.iter().filter(|(_, row)| row.id == 0).filter_map(|(key, _)| ids.get(key).copied()).collect();
            let mut read: HashMap<i64, TrackRow> = HashMap::new();
            for piece in unread.chunks(1_000) {
                read.extend(self.api.track_rows(piece).into_iter().flatten().map(|row| (row.id, row)));
            }
            for (key, row) in &mut rows {
                if let Some(found) = ids.get(key).and_then(|id| read.get(id)) {
                    *row = found.clone();
                }
            }
            rows.retain(|(_, row)| row.id != 0);
        }
        let left_out = asked - rows.len();
        (rows.into_iter().map(|(_, row)| row).collect(), left_out)
    }

    /// Puts the copied songs into the open playlist after the song under the cursor, or at the end of the queue.
    pub(super) fn paste_songs(&mut self) {
        if self.copied.is_empty() {
            self.notice = self.api.t("Nothing is copied yet; C copies the marked songs");
            return;
        }
        if self.queue.is_some() {
            return self.paste_into_queue();
        }
        let Some((id, is_local)) = self.editable_playlist() else { return };
        if id < 0 {
            self.notice = self.api.t("That playlist is not changed from here yet");
            return;
        }
        let asked = self.copied.len();
        if !is_local {
            // A server takes songs at the end only, and only those it has itself.
            let ids: Vec<i64> = self.copied.iter().map(|row| row.id).filter(|id| *id > 0).collect();
            if ids.len() < asked {
                self.notice = self.api.t("That playlist takes only tracks of its own source");
                return;
            }
            self.add_to(id, &ids);
            return;
        }
        // A plugin's song that the library does not keep goes in only while Chilpa still knows it.
        let of_plugins: Vec<i64> = self.copied.iter().map(|row| row.id).filter(|id| *id < 0).collect();
        let known: HashSet<i64> = self.api.track_rows(&of_plugins).into_iter().flatten().map(|row| row.id).collect();
        let songs: Vec<Song> = self.copied.iter().filter(|row| row.id >= 0 || known.contains(&row.id)).map(|row| Song { id: row.id, path: row.path.clone() }).collect();
        let (lost, asked) = (asked - songs.len(), songs.len());
        let Some(count) = self.playlist_insert(id, songs, false) else { return };
        let said = (count > 0).then(|| crate::lang::tf("Pasted {} song", "Pasted {} songs", count as i64, &strs(&counted(count, &[]))));
        let left = asked - count;
        let there = (left > 0).then(|| crate::lang::tf("{} was already there", "{} were already there", left as i64, &strs(&counted(left, &[]))));
        let lost = (lost > 0).then(|| crate::lang::tf("{} song could not be put in", "{} songs could not be put in", lost as i64, &strs(&counted(lost, &[]))));
        self.notice = [said, there, lost].into_iter().flatten().collect::<Vec<_>>().join("; ");
    }

    fn paste_into_queue(&mut self) {
        if self.queue_held.is_some() {
            self.notice = self.api.t("The player is still changing the queue");
            return;
        }
        let rows: Vec<TrackRow> = self.copied.iter().filter(|row| row.available).cloned().collect();
        let left = self.copied.len() - rows.len();
        let mut said = Vec::new();
        if !rows.is_empty() {
            let went = self.add_songs(&rows, Place::End);
            if !self.notice.is_empty() && went.left_out.is_empty() {
                // The player refused them, and said why.
                return;
            }
            said.push(went.and(crate::lang::tf("Pasted {} song at the end of the queue", "Pasted {} songs at the end of the queue", went.songs as i64, &strs(&counted(went.songs, &[])))));
            self.read_queue();
        }
        if left > 0 {
            said.push(crate::lang::tf("{} song cannot be played now and is left out", "{} songs cannot be played now and are left out", left as i64, &strs(&counted(left, &[]))));
        }
        self.notice = said.join(". ");
    }
}
