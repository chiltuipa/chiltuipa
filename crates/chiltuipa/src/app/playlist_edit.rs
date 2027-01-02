//! Edits of an open playlist: move songs up or down, take them out, put copied
//! songs in, rename the playlist, and undo or redo the edits of a local playlist.
//!
//! All changes go through `chilpa-api` (`move_in_playlist`,
//! `move_group_in_playlist`, `remove_from_playlist`,
//! `remove_tracks_from_playlist`, `rename_playlist`, `add_track_ids_again`), so
//! Chilpa keeps ownership of storage and server sync. Where songs go is decided
//! in `chilpa-chiltuipa-playlists` (`block`), which songs are marked in `marking.rs`.
//!
//! Invariants:
//! - An edit is about the marked songs, or the one under the cursor when none
//!   is marked.
//! - Row edits are active only when the playlist is writable and shown in its
//!   own order (`SongOrder::Own`); sorted views refuse with a clear notice.
//! - Rows are addressed by place, so the playlist is read again before a row
//!   edit: when it is not what the page shows, the page is read again and
//!   nothing is changed.
//! - After an edit the cursor stays on the moved row, or on the row that took
//!   a removed row's place, so a screen reader reads where the listener is.
//! - Local playlist edits are pushed onto a bounded undo stack stamped with
//!   the playlist's id, name and songs (ids and paths); undo and redo run only while the
//!   stamp still matches. The newest edit is the one undone, on its own playlist
//!   only: `u` elsewhere, and edits of a server's playlist, leave it alone.
//! - A song that cannot be put back or pasted is never dropped without a word.
//! - Server playlists send each edit through Chilpa's server writer as one
//!   change and never push onto the local undo stack, because writes are
//!   asynchronous and the server may change the playlist meanwhile.
//! - Plugin playlists (`id < 0`) get each edit as one action of their plugin
//!   (`server_playlists.rs`), take pasted songs at their end, have no undo, and
//!   never drop tracks silently.

use super::playlists::{counted, strs};
use super::{App, Item, Rows};
use chilpa_api::navigation::Screen;
use chilpa_chiltuipa_playlists::block::{gathered, moves_needed, steps, target, with_new, Go};
use chilpa_chiltuipa_playlists::{plain, Change, Marks, PlaylistEdit, PopResult, Song, SongOrder, Stamp, MAX_NAME};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::{BTreeSet, HashSet};

/// The most rows one edit of a local playlist may write: Chilpa writes the whole playlist for each single change,
/// and the window waits for them. Measured without optimisation: 3.5 ms a change with 1,000 songs, 44 ms with 10,000.
const MAX_WRITTEN: usize = 1_000_000;

/// What the keys of the playlist page ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Up,
    Down,
    Remove,
    Rename,
    Undo,
    Redo,
}

/// Keys of the playlist page that the facade's keymaps leave free:
/// Alt+Up and Alt+Down move, `d` or Delete removes, `e` renames, `u` undoes, `U` redoes.
pub(super) fn asked(event: &KeyEvent) -> Option<Ask> {
    let alt = event.modifiers == KeyModifiers::ALT;
    let none = event.modifiers.is_empty();
    let letter = !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match event.code {
        KeyCode::Up if alt => Some(Ask::Up),
        KeyCode::Down if alt => Some(Ask::Down),
        KeyCode::Delete | KeyCode::Char('d') if none => Some(Ask::Remove),
        KeyCode::Char('e') if none => Some(Ask::Rename),
        KeyCode::Char('u') if none => Some(Ask::Undo),
        KeyCode::Char('U') if letter => Some(Ask::Redo),
        _ => None,
    }
}

/// The songs an edit is about, in an open playlist that can be edited now.
pub(super) struct Chosen {
    pub(super) playlist_id: i64,
    pub(super) is_local: bool,
    /// Every song of the playlist as it is now, in its own order.
    pub(super) songs: Vec<Song>,
    /// The places of those the edit is about, headings not counted; never empty.
    pub(super) rows: BTreeSet<usize>,
    /// They are marked; else it is the one under the cursor.
    pub(super) marked: bool,
    /// The place under the cursor.
    pub(super) at: Option<usize>,
}

/// What the `o` menu of a row offers of the edits.
pub(super) struct Offers {
    pub rows: bool,
    pub remove: bool,
    pub undo: bool,
    pub redo: bool,
}

