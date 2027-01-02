//! Playlists: the list of them, one open, playing it, adding the selected
//! track or record, making one and deleting one.
//!
//! The decisions (names, command words, the picker, the question before a
//! delete) are in `chilpa-chiltuipa-playlists`; this file reads and writes the
//! playlists through `chilpa-api` (Chilpa's own storage, no format of ours)
//! and keeps the window's state for them.
//!
//! Invariants: nothing is written to a music file; only playlists the facade
//! says are writable are changed, and a refusal is said in words; a delete
//! asks once and only `y` answers yes; the list of playlists shows the
//! library's own playlists and, from `server_playlists.rs`, those of servers
//! and plugins; while the picker or the question is open every key but the ones that quit goes to it; a yes counts
//! only after the question was drawn (`may_answer`).

use super::{App, Item, Rows};
use chilpa_api::navigation::{Route, Screen};
use chilpa_chiltuipa_playlists::{parse, Choice, Command, CommandError, Confirm, NameError, PickError, Picker, Why};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

impl App {
    /// The playlist words of the command line. `None` when the line is not about playlists.
    pub(super) fn playlist_command(&mut self, typed: &str) -> Option<Result<(), String>> {
        let command = match parse(typed) {
            Ok(Some(command)) => command,
            Ok(None) => return None,
            Err(why) => return Some(Err(self.command_wrong(&why))),
        };
        Some(match command {
            Command::List => {
                self.open_playlists("");
                Ok(())
            }
            Command::Find(words) => {
                self.open_playlists(&words);
                Ok(())
            }
            Command::New(name) => self.make_playlist(&name).map(|_| ()),
            Command::Rename(name) => self.rename_playlist_to(&name),
            Command::NewSmart { name, rules } => self.make_smart_playlist(&name, &rules).map(|_| ()),
            Command::Add(text) => self.pick_playlist_with(&text),
            Command::Play if self.smart_here() => self.play_smart(),
            Command::Play => self.play_playlist(),
            Command::Queue => self.queue_smart(),
            Command::Freeze => self.freeze_smart(),
            Command::Delete if self.smart_here() => self.ask_delete_smart(),
            Command::Delete => self.ask_delete(),
            Command::Doubles => self.tidy(App::mark_doubles),
            Command::Gone => self.tidy(App::list_gone),
            Command::Sort => self.tidy(App::keep_shown_order),
            Command::Merge(name) => self.tidy(|app| app.merge_playlist(&name)),
            Command::Split(name) => self.tidy(|app| app.split_playlist(&name)),
            Command::Import { file, again } => self.import_playlist(&file, again),
            Command::Export { file, anyway } => self.export_playlist(&file, anyway),
        })
    }

    /// `:enter play`, `:enter open`, `:enter`: what Enter does on a playlist or a record.
    pub(super) fn enter_command(&mut self, rest: &str) -> Result<(), String> {
        match rest {
            "play" | "open" => {
                self.config.enter_plays = rest == "play";
                self.config.save()?;
            }
            "" => {}
            _ => return Err(self.api.t("Use :enter play or :enter open")),
        }
        self.notice = if self.config.enter_plays {
            self.api.t("Enter plays a playlist or a record from its first song; Right opens it")
        } else {
            self.api.t("Enter opens a playlist or a record; Right opens it too")
        };
        Ok(())
    }

    /// Enter on a playlist row: plays it from its first song. False when the row is not a playlist.
    pub(super) fn play_playlist_row(&mut self, item: &Item) -> bool {
        // On the shelves of the home page Right moves along the shelf, so Enter is the only way in there: it opens.
        if !self.config.enter_plays || self.shelf.tile.is_some() {
            return false;
        }
        self.play_row_now(item)
    }

    /// The key `y`: plays the playlist, album or artist under the cursor from its beginning,
    /// regardless of `:enter` or whether the home page is shown as shelves.
    pub(super) fn play_key(&mut self) {
        let cursor = self.page().cursor;
        let Some(item) = self.item(cursor) else { return };
        if self.hold_row(&item) {
            return;
        }
        self.play_row_now(&item);
    }

