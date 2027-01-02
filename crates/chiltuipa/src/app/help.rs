//! What the window says about its keys: the line of hints at the bottom, the
//! keys sheet, and the table of keys the facade gives.
//!
//! Invariants: the way to leave is named on every hint line; the sheet shows
//! the keys as the facade has them now, the listener's own included, and
//! never the mini player's.

use super::{App, Sheet};
use crate::keys;
use chilpa_api::navigation::Screen;
use serde_json::Value;

/// Actions of the facade's table that this program does not have, and so does not list.
pub const NOT_HERE: [&str; 3] = ["ui.sidebar", "ui.openLink", "ui.miniPlayer"];

/// Actions of the desktop's window that have no key here: this program has no such page or place, and Chilpa's key
/// for the first is this program's own for deleting a playlist. Their keys go on to whatever this program does with them.
pub const NO_KEY_HERE: [&str; 4] = ["ui.details", "nav.current.album", "nav.current.artist", "nav.current.source"];

impl App {
    /// The keys that matter on this page, for the line at the bottom. The
    /// way to leave is on every one.
    pub fn hints(&mut self) -> String {
        let said = self.hints_of_page();
        let with_menu = self.with_menu_hint(said);
        crate::lang::translate_parts(&with_menu)
    }

    /// "o menu" before "? keys" when the row under the cursor has a menu and nothing lies over the page. The line stays
    /// as it is while a command or a search is typed: a line that changes in the same moment is what a screen reader
    /// says, in place of "Command line".
    fn with_menu_hint(&mut self, said: String) -> String {
        let over = self.immersive || self.menu.is_some() || self.sheet.is_some() || self.picker.is_some() || self.confirm.is_some()
            || self.outputs.is_some() || self.settings.is_some() || self.plugins.is_some() || self.servers_page.is_some() || self.folders.is_some() || self.blocklist.is_some() || self.radio_page.is_some() || self.dj_page.is_some();
        if over || !said.contains(" · ? keys") || !self.row_has_menu() {
            return said;
        }
        let key = Some(self.api.shortcut_shown("list.menu")).filter(|k| !k.is_empty()).map(|k| if k.chars().count() == 1 { k.to_lowercase() } else { k }).unwrap_or_else(|| "o".into());
        let word = self.api.tf("{} menu", "{} menu", 1, &[&key]);
        said.replacen(" · ? keys", &format!(" · {word} · ? keys"), 1)
    }

