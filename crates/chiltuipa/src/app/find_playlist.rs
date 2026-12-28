//! Finding a playlist by its name: on the search page (group "Playlists") and on the list of playlists, which
//! a few words narrow while they are typed (`F`, or `:playlists WORDS`).
//!
//! The words and the match are `chilpa_chiltuipa_rank::name_matches` (all words, each at the start of a word of the
//! name, hyphens, spaces and case ignored); this file reads the playlists and keeps the state of the page.
//!
//! Invariants: narrowing never changes the order chosen with `O`, nothing is written to a playlist, a name from
//! a server or plugin is made plain before it is matched or shown, and while the words are typed every key
//! goes to them (the keys that quit excepted).

use super::{App, Item};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::Playlist;
use chilpa_chiltuipa_playlists::MAX_NAME;
use chilpa_chiltuipa_rank::name_matches;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// The playlists whose shown names hold the words (a server's or plugin's name is made plain first), in the
/// order given. No words keep all of them.
pub(super) fn narrow(lists: Vec<Playlist>, text: &str) -> Vec<Playlist> {
    let query = chilpa_chiltuipa_rank::NameQuery::new(text);
    if query.is_empty() {
        return lists;
    }
    lists.into_iter().filter(|p| query.matches(&App::shown_name(p))).collect()
}

impl App {
    /// The playlists a search for these words finds: the listener's own, Chilpa's smart ones, and those of
    /// servers and plugins, as rows of the list (the sign of the source is on each of a server's or plugin's).
    pub(super) fn search_playlists(&mut self, text: &str) -> Vec<Item> {
        let names = self.origin_names();
        let found = narrow(self.api.cached_playlists(), text);
        let mut rows: Vec<Item> = found.into_iter().map(|playlist| self.playlist_row(playlist, &names)).collect();
        rows.extend(self.smart_rows().into_iter().filter(|row| matches!(row, Item::Smart { name, .. } if name_matches(text, name.as_str()))));
        rows
    }

    /// `:playlists WORDS`: the list, narrowed to these names; no words show all of it.
    pub(super) fn open_playlists(&mut self, found: &str) {
        if self.tabs.current().screen == Screen::PlaylistManager && self.queue.is_none() {
            self.playlist_find = found.to_string();
            self.finding = false;
            self.reload();
        } else {
            self.go(Route { screen: Screen::PlaylistManager, id: 0, key: found.to_string() });
        }
        self.say_count();
    }

    /// The key `F` on the list of playlists: words typed narrow it at once.
    pub(super) fn find_playlist_key(&mut self) {
        if self.queue.is_none() && self.tabs.current().screen == Screen::PlaylistManager {
            self.finding = true;
            self.say_count();
        }
    }

    /// What the page says of the narrowing, and what a screen reader says once for it.
    fn say_count(&mut self) {
        let (shown, all) = self.playlist_counts;
        self.notice = if self.playlist_find.is_empty() && !self.finding { String::new() } else { self.api.tf("{} of {} playlist", "{} of {} playlists", all as i64, &[&shown.to_string(), &all.to_string()]) };
    }

    /// Esc on the list while it is narrowed: all of it again.
    pub(super) fn find_cleared(&mut self) -> bool {
        if self.queue.is_some() || self.tabs.current().screen != Screen::PlaylistManager || (self.playlist_find.is_empty() && !self.finding) {
            return false;
        }
        self.playlist_find.clear();
        self.finding = false;
        self.reload();
        self.say_count();
        true
    }