impl App {
    /// True when the current main page is an open playlist (not the queue).
    pub(super) fn on_open_playlist(&self) -> bool {
        self.queue.is_none() && self.tabs.current().screen == Screen::Playlist
    }

    /// Which edits the menu of a playlist's row offers.
    pub(super) fn playlist_editable_here(&mut self) -> Offers {
        let id = self.tabs.current().id;
        let playlist = if self.on_open_playlist() { self.api.playlist(id) } else { None };
        let Some(playlist) = playlist else { return Offers { rows: false, remove: false, undo: false, redo: false } };
        let rows = playlist.writable && self.song_order(id).0 == SongOrder::Own;
        Offers {
            rows,
            remove: rows,
            undo: playlist.mixed && self.playlist_edits.can_undo_for(id),
            redo: playlist.mixed && self.playlist_edits.can_redo_for(id),
        }
    }

    /// Handles a key of an open playlist (or `e` on the playlist manager) that
    /// the facade's keymap left alone. True when it was handled.
    pub(super) fn playlist_edit_key(&mut self, event: &KeyEvent) -> bool {
        if self.menu.is_some() || self.sheet.is_some() {
            return false;
        }
        let Some(ask) = asked(event) else { return false };
        if ask == Ask::Rename
            && self.queue.is_none()
            && matches!(self.tabs.current().screen, Screen::Playlist | Screen::PlaylistManager)
        {
            self.notice.clear();
            self.start_playlist_rename();
            return true;
        }
        if !self.on_open_playlist() {
            return false;
        }
        self.notice.clear();
        match ask {
            Ask::Up => self.playlist_step(true),
            Ask::Down => self.playlist_step(false),
            Ask::Remove => self.playlist_remove_row(),
            Ask::Rename => self.start_playlist_rename(),
            Ask::Undo => self.playlist_undo(),
            Ask::Redo => self.playlist_redo(),
        }
        true
    }

    /// Opens the command line prefilled with `:playlist rename <current name>`.
    pub(super) fn start_playlist_rename(&mut self) {
        let Some((id, name)) = self.selected_playlist() else {
            self.notice = self.api.t("Open a playlist, or put the cursor on one, to rename it");
            return;
        };
        if let Some(playlist) = self.api.playlist(id) {
            if !playlist.writable {
                self.notice = self.api.t("That playlist is read only");
                return;
            }
        } else {
            self.notice = self.api.t("That playlist is gone");
            return;
        }
        let name = plain(&name, MAX_NAME);
        self.open_command(&format!("playlist rename {name}"));
    }

    /// Renames the open or selected playlist to `new_name`.
    pub(super) fn rename_playlist_to(&mut self, new_name: &str) -> Result<(), String> {
        let Some((id, old_name)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to rename it"));
        };
        let Some(playlist) = self.api.playlist(id) else {
            return Err(self.api.t("That playlist is gone"));
        };
        if !playlist.writable {
            return Err(self.api.t("That playlist is read only"));
        }
        if old_name == new_name {
            return Ok(());
        }
        if id < 0 {
            return self.rename_at_plugin(&playlist, new_name);
        }
        let is_local = playlist.mixed;
        if !is_local && super::change_pending(&mut self.api, id) {
            return Err(self.api.t("That playlist's server cannot take changes now"));
        }
        self.api.rename_playlist(id, new_name);
        if !is_local && !super::change_pending(&mut self.api, id) && self.api.playlist(id).is_none_or(|p| p.name != new_name) {
            // Beside a player this window has no connection to the server, and the player is not asked for this.
            return Err(if self.is_remote() { self.api.t("The player cannot do that yet") } else { self.refused_or(self.api.t("The playlist could not be renamed")) });
        }
        if is_local {
            let after_name = self.api.playlist(id).map(|p| Self::shown_name(&p)).unwrap_or_default();
            if after_name != new_name {
                return Err(self.api.t("The playlist could not be renamed"));
            }
            let after = self.playlist_stamp(id);
            self.playlist_edits.push(PlaylistEdit { change: Change::Rename { from: old_name, to: new_name.to_string() }, after });
            self.notice = chilpa_i18n::t_args("Renamed playlist to {}", &[new_name]);
        } else {
            self.notice = chilpa_i18n::t_args("Sent rename to {} to the server", &[new_name]);
        }
        self.refresh_playlists(Some(id));
        Ok(())
    }