    fn hints_of_page(&mut self) -> String {
        let nav_quit = self.api.shortcut_shown("nav.quit").replace(" + ", "+");
        let quit = if crate::player::AVAILABLE && !self.config.quit_stops_music {
            crate::lang::t_args("quit {} · :q", &[&nav_quit])
        } else {
            crate::lang::t_args("quit {} or :q", &[&nav_quit])
        };
        if self.immersive && self.sheet.is_none() && self.menu.is_none() && self.picker.is_none() && self.confirm.is_none() {
            let focus = self.api.shortcut_shown("ui.focusMode");
            let back = if focus.is_empty() {
                chilpa_i18n::t("Esc back")
            } else {
                chilpa_i18n::t_args("{} or Esc back", &[&keys::typed(&focus)])
            };
            if self.immersive_radio_active() {
                return format!("{back} · {} · {quit}", crate::lang::t("↑↓ station · Space play/pause · ? keys"));
            }
            return format!("{back} · {} · {quit}", crate::lang::t("Space play/pause · ? keys"));
        }
        if let Some(page) = self.active_full_page().filter(|_| self.sheet.is_none() && self.queue.is_none()) {
            let line = crate::lang::translate(&self.page_key_line(page));
            return match page {
                super::FullPage::Outputs => {
                    let quit = crate::lang::translate(&format!("quit {}", self.api.shortcut_shown("nav.quit").replace(" + ", "+")));
                    format!("{line} · {quit}")
                }
                super::FullPage::Servers => {
                    // The page has a line of its own with the keys of each step.
                    crate::lang::translate(&format!("quit {}", self.api.shortcut_shown("nav.quit").replace(" + ", "+")))
                }
                super::FullPage::Radio => {
                    let quit = format!("{} {}", crate::lang::translate(&self.api.t("quit")), self.api.shortcut_shown("nav.quit").replace(" + ", "+"));
                    let focus = self.api.shortcut_shown("ui.focusMode");
                    let show_cover = self.radio_page.as_ref().is_some_and(|p| matches!(p.mode, super::radio::RadioMode::List | super::radio::RadioMode::SearchResults { .. }));
                    let cover = if !show_cover || focus.is_empty() { String::new() } else { format!(" · {}", crate::lang::translate(&chilpa_i18n::t_args("{} cover", &[&keys::typed(&focus)]))) };
                    format!("{line}{cover} · {quit}")
                }
                _ => {
                    let quit = format!("{} {}", crate::lang::translate(&self.api.t("quit")), self.api.shortcut_shown("nav.quit").replace(" + ", "+"));
                    format!("{line} · {quit}")
                }
            };
        }
        if self.sheet.is_some() {
            if self.lyrics_paused() {
                let follow = if self.lyrics_follow_key() {
                    format!("f {}", chilpa_i18n::t("Follow lyrics"))
                } else {
                    ":lyrics follow".to_string()
                };
                return format!("↑↓ scroll · {follow} · Esc close · {quit}");
            }
            return format!("↑↓ scroll · Esc close · {quit}");
        }
        if self.menu.is_some() {
            return format!("↑↓ choose · Enter do it · Esc close · {quit}");
        }
        if self.picker.is_some() {
            return "type to narrow · ↑↓ choose · Enter add · Esc cancel".into();
        }
        if self.confirm.is_some() {
            return "y delete · n keep · Esc keep".into();
        }
        let marked = self.marked_count() > 0;
        if marked && self.queue.is_some() {
            return format!("{} · ? keys · {quit}", crate::lang::t("Marked: C copy · x mark · v mark to here · Esc unmark"));
        }
        if self.queue.is_some() {
            return format!("{} · W save as a playlist · Esc back · ? keys · {quit}", crate::lang::t("Alt+↑↓ move · d remove · t next · u undo"));
        }
        if self.is_mix_page() {
            let on = crate::lang::translate(if self.infinite_on() { "infinite play off" } else { "infinite play on" });
            return format!("↑↓ move · Enter play from here · X another list · E {on} · W save as a playlist · Esc back · ? keys · {quit}");
        }
        if self.finding {
            return crate::lang::tf("Type words to narrow the list · Enter keeps them · Esc shows all · {}", "Type words to narrow the list · Enter keeps them · Esc shows all · {}", 1, &[&quit]);
        }
        let search = Some(self.api.shortcut_shown("nav.search")).filter(|s| !s.is_empty()).unwrap_or_else(|| "/".into());
        let enter = if self.config.enter_plays { crate::lang::t("Enter play · → open") } else { crate::lang::t("Enter open") };
        let play = format!("y {}", self.api.t("Play").to_lowercase());
        match self.tabs.current().screen {
            Screen::PlaylistManager if self.smart_here() => format!("↑↓ move · {enter} · {play} · A queue it · W keep · D delete · O order · Esc back · ? keys · {quit}"),
            Screen::PlaylistManager => format!("↑↓ move · {enter} · {play} · O order · F find · c new · D delete · Esc back · ? keys · {quit}"),
            Screen::SmartPlaylist => format!("↑↓ move · Enter play from here · A queue it · W keep as a playlist · D delete · Esc back · ? keys · {quit}"),
            // The keys of an edit come first and the way back still shows in 80 columns.
            Screen::Playlist if marked => format!("{} · ? keys · P add to a playlist · {quit}", crate::lang::t("Marked: Alt+↑↓ move · H move here · d remove · C copy · Esc unmark")),
            Screen::Playlist => format!("Enter play · {} · O order · Esc back · ? keys · P add to a playlist · D delete · {quit}", crate::lang::t("Alt+↑↓ move · d remove · e rename · u undo")),
            Screen::Album => format!("↑↓ move · Enter play · Esc back · {search} search · {}? keys · {quit}", self.rating_hint()),
            Screen::Search if self.on_playlist_row() => format!("↑↓ move · Enter play · → open · {play} · Tab next group · Esc back · {search} search · ? keys · {quit}"),
            Screen::Search => format!("↑↓ move · Enter open · {play} · Tab next group · Esc back · {search} search · ? keys · {quit}"),
            // Covers side by side: Left and Right move too.
            Screen::Home if self.shelf.tile.is_none() && self.on_playlist_row() => format!("↑↓ move · Enter play · → open · {play} · {search} search · ? keys · {quit}"),
            Screen::Home if self.shelf.tile.is_some() => format!("←→↑↓ hjkl move · Enter open · {play} · v lines · {search} search · ? keys · {quit}"),
            Screen::Home => format!("↑↓ move · Enter open · {play} · {search} search · ? keys · {quit}"),
            Screen::Albums if self.config.enter_plays => format!("↑↓ move · Enter play · → open · {play} · {search} search · B block · ? keys · {quit}"),
            Screen::Artist => format!("↑↓ move · Enter open · {play} · Esc back · {search} search · B block · ? keys · {quit}"),
            Screen::Albums | Screen::Artists | Screen::Library => format!("↑↓ move · Enter open · {play} · B block · ? keys · {quit}"),
            Screen::Tracks => format!("↑↓ move · Enter open · {search} search · B block · ? keys · {quit}"),
            _ => format!("Esc back · ? keys · {quit}"),
        }
    }

