//! The menu (`o`) of a row that is no song: a record, an artist, a playlist, a result of a service.
//!
//! Why: the menu opened on the songs of a list only, and `o` on anything else did nothing, without a word.
//!
//! Invariants: no entry plays or queues by a way of its own. Each one ends in the call the key of the same
//! name makes (Enter, `P`, `B`, `R`, `D`, `A`, or the starting calls of `start.rs`), so a ban, a filter, a
//! server that is asked first and a background player are passed as they are for the key. An entry that cannot
//! work on this row is not in the menu. A row with no menu says so on the notice line.

use super::start::Place;
use super::{route, App, Item, Menu};
use chilpa_api::navigation::Screen;
use chilpa_api::{FoundRow, TrackRow};
use serde_json::Value;

impl App {
    /// Whether `o` has a menu on this row (the line of keys says so).
    pub(super) fn row_has_menu(&mut self) -> bool {
        let cursor = self.page().cursor;
        let item = self.item(cursor);
        match &item {
            Some(Item::Track { .. } | Item::Pick { .. }) => true,
            other => !self.row_menu_entries(other.as_ref()).is_empty(),
        }
    }

    /// `o` on a row that is no song.
    pub(super) fn open_row_menu(&mut self, item: Option<Item>) {
        let entries = self.row_menu_entries(item.as_ref());
        match item {
            Some(item) if !entries.is_empty() => {
                let keys = self.menu_keys(&entries);
                self.menu = Some(Menu { entries, keys, cursor: 0, key: String::new(), row: None, item: Some(item), at: None });
            }
            _ => self.notice = self.api.t("This row has no menu"),
        }
    }

    /// The entries of a row: the act and its words.
    fn row_menu_entries(&mut self, item: Option<&Item>) -> Vec<(String, String)> {
        let mut entries: Vec<(String, String)> = Vec::new();
        match item {
            Some(Item::Album(album) | Item::Found { album, .. }) => {
                entries.push(("open".into(), self.api.t("Open")));
                entries.push(("play".into(), self.api.t("Play now")));
                entries.push(("next".into(), self.api.t("Play next")));
                entries.push(("later".into(), self.api.t("Play later")));
                entries.push(("queue".into(), self.api.t("Add to queue")));
                entries.push(("pick".into(), self.api.t("Add to playlist…")));
                if !album.artist.is_empty() {
                    entries.push(("artist".into(), self.api.t("Go to artist")));
                }
                let said: Value = serde_json::from_str(&self.api.blacklist_album_menu_json(album.id)).unwrap_or_default();
                let block = said.as_array().into_iter().flatten().find(|e| e["act"].as_str().is_some_and(|a| a.starts_with("blacklist:")));
                if let Some(text) = block.and_then(|e| e["text"].as_str()) {
                    entries.push(("block".into(), text.to_string()));
                }
            }
            Some(Item::Artist(_)) => {
                entries.push(("open".into(), self.api.t("Open")));
                entries.push(("play".into(), self.api.t("Play now")));
                entries.push(("swarm".into(), self.api.t("Song Swarm")));
                entries.push(("block".into(), self.api.t("Block")));
            }
            Some(Item::Playlist { id, name, .. }) => {
                entries.push(("open".into(), self.api.t("Open")));
                entries.push(("play".into(), self.api.t("Play now")));
                entries.push(("queue".into(), self.api.t("Add to queue")));
                if self.queue.is_none() && *id >= 0 && self.api.playlist(*id).is_some_and(|p| p.writable) {
                    entries.push(("rename".into(), self.api.t("Rename")));
                }
                if self.queue.is_none() && self.not_deleted_here(*id, name).is_none() {
                    entries.push(("delete".into(), self.api.t("Delete")));
                }
            }
            Some(Item::Smart { .. }) => {
                entries.push(("open".into(), self.api.t("Open")));
                entries.push(("play".into(), self.api.t("Play now")));
                entries.push(("queue".into(), self.api.t("Add to queue")));
                entries.push(("delete".into(), self.api.t("Delete")));
            }
            Some(Item::Weekly { .. }) => {
                entries.push(("open".into(), self.api.t("Open")));
                entries.push(("play".into(), self.api.t("Play now")));
                entries.push(("queue".into(), self.api.t("Add to queue")));
            }
            Some(Item::Source { row, playable, .. }) => {
                for e in self.api.found_menu(row) {
                    let (Some(act), Some(text)) = (e["act"].as_str(), e["text"].as_str()) else { continue };
                    let audio = matches!(act, "play" | "next" | "later" | "queue");
                    // What a service that delivers no audio cannot do is left out.
                    if (audio && !*playable) || !matches!(act, "play" | "next" | "later" | "queue" | "open" | "favorite" | "unfavorite") {
                        continue;
                    }
                    entries.push((act.to_string(), text.to_string()));
                }
            }
            _ => {}
        }
        // A Song Swarm from a record or a playlist; an artist has its own entry above, a service's row none.
        if matches!(item, Some(Item::Album(_) | Item::Found { .. } | Item::Playlist { .. })) {
            self.add_swarm_entries(&mut entries);
        } else if matches!(item, Some(Item::Artist(_))) && self.keeping_possible() {
            entries.push(("keep".into(), self.api.t("Keep as playlist")));
        }
        entries
    }

    /// "Song Swarm" below "Play now", and "Keep as playlist" while a swarm is open or plays.
    pub(super) fn add_swarm_entries(&mut self, entries: &mut Vec<(String, String)>) {
        if !entries.iter().any(|(act, _)| act == "swarm") {
            let at = entries.iter().position(|(act, _)| act == "play").map_or(0, |at| at + 1);
            entries.insert(at.min(entries.len()), ("swarm".into(), self.api.t("Song Swarm")));
        }
        if self.keeping_possible() {
            let at = entries.iter().position(|(act, _)| act == "swarm").map_or(entries.len(), |at| at + 1);
            entries.insert(at, ("keep".into(), self.api.t("Keep as playlist")));
        }
    }