    /// Snapshot of a local playlist for undo guarding.
    fn playlist_stamp(&mut self, id: i64) -> Stamp {
        let name = self.api.playlist(id).map(|p| Self::shown_name(&p)).unwrap_or_default();
        Stamp { playlist_id: id, name, songs: self.songs_now(id) }
    }

    /// The songs a playlist holds now, in its own order.
    pub(super) fn songs_now(&mut self, id: i64) -> Vec<Song> {
        self.api.playlist_rows(id).into_iter().map(|row| Song { id: row.id, path: row.path }).collect()
    }

    /// The open playlist, when its songs can be changed now: its id and whether it is a local one. Otherwise the
    /// notice says why not.
    pub(super) fn editable_playlist(&mut self) -> Option<(i64, bool)> {
        let id = self.tabs.current().id;
        let Some(playlist) = self.api.playlist(id) else {
            self.notice = self.api.t("That playlist is gone");
            return None;
        };
        if !playlist.writable {
            self.notice = self.api.t("That playlist is read only");
            return None;
        }
        if self.song_order(id).0 != SongOrder::Own {
            self.notice = self.api.t("Press O to return to the playlist's own order");
            return None;
        }
        Some((id, playlist.mixed))
    }

    /// The songs of the open playlist as they are now, when the page shows the same ones. Otherwise the page is read
    /// again and the notice says so: places on an old page would name other songs.
    pub(super) fn songs_as_shown(&mut self, id: i64) -> Option<Vec<Song>> {
        let now: Vec<Song> = self.playlist_rows_of(id).into_iter().map(|row| Song { id: row.id, path: row.path }).collect();
        let shown = match &self.page().rows {
            Rows::Mixed(items) => tracks(items).map(|row| row.path.as_str()).eq(now.iter().map(|song| song.path.as_str())),
            _ => return None,
        };
        if shown {
            return Some(now);
        }
        self.marked = Marks::default();
        self.reload();
        self.notice = self.api.t("The playlist had changed and was read again; nothing was done");
        None
    }

    /// What an edit of songs is about; the notice says why when there is nothing to edit.
    pub(super) fn chosen_songs(&mut self) -> Option<Chosen> {
        let (playlist_id, is_local) = self.editable_playlist()?;
        let songs = self.songs_as_shown(playlist_id)?;
        if songs.is_empty() {
            self.notice = self.api.t("This playlist is empty");
            return None;
        }
        let at = self.place_under_cursor();
        // The page shows what the playlist holds, so the marks on it are true, or gone.
        let rows = self.marked_places();
        let marked = !rows.is_empty();
        let rows = if marked { rows } else { at.into_iter().collect() };
        if rows.is_empty() {
            self.notice = self.api.t("Select a song to edit the playlist");
            return None;
        }
        Some(Chosen { playlist_id, is_local, songs, rows, marked, at })
    }

    /// The place among the songs of the row under the cursor, headings not counted.
    pub(super) fn place_under_cursor(&mut self) -> Option<usize> {
        let page = self.page();
        let Rows::Mixed(items) = &page.rows else { return None };
        matches!(items.get(page.cursor), Some(Item::Track { .. })).then(|| tracks(&items[..page.cursor]).count())
    }

    /// Reloads the open playlist and puts the cursor on track position `track_pos`
    /// (clamped to the last row).
    pub(super) fn reload_playlist_at(&mut self, track_pos: usize) {
        self.reload();
        let page = self.page();
        if let Rows::Mixed(items) = &page.rows {
            let mut seen = 0usize;
            let mut target = None;
            for (idx, item) in items.iter().enumerate() {
                if matches!(item, Item::Track { .. }) {
                    if seen == track_pos {
                        target = Some(idx);
                        break;
                    }
                    target = Some(idx);
                    seen += 1;
                }
            }
            if let Some(idx) = target {
                page.move_to(idx, 1);
            }
        }
    }

    pub(super) fn playlist_step(&mut self, up: bool) {
        self.playlist_move(if up { Go::Up } else { Go::Down });
    }