    /// The rows the keys sheet adds for the keys of the queue page and the pages that lie over the tab, which are this program's.
    fn page_help(&self, lines: &mut Vec<(String, String)>) {
        let alt = |key: &str, said: String| (key.to_string(), if self.every_key || keys::plain_terminal_sends(key) { said } else { format!("{said}  (this terminal cannot send the key)") });
        lines.extend([
            (String::new(), self.api.t("Queue")),
            alt("Alt+Up", self.api.t("Move up")),
            alt("Alt+Down", self.api.t("Move down")),
            ("d, Delete".into(), self.api.t("Remove from queue")),
            ("t".into(), self.api.t("Play next")),
            ("u".into(), self.api.t("Undo the last change of the queue")),
            ("W".into(), self.api.t("On its page: save it as a playlist")),
            ("x, v".into(), self.api.t("Mark the song and go on to the next, or mark all from the last mark to here")),
            ("C".into(), self.api.t("Copy the marked songs, or the one under the cursor")),
            ("V".into(), self.api.t("Paste the copied songs at the end")),
            (String::new(), self.api.t("Menu of a row")),
            ("o".into(), self.api.t("Open the menu of the row under the cursor: a song, a record, an artist, a playlist or a result of a service")),
            (String::new(), self.api.t("Playlists")),
            ("P".into(), self.api.t("Add to playlist")),
            ("c".into(), self.api.t("Make a playlist")),
            ("D".into(), self.api.t("Delete the playlist, after a question")),
            ("O".into(), self.api.t("Order the list of playlists, or the songs of the open playlist")),
            alt("Alt+Up", self.api.t("Move up")),
            alt("Alt+Down", self.api.t("Move down")),
            ("d, Delete".into(), self.api.t("Remove from playlist")),
            ("e".into(), self.api.t("Rename the playlist")),
            ("u".into(), self.api.t("Undo the last change of the playlist")),
            ("U".into(), self.api.t("Make the change again that was undone")),
            ("x, v".into(), self.api.t("Mark the song and go on to the next, or mark all from the last mark to here")),
            ("H".into(), self.api.t("Move the marked songs to the one under the cursor, after it")),
            ("C".into(), self.api.t("Copy the marked songs, or the one under the cursor")),
            ("V".into(), self.api.t("Paste the copied songs after the one under the cursor")),
            ("Esc".into(), self.api.t("Take all marks away")),
            ("F".into(), self.api.t("Find a playlist: type words of its name to narrow the list")),
            ("A".into(), self.api.t("On a smart playlist: add its songs to the queue")),
            ("W".into(), self.api.t("On a smart playlist: keep its songs as a playlist of its own")),
            ("D".into(), self.api.t("On a smart playlist: delete it, after a question")),
            (String::new(), self.api.t("Plugins")),
            ("Tab, ←, →".into(), self.api.t("Switch between Installed, Catalog and Updates")),
            ("Enter, e".into(), self.api.t("Turn the plugin on or off, or activate a form item")),
            ("i".into(), self.api.t("Install the selected catalog plugin")),
            ("/".into(), self.api.t("Search the catalog")),
            ("s".into(), self.api.t("Open the selected plugin's settings")),
            ("U".into(), self.api.t("Install available plugin updates")),
            ("c".into(), self.api.t("Check for updates, or copy a link or code")),
            ("Space".into(), self.api.t("Turn automatic updates on or off")),
            ("z".into(), self.api.t("Install a plugin from a local ZIP file")),
            ("R".into(), self.api.t("Manage plugin repositories")),
            ("u, Delete".into(), self.api.t("Remove the plugin or repository")),
            ("y".into(), self.api.t("Answer a question with yes")),
            ("n, Esc".into(), self.api.t("Answer a question with no")),
            (String::new(), self.api.t("Library folders")),
            ("T".into(), self.api.t("Open the folders of the library")),
            ("a".into(), self.api.t("Add a folder")),
            ("r".into(), self.api.t("Read this folder again")),
            ("R".into(), self.api.t("Read every folder again")),
            ("s".into(), self.api.t("Change how often the folder is read again")),
            ("d, Delete".into(), self.api.t("Take the folder out of the library, after a question")),
            (String::new(), self.api.t("Blacklist")),
            ("B".into(), self.api.t("Block the artist or record under the cursor, or unblock it")),
            ("b".into(), self.api.t("Block the artist or record whose page is open, or unblock it")),
            (":blacklist".into(), self.api.t("Open the blacklist page")),
            (":block genre NAME".into(), self.api.t("Block a genre; :unblock genre NAME shows it again")),
            (String::new(), self.api.t("Music servers")),
            ("a".into(), self.api.t("Add a music server")),
            ("s".into(), self.api.t("Sync the server")),
            ("d".into(), self.api.t("Turn the server on or off")),
            ("x".into(), self.api.t("Remove the server, after a question")),
            (String::new(), self.api.t("Radio")),
            (":radio".into(), chilpa_i18n::t("Open saved radio stations")),
            (":radio ADDRESS".into(), chilpa_i18n::t("Play a radio station (http, https, .m3u, .pls)")),
            ("a, A".into(), chilpa_i18n::t("Save the playing station (a) or add an address (A)")),
            ("e".into(), chilpa_i18n::t("Rename the selected station")),
            alt("Alt+Up, Alt+Down", chilpa_i18n::t("Reorder saved stations")),
            ("d, Delete".into(), chilpa_i18n::t("Remove the selected station, after a question")),
            ("s, /".into(), chilpa_i18n::t("Search stations in Radio Browser")),
            ("Space".into(), chilpa_i18n::t("Stop or restart the active radio station")),
            ("↑↓, j/k".into(), chilpa_i18n::t("In cover view: next or previous station (connects after half a second)")),
            (String::new(), chilpa_i18n::t("DJ mode")),
            (":dj".into(), chilpa_i18n::t("Switch DJ mode on and open its page: what comes next, when and why")),
            ("o".into(), chilpa_i18n::t("Switch DJ mode on or off")),
            ("c".into(), chilpa_i18n::t("Change to the next song now")),
            ("w".into(), chilpa_i18n::t("Let the change come later")),
            ("a".into(), chilpa_i18n::t("Take another kind of change")),
            ("x".into(), chilpa_i18n::t("Leave the next song out of the queue")),
            (String::new(), chilpa_i18n::t("Closing")),
        ]);
        if crate::player::AVAILABLE && !self.config.quit_stops_music {
            lines.extend([
                (":q, :wq, :x, ZZ".into(), chilpa_i18n::t("Close this window; music keeps playing")),
                (":q (when nothing plays)".into(), chilpa_i18n::t("End everything when no other window is open")),
                (":q (server being read)".into(), crate::lang::t("The player reads it to the end, then ends")),
                (":qa, Ctrl+Q, Ctrl+C twice".into(), chilpa_i18n::t("End everything: music, player and all windows")),
                (":detach, :headless".into(), chilpa_i18n::t("Leave the player waiting (even when paused)")),
            ]);
        } else {
            lines.extend([
                (":q, :wq, :x, ZZ".into(), chilpa_i18n::t("End everything")),
                (":qa, Ctrl+Q, Ctrl+C twice".into(), chilpa_i18n::t("End everything")),
                (":detach, :headless".into(), if crate::player::AVAILABLE {
                    chilpa_i18n::t("Close this window and leave the player waiting")
                } else {
                    crate::player::unavailable()
                }),
            ]);
        }
    }

