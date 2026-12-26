//! The blacklist page: Chilpa's own list of blocked artists, albums and genres, and the keys that
//! block or unblock. Chilpa keeps the list, enforces it and says what a change did (`blacklist_json`,
//! `blacklist_remove`, `blacklist_clear`, `blacklist_set_enabled`, `blacklist_toggle_artist`,
//! `blacklist_album_call`, `blacklist_toggle_genre`); this keeps no list of its own and writes no file.
//!
//! Invariants: it is one of the pages of `pagemouse.rs`; the rows are the facade's document read again
//! after every change, so the page and Chilpa cannot disagree; clearing a tab asks, answered by a fresh
//! `y`, and takes only that tab; turning the list off keeps every entry; what the facade could not do is
//! said in words; every notice says what happened and how to undo it.

use super::App;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::Value;
use std::collections::HashSet;

const KINDS: [&str; 3] = ["artist", "album", "genre"];
const TABS: [&str; 3] = ["artists", "albums", "genres"];
/// How many rows of a tab the page keeps.
const KEPT: usize = 5000;

/// One entry of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub name: String,
    /// The artist of a blocked album.
    pub artist: String,
}

/// The open page.
#[derive(Default)]
pub struct Blocks {
    pub tab: usize,
    pub enabled: bool,
    pub counts: [usize; 3],
    pub rows: Vec<Entry>,
    pub query: String,
    pub typing: bool,
    pub cursor: usize,
    pub top: usize,
    pub notice: String,
    clearing: bool,
    /// The document the rows were read from, to see whether Chilpa holds another now.
    seen: String,
    /// When the document was last asked for without a change of ours.
    looked: Option<std::time::Instant>,
}

/// What is on the list, for the marks in rows (kept while the list is read on a page, not asked for each row).
#[derive(Default, PartialEq)]
pub struct BlockMarks {
    pub artists: HashSet<String>,
    pub albums: HashSet<(String, String)>,
    pub on: bool,
}

/// What a key on a row or a page blocks.
enum Target {
    Artist(String),
    Album(i64, String),
}

impl Entry {
    /// The line as drawn and read: the name, and for an album its artist.
    pub fn text(&self) -> String {
        if self.artist.is_empty() { self.name.clone() } else { chilpa_i18n::t_args("{} by {}", &[&self.name, &self.artist]) }
    }
}

impl Blocks {
    fn step(&mut self, direction: isize, by: usize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + direction * by as isize).clamp(0, last) as usize;
    }

    pub fn asking(&self) -> bool {
        self.clearing
    }

    pub fn title(&self) -> String {
        let name = [chilpa_i18n::t("Artists"), chilpa_i18n::t("Albums"), chilpa_i18n::t("Genres")];
        let tabs: Vec<String> = (0..3).map(|at| if at == self.tab { format!("[{} {}]", name[at], self.counts[at]) } else { format!("{} {}", name[at], self.counts[at]) }).collect();
        let state = if self.enabled { chilpa_i18n::t("on") } else { chilpa_i18n::t("OFF: nothing is hidden") };
        format!("{} ({state}) · {}", chilpa_i18n::t("Blacklist"), tabs.join(" · "))
    }

    /// The open question, or nothing. The keys come first: a narrow window cuts off the end.
    pub fn question(&self) -> String {
        if !self.clearing {
            return String::new();
        }
        let tab = [chilpa_i18n::t("artists"), chilpa_i18n::t("albums"), chilpa_i18n::t("genres")][self.tab].clone();
        chilpa_i18n::t_args("Take all {} off the blacklist? y yes, n no. They are shown and played again", &[&tab])
    }

    /// What the line under the title says when there is nothing to list.
    pub fn empty(&self) -> String {
        if self.query.is_empty() { chilpa_i18n::t("Nothing is blocked here. B on an artist or a record blocks it") } else { chilpa_i18n::t("Nothing found. Esc clears the search") }
    }
}