    /// Moves the chosen songs as one block.
    pub(super) fn playlist_move(&mut self, go: Go) {
        let Some(chosen) = self.chosen_songs() else { return };
        let (id, count) = (chosen.playlist_id, chosen.rows.len());
        let Some(to) = target(chosen.songs.len(), &chosen.rows, go) else {
            self.notice = match go {
                Go::Up => self.api.t("Already the first song"),
                Go::Down => self.api.t("Already the last song"),
                Go::After(_) => self.api.t("The marked songs are there already"),
            };
            return;
        };
        if !chosen.is_local {
            let rows: Vec<usize> = chosen.rows.iter().copied().collect();
            let sent = self.api.move_group_in_playlist(id, &rows, to);
            self.notice = match go {
                _ if !sent => self.api.t("The playlist could not be changed"),
                Go::Up if !chosen.marked => self.api.t("Sent move up to the server"),
                Go::Down if !chosen.marked => self.api.t("Sent move down to the server"),
                _ => self.api.tf("Sent the move of {} song to the server", "Sent the move of {} songs to the server", count as i64, &strs(&counted(count, &[]))),
            };
            if sent {
                self.marked = Marks::default();
            }
            self.reload_playlist_at(chosen.at.unwrap_or(0));
            return;
        }
        let order = gathered(chosen.songs.len(), &chosen.rows, to);
        let mut places = vec![0; order.len()];
        for (place, &old) in order.iter().enumerate() {
            places[old] = place;
        }
        let now = |old: usize| places.get(old).copied().unwrap_or(0);
        // Asked before the moves are worked out, which takes long too when they are many.
        if self.too_many(if count == 1 { 1 } else { moves_needed(&order) }, chosen.songs.len()) {
            return;
        }
        // One song is one move, and that move is about this song, not about the one it changes places with.
        let moves = match chosen.rows.first() {
            Some(&from) if count == 1 => vec![(from, now(from))],
            _ => steps(&order),
        };
        let cursor = chosen.at.map_or(0, now);
        let Some(done) = self.make_change(id, &Change::Move(moves)) else {
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(chosen.at.unwrap_or(0));
            return;
        };
        self.remember_change(id, done);
        self.notice = match go {
            Go::Up if !chosen.marked => self.api.t("Move up"),
            Go::Down if !chosen.marked => self.api.t("Move down"),
            _ => self.api.tf("Moved {} song", "Moved {} songs", count as i64, &strs(&counted(count, &[]))),
        };
        if chosen.marked {
            self.marked = Marks::on(id, chosen.rows.iter().map(|&old| (now(old), chosen.songs[old].path.clone())));
        }
        self.reload_playlist_at(cursor);
    }

    /// Takes the chosen songs out.
    pub(super) fn playlist_remove_row(&mut self) {
        let Some(chosen) = self.chosen_songs() else { return };
        let (id, count) = (chosen.playlist_id, chosen.rows.len());
        let first = chosen.rows.first().copied().unwrap_or(0);
        let gone: Vec<(usize, Song)> = chosen.rows.iter().map(|&at| (at, chosen.songs[at].clone())).collect();
        if !chosen.is_local {
            let sent = if id < 0 {
                let places: Vec<usize> = chosen.rows.iter().copied().collect();
                if !self.remove_at_plugin(id, &places) {
                    return;
                }
                true
            } else if count == 1 {
                self.api.remove_from_playlist(id, first)
            } else if let Some(ids) = whole_ids(&chosen.songs, &gone) {
                self.api.remove_tracks_from_playlist(id, &ids) == count
            } else {
                self.notice = self.api.t("A marked song is in this playlist more than once; take such songs out one at a time");
                return;
            };
            self.notice = if !sent {
                self.api.t("The playlist could not be changed")
            } else if chosen.marked {
                self.api.tf("Sent the removal of {} song to the server", "Sent the removal of {} songs to the server", count as i64, &strs(&counted(count, &[])))
            } else {
                self.api.t("Sent removal to the server")
            };
            if sent {
                self.marked = Marks::default();
            }
            self.reload_playlist_at(first);
            return;
        }
        if self.too_many_to_remove(&chosen.songs, &gone) {
            return;
        }
        let Some(done) = self.make_change(id, &Change::Remove(gone)) else {
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(first);
            return;
        };
        let taken = if let Change::Remove(songs) = &done { songs.len() } else { 0 };
        self.remember_change(id, done);
        self.marked = Marks::default();
        self.notice = if chosen.marked {
            self.api.tf("Removed {} song from the playlist", "Removed {} songs from the playlist", taken as i64, &strs(&counted(taken, &[])))
        } else {
            self.api.t("Remove from playlist")
        };
        self.reload_playlist_at(first);
    }