    /// With the vi keys the letters are the arrows, and the way forward in the history has its own keys (#243).
    fn vi_help(&mut self, lines: &mut Vec<(String, String)>) {
        if !self.vi_in_use() {
            return;
        }
        let words: Vec<String> = ["Left", "Down", "Up", "Right"].into_iter().map(|word| self.api.t(word)).collect();
        lines.push((String::new(), self.api.t("Go Back")));
        lines.push(("h, j, k, l".into(), words.join(", ")));
        lines.push((format!("Alt + {}, Ctrl + I", self.api.t("Right")), self.api.t("Go Forward")));
    }

    /// The keys as the facade has them now, the listener's own included.
    pub(super) fn show_keys(&mut self) {
        let mut lines = Vec::new();
        let mut group = String::new();
        for row in key_rows(&self.api.keys_json()) {
            // The mini player and the sidebar are other windows, and a link opens in the desktop: not here.
            if row.id.starts_with("mini.") || NOT_HERE.contains(&row.id.as_str()) || (row.shown.is_empty() && row.command.is_empty()) {
                continue;
            }
            if row.group != group {
                group = row.group.clone();
                lines.push((String::new(), group.clone()));
            }
            let mut said = row.label.clone();
            if row.id == "nav.quit" && crate::player::AVAILABLE && !self.config.quit_stops_music {
                said = format!("{said} ({})", chilpa_i18n::t("End everything: music, player and all windows"));
            } else if !row.command.is_empty() {
                said = format!("{said}  {}", row.command);
            }
            if !self.every_key && !keys::plain_terminal_sends(&row.shown) {
                said.push_str("  (this terminal cannot send the key)");
            }
            lines.push((keys::spoken(&row.shown), said));
        }
        self.mix_help(&mut lines);
        self.page_help(&mut lines);
        self.vi_help(&mut lines);
        self.source_help(&mut lines);
        self.search_help(&mut lines);
        self.rating_help(&mut lines);
        if crate::lang::is_korean() {
            let no_key = "  (this terminal cannot send the key)";
            for (key, desc) in &mut lines {
                if key.is_empty() {
                    *desc = crate::lang::translate(desc);
                } else if let Some(base) = desc.strip_suffix(no_key) {
                    *desc = format!("{}{}", crate::lang::translate_parts(base), crate::lang::translate(no_key));
                } else {
                    *desc = crate::lang::translate_parts(desc);
                }
            }
        }
        self.sheet = Some(Sheet { title: crate::lang::translate("Keyboard Shortcuts"), lines, top: 0, mark: None });
    }
}

/// One line of the facade's table of keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub group: String,
    pub id: String,
    pub label: String,
    pub shown: String,
    pub command: String,
}

/// The facade's table of keys, without the actions that have no key here.
pub fn key_rows(document: &str) -> Vec<KeyRow> {
    every_row(document).into_iter().filter(|row| !NO_KEY_HERE.contains(&row.id.as_str())).collect()
}

/// The whole table, for the name of an action.
pub(super) fn every_row(document: &str) -> Vec<KeyRow> {
    let document: Value = serde_json::from_str(document).unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    ["col1", "col2", "col3"].iter()
        .flat_map(|column| document[column].as_array().cloned().unwrap_or_default())
        .flat_map(|group| {
            let name = text(&group["label"]);
            group["rows"].as_array().cloned().unwrap_or_default().into_iter()
                .map(move |row| KeyRow { group: name.clone(), id: text(&row["id"]), label: text(&row["label"]), shown: text(&row["shortcut"]), command: text(&row["command"]) })
        })
        .collect()
}