/// Reads the facade's document: the switch, the counts and the rows of one tab.
fn read(doc: &str, tab: usize, page: &mut Blocks) {
    let Ok(doc) = serde_json::from_str::<Value>(doc) else { return };
    page.enabled = doc["enabled"].as_bool().unwrap_or(true);
    for (at, name) in TABS.iter().enumerate() {
        page.counts[at] = doc[name]["count"].as_u64().unwrap_or(0) as usize;
    }
    let clean = |v: &Value| v.as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).collect::<String>();
    page.rows = doc[TABS[tab]]["rows"].as_array().into_iter().flatten().take(KEPT).map(|r| Entry { key: clean(&r["key"]), name: clean(&r["name"]), artist: clean(&r["artist"]) }).collect();
    page.cursor = page.cursor.min(page.rows.len().saturating_sub(1));
}

impl App {
    pub fn open_blacklist(&mut self) {
        if self.blocklist.is_some() && self.sheet.is_none() {
            return;
        }
        self.close_pages();
        self.notice.clear();
        self.blocklist = Some(Blocks::default());
        self.blacklist_read();
    }

    /// Asks the facade for the list again.
    fn blacklist_read(&mut self) {
        let Some(page) = &mut self.blocklist else { return };
        let doc = self.api.blacklist_json(page.tab as u8, &page.query);
        read(&doc, page.tab, page);
        (page.seen, page.looked) = (doc, Some(std::time::Instant::now()));
        self.blocked_read();
    }

    /// What the rows mark: read again when a page loads and after every change made here.
    pub(super) fn blocked_read(&mut self) {
        let doc: Value = serde_json::from_str(&self.api.blacklist_json(0, "")).unwrap_or_default();
        let name = |v: &Value| v.as_str().unwrap_or_default().to_lowercase();
        let before = std::mem::take(&mut self.blocked);
        self.blocked = BlockMarks {
            artists: doc["artists"]["rows"].as_array().into_iter().flatten().map(|r| name(&r["name"])).collect(),
            albums: doc["albums"]["rows"].as_array().into_iter().flatten().map(|r| (name(&r["name"]), name(&r["artist"]))).collect(),
            on: doc["enabled"].as_bool().unwrap_or(true),
        };
        self.ban_read(&doc);
        if self.blocked != before {
            // Something was blocked or let go: Discover asks the library again at once, whatever it rests.
            self.discover_blocks_changed();
        }
    }

    /// The word a row carries when the list holds it and Chilpa shows it all the same (the list is off, or the page is older).
    pub fn block_word(&self, artist: &str, album: Option<&str>) -> String {
        let listed = match album {
            Some(title) => self.blocked.albums.contains(&(title.to_lowercase(), artist.to_lowercase())),
            None => self.blocked.artists.contains(&artist.to_lowercase()),
        };
        match (listed, self.blocked.on) {
            (false, _) => String::new(),
            (true, true) => chilpa_i18n::t("blocked"),
            (true, false) => chilpa_i18n::t("blocked, list off"),
        }
    }