    /// Puts songs into the open local playlist, right after the row under the cursor or at its end. `None`: nothing
    /// was changed, and the notice says why. Else how many went in.
    pub(super) fn playlist_insert(&mut self, id: i64, songs: Vec<Song>, at_end: bool) -> Option<usize> {
        let there = self.songs_as_shown(id)?;
        let len = there.len();
        // Chilpa does not take a song by its path a second time.
        if songs.iter().all(|song| song.id == 0 && there.iter().any(|old| old.path == song.path)) {
            return Some(0);
        }
        let at = self.place_under_cursor().filter(|_| !at_end).map_or(len, |at| at + 1);
        let wanted: Vec<(usize, Song)> = songs.into_iter().enumerate().map(|(nth, song)| (at + nth, song)).collect();
        let places: Vec<usize> = wanted.iter().map(|(place, _)| *place).collect();
        // A song without an id is added alone, and all may have to be taken out again one by one.
        if self.too_many(moves_needed(&with_new(len, &places)).max(wanted.iter().filter(|(_, song)| song.id == 0).count()), len + wanted.len()) {
            return None;
        }
        let done = self.make_change(id, &Change::Insert(wanted));
        let Some(Change::Insert(added)) = &done else {
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(at.saturating_sub(1));
            return None;
        };
        let (count, first) = (added.len(), added.first().map_or(at, |(place, _)| *place));
        if let Some(done) = done {
            self.remember_change(id, done);
        }
        self.marked = Marks::default();
        self.reload_playlist_at(first);
        Some(count)
    }

    /// Says so when an edit would take more single changes than the window may wait for.
    fn too_many(&mut self, changes: usize, songs: usize) -> bool {
        let many = writes_too_much(changes, songs);
        if many {
            self.notice = self.api.t("That is too many songs for one step; mark fewer");
        }
        many
    }

    /// The same for taking these songs out. Putting them back must be possible too, so its steps count as well.
    pub(super) fn too_many_to_remove(&mut self, songs: &[Song], gone: &[(usize, Song)]) -> bool {
        self.too_many(changes_to_remove(songs, gone), songs.len())
    }

    pub(super) fn remember_change(&mut self, id: i64, change: Change) {
        let after = self.playlist_stamp(id);
        self.playlist_edits.push(PlaylistEdit { change, after });
    }

    /// Makes a change to a local playlist and gives what was really done; `None` when nothing was.
    pub(super) fn make_change(&mut self, id: i64, change: &Change) -> Option<Change> {
        match change {
            Change::Move(moves) => self.make_moves(id, moves).then(|| change.clone()),
            Change::Remove(songs) => {
                let now = self.songs_now(id);
                if let Some(ids) = whole_ids(&now, songs).filter(|_| songs.len() > 1) {
                    return (self.api.remove_tracks_from_playlist(id, &ids) == songs.len()).then(|| change.clone());
                }
                // From the end, so that the places before stay true.
                let mut done: Vec<(usize, Song)> = songs.iter().rev().take_while(|(place, _)| self.api.remove_from_playlist(id, *place)).cloned().collect();
                done.reverse();
                (!done.is_empty()).then_some(Change::Remove(done))
            }
            Change::Insert(songs) => {
                let len = self.api.playlist_rows(id).len();
                let mut added = self.append_songs(id, songs);
                if added.is_empty() {
                    return None;
                }
                // Chilpa keeps a plugin's song in the library when a playlist takes it: from here on it has that id,
                // which stays true when the plugin's own list has forgotten the song.
                for ((_, song), stored) in added.iter_mut().zip(self.songs_now(id).into_iter().skip(len)) {
                    if stored.path == song.path {
                        song.id = stored.id;
                    }
                }
                let places: Vec<usize> = added.iter().map(|(place, _)| *place).collect();
                if self.make_moves(id, &steps(&with_new(len, &places))) {
                    return Some(Change::Insert(added));
                }
                // They stay where they were added: at the end.
                Some(Change::Insert(added.into_iter().enumerate().map(|(nth, (_, song))| (len + nth, song)).collect()))
            }
            Change::Replace { to, .. } => {
                let from = self.songs_now(id);
                let numbered = |songs: &[Song]| songs.iter().cloned().enumerate().collect::<Vec<_>>();
                let emptied = self.empty_playlist(id, &from);
                if !emptied || (self.append_songs(id, &numbered(to)).is_empty() && !to.is_empty()) {
                    // What went out before it failed goes in again; all of it goes out first, so that the order is the old one.
                    let left = self.songs_now(id);
                    if left != from && self.empty_playlist(id, &left) {
                        self.append_songs(id, &numbered(&from));
                    }
                    return None;
                }
                Some(Change::Replace { from, to: self.songs_now(id) })
            }
            Change::Rename { to, .. } => {
                self.api.rename_playlist(id, to);
                let now = self.api.playlist(id).map(|p| Self::shown_name(&p)).unwrap_or_default();
                (now == *to).then(|| change.clone())
            }
        }
    }