    /// A key while the words are typed.
    pub(super) fn finding_key(&mut self, event: KeyEvent) {
        if event.kind == KeyEventKind::Release || event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && !matches!(event.code, KeyCode::Char(_)) {
            return;
        }
        match event.code {
            KeyCode::Esc => {
                self.find_cleared();
                return;
            }
            KeyCode::Enter => {
                self.finding = false;
                self.reload();
                self.first_playlist();
                return;
            }
            KeyCode::Up => return self.run("list.up", &serde_json::Value::Null),
            KeyCode::Down => return self.run("list.down", &serde_json::Value::Null),
            KeyCode::Backspace => {
                self.playlist_find.pop();
            }
            KeyCode::Char(c) if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                if self.playlist_find.chars().count() < MAX_NAME && !c.is_control() && !chilpa_chiltuipa_playlists::is_invisible(c) {
                    self.playlist_find.push(c);
                }
            }
            _ => return,
        }
        self.reload();
        self.say_count();
    }

    /// The cursor on the first playlist of the page, past its headings.
    fn first_playlist(&mut self) {
        let page = self.page();
        if let super::Rows::Mixed(items) = &page.rows {
            if let Some(at) = items.iter().position(|i| matches!(i, Item::Playlist { .. } | Item::Smart { .. })) {
                page.move_to(at, 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(id: i64, name: &str, source: &str) -> Playlist {
        Playlist { id, source_id: 0, name: name.into(), description: String::new(), artwork_path: String::new(), covers: Vec::new(), tags: Vec::new(), provider: "navidrome".into(), instance: String::new(), track_count: 3, play_count: 0, last_played_at: None, folder_id: None, custom_position: 0, visible_sidebar: false, updated_at: 0, writable: source.is_empty(), mixed: source.is_empty(), source: source.into(), external_id: String::new(), unsent: false }
    }

    fn names(found: &[Playlist]) -> Vec<&str> {
        found.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn own_and_server_playlists_are_found_by_words_of_their_names_and_the_order_stays() {
        let all = vec![list(1, "Evening Jazz", ""), list(2, "Lo-Fi Hip-Hop Beats", "srv"), list(3, "lofi hip hop radio", "srv"), list(4, "Hip Hop Classics", "")];
        assert_eq!(names(&narrow(all.clone(), "lo fi hip hop")), ["Lo-Fi Hip-Hop Beats"]);
        assert_eq!(names(&narrow(all.clone(), "HIP")), ["Lo-Fi Hip-Hop Beats", "lofi hip hop radio", "Hip Hop Classics"]);
        assert_eq!(narrow(all.clone(), "  ").len(), 4, "no words: all of them");
        assert!(narrow(all, "zzz").is_empty());
    }

    #[test]
    fn control_characters_of_a_servers_names_are_cleaned_before_they_are_matched_or_shown() {
        let evil = vec![list(1, "Rock\u{1b}[2J\u{7} Hits\u{202e}", "srv")];
        let found = narrow(evil.clone(), "rock hits");
        assert_eq!(found.len(), 1);
        let shown = App::shown_name(&found[0]);
        assert!(!shown.chars().any(|c| c.is_control() || c == '\u{202e}'), "{shown:?}");
        assert_eq!(narrow(evil, "zz").len(), 0);
    }

    #[test]
    #[cfg_attr(windows, ignore = "a time limit measured on Linux; GitHub's Windows machine is slower")]
    fn a_thousand_playlists_are_narrowed_in_under_five_milliseconds_and_names_in_japanese_are_found() {
        let mut all: Vec<Playlist> = (0..1000).map(|n| list(n, &format!("Playlist {n} of the road {}", "x".repeat((n % 30) as usize)), if n % 2 == 0 { "srv" } else { "" })).collect();
        all[500].name = "ローファイ・ヒップホップ 作業用".into();
        // Best of ten runs; an instrumented build (cargo-llvm-cov sets LLVM_PROFILE_FILE) checks only the result, not the clock.
        let mut found = Vec::new();
        let mut took = std::time::Duration::MAX;
        for _ in 0..10 {
            let copy = all.clone();
            let start = std::time::Instant::now();
            found = narrow(copy, "playlist 77");
            took = took.min(start.elapsed());
        }
        if std::env::var_os("LLVM_PROFILE_FILE").is_none() {
            assert!(took < std::time::Duration::from_millis(5), "{took:?}");
        }
        assert_eq!(found.len(), 11, "77 and 770 to 779");
        assert_eq!(names(&narrow(all.clone(), "ヒップホップ")), ["ローファイ・ヒップホップ 作業用"]);
        assert_eq!(names(&narrow(all, "作業")), ["ローファイ・ヒップホップ 作業用"]);
    }
}