    /// Plays the playlist, record, artist or result of a service the cursor is on, from its first song (`y`, Enter with `:enter play`, and the row's menu).
    pub(super) fn play_row_now(&mut self, item: &Item) -> bool {
        let said = match item {
            Item::Playlist { .. } => self.play_playlist(),
            Item::Smart { id, name, .. } | Item::Weekly { id, name, .. } => self.play_smart_of(*id, name),
            Item::Source { row: chilpa_api::FoundRow::Remote(r), playable, .. } if r.collection && r.entity == "playlist" => {
                if !*playable {
                    self.notice = self.api.t("That source does not deliver audio");
                    return true;
                }
                // The service sends its songs when asked: the line says so, and the songs start when they are in.
                self.notice = self.api.tf("Loading {}", "Loading {}", 1, &[&r.title]);
                self.start_collection(chilpa_api::FoundRow::Remote(r.clone()));
                Ok(())
            }
            Item::Album(album) | Item::Found { album, .. } => {
                let rows = self.chosen_rows();
                let went = self.start_all(&rows);
                if went.songs == 0 {
                    self.notice = went.and(crate::lang::tf("{} has nothing to play", "{} has nothing to play", 1, &[&album.title]));
                } else {
                    self.notice = went.and(crate::lang::tf("Playing {}", "Playing {}", 1, &[&album.title]));
                }
                return true;
            }
            Item::Artist(artist) => {
                let rows = self.chosen_rows();
                let went = self.start_all(&rows);
                if went.songs == 0 {
                    self.notice = went.and(crate::lang::tf("{} has nothing to play", "{} has nothing to play", 1, &[&artist.name]));
                } else {
                    self.notice = went.and(crate::lang::tf("Playing {}", "Playing {}", 1, &[&artist.name]));
                }
                return true;
            }
            _ => return false,
        };
        if let Err(why) = said {
            self.notice = why;
        }
        true
    }

