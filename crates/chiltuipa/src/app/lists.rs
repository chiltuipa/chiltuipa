//! The list the cursor is in: moving, opening a row, queueing, marking a
//! favourite, and the menu of a track.
//!
//! Invariants: an open sheet takes list steps first (it scrolls), then an
//! open menu, then the page; a cursor never leaves `0..rows.len()`; opening
//! a row either goes to a page or plays, and playing a row hands the facade
//! the paths around it as the queue.

use super::start::Place;
use super::{route, App, Item, Menu, Rows};
use chilpa_api::navigation::Screen;
use chilpa_api::TrackRow;

impl App {
    /// To the first row of the next group (artists, albums, tracks, an
    /// edition's record), or the previous one.
    pub(super) fn group(&mut self, by: isize) {
        let page = self.page();
        let Rows::Mixed(items) = &page.rows else { return };
        let heads: Vec<usize> = items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Heading(_))).map(|(at, _)| at).collect();
        let target = if by > 0 {
            heads.iter().copied().find(|&h| h > page.cursor)
        } else {
            heads.iter().copied().rev().find(|&h| h + 1 < page.cursor)
        };
        if let Some(head) = target {
            page.move_to(head, 1);
        }
    }

    pub(crate) fn list(&mut self, step: &str) {
        let half = (self.room / 2).max(1);
        let full = self.room.saturating_sub(1).max(1);
        let room = self.room;
        if let Some(sheet) = &mut self.sheet {
            let scrolled = matches!(step, "down" | "up" | "halfDown" | "halfUp" | "pageDown" | "pageUp" | "first" | "last");
            let is_lyrics = self.lyricpage.as_ref().is_some_and(|l| l.is_title(&sheet.title));
            sheet.top = match step {
                "down" => sheet.top + 1,
                "up" => sheet.top.saturating_sub(1),
                "halfDown" => sheet.top + half,
                "halfUp" => sheet.top.saturating_sub(half),
                "pageDown" => sheet.top + room.saturating_sub(1).max(1),
                "pageUp" => sheet.top.saturating_sub(room.saturating_sub(1).max(1)),
                "first" => 0,
                "last" => sheet.lines.len(),
                _ => sheet.top,
            }
            .min(sheet.lines.len().saturating_sub(1));
            if scrolled && is_lyrics {
                self.lyrics_browsed();
            }
            return;
        }
        if self.menu.is_some() {
            return self.menu_step(step);
        }
        let page = self.page();
        let last = page.rows.len().saturating_sub(1);
        match step {
            "down" => page.move_to(page.cursor + 1, 1),
            "up" => page.move_to(page.cursor.saturating_sub(1), -1),
            "halfDown" => page.move_to((page.cursor + half).min(last), 1),
            "halfUp" => page.move_to(page.cursor.saturating_sub(half), -1),
            "pageDown" => page.move_to((page.cursor + full).min(last), 1),
            "pageUp" => page.move_to(page.cursor.saturating_sub(full), -1),
            "first" => page.move_to(0, 1),
            "last" => page.move_to(last, -1),
            "play" => self.open_row(false),
            // Right and `l`: what Enter did before; a playlist opens where Enter plays it.
            "open" => self.open_row(true),
            "queue" => {
                let rows = self.chosen_rows();
                if !rows.is_empty() {
                    let paths: Vec<String> = rows.iter().map(|row| row.path.clone()).collect();
                    if self.hold(&paths, crate::reach::Again::Queue) {
                        return;
                    }
                    let went = self.add_songs(&rows, Place::End);
                    self.notice = went.and(format!("Added to the queue: {}", went.songs));
                    if self.queue.is_some() {
                        self.read_queue();
                    }
                }
            }
            "favorite" => {
                let cursor = self.page().cursor;
                if let Some(Item::Track { row, .. } | Item::Pick { row, .. }) = self.item(cursor) {
                    let on = !self.favorite(row.id);
                    let kept = self.favorite_track(row.id, on);
                    self.marks = None;
                    if kept {
                        self.say_favorite(&row.title, on);
                    } else {
                        self.notice = self.api.t("The favorite could not be saved");
                    }
                }
            }
            "menu" => self.open_menu(),
            _ => {}
        }
        // The next key may come before the next tick, and it needs the song under the cursor.
        self.remote_queue_follow();
    }

    pub(super) fn step_result(&mut self, by: isize) {
        if self.tabs.current().screen != Screen::Search {
            return;
        }
        self.list(if by > 0 { "down" } else { "up" });
    }

    /// Enter: a record or an artist opens, a track plays with what is
    /// around it as the queue.
    /// `opens`: Right and `l`. A playlist (own, smart, of a server, a plugin or a service, the week's) plays on
    /// Enter, from its first song, and opens on Right.
    pub(super) fn open_row(&mut self, opens: bool) {
        let cursor = self.page().cursor;
        let Some(item) = self.item(cursor) else { return };
        if self.hold_row(&item) {
            return;
        }
        if !opens && self.play_playlist_row(&item) {
            return;
        }
        match item {
            Item::Heading(_) | Item::Waiting(_) => {}
            Item::Begin { key, .. } => self.begin_go(key),
            Item::More { group, .. } => self.open_group(group),
            Item::Pick { .. } => self.play_mix_from(cursor),
            Item::Silent(_) => self.open_silent(),
            Item::Album(album) | Item::Found { album, .. } => {
                let key = self.page().entry_key(album.id);
                self.go(route(Screen::Album, album.id, key));
            }
            Item::Edition { album_id, part, .. } => self.go(route(Screen::Album, album_id, &format!("ed:{album_id}:{part}"))),
            Item::Artist(artist) => self.go(route(Screen::Artist, 0, &artist.name)),
            Item::Playlist { id, .. } => self.go(route(Screen::Playlist, id, "")),
            Item::Smart { id, .. } => self.go(route(Screen::SmartPlaylist, id, "")),
            Item::Source { row: chilpa_api::FoundRow::Remote(r), source, .. } if r.entity == "artist" => {
                // Chilpa's page of a source's artist has no console page yet: the songs and records the
                // source has under that name, by a search in that source alone.
                self.notice = self.api.tf("Songs and records of {} at {}, found by a search", "Songs and records of {} at {}, found by a search", 1, &[&r.title, &source]);
                self.go(route(Screen::Search, 0, &format!("{} {}", r.source, r.title)));
            }
            Item::Weekly { id, .. } => self.go(route(Screen::SmartPlaylist, id, "")),
            Item::Source { row, playable, .. } => {
                if !playable {
                    self.notice = "That source does not deliver audio".into();
                    return;
                }
                // An album or a playlist opens its page; a song plays. Whatever else
                // the row leads to (an artist, a source's own page) has no place here yet.
                if let chilpa_api::Leads::Screen("album" | "playlist", id) = self.start_found(row) {
                    self.go(route(Screen::Album, id, ""));
                }
            }
            Item::Hit { at, playable, .. } => {
                if playable {
                    self.start_hit(at);
                }
            }
            Item::Track { key, .. } if !key.is_empty() => {
                self.queue_act(&key, "play", "");
            }
            Item::Track { .. } => {
                let in_search = self.tabs.current().screen == Screen::Search;
                let place = self.tabs.current();
                let skip = super::silent::skips_here(self.config.skip_silent, place.screen, &place.key);
                let (songs, start) = match &self.page().rows {
                    Rows::Tracks(ids) => {
                        let ids = ids.clone();
                        self.start_id(&ids, cursor);
                        return;
                    }
                    Rows::Mixed(items) => {
                        // In a search the songs of the record the row is
                        // under; on a record's page the whole edition.
                        let (from, to) = if in_search {
                            let from = items[..=cursor.min(items.len() - 1)].iter().rposition(|i| matches!(i, Item::Heading(_))).map_or(0, |h| h + 1);
                            let to = items[from..].iter().position(|i| matches!(i, Item::Heading(_))).map_or(items.len(), |h| from + h);
                            (from, to)
                        } else {
                            (0, items.len())
                        };
                        let rows = &items[from..to];
                        super::silent::queue(rows, cursor.saturating_sub(from), skip)
                    }
                    _ => return,
                };
                if let Some(start) = start {
                    self.start_song(&songs, start);
                }
            }
        }
    }

    /// The songs the row under the cursor stands for: itself, or those of its record or artist.
    pub(crate) fn chosen_rows(&mut self) -> Vec<TrackRow> {
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Track { row, .. } | Item::Pick { row, .. }) => vec![row],
            Some(Item::Album(album) | Item::Found { album, .. }) if self.is_compilation(album.id) => self.compilation_rows(album.id),
            Some(Item::Album(album) | Item::Found { album, .. }) => self.best_edition(album.id),
            Some(Item::Edition { album_id, part, .. }) => {
                let all = self.editions_of(album_id);
                all.into_iter().find(|(id, p, _)| *id == album_id && *p == part).map(|(_, _, rows)| rows).unwrap_or_default()
            }
            Some(Item::Artist(artist)) => {
                let ids: Vec<i64> = self.api.artist_albums(&artist.name).iter().map(|a| a.id).collect();
                ids.into_iter().flat_map(|id| self.best_edition(id)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Their files.
    pub(crate) fn chosen_paths(&mut self) -> Vec<String> {
        self.chosen_rows().into_iter().map(|row| row.path).collect()
    }

    /// The songs of the best edition of a record, which is what a record
    /// stands for when it is played or queued as a whole.
    fn best_edition(&mut self, album: i64) -> Vec<TrackRow> {
        self.editions_of(album).into_iter().next().map(|(_, _, rows)| rows).unwrap_or_default()
    }

    // --- the track's menu -------------------------------------------------

    fn open_menu(&mut self) {
        let cursor = self.page().cursor;
        let (row, key) = match self.item(cursor) {
            Some(Item::Track { row, key }) => (row, key),
            Some(Item::Pick { row, .. }) => (row, String::new()),
            other => return self.open_row_menu(other),
        };
        let entries = if key.is_empty() {
            chilpa_api::track_menu(chilpa_api::TrackMenuContext {
                count: 1,
                album: row.album_id != 0,
                artist: !row.artist.is_empty(),
                unavailable: !row.available,
                ..Default::default()
            })
        } else {
            self.row_menu(&key)
        };
        // Only what this window can do: the rest needs its own pages.
        let can = ["play", "queue", "next", "later", "album", "artist", "pick"];
        let entries: Vec<(String, String)> = entries.iter()
            .filter_map(|e| Some((e["act"].as_str()?.to_string(), e["text"].as_str()?.to_string())))
            .filter(|(act, _)| can.contains(&act.as_str()) || act.starts_with("listen:"))
            .collect();
        let mut entries = entries;
        let offers = self.playlist_editable_here();
        if offers.rows {
            entries.push(("pl:up".to_string(), self.api.t("Move up")));
            entries.push(("pl:down".to_string(), self.api.t("Move down")));
        }
        if offers.remove {
            entries.push(("pl:remove".to_string(), self.api.t("Remove from playlist")));
        }
        if self.on_open_playlist() {
            entries.push(("pl:mark".to_string(), self.api.t("Mark or unmark")));
            if offers.rows && self.marked_count() > 0 {
                entries.push(("pl:here".to_string(), self.api.t("Move the marked songs here")));
            }
            entries.push(("pl:copy".to_string(), self.api.t("Copy")));
            if offers.remove && !self.copied.is_empty() {
                entries.push(("pl:paste".to_string(), self.api.t("Paste")));
            }
        }
        if offers.undo {
            entries.push(("pl:undo".to_string(), self.api.t("Undo")));
        }
        if offers.redo {
            entries.push(("pl:redo".to_string(), self.api.t("Redo")));
        }
        entries.push(("info".to_string(), self.api.t("Information")));
        self.add_swarm_entries(&mut entries);
        if !entries.is_empty() {
            let keys = self.menu_keys(&entries);
            self.menu = Some(Menu { entries, keys, cursor: 0, key, row: Some(row), item: None, at: None });
        }
    }

    fn menu_step(&mut self, step: &str) {
        let Some(menu) = &mut self.menu else { return };
        let last = menu.entries.len() - 1;
        match step {
            "down" => menu.cursor = (menu.cursor + 1).min(last),
            "up" => menu.cursor = menu.cursor.saturating_sub(1),
            "first" => menu.cursor = 0,
            "pageUp" => menu.cursor = 0,
            "pageDown" => menu.cursor = last,
            "last" => menu.cursor = last,
            "play" => {
                let Some(menu) = self.menu.take() else { return };
                if let Some(item) = &menu.item {
                    let act = menu.entries[menu.cursor].0.clone();
                    return self.row_menu_do(item, &act);
                }
                let (act, label) = &menu.entries[menu.cursor];
                if let Some(code) = act.strip_prefix("language:") {
                    if let Some(why) = self.choose_language(code) {
                        self.notice = why;
                    } else {
                        self.notice = label.clone();
                    }
                    return;
                }
                let Some(row) = &menu.row else { return };
                let song = std::slice::from_ref(row);
                // What the facade names the row by: its key in a queue, else its file.
                let path = if menu.key.is_empty() { &row.path } else { &menu.key };
                match act.as_str() {
                    "play" if self.queue.is_some() => { self.queue_act(path, "play", ""); }
                    "play" => { self.start_song(song, 0); }
                    "queue" => { self.add_songs(song, Place::End); }
                    "next" => { self.add_songs(song, Place::Next); }
                    "later" => { self.add_songs(song, Place::Later); }
                    "info" => self.open_info(Some(path.clone())),
                    "swarm" => self.mix_highlighted_key(),
                    "keep" => self.mix_keep_key(),
                    "album" => self.go(route(Screen::Album, row.album_id, "")),
                    "artist" => self.go(route(Screen::Artist, 0, &row.artist)),
                    "pick" => self.pick_playlist(),
                    "pl:up" => self.playlist_step(true),
                    "pl:down" => self.playlist_step(false),
                    "pl:remove" => self.playlist_remove_row(),
                    "pl:mark" => self.mark_song(),
                    "pl:here" => self.move_marked_here(),
                    "pl:copy" => self.copy_songs(),
                    "pl:paste" => self.paste_songs(),
                    "pl:undo" => self.playlist_undo(),
                    "pl:redo" => self.playlist_redo(),
                    act => {
                        self.queue_act(path, act.trim_start_matches("listen:"), "");
                        self.read_queue();
                    }
                }
            }
            _ => {}
        }
    }
}
