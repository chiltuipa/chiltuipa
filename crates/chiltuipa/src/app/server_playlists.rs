//! Playlists of music servers and plugins, next to the library's own.
//!
//! A server's playlist is in the library like any other (Chilpa syncs it), so
//! it opens and plays through the same calls; what differs is whose it is, and
//! that a change to it goes to the server and is only shown once the server
//! has taken it. A plugin's playlist (a negative id) is a card of its source:
//! its tracks are read through the source's album rows.
//!
//! Invariants: an owner is shown by the name the listener gave the server (or
//! the plugin's name), never an address, a user name or a token; a playlist
//! of a server or plugin is never deleted from here; adding goes only to a
//! playlist the facade says is open now, and the others are listed with the
//! reason in words; playing a playlist of a server first asks whether the
//! server answers (the same gate as a track), on a thread, so keys stay live
//! and the queue is untouched when it does not answer.

use super::{App, Item, Rows};
use chilpa_api::Playlist;
use super::playlists::{counted, strs};
use chilpa_chiltuipa_playlists::{delete_refusal, marked, plain, DeleteRefusal, Target, Why, MAX_ORIGIN};
use std::collections::{HashMap, HashSet};

impl App {
    /// The names the listener gave their servers, by the key their playlists carry.
    pub(super) fn origin_names(&mut self) -> HashMap<String, String> {
        let said: HashMap<String, serde_json::Value> = serde_json::from_str(&self.api.playlist_servers_json()).unwrap_or_default();
        said.into_iter().filter_map(|(key, server)| Some((key, plain(server["name"].as_str()?, MAX_ORIGIN)))).collect()
    }

    /// A playlist's name as drawn: the library's own as it is, a server's or plugin's made plain.
    pub(super) fn shown_name(playlist: &Playlist) -> String {
        if playlist.mixed { playlist.name.clone() } else { plain(&playlist.name, 120) }
    }

    /// Whose a playlist is: empty for the library's own.
    pub(super) fn origin_of(playlist: &Playlist, names: &HashMap<String, String>) -> String {
        if playlist.mixed || playlist.source.is_empty() {
            String::new()
        } else if playlist.id < 0 {
            plain(&playlist.provider, MAX_ORIGIN)
        } else {
            names.get(&playlist.source).cloned().unwrap_or_else(|| plain(&playlist.provider, MAX_ORIGIN))
        }
    }

    /// The row of a playlist on the list: its count, its owner, and "read only" when it is.
    pub(super) fn playlist_row(&mut self, playlist: Playlist, names: &HashMap<String, String>) -> Item {
        let origin = Self::origin_of(&playlist, names);
        let mut detail = marked(&crate::lang::tf("{} track", "{} tracks", playlist.track_count as i64, &strs(&counted(playlist.track_count, &[]))), &origin);
        if !playlist.writable {
            detail = format!("{detail} · {}", crate::lang::t("read only"));
        }
        let name = Self::shown_name(&playlist);
        let from = (!origin.is_empty()).then(|| (origin, playlist.provider.clone()));
        Item::Playlist { id: playlist.id, name, detail, from }
    }

    /// The rows of the list of playlists: the library's own, and those of servers and plugins.
    pub(super) fn playlist_list_items(&mut self) -> Vec<Item> {
        let names = self.origin_names();
        let lists = self.api.cached_playlists();
        self.playlist_list_rows(lists, &names)
    }

    /// The tracks of a playlist in the order shown, which is the one Chilpa kept for it: the page, playing
    /// and the queue all read through here. A plugin's are read from its card.
    pub(super) fn playlist_rows_of(&mut self, id: i64) -> Vec<chilpa_api::TrackRow> {
        if id < 0 {
            return self.api.album_track_rows(id);
        }
        let (order, ascending) = self.song_order(id);
        if order == chilpa_chiltuipa_playlists::SongOrder::Own { self.api.playlist_rows(id) } else { self.api.playlist_rows_sorted(id, order.key(), ascending) }
    }

    /// The rows of one playlist: a heading (with its owner) and its tracks in its order.
    pub(super) fn playlist_track_items(&mut self, id: i64) -> Rows {
        let Some(playlist) = self.api.playlist(id) else {
            return Rows::Failed(crate::lang::t("That playlist is gone"));
        };
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        let (order, ascending) = self.song_order(id);
        let rows = self.playlist_rows_of(id);
        let count = crate::lang::tf("{} track", "{} tracks", rows.len() as i64, &strs(&counted(rows.len(), &[])));
        let shown = Self::shown_name(&playlist);
        let mut heading = format!("{} · {}", shown, marked(&count, &origin));
        if let Some(by) = self.song_order_heading(order, ascending) {
            heading = format!("{heading} · {by}");
        }
        if !playlist.writable {
            heading = format!("{heading} · {}", crate::lang::t("read only"));
        }
        let mut items = vec![Item::Heading(heading)];
        items.extend(rows.into_iter().map(|row| Item::Track { row, key: String::new() }));
        Rows::Mixed(items)
    }

