//! Edits of an open playlist: move a song up or down, take it out, rename the
//! playlist, and undo the last edit of a local playlist.
//!
//! All changes go through `chilpa-api` (`move_in_playlist`,
//! `remove_from_playlist`, `rename_playlist`, `add_track_ids_again`), so
//! Chilpa keeps ownership of storage and server sync.
//!
//! Invariants:
//! - Row edits are active only when the playlist is writable and shown in its
//!   own order (`SongOrder::Own`); sorted views refuse with a clear notice.
//! - After an edit the cursor stays on the moved row, or on the row that took
//!   a removed row's place, so a screen reader reads where the listener is.
//! - Local playlist edits are pushed onto a bounded undo stack stamped with
//!   the playlist's id, name, and track ids; undo runs only while the stamp
//!   still matches. The newest edit is the one undone, on its own playlist
//!   only: `u` elsewhere, and edits of a server's playlist, leave it alone.
//! - Server playlists send changes through Chilpa's server writer and never
//!   push onto the local undo stack, because writes are asynchronous and the
//!   server may change the playlist meanwhile.
//! - Plugin playlists (`id < 0`) refuse rename and remove (no facade wrapper
//!   yet), and never drop tracks silently.

use super::{App, Item, Rows};
use chilpa_api::navigation::Screen;
use chilpa_chiltuipa_playlists::{plain, plan_move, PlaylistEdit, PopResult, SongOrder, Stamp, MAX_NAME};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What the keys of the playlist page ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Up,
    Down,
    Remove,
    Rename,
    Undo,
}

/// Keys of the playlist page that the facade's keymaps leave free:
/// Alt+Up and Alt+Down move, `d` or Delete removes, `e` renames, `u` undoes.
pub(super) fn asked(event: &KeyEvent) -> Option<Ask> {
    let alt = event.modifiers == KeyModifiers::ALT;
    let none = event.modifiers.is_empty();
    match event.code {
        KeyCode::Up if alt => Some(Ask::Up),
        KeyCode::Down if alt => Some(Ask::Down),
        KeyCode::Delete | KeyCode::Char('d') if none => Some(Ask::Remove),
        KeyCode::Char('e') if none => Some(Ask::Rename),
        KeyCode::Char('u') if none => Some(Ask::Undo),
        _ => None,
    }
}

/// The song under the cursor in an open playlist that can be edited now.
struct EditRow {
    playlist_id: i64,
    /// Its place among the songs, headings not counted.
    at: usize,
    track_id: i64,
    path: String,
    /// How many songs the playlist has.
    len: usize,
    is_local: bool,
}

impl App {
    /// True when the current main page is an open playlist (not the queue).
    pub(super) fn on_open_playlist(&self) -> bool {
        self.queue.is_none() && self.tabs.current().screen == Screen::Playlist
    }

