//! Chilpa's smart playlists on the list of playlists, and the order of that list and of the songs in a
//! playlist.
//!
//! Chilpa keeps the rules, runs them and stores the playlists made from them; this file lists them next
//! to the playlists with the words "smart playlist", opens one with its rules in words, plays it, adds it
//! to the queue, keeps it as a playlist of its own (the songs as they are now) and deletes it after a
//! question. The rules are not edited here.
//!
//! Invariants: nothing here writes a rule; a smart playlist is run only when it is opened, played, queued
//! or kept, never to draw the list; a delete asks once and only `y` answers yes; the order of the list is
//! kept in Chilpa's preferences under one key of ours, the order of the songs of a playlist by Chilpa
//! itself (the desktop shows the same order); the order in use is always said on the page.

use super::playlists::{counted, strs};
use super::{App, Item, Rows};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::{Playlist, TrackRow};
use chilpa_chiltuipa_playlists::{plain, Confirm, Facts, ListOrder, SongOrder};
use serde_json::Value;

/// Where the order of the list of playlists is kept.
const LIST_ORDER: &str = "chiltuipa.playlists.order";

fn text(value: &Value, key: &str) -> String {
    plain(value[key].as_str().unwrap_or_default(), 240)
}

impl App {
    // --- the order of the list and of the songs --------------------------------------------------

    pub(super) fn list_order(&self) -> ListOrder {
        ListOrder::from_key(&self.api.preference(LIST_ORDER).unwrap_or_default())
    }

    fn list_order_words(&self, order: ListOrder) -> String {
        match order {
            ListOrder::Name => crate::lang::t("name"),
            ListOrder::Newest => crate::lang::t("last changed, newest first"),
            ListOrder::Songs => crate::lang::t("most songs first"),
            ListOrder::Plays => crate::lang::t("most played first"),
            ListOrder::Origin => crate::lang::t("where it comes from"),
        }
    }

    fn song_order_words(&self, order: SongOrder) -> String {
        match order {
            SongOrder::Own => crate::lang::t("the playlist's own order"),
            SongOrder::Added => crate::lang::t("newest added first"),
            SongOrder::Title => crate::lang::t("title"),
            SongOrder::Artist => crate::lang::t("artist"),
            SongOrder::Album => crate::lang::t("album"),
            SongOrder::Length => crate::lang::t("length"),
            SongOrder::Plays => crate::lang::t("most played first"),
        }
    }

    /// The line over the list that says what it is ordered by.
    fn order_line(&self, order: ListOrder) -> String {
        crate::lang::tf("Playlists by {}; O changes the order", "Playlists by {}; O changes the order", 1, &[&self.list_order_words(order)])
    }

    /// The order of the songs of a playlist as Chilpa kept it, and whether it runs its own way (Chilpa
    /// keeps "title-desc" for the other way round, the desktop's second press).
    pub(super) fn song_order(&self, id: i64) -> (SongOrder, bool) {
        if id <= 0 {
            return (SongOrder::Own, true);
        }
        let kept = self.api.playlist_track_order(id);
        (SongOrder::from_kept(&kept), !kept.ends_with("-desc"))
    }

    /// The words that go in the heading of a playlist when its songs are not in its own order.
    pub(super) fn song_order_heading(&self, order: SongOrder, ascending: bool) -> Option<String> {
        let by = crate::lang::tf("by {}", "by {}", 1, &[&self.song_order_words(order)]);
        (order != SongOrder::Own).then(|| if ascending { by } else { format!("{by}, {}", crate::lang::t("reversed")) })
    }

    pub(super) fn playlist_facts(&self, playlist: &Playlist, origin: &str) -> Facts {
        Facts { name: playlist.name.clone(), changed: playlist.updated_at, songs: playlist.track_count, plays: playlist.play_count, origin: origin.to_string() }
    }

    /// The key `O`: the next order of the list of playlists, or of the songs of the open playlist.
    pub(super) fn order_key(&mut self) {
        let at = self.tabs.current();
        if at.screen == Screen::PlaylistManager {
            let next = self.list_order().next();
            self.api.remember_preference(LIST_ORDER, next.key());
            self.refresh_playlists(None);
            self.notice = self.api.tf("Playlists by {}", "Playlists by {}", 1, &[&self.list_order_words(next)]);
        } else if at.id <= 0 {
            self.notice = self.api.t("This playlist keeps its own order");
        } else {
            let next = self.song_order(at.id).0.next();
            self.api.set_playlist_track_order(at.id, next.key());
            self.refresh_playlists(None);
            self.notice = self.api.tf("Songs by {}", "Songs by {}", 1, &[&self.song_order_words(next)]);
        }
    }

    /// Whether `O` has an order to change here.
    pub(super) fn order_here(&self) -> bool {
        self.queue.is_none() && matches!(self.tabs.current().screen, Screen::PlaylistManager | Screen::Playlist)
    }

    // --- the rows of the list ------------------------------------------------------------------------

