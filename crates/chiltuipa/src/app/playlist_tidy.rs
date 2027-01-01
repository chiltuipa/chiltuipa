//! Tidying up an open playlist: `:playlist doubles`, `:playlist gone`,
//! `:playlist sort`, `:playlist merge NAME` and `:playlist split NAME`.
//!
//! Which songs are doubles, which are new and how an order is reached is
//! decided in `chilpa_chiltuipa_playlists::tidy`; the changes go through
//! `playlist_edit.rs`, so its guards and its undo hold for them too.
//!
//! Invariants:
//! - `doubles` and `gone` change nothing: they mark the songs, and the key that
//!   takes marked songs out takes these out.
//! - Only a file of this computer can be gone. A song whose server or plugin is
//!   off or away is not listed.
//! - A merge leaves the other playlist as it is, and counts the songs that were
//!   there already.
//! - A split makes the new playlist first and takes the songs out only when all
//!   of them are in it, so no song is ever in neither.

use super::playlist_edit::writes_too_much;
use super::playlists::{counted, strs};
use super::{App, Sheet};
use chilpa_chiltuipa_open::{plain, MAX_NOTICE};
use chilpa_chiltuipa_playlists::block::{moves_needed, steps};
use chilpa_chiltuipa_playlists::m3u::free_name;
use chilpa_chiltuipa_playlists::tidy::{doubles, new_songs, order_of};
use chilpa_chiltuipa_playlists::{Change, Marks, Song, SongOrder};

/// Whether a song's path is a file of this computer; a song of a music server or a plugin has an address of another kind.
pub(crate) fn is_file_path(path: &str) -> bool {
    !path.starts_with("remote:")
}

impl App {
    /// Runs one of these commands on the open playlist. What it did, or why it did nothing, is on the notice line.
    pub(super) fn tidy(&mut self, work: impl FnOnce(&mut App)) -> Result<(), String> {
        if !self.on_open_playlist() {
            return Err(self.api.t("Open a playlist first"));
        }
        self.notice.clear();
        work(self);
        Ok(())
    }

    /// Marks every song that stands in the playlist before already.
    pub(super) fn mark_doubles(&mut self) {
        let Some((id, _)) = self.editable_playlist() else { return };
        let Some(songs) = self.songs_as_shown(id) else { return };
        let twice = doubles(&songs);
        let Some(first) = twice.first().copied() else {
            self.notice = self.api.t("No song stands in this playlist twice");
            return;
        };
        let count = twice.len();
        self.marked = Marks::on(id, twice.into_iter().map(|at| (at, songs[at].path.clone())));
        self.reload_playlist_at(first);
        self.notice = self.api.tf("{} double is marked; d takes it out", "{} doubles are marked; d takes them out", count as i64, &strs(&counted(count, &[])));
    }

    /// Lists the songs whose files are gone, and marks them where they can be taken out.
    pub(super) fn list_gone(&mut self) {
        let id = self.tabs.current().id;
        // The places are those on the page, so it has to show what the playlist holds.
        if self.songs_as_shown(id).is_none() {
            return;
        }
        let gone: Vec<(usize, chilpa_api::TrackRow)> = self.playlist_rows_of(id).into_iter().enumerate().filter(|(_, row)| !row.available && is_file_path(&row.path)).collect();
        let count = gone.len();
        if count == 0 {
            self.notice = self.api.t("No file of this playlist is gone");
            return;
        }
        let title = self.api.tf("The file of {} song is gone", "The files of {} songs are gone", count as i64, &strs(&counted(count, &[])));
        let lines = gone
            .iter()
            .map(|(at, row)| {
                let named = if row.title.is_empty() { &row.path } else { &row.title };
                let said = if row.artist.is_empty() { named.clone() } else { format!("{} - {named}", row.artist) };
                ((at + 1).to_string(), plain(&said, MAX_NOTICE))
            })
            .collect();
        let can_go = id >= 0 && self.song_order(id).0 == SongOrder::Own && self.api.playlist(id).is_some_and(|playlist| playlist.writable);
        if can_go {
            self.marked = Marks::on(id, gone.into_iter().map(|(at, row)| (at, row.path)));
            self.notice = self.api.tf("{} song marked", "{} songs marked", count as i64, &strs(&counted(count, &[])));
        }
        self.sheet = Some(Sheet { title, lines, top: 0, mark: None });
    }

    /// The open playlist, when it is the library's own and can be changed: its id.
    fn own_playlist(&mut self) -> Option<i64> {
        let id = self.tabs.current().id;
        let Some(playlist) = self.api.playlist(id) else {
            self.notice = self.api.t("That playlist is gone");
            return None;
        };
        if !playlist.mixed {
            self.notice = self.api.t("That works only on a playlist of your own");
            return None;
        }
        if !playlist.writable {
            self.notice = self.api.t("That playlist is read only");
            return None;
        }
        Some(id)
    }