    /// Takes every song out of a local playlist that holds `songs`. Those with an id go at once.
    fn empty_playlist(&mut self, id: i64, songs: &[Song]) -> bool {
        let ids: BTreeSet<i64> = songs.iter().map(|song| song.id).filter(|id| *id > 0).collect();
        if !ids.is_empty() {
            self.api.remove_tracks_from_playlist(id, &ids.into_iter().collect::<Vec<_>>());
        }
        let left = self.api.playlist_rows(id).len();
        (0..left).all(|_| self.api.remove_from_playlist(id, 0))
    }

    /// All of the moves, or none: when one fails, those before it are taken back.
    fn make_moves(&mut self, id: i64, moves: &[(usize, usize)]) -> bool {
        for (nth, &(from, to)) in moves.iter().enumerate() {
            if !self.api.move_in_playlist(id, from, to) {
                for &(from, to) in moves[..nth].iter().rev() {
                    self.api.move_in_playlist(id, to, from);
                }
                return false;
            }
        }
        true
    }

    /// Adds the songs at the end, in their order. Gives those that went in, each with its place; the places of the
    /// ones behind a song that did not go in close up.
    pub(super) fn append_songs(&mut self, id: i64, songs: &[(usize, Song)]) -> Vec<(usize, Song)> {
        let mut added: Vec<(usize, Song)> = Vec::with_capacity(songs.len());
        let mut missed = 0;
        // Songs with an id go in together, for each call writes the whole playlist. A plugin's song has one below 0
        // until the library keeps it; by its path alone it would go in without title, artist and length.
        for run in songs.chunk_by(|(_, a), (_, b)| a.id != 0 && b.id != 0) {
            let ids: Vec<i64> = run.iter().map(|(_, song)| song.id).collect();
            let all = ids[0] != 0 && self.api.add_track_ids_again(id, &ids).added == ids.len();
            for (place, song) in run {
                // A file or a server's song the library does not hold has no id; it goes in by its path.
                if all || (song.id >= 0 && self.api.add_to_playlist(id, std::slice::from_ref(&song.path)) > 0) {
                    added.push((place - missed, song.clone()));
                } else {
                    missed += 1;
                }
            }
        }
        added
    }

    pub(super) fn playlist_undo(&mut self) {
        self.playlist_again(true);
    }

    pub(super) fn playlist_redo(&mut self) {
        self.playlist_again(false);
    }