    /// The playlists in the order chosen, then the smart ones, under a line that says the order.
    pub(super) fn playlist_list_rows(&mut self, mut lists: Vec<Playlist>, names: &std::collections::HashMap<String, String>) -> Vec<Item> {
        let order = self.list_order();
        let (find, total) = (self.playlist_find.clone(), lists.len());
        let narrowed = !find.is_empty();
        lists = super::find_playlist::narrow(lists, &find);
        lists.sort_by_key(|p| (p.name.to_lowercase(), p.id));
        let facts = |app: &App, p: &Playlist| app.playlist_facts(p, &Self::origin_of(p, names));
        lists.sort_by(|a, b| order.compare(&facts(self, a), &facts(self, b)));
        let mut items: Vec<Item> = Vec::new();
        for playlist in lists {
            let undated = order == ListOrder::Newest && playlist.updated_at <= 0;
            let mut row = self.playlist_row(playlist, names);
            if let (true, Item::Playlist { detail, .. }) = (undated, &mut row) {
                *detail = format!("{detail} · {}", crate::lang::t("no date"));
            }
            items.push(row);
        }
        let mut smart = self.smart_rows();
        let total = total + smart.len();
        if narrowed {
            smart.retain(|row| matches!(row, Item::Smart { name, .. } if chilpa_chiltuipa_rank::name_matches(&find, name)));
        }
        self.playlist_counts = (items.len() + smart.len(), total);
        if !items.is_empty() && !smart.is_empty() {
            items.push(Item::Heading(crate::lang::t("Smart playlists")));
        }
        items.extend(smart);
        if !items.is_empty() || narrowed || self.finding {
            items.insert(0, Item::Heading(self.order_line(order)));
        }
        if narrowed || self.finding {
            let (shown, all) = self.playlist_counts;
            let text = if self.finding { format!("{find}_") } else { find };
            let said = crate::lang::tf("{} of {} playlist for \"{}\"; Esc shows all", "{} of {} playlists for \"{}\"; Esc shows all", all as i64, &[&shown.to_string(), &all.to_string(), &text]);
            items.insert(0, Item::Heading(said));
        }
        items
    }

    /// Chilpa's smart playlists as rows of the list: no rule is run for them.
    pub(super) fn smart_rows(&mut self) -> Vec<Item> {
        let lists: Vec<Value> = serde_json::from_str(&self.api.smart_lists_json()).unwrap_or_default();
        let word = crate::lang::t("smart playlist");
        lists.iter().filter_map(|list| {
            let id = list["id"].as_i64().filter(|id| *id > 0)?;
            let broken = !text(list, "error").is_empty();
            let detail = if broken { format!("{word} · {}", crate::lang::t("its rules cannot be read")) } else { word.clone() };
            Some(Item::Smart { id, name: text(list, "name"), detail })
        }).collect()
    }

    // --- one smart playlist ------------------------------------------------------------------------------

    /// The page of a smart playlist: what it is, its rules in words, then its songs in the order of its rules.
    pub(super) fn smart_page(&mut self, visit: u64, id: i64) {
        self.ask(visit, move |reader| {
            let (page, rows) = reader.smart_list_page(id);
            let page: Value = serde_json::from_str(&page).unwrap_or_default();
            if page["id"].as_i64().unwrap_or(0) == 0 {
                return Rows::Failed(crate::lang::t("That smart playlist is gone"));
            }
            let count = crate::lang::tf("{} track", "{} tracks", rows.len() as i64, &[&rows.len().to_string()]);
            let mut items = vec![Item::Heading(format!("{} · {} · {}", text(&page, "name"), crate::lang::t("smart playlist"), count))];
            let mode = text(&page, "mode");
            if !mode.is_empty() {
                items.push(Item::Heading(format!("  {mode}")));
            }
            let lines = |key: &str| page[key].as_array().map(|all| all.iter().filter_map(Value::as_str).map(|line| plain(line, 240)).collect::<Vec<_>>()).unwrap_or_default();
            items.extend(lines("rules").into_iter().map(|rule| Item::Heading(format!("    {rule}"))));
            items.extend(lines("bounds").into_iter().map(|bound| Item::Heading(format!("  {bound}"))));
            for key in ["error", "empty"] {
                let said = text(&page, key);
                if !said.is_empty() {
                    items.push(Item::Heading(said));
                }
            }
            items.extend(rows.into_iter().map(|row| Item::Track { row, key: String::new() }));
            Rows::Mixed(items)
        });
    }

