//! The lyrics page: the words of the playing song as a sheet, following the music.
//!
//! Invariants: the facade's answer is read only when the lyrics revision changed or while it says
//! it is searching; between two lines nothing is asked and nothing is redrawn (no redraw when
//! idle). The sheet is rebuilt when the sung line, the answer, the height or the width changed.
//! Scrolling timed lyrics by hand turns `ui.lyrics.follow` off (matching desktop Chilpa's
//! `LyricTracker`) and keeps the scroll position until the listener asks to follow again (`f` or
//! `:lyrics follow`). Every text reaches the sheet through `ui::fit`.

use super::{App, Sheet};
use crate::ui::fit;
use chilpa_chiltuipa_lyricview::{parse, rows, Page, Status};

const FOLLOW: &str = "ui.lyrics.follow";

/// What the open page was last drawn from.
pub struct LyricPage {
    title: String,
    path: String,
    page: Page,
    revision: u64,
    at: i32,
    room: usize,
    columns: usize,
    follow: bool,
    fresh: bool,
}

impl LyricPage {
    pub(crate) fn is_title(&self, title: &str) -> bool {
        self.title == title
    }

    /// Whether the page holds a sentence in place of words: none were found, the search runs or failed, nothing plays.
    pub(crate) fn is_message(&self) -> bool {
        self.page.status != Status::Found
    }
}

fn same_words(was: &[chilpa_chiltuipa_lyricview::Line], now: &[chilpa_chiltuipa_lyricview::Line]) -> bool {
    was.len() == now.len() && was.iter().zip(now).all(|(a, b)| a.start_ms == b.start_ms && a.text == b.text)
}

impl App {
    /// Opens the page for what plays.
    pub fn open_lyrics(&mut self) {
        if self.is_remote() {
            self.notice = self.api.t("The words of a song that plays in the background are not shown yet");
            return;
        }
        let title = self.api.t("Lyrics");
        let follow = self.api.preference(FOLLOW).as_deref() != Some("false");
        self.menu = None;
        self.lyricpage = Some(LyricPage { title: title.clone(), path: String::new(), page: Page::default(), revision: 0, at: i32::MIN, room: 0, columns: 0, follow, fresh: false });
        self.sheet = Some(Sheet { title, lines: Vec::new(), top: 0, mark: None });
        self.lyrics_refresh(true);
    }

    /// True while the lyrics page is open on timed words and following is paused by hand.
    pub(super) fn lyrics_paused(&self) -> bool {
        matches!((&self.lyricpage, &self.sheet), (Some(l), Some(s)) if s.title == l.title && l.page.synced && !l.follow)
    }

    /// Whether plain `f` on a paused lyrics sheet is free to follow lyrics (not taken by the keymap or user).
    pub(super) fn lyrics_follow_key(&mut self) -> bool {
        !self.bound_by_hand('f') && !super::key_rows(&self.api.keys_json()).into_iter().any(|r| r.id != "list.favorite" && r.shown == "F")
    }

    fn follow_paused_notice(&mut self) -> String {
        if self.lyrics_follow_key() {
            self.api.t("Following paused; press f or :lyrics follow")
        } else {
            self.api.t("Following paused; run :lyrics follow")
        }
    }

    fn follow_paused_timing(&mut self) -> String {
        if self.lyrics_follow_key() {
            self.api.t("Paused; press f or :lyrics follow")
        } else {
            self.api.t("Paused; run :lyrics follow")
        }
    }

    /// Stops following after a manual scroll on timed words, as desktop Chilpa does.
    pub(super) fn lyrics_browsed(&mut self) {
        let Some(state) = &mut self.lyricpage else { return };
        if !state.page.synced || !state.follow {
            return;
        }
        state.follow = false;
        self.api.remember_preference(FOLLOW, "false");
        self.notice = self.follow_paused_notice();
        self.lyrics_refresh(true);
    }

    /// `:lyrics follow` and `f` while paused: follow the sung line again.
    pub(super) fn lyrics_follow(&mut self) -> Result<(), String> {
        if self.is_remote() {
            return Err(self.api.t("The words of a song that plays in the background are not shown yet"));
        }
        if self.api.preference(FOLLOW).as_deref() == Some("false") || self.lyricpage.as_ref().is_some_and(|l| !l.follow) {
            self.api.remember_preference(FOLLOW, "true");
        }
        let open = matches!((&self.lyricpage, &self.sheet), (Some(l), Some(s)) if s.title == l.title);
        if !open {
            self.open_lyrics();
            if self.lyricpage.as_ref().is_some_and(|l| l.page.synced) {
                self.notice = self.api.t("Follows the music");
            }
            return Ok(());
        }
        let synced = if let Some(state) = &mut self.lyricpage {
            state.follow = true;
            state.page.synced
        } else {
            false
        };
        self.lyrics_refresh(true);
        if synced {
            self.notice = self.api.t("Follows the music");
        }
        Ok(())
    }