    /// The page follows the list as Chilpa holds it, also after a change made by the desktop program: looked at when the
    /// library says it changed, and every two seconds while the page is open. True when the page changed.
    pub(super) fn blacklist_follow(&mut self, library_changed: bool) -> bool {
        let Some(page) = &self.blocklist else { return false };
        if !library_changed && page.looked.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
            return false;
        }
        let doc = self.api.blacklist_json(page.tab as u8, &page.query);
        let same = doc == page.seen;
        if same {
            if let Some(page) = &mut self.blocklist { page.looked = Some(std::time::Instant::now()); }
            return false;
        }
        self.blacklist_read();
        true
    }

    pub(super) fn blacklist_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.blocklist else { return };
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        let press = event.kind == KeyEventKind::Press;
        if page.typing {
            match event.code {
                KeyCode::Char(c) => page.query.push(c),
                KeyCode::Backspace => drop(page.query.pop()),
                KeyCode::Enter => page.typing = false,
                KeyCode::Esc => (page.typing, page.query) = (false, String::new()),
                _ => return,
            }
            page.cursor = 0;
            return self.blacklist_read();
        }
        if page.asking() {
            if !press {
                return;
            }
            return match event.code {
                KeyCode::Char('y' | 'Y') => self.blacklist_clear(),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => (page.clearing, page.notice) = (false, chilpa_i18n::t("Kept: nothing was taken off")),
                _ => {}
            };
        }
        page.notice.clear();
        match event.code {
            KeyCode::Down => page.step(1, 1),
            KeyCode::Up => page.step(-1, 1),
            KeyCode::PageDown => page.step(1, self.room.max(1)),
            KeyCode::PageUp => page.step(-1, self.room.max(1)),
            KeyCode::Home => page.cursor = 0,
            KeyCode::End => page.cursor = page.rows.len().saturating_sub(1),
            _ if !press => {}
            KeyCode::Esc if !page.query.is_empty() => (page.query, page.cursor) = (String::new(), 0),
            KeyCode::Esc => self.blocklist = None,
            KeyCode::Right | KeyCode::Tab => self.blacklist_tab(1),
            KeyCode::Left | KeyCode::BackTab => self.blacklist_tab(2),
            KeyCode::Char('/') => page.typing = true,
            KeyCode::Char('u' | 'x') | KeyCode::Delete => self.blacklist_take_off(),
            KeyCode::Char('C') => {
                if page.rows.is_empty() && page.counts[page.tab] == 0 {
                    page.notice = chilpa_i18n::t("Nothing is blocked here, so there is nothing to take off");
                } else {
                    page.clearing = true;
                }
            }
            KeyCode::Char('s') => {
                // What the listener sees now, not what the page showed a while ago.
                self.blacklist_read();
                let Some(page) = &self.blocklist else { return };
                let on = !page.enabled;
                let done = self.api.blacklist_set_enabled(on);
                let said = if !done { chilpa_i18n::t("The blacklist could not be switched") } else if on { chilpa_i18n::t("The blacklist is on: what it lists is hidden. s turns it off again, the list stays") } else { chilpa_i18n::t("The blacklist is off: nothing is hidden, the list is kept. s turns it on again") };
                self.blacklist_changed(said);
            }
            _ => {}
        }
    }

    fn blacklist_tab(&mut self, by: usize) {
        let Some(page) = &mut self.blocklist else { return };
        page.tab = (page.tab + by) % 3;
        (page.cursor, page.top, page.query) = (0, 0, String::new());
        self.blacklist_read();
        if let Some(page) = &mut self.blocklist {
            page.notice = [chilpa_i18n::t("Artists"), chilpa_i18n::t("Albums"), chilpa_i18n::t("Genres")][page.tab].clone();
        }
    }

    /// Notes what Chilpa said of the change just made, so that the line at the bottom shows ours.
    fn chilpa_spoke(&mut self) {
        self.chilpa_said = self.api.now_playing().error.clone();
        self.now.error.clear();
    }

    /// The facade changed the list: reads the page and the marks again, and says it.
    fn blacklist_changed(&mut self, said: String) {
        self.chilpa_spoke();
        self.blacklist_read();
        self.reload();
        if let Some(page) = &mut self.blocklist {
            page.notice = said;
        }
    }

    fn blacklist_take_off(&mut self) {
        let Some(page) = &self.blocklist else { return };
        let Some(entry) = page.rows.get(page.cursor).cloned() else { return };
        let kind = KINDS[page.tab];
        let said = if self.api.blacklist_remove(kind, &entry.key) {
            chilpa_i18n::t_args("Taken off: {}. B on it blocks it again", &[&entry.text()])
        } else {
            chilpa_i18n::t("It could not be taken off")
        };
        self.blacklist_changed(said);
    }

    fn blacklist_clear(&mut self) {
        let Some(page) = &mut self.blocklist else { return };
        page.clearing = false;
        let taken = self.api.blacklist_clear(KINDS[page.tab]);
        let said = if taken == 0 { chilpa_i18n::t("Nothing could be taken off") } else { chilpa_i18n::tf("Taken off: {} entry. B on it blocks it again", "Taken off: {} entries. B on one blocks it again", taken as i64, &[&taken.to_string()]) };
        self.blacklist_changed(said);
    }

    /// B on a row, b on the page: blocks what it names, or unblocks it when it is blocked.
    pub(super) fn block_key(&mut self, whole_page: bool) {
        let target = if whole_page { self.page_target() } else { self.row_target().or_else(|| self.page_target()) };
        let Some(target) = target else {
            self.notice = chilpa_i18n::t("Put the cursor on an artist or a record to block it (B), or open one and press b");
            return;
        };
        let said = match target {
            Target::Artist(name) => {
                let was = self.api.blacklist_artist_blocked(&name);
                match self.api.blacklist_toggle_artist(&name, "") {
                    Some(now) if now != was => blocked_words(&name, now),
                    _ => chilpa_i18n::t("The blacklist could not be changed"),
                }
            }
            Target::Album(id, title) => {
                let menu: Value = serde_json::from_str(&self.api.blacklist_album_menu_json(id)).unwrap_or_default();
                let was = menu.as_array().into_iter().flatten().any(|e| e["act"] == "blacklist:unblock");
                match self.api.blacklist_album_call(if was { "blacklist:unblock" } else { "blacklist:block" }, id) {
                    Some(now) if now != was => blocked_words(&title, now),
                    _ => chilpa_i18n::t("The blacklist could not be changed"),
                }
            }
        };
        self.chilpa_spoke();
        self.notice = said;
        self.blocked_read();
        self.reload();
    }

    fn row_target(&mut self) -> Option<Target> {
        let cursor = self.page().cursor;
        match self.item(cursor)? {
            super::Item::Artist(artist) => Some(Target::Artist(artist.name)),
            super::Item::Album(album) | super::Item::Found { album, .. } => Some(Target::Album(album.id, album.title)),
            super::Item::Track { row, .. } if row.album_id > 0 => Some(Target::Album(row.album_id, row.album)),
            _ => None,
        }
    }

    fn page_target(&mut self) -> Option<Target> {
        let at = self.tabs.current();
        match at.screen {
            chilpa_api::navigation::Screen::Artist if !at.key.is_empty() => Some(Target::Artist(at.key.clone())),
            chilpa_api::navigation::Screen::Album if at.id > 0 => {
                let title = self.api.album(at.id).map(|a| a.title).unwrap_or_default();
                Some(Target::Album(at.id, title))
            }
            _ => None,
        }
    }

    /// `:block genre NAME` and `:unblock genre NAME`: Chilpa's own genre switch, since no page of ours lists genres.
    pub(super) fn block_genre(&mut self, name: &str, block: bool) -> Result<(), String> {
        let info: Value = serde_json::from_str(&self.api.blacklist_genre_json(name)).unwrap_or_default();
        let Some(blocked) = info["blocked"].as_bool() else { return Err(chilpa_i18n::t("That is not a genre")) };
        let shown = info["name"].as_str().unwrap_or(name).to_string();
        if blocked != block && self.api.blacklist_toggle_genre(name).is_none() {
            return Err(chilpa_i18n::t("The blacklist could not be changed"));
        }
        self.chilpa_spoke();
        self.notice = if blocked == block { chilpa_i18n::t_args("{} was already so", &[&shown]) } else { blocked_words(&shown, block) };
        self.blocked_read();
        self.reload();
        Ok(())
    }
}

/// What the key did, and how to undo it.
fn blocked_words(name: &str, now: bool) -> String {
    if now {
        chilpa_i18n::t_args("{} is blocked: Undo: press the same key again", &[name])
    } else {
        chilpa_i18n::t_args("{} is not blocked now. Block it again: the same key", &[name])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_is_read_by_tab() {
        let doc = r#"{"enabled":false,"artists":{"count":2,"rows":[{"key":"a","name":"A"}]},"albums":{"count":1,"rows":[{"key":"k","name":"Rec","artist":"A"}]},"genres":{"count":0,"rows":[]}}"#;
        let mut page = Blocks::default();
        read(doc, 1, &mut page);
        assert_eq!((page.enabled, page.counts), (false, [2, 1, 0]));
        assert_eq!(page.rows.iter().map(Entry::text).collect::<Vec<_>>(), ["Rec by A"]);
    }
}