    /// The songs of the selected playlist that can play, in order.
    pub(crate) fn playlist_rows_now(&mut self) -> Vec<chilpa_api::TrackRow> {
        match self.selected_playlist() {
            Some((id, _)) => self.playlist_rows_of(id).into_iter().filter(|row| row.available).collect(),
            None => Vec::new(),
        }
    }

    /// Their files.
    pub(crate) fn playlist_paths_now(&mut self) -> Vec<String> {
        self.playlist_rows_now().into_iter().map(|row| row.path).collect()
    }

    /// Plays the playlist that is open or under the cursor, from its start. A playlist of a
    /// server is first held while the server is asked whether it answers.
    pub(super) fn play_playlist(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to play it"));
        };
        let rows = self.playlist_rows_now();
        let paths: Vec<String> = rows.iter().map(|row| row.path.clone()).collect();
        if self.hold(&paths, crate::reach::Again::Playlist) {
            return Ok(());
        }
        if paths.is_empty() {
            return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[&name]));
        }
        let went = self.start_playlist(id, &rows);
        if went.songs == 0 {
            return Err(went.and(crate::lang::tf("{} has nothing to play", "{} has nothing to play", 1, &[&name])));
        }
        self.notice = went.and(crate::lang::tf("Playing {}", "Playing {}", 1, &[&name]));
        Ok(())
    }

    /// The held play of a playlist, run again after the server answered.
    pub(crate) fn play_playlist_again(&mut self) {
        if let Err(why) = self.play_playlist() {
            self.notice = why;
        }
    }

    /// Why a playlist is not deleted from here: it is a server's or a plugin's.
    pub(super) fn not_deleted_here(&mut self, id: i64, name: &str) -> Option<String> {
        // A playlist the facade no longer knows is refused as well: nothing is deleted blind.
        let Some(playlist) = self.api.playlist(id) else { return Some(self.api.t("That playlist is gone")) };
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        let refusal = delete_refusal(playlist.mixed, playlist.writable, &origin)?;
        Some(match &refusal {
            DeleteRefusal::Of(origin) => self.api.tf("{} is a playlist of {}; it is not deleted from here", "{} is a playlist of {}; it is not deleted from here", 1, &[name, origin]),
            DeleteRefusal::Source => self.api.tf("{} belongs to its source and cannot be deleted here", "{} belongs to its source and cannot be deleted here", 1, &[name]),
        })
    }

    /// The playlists the picker offers for these tracks: those that take them, and every
    /// other one of a server or plugin with the reason in words, so none is missing without a word.
    pub(super) fn picker_targets(&mut self, ids: &[i64]) -> Vec<Target> {
        let names = self.origin_names();
        let mut seen = HashSet::new();
        let mut targets: Vec<Target> = self
            .api
            .playlist_targets(ids, "")
            .into_iter()
            .filter(|t| t.playlist.id >= 0)
            .map(|t| {
                seen.insert(t.playlist.id);
                let why = (!t.accepts).then_some(if t.playlist.writable { Why::OtherSource } else { Why::ReadOnly });
                Target { id: t.playlist.id, origin: Self::origin_of(&t.playlist, &names), name: Self::shown_name(&t.playlist), present: t.exact, accepts: t.accepts, why }
            })
            .collect();
        for playlist in self.api.cached_playlists() {
            if playlist.mixed || seen.contains(&playlist.id) {
                continue;
            }
            let why = if playlist.id < 0 { Why::NotHere } else if playlist.writable { Why::NotNow } else { Why::ReadOnly };
            targets.push(Target { id: playlist.id, origin: Self::origin_of(&playlist, &names), name: Self::shown_name(&playlist), present: 0, accepts: false, why: Some(why) });
        }
        targets.sort_by_key(|t| (t.name.to_lowercase(), t.id));
        targets
    }

    /// Why a playlist in the picker does not take the tracks.
    pub fn why_not(&self, why: Why) -> String {
        match why {
            Why::ReadOnly => crate::lang::t("read only"),
            Why::NotNow => crate::lang::t("its server cannot take changes now"),
            Why::OtherSource => crate::lang::t("takes only tracks of its own source"),
            Why::NotHere => crate::lang::t("not changed from here yet"),
        }
    }

    /// The playlist a pick went to, as the picker needs to say it: its name and owner.
    pub(super) fn owner_of_playlist(&mut self, id: i64) -> Option<(String, String)> {
        let playlist = self.api.playlist(id)?;
        if playlist.mixed {
            return None;
        }
        let names = self.origin_names();
        let origin = Self::origin_of(&playlist, &names);
        Some((Self::shown_name(&playlist), origin))
    }
}