    /// Whether Enter plays here (the setting is on) and the cursor is on a playlist or a record: Right opens it.
    pub fn on_playlist_row(&mut self) -> bool {
        if !self.config.enter_plays || self.shelf.tile.is_some() {
            return false;
        }
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Playlist { .. } | Item::Smart { .. } | Item::Weekly { .. } | Item::Album(_) | Item::Found { .. }) => true,
            Some(Item::Source { row: chilpa_api::FoundRow::Remote(r), .. }) => r.collection && r.entity == "playlist",
            _ => false,
        }
    }

    // --- what went wrong, each text in its own call so that Chilpa's extractor finds it ---

    fn name_wrong(&self, why: &NameError) -> String {
        match why {
            NameError::Empty => self.api.t("A playlist needs a name"),
            NameError::TooLong => self.api.t("That playlist name is too long"),
            NameError::Control => self.api.t("A playlist name cannot hold control characters"),
        }
    }

    fn command_wrong(&self, why: &CommandError) -> String {
        match why {
            CommandError::Name(why) => self.name_wrong(why),
            CommandError::Unknown => self.api.t("playlist: new NAME, rename NAME, add, play, queue, freeze, delete, doubles, gone, sort, merge NAME, split NAME, import FILE, export FILE, or playlists to list them"),
            CommandError::NoArgument => self.api.t("That playlist word takes no argument"),
            CommandError::NoRules => self.api.t("Write rules for the smart playlist"),
            CommandError::NoFile => self.api.t("Name a playlist file, for example :playlist import ~/mix.m3u8"),
        }
    }

    fn pick_wrong(&self, why: &PickError) -> String {
        match why {
            PickError::NoRow => self.api.t("No playlist matches; type a name to make one"),
            PickError::NotAccepted(_, Why::ReadOnly) => self.api.t("That playlist is read only"),
            PickError::NotAccepted(_, Why::NotNow) => self.api.t("That playlist's server cannot take changes now"),
            PickError::NotAccepted(_, Why::NotHere) => self.api.t("That playlist is not changed from here yet"),
            PickError::NotAccepted(_, Why::OtherSource) => self.api.t("That playlist takes only tracks of its own source"),
            PickError::Name(why) => self.name_wrong(why),
        }
    }

    /// The playlist the cursor is on, or the one that is open: its id and name.
    pub(super) fn selected_playlist(&mut self) -> Option<(i64, String)> {
        let at = self.tabs.current();
        if self.queue.is_none() && at.screen == Screen::Playlist {
            return self.api.playlist(at.id).map(|p| (p.id, Self::shown_name(&p)));
        }
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Playlist { id, name, .. }) if self.queue.is_none() => Some((id, name)),
            _ => None,
        }
    }

    // --- play, make, delete -------------------------------------------------

    /// Makes an empty playlist. Returns its id.
    fn make_playlist(&mut self, name: &str) -> Result<i64, String> {
        let Some(id) = self.api.create_playlist(name) else {
            return Err(self.api.t("The playlist was not made"));
        };
        self.notice = self.api.tf("Made the playlist {}", "Made the playlist {}", 1, &[name]);
        self.refresh_playlists(Some(id));
        Ok(id)
    }

    /// Makes a smart playlist from Chilpa's library filter query syntax. Returns `(id, matched_count)`.
    fn make_smart_playlist(&mut self, name: &str, rules: &str) -> Result<(i64, usize), String> {
        let (id, count) = create_smart_playlist(&mut self.api, name, rules)?;
        self.notice = self.api.tf(
            "Made the smart playlist \"{}\" with {} song.",
            "Made the smart playlist \"{}\" with {} songs.",
            count as i64,
            &[name, &count.to_string()],
        );
        self.refresh_playlists(None);
        Ok((id, count))
    }

    /// Reads the open page again when it is the list of playlists or one of them, and puts the
    /// cursor on `focus` when it is on the list.
    pub(super) fn refresh_playlists(&mut self, focus: Option<i64>) {
        let at = self.tabs.current();
        if !matches!(at.screen, Screen::PlaylistManager | Screen::Playlist | Screen::SmartPlaylist) {
            return;
        }
        self.reload();
        if let Some(id) = focus {
            let page = self.page();
            if let Rows::Mixed(items) = &page.rows {
                if let Some(at) = items.iter().position(|i| matches!(i, Item::Playlist { id: found, .. } if *found == id)) {
                    page.move_to(at, 1);
                }
            }
        }
    }

    /// Asks once before deleting the playlist that is open or under the cursor.
    fn ask_delete(&mut self) -> Result<(), String> {
        let Some((id, name)) = self.selected_playlist() else {
            return Err(self.api.t("Open a playlist, or put the cursor on one, to delete it"));
        };
        if let Some(why) = self.not_deleted_here(id, &name) {
            return Err(why);
        }
        self.leave_page();
        self.confirm = Some(Confirm::new(id, &name));
        Ok(())
    }

    /// Whether the chooser of a playlist or the question before a delete is open: its own keys answer it, not the mouse.
    pub fn playlist_asks(&self) -> bool {
        self.picker.is_some() || self.confirm.is_some()
    }

    /// The key `D` on a playlist.
    pub(super) fn delete_key(&mut self) {
        if let Err(why) = if self.smart_here() { self.ask_delete_smart() } else { self.ask_delete() } {
            self.notice = why;
        }
    }

    /// The key `c` on the list of playlists: the command line with the word that makes one.
    pub(super) fn new_playlist_key(&mut self) {
        if self.queue.is_none() && self.tabs.current().screen == Screen::PlaylistManager {
            self.open_command("playlist new ");
        }
    }

    pub(super) fn confirm_key(&mut self, event: KeyEvent) {
        let Some(ask) = self.confirm.clone() else { return };
        if !self.may_answer(&event) {
            return;
        }
        let answer = match event.code {
            KeyCode::Esc => chilpa_chiltuipa_playlists::confirm::Answer::No,
            KeyCode::Char(c) if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => ask.answer(c),
            _ => chilpa_chiltuipa_playlists::confirm::Answer::Open,
        };
        match answer {
            chilpa_chiltuipa_playlists::confirm::Answer::Open => {}
            chilpa_chiltuipa_playlists::confirm::Answer::No => {
                self.confirm = None;
                self.notice = self.api.tf("Kept {}", "Kept {}", 1, &[&ask.name]);
            }
            chilpa_chiltuipa_playlists::confirm::Answer::Yes => {
                self.confirm = None;
                if ask.smart {
                    self.delete_smart(ask.id, &ask.name);
                    return;
                }
                // Asked a while ago: check again before the call, which cannot be taken back.
                if let Some(why) = self.not_deleted_here(ask.id, &ask.name) {
                    self.notice = why;
                    return;
                }
                self.api.delete_playlist(ask.id);
                // The call returns nothing: say "Deleted" only when the playlist is gone.
                let gone = self.api.playlist(ask.id).is_none();
                if gone {
                    // A tab that was on it goes back to where it came from.
                    self.tabs.forget(&Route { screen: Screen::Playlist, id: ask.id, key: String::new() });
                }
                self.mix_note_places();
                self.pages.clear();
                self.searched.clear();
                self.load();
                self.notice = if gone {
                    self.api.tf("Deleted the playlist {}", "Deleted the playlist {}", 1, &[&ask.name])
                } else {
                    self.api.tf("{} was not deleted; it is still there", "{} was not deleted; it is still there", 1, &[&ask.name])
                };
            }
        }
    }

    // --- adding -------------------------------------------------------------

    /// The library ids of what is under the cursor: a track, or the best edition of a record.
    pub(super) fn chosen_ids(&mut self) -> Vec<i64> {
        let cursor = self.page().cursor;
        match self.item(cursor) {
            Some(Item::Track { row, .. } | Item::Pick { row, .. }) => vec![row.id],
            Some(Item::Album(album) | Item::Found { album, .. }) => self.editions_of(album.id).into_iter().next().map(|(_, _, rows)| rows.into_iter().map(|r| r.id).collect()).unwrap_or_default(),
            Some(Item::Edition { album_id, part, .. }) => {
                let all = self.editions_of(album_id);
                all.into_iter().find(|(id, p, _)| *id == album_id && *p == part).map(|(_, _, rows)| rows.into_iter().map(|r| r.id).collect()).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    /// The key `P`, and "Add to playlist" in the menu of a track.
    pub(super) fn pick_playlist(&mut self) {
        if let Err(why) = self.pick_playlist_with("") {
            self.notice = why;
        }
    }

    fn pick_playlist_with(&mut self, text: &str) -> Result<(), String> {
        let (marked, left_out) = self.marked_songs();
        let ids = if marked.is_empty() { self.chosen_ids() } else { marked.into_iter().map(|row| row.id).collect() };
        if ids.contains(&0) || left_out > 0 {
            // A file opened from outside (`:open`) has no row in the library to put into a list.
            return Err(self.api.t("Only tracks in the library can be added to a playlist"));
        }
        if ids.is_empty() {
            return Err(self.api.t("Put the cursor on a track or a record to add it to a playlist"));
        }
        self.pick_playlist_for(ids, text);
        Ok(())
    }

    /// The choice of a playlist for these songs, in this order, with a name already typed.
    pub(super) fn pick_playlist_for(&mut self, ids: Vec<i64>, name: &str) {
        let targets = self.picker_targets(&ids);
        self.leave_page();
        self.menu = None;
        self.picker = Some((Picker::new(targets, name), ids));
    }

    /// Keeps an open list of playlists following changes made by another program (#147).
    /// Checked at most once a second so idle ticks stay quiet.
    pub(super) fn playlists_tick(&mut self) -> bool {
        if self.queue.is_some() || self.tabs.current().screen != Screen::PlaylistManager {
            return false;
        }
        const REFRESH: std::time::Duration = std::time::Duration::from_secs(1);
        if self.playlists_checked.is_some_and(|at| at.elapsed() < REFRESH) {
            return false;
        }
        self.playlists_checked = Some(std::time::Instant::now());
        let visit = self.tabs.visit();
        if !self.pages.contains_key(&visit) {
            return false;
        }
        let items = self.playlist_list_items();
        let unchanged = matches!(self.pages.get(&visit).map(|p| &p.rows), Some(Rows::Mixed(current)) if playlist_items_equal(current, &items));
        if unchanged {
            return false;
        }
        if let Some(page) = self.pages.get_mut(&visit) {
            page.keep_row = page.keep_row.saturating_add(1);
        }
        self.fill(visit, Rows::Mixed(items));
        true
    }

    pub(super) fn picker_key(&mut self, event: KeyEvent) {
        let step = self.room.saturating_sub(1).max(1);
        let Some((picker, _)) = &mut self.picker else { return };
        match event.code {
            // A held Enter, which may be the one that opened the choice, chooses nothing.
            KeyCode::Enter if event.kind != KeyEventKind::Press => {}
            KeyCode::Esc => self.picker = None,
            KeyCode::Up => picker.up(),
            KeyCode::Down => picker.down(),
            KeyCode::PageUp => picker.page_up(step),
            KeyCode::PageDown => picker.page_down(step),
            KeyCode::Home => picker.first(),
            KeyCode::End => picker.last(),
            KeyCode::Backspace => picker.pop(),
            KeyCode::Enter => self.pick_chosen(),
            KeyCode::Char(c) if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => picker.push(c),
            _ => {}
        }
    }

    pub fn picker_paste(&mut self, text: &str) {
        if let Some((picker, _)) = &mut self.picker {
            text.chars().for_each(|c| picker.push(c));
        }
    }

    fn pick_chosen(&mut self) {
        let Some((picker, ids)) = &self.picker else { return };
        let ids = ids.clone();
        match picker.choice() {
            Err(why) => self.notice = self.pick_wrong(&why),
            Ok(choice) => {
                self.picker = None;
                let target = match choice {
                    Choice::Existing(id) => Some(id),
                    Choice::New(name) => match self.make_playlist(&name) {
                        Ok(id) => Some(id),
                        Err(why) => {
                            self.notice = why;
                            None
                        }
                    },
                };
                if let Some(id) = target {
                    self.add_to(id, &ids);
                }
            }
        }
    }

    /// For tests: runs the add-to-playlist path for `ids` on `playlist`.
    #[doc(hidden)]
    pub fn add_ids_to_playlist(&mut self, playlist: i64, ids: &[i64]) {
        self.add_to(playlist, ids);
    }

    pub(super) fn add_to(&mut self, id: i64, ids: &[i64]) {
        if ids.is_empty() {
            return;
        }
        let name = self.api.playlist(id).map(|p| Self::shown_name(&p)).unwrap_or_default();
        let owner = self.owner_of_playlist(id);
        if self.is_remote() && owner.is_some() {
            if let Some((origin_name, origin)) = owner {
                let mut held: std::collections::HashSet<i64> = self
                    .api
                    .playlist_rows(id)
                    .into_iter()
                    .filter(|row| row.id > 0)
                    .map(|row| row.id)
                    .collect();
                let new_ids: Vec<i64> = ids.iter().copied().filter(|track_id| held.insert(*track_id)).collect();
                if new_ids.is_empty() {
                    self.notice = self.api.tf("{} track is already in {}", "{} tracks are already in {}", ids.len() as i64, &strs(&counted(ids.len(), &[&name])));
                    self.refresh_playlists(None);
                    return;
                }
                if new_ids.len() > chilpa_chiltuipa_remote::state::MAX_ENQUEUE {
                    self.notice = self.api.tf("{} cannot take these tracks", "{} cannot take these tracks", 1, &[&name]);
                    return;
                }
                let added = new_ids.len();
                let cmd = chilpa_chiltuipa_remote::Cmd::AddToPlaylist { playlist: id, tracks: new_ids };
                let super::Playback::Remote(r) = &mut self.playback else { return };
                match r.player.send(cmd) {
                    Ok(()) => {
                        // Until the player answers, the window is busy: it ticks fast and shows the answer (or the refusal of an older player) at once.
                        r.marks_pending = true;
                        self.notice = self.api.tf(
                            "Sent {} track to {} on {}; it shows once the server has taken it",
                            "Sent {} tracks to {} on {}; they show once the server has taken them",
                            added as i64,
                            &strs(&counted(added, &[&origin_name, &origin])),
                        );
                    }
                    Err(why) => {
                        self.notice = why.text();
                        if why == crate::player::client::Refused::Lost {
                            self.restart_player();
                        }
                    }
                }
            }
            return;
        }
        let result = self.api.add_track_ids_to_playlist(id, ids);
        self.notice = if result.rejected {
            self.api.tf("{} cannot take these tracks", "{} cannot take these tracks", 1, &[&name])
        } else if result.added == 0 && result.exact == 0 {
            self.api.tf("Nothing was added to {}: it has tracks like these", "Nothing was added to {}: it has tracks like these", 1, &[&name])
        } else if result.added == 0 {
            self.api.tf("{} track is already in {}", "{} tracks are already in {}", ids.len() as i64, &strs(&counted(ids.len(), &[&name])))
        } else if let Some((name, origin)) = owner {
            // The server answers later: nothing is there yet, so nothing is claimed.
            self.api.tf("Sent {} track to {} on {}; it shows once the server has taken it", "Sent {} tracks to {} on {}; they show once the server has taken them", result.added as i64, &strs(&counted(result.added, &[&name, &origin])))
        } else {
            let said = crate::lang::tf("Added {} track to {}", "Added {} tracks to {}", result.added as i64, &strs(&counted(result.added, &[&name])));
            match ids.len() - result.added.min(ids.len()) {
                0 => said,
                left => format!("{said}; {}", crate::lang::tf("{} was already there", "{} were already there", left as i64, &strs(&counted(left, &[])))),
            }
        };
        self.refresh_playlists(None);
    }
}

/// The holes of a counted message: the count first, then the rest, as the strings `tf` wants.
pub(super) fn counted(n: usize, rest: &[&str]) -> Vec<String> {
    let mut all = vec![n.to_string()];
    all.extend(rest.iter().map(|r| (*r).to_string()));
    all
}

pub(super) fn strs(all: &[String]) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

/// Validates `name` and `rules` through Chilpa's library filter and saves a new smart playlist.
/// Returns `(id, matched_count)`.
pub fn create_smart_playlist(api: &mut chilpa_api::Chilpa, name: &str, rules: &str) -> Result<(i64, usize), String> {
    let name = chilpa_chiltuipa_playlists::clean(name).map_err(|why| api.t(&why.to_string()))?;
    if rules.trim().is_empty() {
        return Err(api.t("Write rules for the smart playlist"));
    }
    let Some(reader) = api.reader() else {
        return Err(api.t("The library cannot be read"));
    };
    let definition = if rules.trim_start().starts_with('{') {
        rules.to_string()
    } else {
        let parsed: serde_json::Value = serde_json::from_str(&reader.smart_list_from_query(rules)).unwrap_or_default();
        if let Some(error) = parsed["error"].as_str().filter(|e| !e.is_empty()) {
            return Err(error.to_string());
        }
        parsed["definition"].to_string()
    };
    let preview: serde_json::Value = serde_json::from_str(&reader.smart_list_preview(&definition)).unwrap_or_default();
    if let Some(error) = preview["error"].as_str().filter(|e| !e.is_empty()) {
        return Err(error.to_string());
    }
    let count = preview["matched"].as_u64().unwrap_or(0) as usize;
    drop(reader);
    let saved: serde_json::Value = serde_json::from_str(&api.save_smart_list(0, &name, "", &definition)).unwrap_or_default();
    if let Some(error) = saved["error"].as_str().filter(|e| !e.is_empty()) {
        return Err(error.to_string());
    }
    let id = saved["id"].as_i64().filter(|id| *id > 0).ok_or_else(|| api.t("The playlist was not made"))?;
    Ok((id, count))
}

fn playlist_items_equal(a: &[Item], b: &[Item]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (Item::Heading(x), Item::Heading(y)) => x == y,
            (
                Item::Playlist { id: xi, name: xn, detail: xd, from: xf },
                Item::Playlist { id: yi, name: yn, detail: yd, from: yf },
            ) => xi == yi && xn == yn && xd == yd && xf == yf,
            (
                Item::Smart { id: xi, name: xn, detail: xd },
                Item::Smart { id: yi, name: yn, detail: yd },
            ) => xi == yi && xn == yn && xd == yd,
            (
                Item::Weekly { id: xi, name: xn, detail: xd, cover: xc },
                Item::Weekly { id: yi, name: yn, detail: yd, cover: yc },
            ) => xi == yi && xn == yn && xd == yd && xc == yc,
            _ => false,
        })
}