    /// True when the playlist row menu should offer edit actions.
    pub(super) fn playlist_editable_here(&mut self) -> (bool, bool, bool) {
        if !self.on_open_playlist() {
            return (false, false, false);
        }
        let id = self.tabs.current().id;
        let Some(playlist) = self.api.playlist(id) else {
            return (false, false, false);
        };
        let in_order = self.song_order(id).0 == SongOrder::Own;
        let row_edit = playlist.writable && in_order;
        let can_undo = playlist.mixed && self.playlist_edits.can_undo_for(id);
        let can_remove = row_edit && id >= 0;
        (row_edit, can_remove, can_undo)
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
        }
        true
    }

    /// Opens the command line prefilled with `:playlist rename <current name>`.
    pub(super) fn start_playlist_rename(&mut self) {
        let Some((id, name)) = self.selected_playlist() else {
            self.notice = self.api.t("Open a playlist, or put the cursor on one, to rename it");
            return;
        };
        if id < 0 {
            self.notice = self.api.t("That playlist is not changed from here yet");
            return;
        }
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
        if id < 0 {
            return Err(self.api.t("That playlist is not changed from here yet"));
        }
        let Some(playlist) = self.api.playlist(id) else {
            return Err(self.api.t("That playlist is gone"));
        };
        if !playlist.writable {
            return Err(self.api.t("That playlist is read only"));
        }
        if old_name == new_name {
            return Ok(());
        }
        let is_local = playlist.mixed;
        self.api.rename_playlist(id, new_name);
        if is_local {
            let after_name = self.api.playlist(id).map(|p| Self::shown_name(&p)).unwrap_or_default();
            if after_name != new_name {
                return Err(self.api.t("The playlist could not be renamed"));
            }
            let after = self.playlist_stamp(id);
            self.playlist_edits.push(PlaylistEdit::Rename {
                playlist_id: id,
                old_name,
                new_name: new_name.to_string(),
                after,
            });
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
        let track_ids = self.api.playlist_rows(id).into_iter().map(|r| r.id).collect();
        Stamp { playlist_id: id, name, track_ids }
    }

    /// The row under the cursor when it is a track inside an editable playlist
    /// shown in its own order; otherwise the notice says why not.
    fn editable_playlist_row(&mut self) -> Option<EditRow> {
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
        let cursor = self.page().cursor;
        let (at, track_id, path, len) = match &self.page().rows {
            Rows::Mixed(items) => {
                if !items.iter().any(|i| matches!(i, Item::Track { .. })) {
                    self.notice = self.api.t("This playlist is empty");
                    return None;
                }
                let Some(Item::Track { row, .. }) = items.get(cursor) else {
                    self.notice = self.api.t("Select a song to edit the playlist");
                    return None;
                };
                // Count only track rows before the cursor (skipping the heading).
                let at = items[..cursor].iter().filter(|i| matches!(i, Item::Track { .. })).count();
                let len = items.iter().filter(|i| matches!(i, Item::Track { .. })).count();
                (at, row.id, row.path.clone(), len)
            }
            _ => return None,
        };
        Some(EditRow { playlist_id: id, at, track_id, path, len, is_local: playlist.mixed })
    }

    /// Reloads the open playlist and puts the cursor on track position `track_pos`
    /// (clamped to the last row).
    fn reload_playlist_at(&mut self, track_pos: usize) {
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
        let Some(EditRow { playlist_id: id, at: from, len, is_local, .. }) = self.editable_playlist_row() else { return };
        let Some(to) = plan_move(len, from, up) else {
            self.notice = if up { self.api.t("Already the first song") } else { self.api.t("Already the last song") };
            return;
        };
        if self.api.move_in_playlist(id, from, to) {
            if is_local {
                let after = self.playlist_stamp(id);
                self.playlist_edits.push(PlaylistEdit::Move { playlist_id: id, from, to, after });
                self.notice = if up { self.api.t("Move up") } else { self.api.t("Move down") };
                self.reload_playlist_at(to);
            } else {
                self.notice = if up { self.api.t("Sent move up to the server") } else { self.api.t("Sent move down to the server") };
                self.reload_playlist_at(from);
            }
        } else {
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(from);
        }
    }

    pub(super) fn playlist_remove_row(&mut self) {
        let Some(EditRow { playlist_id: id, at: pos, track_id, path, is_local, .. }) = self.editable_playlist_row() else { return };
        if id < 0 {
            self.notice = self.api.t("That playlist is not changed from here yet");
            return;
        }
        if self.api.remove_from_playlist(id, pos) {
            if is_local {
                let after = self.playlist_stamp(id);
                self.playlist_edits.push(PlaylistEdit::Remove { playlist_id: id, position: pos, track_id, path, after });
                self.notice = self.api.t("Remove from playlist");
                self.reload_playlist_at(pos);
            } else {
                self.notice = self.api.t("Sent removal to the server");
                self.reload_playlist_at(pos);
            }
        } else {
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(pos);
        }
    }

    pub(super) fn playlist_undo(&mut self) {
        let id = self.tabs.current().id;
        let Some(playlist) = self.api.playlist(id) else {
            self.notice = self.api.t("That playlist is gone");
            return;
        };
        if !playlist.mixed {
            self.notice = self.api.t("Undo is available for local playlists only");
            return;
        }
        let current = self.playlist_stamp(id);
        let edit = match self.playlist_edits.pop_if_matches(&current) {
            PopResult::Empty => {
                self.notice = self.api.t("Nothing to undo");
                return;
            }
            PopResult::Changed => {
                self.notice = self.api.t("The playlist has changed, nothing to undo");
                return;
            }
            PopResult::Edit(edit) => edit,
        };
        match edit {
            PlaylistEdit::Move { playlist_id, from, to, .. } => {
                if self.api.move_in_playlist(playlist_id, to, from) {
                    self.notice = self.api.t("Undo");
                    self.reload_playlist_at(from);
                } else {
                    self.notice = self.api.t("The playlist could not be changed");
                    self.reload_playlist_at(to);
                }
            }
            PlaylistEdit::Remove { playlist_id, position, track_id, path, .. } => {
                // A file or a server's song the library does not hold has no id; it comes back by its path.
                let added = if track_id > 0 { self.api.add_track_ids_again(playlist_id, &[track_id]).added } else { self.api.add_to_playlist(playlist_id, &[path]) };
                if added > 0 {
                    let len = self.api.playlist_rows(playlist_id).len();
                    let moved = if len > 0 && position < len - 1 {
                        self.api.move_in_playlist(playlist_id, len - 1, position)
                    } else {
                        true
                    };
                    if moved {
                        self.notice = self.api.t("Undo");
                        self.reload_playlist_at(position);
                    } else {
                        self.notice = self.api.t("The playlist could not be changed");
                        self.reload_playlist_at(len.saturating_sub(1));
                    }
                } else {
                    self.notice = self.api.t("The playlist could not be changed");
                    self.reload_playlist_at(position);
                }
            }
            PlaylistEdit::Rename { playlist_id, old_name, .. } => {
                self.api.rename_playlist(playlist_id, &old_name);
                let now_name = self.api.playlist(playlist_id).map(|p| Self::shown_name(&p)).unwrap_or_default();
                if now_name == old_name {
                    self.notice = self.api.t("Undo");
                } else {
                    self.notice = self.api.t("The playlist could not be renamed");
                }
                self.refresh_playlists(Some(playlist_id));
            }
        }
    }
}