    /// The smart playlist that is open or under the cursor.
    pub(super) fn selected_smart(&mut self) -> Option<(i64, String)> {
        if self.queue.is_some() {
            return None;
        }
        let at = self.tabs.current();
        if at.screen == Screen::SmartPlaylist {
            let name = text(&serde_json::from_str(&self.api.smart_list_json(at.id)).unwrap_or_default(), "name");
            return (!name.is_empty()).then_some((at.id, name));
        }
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Smart { id, name, .. }) => Some((id, name)),
            _ => None,
        }
    }

    /// Whether the keys of a smart playlist have one to act on here.
    pub(super) fn smart_here(&mut self) -> bool {
        self.selected_smart().is_some()
    }

    /// Its songs now, those that can play.
    fn smart_songs(&mut self, id: i64) -> Vec<TrackRow> {
        let Some(reader) = self.api.reader() else { return Vec::new() };
        reader.smart_list_page(id).1.into_iter().filter(|row| row.available).collect()
    }

    fn no_smart(&self) -> String {
        self.api.t("Open a smart playlist, or put the cursor on one, to do that")
    }

    /// Plays it from its first song; Chilpa counts the play.
    pub(super) fn play_smart(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_smart() else { return Err(self.no_smart()) };
        self.play_smart_of(id, &name)
    }

    /// Plays the smart playlist `id` from its first song, in the order shown.
    pub fn play_smart_of(&mut self, id: i64, name: &str) -> Result<(), String> {
        let paths: Vec<String> = self.smart_songs(id).into_iter().map(|row| row.path).collect();
        if paths.is_empty() {
            return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[name]));
        }
        let rows = self.smart_songs(id);
        self.ban_note(rows.iter().map(|row| (row.path.clone(), (row.artist.clone(), row.title.clone()))));
        let paths = self.sieve_paths(paths);
        if paths.is_empty() {
            return Ok(());
        }
        if self.is_remote() {
            self.start_paths(&paths);
        } else {
            self.start_other(|app| app.api.use_smart_list(id, "play", &paths));
        }
        self.notice = self.api.tf("Playing {}", "Playing {}", 1, &[name]);
        Ok(())
    }

    /// Puts it at the end of the queue.
    pub(super) fn queue_smart(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_smart() else { return Err(self.no_smart()) };
        self.queue_smart_of(id, name)
    }

    /// Puts the smart playlist `id` (or a list of the week) at the end of the queue.
    pub(super) fn queue_smart_of(&mut self, id: i64, name: String) -> Result<(), String> {
        let paths: Vec<String> = self.smart_songs(id).into_iter().map(|row| row.path).collect();
        if paths.is_empty() {
            return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[&name]));
        }
        let rows = self.smart_songs(id);
        self.ban_note(rows.iter().map(|row| (row.path.clone(), (row.artist.clone(), row.title.clone()))));
        let paths = self.sieve_paths(paths);
        if paths.is_empty() {
            return Ok(());
        }
        self.api.use_smart_list(id, "queue", &paths);
        self.notice = self.api.tf("Added {} track to the queue from {}", "Added {} tracks to the queue from {}", paths.len() as i64, &strs(&counted(paths.len(), &[&name])));
        Ok(())
    }

    /// Keeps its songs, as they are now, as a playlist of its own.
    pub(super) fn freeze_smart(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_smart() else { return Err(self.no_smart()) };
        let ids: Vec<i64> = self.smart_songs(id).into_iter().map(|row| row.id).filter(|id| *id > 0).collect();
        if ids.is_empty() {
            return Err(self.api.tf("{} has nothing to keep", "{} has nothing to keep", 1, &[&name]));
        }
        let said: Value = serde_json::from_str(&self.api.freeze_smart_list(&name, "", &ids)).unwrap_or_default();
        if said["id"].as_i64().unwrap_or(0) == 0 {
            let why = text(&said, "error");
            return Err(if why.is_empty() { self.api.t("The playlist was not made") } else { why });
        }
        self.notice = self.api.tf("Kept {} as a playlist of {} track", "Kept {} as a playlist of {} tracks", ids.len() as i64, &strs(&[name, ids.len().to_string()]));
        self.refresh_playlists(None);
        Ok(())
    }

    /// Asks once before a smart playlist is deleted.
    pub(super) fn ask_delete_smart(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_smart() else { return Err(self.no_smart()) };
        self.leave_page();
        self.confirm = Some(Confirm::smart(id, &name));
        Ok(())
    }

    /// The answer yes to that question: deletes it and says whether it is gone.
    pub(super) fn delete_smart(&mut self, id: i64, name: &str) {
        let said: Value = serde_json::from_str(&self.api.delete_smart_list(id)).unwrap_or_default();
        let gone = text(&said, "error").is_empty();
        if gone {
            self.tabs.forget(&Route { screen: Screen::SmartPlaylist, id, key: String::new() });
        }
        self.mix_note_places();
        self.pages.clear();
        self.load();
        self.notice = if gone {
            self.api.tf("Deleted the smart playlist {}", "Deleted the smart playlist {}", 1, &[name])
        } else {
            self.api.tf("{} was not deleted: {}", "{} was not deleted: {}", 1, &[name, &text(&said, "error")])
        };
    }

    pub(super) fn smart_key(&mut self, what: fn(&mut App) -> Result<(), String>) {
        if let Err(why) = what(self) {
            self.notice = why;
        }
    }
}