    /// Takes the newest edit back (`undo`), or makes the one that was taken back again.
    fn playlist_again(&mut self, undo: bool) {
        let id = self.tabs.current().id;
        let Some(playlist) = self.api.playlist(id) else {
            self.notice = self.api.t("That playlist is gone");
            return;
        };
        if !playlist.mixed {
            self.notice = if undo { self.api.t("Undo is available for local playlists only") } else { self.api.t("Redo is available for local playlists only") };
            return;
        }
        let current = self.playlist_stamp(id);
        let popped = if undo { self.playlist_edits.pop_if_matches(&current) } else { self.playlist_edits.pop_undone_if_matches(&current) };
        let edit = match popped {
            PopResult::Empty => {
                self.notice = if undo { self.api.t("Nothing to undo") } else { self.api.t("Nothing to redo") };
                return;
            }
            PopResult::Changed => {
                self.notice = if undo { self.api.t("The playlist has changed, nothing to undo") } else { self.api.t("The playlist has changed, nothing to redo") };
                return;
            }
            PopResult::Edit(edit) => edit,
        };
        self.marked = Marks::default();
        let wanted = if undo { edit.change.turned() } else { edit.change };
        let done = self.make_change(id, &wanted);
        let said = match (&wanted, &done) {
            (Change::Rename { .. }, None) => crate::lang::t("The playlist could not be renamed"),
            (_, None) => crate::lang::t("The playlist could not be changed"),
            _ if undo => crate::lang::t("Undo"),
            _ => crate::lang::t("Redo"),
        };
        let said = match (&wanted, &done) {
            (Change::Insert(asked), Some(Change::Insert(added))) if added.len() < asked.len() => {
                let left = asked.len() - added.len();
                format!("{said}; {}", crate::lang::tf("{} song could not be put in", "{} songs could not be put in", left as i64, &strs(&counted(left, &[]))))
            }
            (Change::Replace { to: asked, .. }, Some(Change::Replace { to: now, .. })) if now.len() < asked.len() => {
                let left = asked.len() - now.len();
                format!("{said}; {}", crate::lang::tf("{} song could not be put in", "{} songs could not be put in", left as i64, &strs(&counted(left, &[]))))
            }
            _ => said,
        };
        match &wanted {
            Change::Rename { .. } => self.refresh_playlists(Some(id)),
            Change::Move(moves) => self.reload_playlist_at(moves.last().map_or(0, |&(from, to)| if done.is_some() { to } else { from })),
            Change::Replace { .. } => self.reload_playlist_at(0),
            Change::Remove(songs) | Change::Insert(songs) => self.reload_playlist_at(songs.first().map_or(0, |(place, _)| *place)),
        }
        if let Some(done) = done {
            let after = self.playlist_stamp(id);
            if undo {
                self.playlist_edits.push_undone(PlaylistEdit { change: done.turned(), after });
            } else {
                self.playlist_edits.push_redone(PlaylistEdit { change: done, after });
            }
        }
        self.notice = said;
    }
}

/// Whether so many single changes of a playlist of this length take longer than the window may wait.
pub(super) fn writes_too_much(changes: usize, songs: usize) -> bool {
    changes > 1 && changes.saturating_mul(songs) > MAX_WRITTEN
}

/// How many single changes it takes to take these songs out, or to put them back when that takes more.
fn changes_to_remove(songs: &[Song], gone: &[(usize, Song)]) -> usize {
    let places: Vec<usize> = gone.iter().map(|(place, _)| *place).collect();
    let back = moves_needed(&with_new(songs.len() - gone.len(), &places));
    let out = if whole_ids(songs, gone).is_some() { 1 } else { gone.len() };
    back.max(out)
}

/// Whether `d` takes these songs out of a playlist that can be edited, all at once; where not, it refuses
/// (`playlist_remove_row`).
pub(super) fn can_remove(id: i64, is_local: bool, songs: &[Song], gone: &[(usize, Song)]) -> bool {
    if id < 0 {
        return gone.len() <= super::server_playlists::MAX_AT_PLUGIN;
    }
    if is_local { !writes_too_much(changes_to_remove(songs, gone), songs.len()) } else { gone.len() == 1 || whole_ids(songs, gone).is_some() }
}

/// The songs of a page, without its headings.
pub(super) fn tracks(items: &[Item]) -> impl Iterator<Item = &chilpa_api::TrackRow> {
    items.iter().filter_map(|item| if let Item::Track { row, .. } = item { Some(row) } else { None })
}

/// The library ids of `gone`, when taking every row with these ids out of `songs` takes exactly those: each has an
/// id, and none stands in the playlist a second time.
fn whole_ids(songs: &[Song], gone: &[(usize, Song)]) -> Option<Vec<i64>> {
    let ids: HashSet<i64> = gone.iter().map(|(_, song)| song.id).collect();
    let rows = songs.iter().filter(|song| ids.contains(&song.id)).count();
    (ids.iter().all(|id| *id > 0) && rows == gone.len()).then(|| ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_go_at_once_only_where_the_first_copies_can_stay() {
        let songs: Vec<Song> = [1, 2, 1, 2, 3].iter().map(|&id| Song { id, path: format!("/{id}") }).collect();
        let picked = |places: &[usize]| places.iter().map(|&at| (at, songs[at].clone())).collect::<Vec<_>>();
        assert!(can_remove(7, true, &songs, &picked(&[2, 3])), "a local playlist goes by place");
        assert!(!can_remove(7, false, &songs, &picked(&[2, 3])), "a server would take the first copies too");
        assert!(can_remove(7, false, &songs, &picked(&[2])), "one song goes by place there too");
        assert!(can_remove(7, false, &songs, &picked(&[0, 2, 4])), "every copy goes");
        assert!(can_remove(-7, false, &songs, &picked(&[2, 3])), "a plugin goes by its own name of each place");
    }
}