    /// Makes the order that is shown the playlist's own.
    pub(super) fn keep_shown_order(&mut self) {
        let Some(id) = self.own_playlist() else { return };
        if self.song_order(id).0 == SongOrder::Own {
            self.notice = self.api.t("Choose an order with O first; this keeps it");
            return;
        }
        let Some(shown) = self.songs_as_shown(id) else { return };
        let own = self.songs_now(id);
        let Some(order) = order_of(&own, &shown) else {
            self.notice = self.api.t("The playlist could not be changed");
            return;
        };
        // Asked before the moves are worked out, which takes long too when they are many.
        let moves = moves_needed(&order);
        if writes_too_much(moves, own.len()) {
            self.notice = self.api.t("This playlist is too long for that; mark all its songs, copy them (C) and paste them (V) into a new one");
            return;
        }
        let at = self.place_under_cursor().unwrap_or(0);
        if moves > 0 {
            let Some(done) = self.make_change(id, &Change::Move(steps(&order))) else {
                self.notice = self.api.t("The playlist could not be changed");
                return;
            };
            self.remember_change(id, done);
        }
        self.api.set_playlist_track_order(id, SongOrder::Own.key());
        self.marked = Marks::default();
        self.reload_playlist_at(at);
        self.notice = self.api.t("This is the playlist's own order now");
    }

    /// Adds the songs of the playlist called `name` that the open one does not have, at its end.
    pub(super) fn merge_playlist(&mut self, name: &str) {
        let Some((id, is_local)) = self.editable_playlist() else { return };
        if id < 0 {
            self.notice = self.api.t("That playlist is not changed from here yet");
            return;
        }
        let wanted = name.to_lowercase();
        // A plugin's playlist is not in the library: its songs are not known before it is opened.
        let found: Vec<(i64, String)> = self
            .api
            .cached_playlists()
            .iter()
            .filter(|playlist| playlist.id >= 0 && playlist.id != id)
            .map(|playlist| (playlist.id, Self::shown_name(playlist)))
            .filter(|(_, called)| called.trim().to_lowercase() == wanted)
            .collect();
        let (from, called) = match found.as_slice() {
            [one] => one.clone(),
            [] => {
                self.notice = chilpa_i18n::t_args("The library has no other playlist named {}", &[name]);
                return;
            }
            _ => {
                self.notice = chilpa_i18n::t_args("More than one playlist is named {}; rename one first", &[name]);
                return;
            }
        };
        let songs = self.songs_now(from);
        if songs.is_empty() {
            self.notice = chilpa_i18n::t_args("The playlist {} is empty", &[called.as_str()]);
            return;
        }
        if !is_local {
            // A server takes only songs it has itself, and leaves out those the playlist has.
            let ids: Vec<i64> = songs.iter().map(|song| song.id).filter(|id| *id > 0).collect();
            if ids.len() < songs.len() {
                self.notice = self.api.t("That playlist takes only tracks of its own source");
                return;
            }
            self.add_to(id, &ids);
            return;
        }
        let there = self.songs_now(id);
        let new = new_songs(&there, &songs);
        let (asked, known) = (new.len(), songs.len() - new.len());
        let mut count = 0;
        if asked > 0 {
            let Some(added) = self.playlist_insert(id, new, true) else { return };
            count = added;
        }
        let said = (count > 0).then(|| self.api.tf("Added {} song from {}", "Added {} songs from {}", count as i64, &strs(&counted(count, &[called.as_str()]))));
        let known = (known > 0).then(|| self.api.tf("{} was already there", "{} were already there", known as i64, &strs(&counted(known, &[]))));
        let left = asked.saturating_sub(count);
        let lost = (left > 0).then(|| self.api.tf("{} song could not be put in", "{} songs could not be put in", left as i64, &strs(&counted(left, &[]))));
        self.notice = [said, known, lost].into_iter().flatten().collect::<Vec<_>>().join("; ");
    }

    /// Moves the marked songs, or all from the cursor on, into a new playlist.
    pub(super) fn split_playlist(&mut self, name: &str) {
        if self.own_playlist().is_none() {
            return;
        }
        let Some(mut chosen) = self.chosen_songs() else { return };
        let (id, len) = (chosen.playlist_id, chosen.songs.len());
        if let Some(at) = chosen.at.filter(|_| !chosen.marked) {
            chosen.rows = (at..len).collect();
        }
        if chosen.rows.len() == len {
            self.notice = self.api.t("Mark the songs that go (x), or put the cursor on the first song of the second part");
            return;
        }
        let gone: Vec<(usize, Song)> = chosen.rows.iter().map(|&at| (at, chosen.songs[at].clone())).collect();
        if self.too_many_to_remove(&chosen.songs, &gone) {
            return;
        }
        let taken: Vec<String> = self.api.local_playlists().into_iter().map(|playlist| playlist.name).collect();
        let name = free_name(name, &taken);
        let Some(new) = self.api.create_playlist(&name) else {
            self.notice = self.api.t("The playlist was not made");
            return;
        };
        let first = chosen.rows.first().copied().unwrap_or(0);
        let all_in = self.append_songs(new, &gone).len() == gone.len();
        let done = if all_in { self.make_change(id, &Change::Remove(gone)) } else { None };
        let Some(done) = done else {
            // Nothing was taken out of the open playlist, so the new one goes again.
            self.api.delete_playlist(new);
            self.notice = self.api.t("The playlist could not be changed");
            self.reload_playlist_at(first);
            return;
        };
        let count = if let Change::Remove(songs) = &done { songs.len() } else { 0 };
        self.remember_change(id, done);
        self.marked = Marks::default();
        self.reload_playlist_at(first);
        self.notice = self.api.tf("Moved {} song into the new playlist {}", "Moved {} songs into the new playlist {}", count as i64, &strs(&counted(count, &[name.as_str()])));
    }
}