    /// The key of each entry, as the facade has it now where the listener can change it.
    pub(super) fn menu_keys(&mut self, entries: &[(String, String)]) -> Vec<String> {
        let shown = |app: &mut App, action: &str, own: &str| {
            let key = app.api.shortcut_shown(action);
            if key.is_empty() { own.to_string() } else if key.chars().count() == 1 { key.to_lowercase() } else { key.replace(" + ", "+") }
        };
        entries
            .iter()
            .map(|(act, _)| match act.as_str() {
                "play" => shown(self, "list.play", "Enter"),
                "queue" => shown(self, "list.queue", ""),
                "swarm" => "R".into(),
                "keep" => "W".into(),
                "pick" => "P".into(),
                "block" => "B".into(),
                "delete" => "D".into(),
                "rename" => "e".into(),
                "pl:up" => "Alt+Up".into(),
                "pl:down" => "Alt+Down".into(),
                "pl:remove" => "d".into(),
                "pl:mark" => "x".into(),
                "pl:here" => "H".into(),
                "pl:copy" => "C".into(),
                "pl:paste" => "V".into(),
                "pl:undo" => "u".into(),
                "pl:redo" => "U".into(),
                _ => String::new(),
            })
            .collect()
    }

    /// Does what the entry says on the row, which the cursor is on.
    pub(super) fn row_menu_do(&mut self, item: &Item, act: &str) {
        match (item, act) {
            (_, "open") => self.open_row(true),
            (Item::Artist(artist), "play") => {
                let rows = self.chosen_rows();
                let went = self.start_all(&rows);
                self.notice = if went.songs == 0 {
                    went.and(crate::lang::tf("{} has nothing to play", "{} has nothing to play", 1, &[&artist.name]))
                } else {
                    went.and(crate::lang::tf("Playing {}", "Playing {}", 1, &[&artist.name]))
                };
            }
            (_, "swarm") => self.mix_highlighted_key(),
            (_, "keep") => self.mix_keep_key(),
            (_, "block") => self.block_key(false),
            (Item::Source { row, .. }, _) => self.found_menu_do(row, act),
            (_, "play") => {
                self.play_row_now(item);
            }
            (Item::Album(_) | Item::Found { .. }, "queue") => self.list("queue"),
            (Item::Album(_) | Item::Found { .. }, "next" | "later") => {
                let rows = self.chosen_rows();
                self.add_songs(&rows, if act == "next" { Place::Next } else { Place::Later });
            }
            (Item::Album(_) | Item::Found { .. }, "pick") => self.pick_playlist(),
            (Item::Album(album) | Item::Found { album, .. }, "artist") => {
                let artist = self.api.album(album.id).map_or_else(|| album.artist.clone(), |a| a.artist);
                self.go(route(Screen::Artist, 0, &artist));
            }
            (Item::Playlist { .. }, "queue") => self.queue_playlist_key(),
            (Item::Smart { id, name, .. } | Item::Weekly { id, name, .. }, "queue") => {
                if let Err(why) = self.queue_smart_of(*id, name.clone()) {
                    self.notice = why;
                }
            }
            (Item::Playlist { .. }, "rename") => self.start_playlist_rename(),
            (Item::Playlist { .. } | Item::Smart { .. }, "delete") => self.delete_key(),
            _ => {}
        }
    }

    /// The entries of a result of a service: its own calls, with the ban looked at first.
    fn found_menu_do(&mut self, row: &FoundRow, act: &str) {
        let collection = matches!(row, FoundRow::Remote(r) if r.collection);
        match act {
            "play" if !collection => {
                self.start_found(row.clone());
            }
            "play" => {
                if let FoundRow::Remote(r) = row {
                    self.notice = self.api.tf("Loading {}", "Loading {}", 1, &[&r.title]);
                }
                self.start_collection(row.clone());
            }
            "queue" | "next" | "later" if !collection && self.bans_any() && !self.is_remote() => {
                let ids = self.api.found_track_ids(row);
                let rows: Vec<TrackRow> = self.rows_of(&ids).into_iter().flatten().collect();
                if self.sift(&rows, None).2.left_out.is_empty() {
                    self.act_on_found(row.clone(), act);
                } else {
                    self.add_songs(&rows, match act { "queue" => Place::End, "next" => Place::Next, _ => Place::Later });
                }
            }
            _ => {
                self.act_on_found(row.clone(), act);
            }
        }
    }

    /// "Add to queue" of a playlist: its songs behind the queue, through the same gates as a song.
    pub(super) fn queue_playlist_key(&mut self) {
        if let Err(why) = self.queue_playlist() {
            self.notice = why;
        }
    }

    pub(crate) fn queue_playlist_again(&mut self) {
        self.queue_playlist_key();
    }

    fn queue_playlist(&mut self) -> Result<(), String> {
        let Some((_, name)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to play it"));
        };
        let rows = self.playlist_rows_now();
        let paths: Vec<String> = rows.iter().map(|row| row.path.clone()).collect();
        if self.hold(&paths, crate::reach::Again::QueuePlaylist) {
            return Ok(());
        }
        if paths.is_empty() {
            return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[&name]));
        }
        let went = self.add_songs(&rows, Place::End);
        self.notice = went.and(format!("Added to the queue: {}", went.songs));
        if self.queue.is_some() {
            self.read_queue();
        }
        Ok(())
    }
}