    /// `:lyrics reject` and `:lyrics source`: ask another source, for the document shown.
    pub(super) fn lyrics_other(&mut self, reject: bool) -> Result<(), String> {
        if self.is_remote() {
            return Err(self.api.t("The words of a song that plays in the background are not shown yet"));
        }
        let page = parse(&self.api.lyrics_json()).map_err(|e| e.to_string())?;
        let done = match (page.status, reject, page.can_change_source) {
            (Status::Found, true, _) => self.api.reject_lyrics(&page.revision),
            (Status::Found, false, true) => self.lyrics_next_source(&page.revision),
            _ => false,
        };
        if done {
            if reject {
                self.notice = self.api.t("Looking for other lyrics");
            }
            Ok(())
        } else {
            Err(self.api.t("There are no other lyrics to look for"))
        }
    }

    /// `:lyrics source`: the first time it asks every source; each time after, the next source found
    /// shows its lyrics (Chilpa 0.1.6 keeps what each gave, so nothing is rejected or reported).
    fn lyrics_next_source(&mut self, revision: &str) -> bool {
        let found: serde_json::Value = serde_json::from_str(&self.api.lyrics_sources_json()).unwrap_or_default();
        let sources = found["sources"].as_array().cloned().unwrap_or_default();
        let at = sources.iter().position(|one| one["current"].as_bool() == Some(true));
        let next = sources.get(at.map_or(0, |at| (at + 1) % sources.len())).filter(|_| sources.len() > 1);
        let Some(next) = next else {
            let asked = self.api.look_for_lyrics_sources(revision);
            if asked {
                self.notice = self.api.t("Looking for other lyrics");
            }
            return asked;
        };
        let (id, name) = (next["id"].as_str().unwrap_or_default().to_string(), next["name"].as_str().unwrap_or_default().to_string());
        let chosen = self.api.choose_lyrics_source(revision, &id);
        if chosen {
            self.notice = format!("{}: {name}", self.api.t("Lyrics"));
        }
        chosen
    }

    /// Follows the song while the page is open; true when the page changed.
    pub fn lyrics_tick(&mut self) -> bool {
        let open = matches!((&self.lyricpage, &self.sheet), (Some(l), Some(s)) if s.title == l.title);
        if !open {
            self.lyricpage = None;
            return false;
        }
        self.lyrics_refresh(false)
    }

    fn sheet_columns(&self) -> usize {
        if self.columns > 0 { self.columns } else { usize::from(crossterm::terminal::size().map_or(80, |(w, _)| w)) }
    }

    fn lyrics_refresh(&mut self, first: bool) -> bool {
        let seen = self.lyrics_seen;
        let at = self.lyric_at;
        let columns = self.sheet_columns();
        let room_rows = self.room.max(1);
        let Some(state) = &self.lyricpage else { return false };
        let searching = state.page.status == Status::Searching;
        if !first && state.fresh && state.revision == seen && state.at == at && state.room == room_rows && state.columns == columns && !searching {
            return false;
        }
        let reload = first || !state.fresh || state.revision != seen || searching;
        let was_synced = state.page.synced;
        let follow = state.follow;
        let was_fresh = state.fresh;
        let new_words_head = !was_fresh || state.path != self.now.path;
        let old_page = state.page.clone();
        let page = if reload {
            match parse(&self.api.lyrics_json()) {
                Ok(page) => page,
                Err(why) => {
                    self.notice = why.to_string();
                    Page::default()
                }
            }
        } else {
            old_page.clone()
        };
        let new_words = new_words_head || old_page.status != page.status || !same_words(&old_page.lines, &page.lines);
        let mut shown = rows(&page, at);
        if page.status == Status::None {
            shown.rows.extend(crate::services::lyrics_note().map(|said| (crate::lang::t("Notice"), said)));
        }
        let paused_timing = (page.synced && !follow).then(|| self.follow_paused_timing());
        let paused_notice = (page.synced && !follow).then(|| self.follow_paused_notice());
        if let Some(words) = paused_timing {
            let timing_key = crate::lang::t("Timing");
            if let Some((_, timing)) = shown.rows.iter_mut().take(3).find(|(k, _)| *k == timing_key) {
                *timing = words;
            }
        }
        let (Some(state), Some(sheet)) = (&mut self.lyricpage, &mut self.sheet) else { return false };
        let room = columns.saturating_sub(columns / 4 + 8).max(12);
        let lines: Vec<(String, String)> = shown.rows.iter().map(|(k, v)| (k.clone(), fit(v, room).trim_end().to_string())).collect();
        // Keep the sung line in view, about a third of the way down when there is room.
        let top = if state.follow && page.synced {
            shown.focus.saturating_sub((room_rows - 1) / 3).min(lines.len().saturating_sub(1))
        } else if new_words {
            0
        } else {
            sheet.top.min(lines.len().saturating_sub(1))
        };
        let mark = Some(shown.focus).filter(|at| lines.get(*at).is_some_and(|(k, _)| k.starts_with('>')));
        let changed = sheet.lines != lines || sheet.top != top || sheet.mark != mark || !was_fresh;
        (sheet.lines, sheet.top, sheet.mark) = (lines, top, mark);
        (state.path, state.page, state.revision, state.at, state.room, state.columns, state.fresh) = (self.now.path.clone(), page, seen, at, room_rows, columns, true);
        if (!was_fresh || !was_synced) && self.notice.is_empty() {
            if let Some(words) = paused_notice {
                self.notice = words;
            }
        }
        changed
    }
}
