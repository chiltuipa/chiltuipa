//! The lyrics page: the words of the playing song as a sheet, following the music.
//!
//! Invariants: the facade's answer is read only when the lyrics revision changed or while it says
//! it is searching; between two lines nothing is asked and nothing is redrawn (no redraw when
//! idle). The sheet is rebuilt only when the sung line or the answer changed, and then it scrolls
//! to keep the sung line in view. Every text reaches the sheet through `ui::fit`.

use super::{App, Sheet};
use crate::ui::fit;
use chilpa_lyricview::{parse, rows, Page, Status};

/// What the open page was last drawn from.
pub struct LyricPage {
    title: String,
    page: Page,
    revision: u64,
    at: i32,
    room: usize,
    fresh: bool,
}

impl App {
    /// Opens the page for what plays.
    pub fn open_lyrics(&mut self) {
        if self.is_remote() {
            self.notice = self.api.t("The words of a song that plays in the background are not shown yet");
            return;
        }
        let title = self.api.t("Lyrics");
        self.menu = None;
        self.lyricpage = Some(LyricPage { title: title.clone(), page: Page::default(), revision: 0, at: i32::MIN, room: 0, fresh: false });
        self.sheet = Some(Sheet { title, lines: Vec::new(), top: 0, mark: None });
        self.lyrics_refresh(true);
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

    fn lyrics_refresh(&mut self, first: bool) -> bool {
        let seen = self.lyrics_seen;
        let at = self.lyric_at;
        let Some(state) = &self.lyricpage else { return false };
        let searching = state.page.status == Status::Searching;
        if !first && state.fresh && state.revision == seen && state.at == at && state.room == self.room && !searching {
            return false;
        }
        let reload = first || !state.fresh || state.revision != seen || searching;
        let page = if reload {
            match parse(&self.api.lyrics_json()) {
                Ok(page) => page,
                Err(why) => {
                    self.notice = why.to_string();
                    Page::default()
                }
            }
        } else {
            state.page.clone()
        };
        let mut shown = rows(&page, at);
        if page.status == Status::None {
            shown.rows.extend(crate::services::lyrics_note().map(|said| (chilpa_i18n::t("Notice"), said)));
        }
        let (Some(state), Some(sheet)) = (&mut self.lyricpage, &mut self.sheet) else { return false };
        let columns = usize::from(crossterm::terminal::size().map_or(80, |(w, _)| w));
        let room = columns.saturating_sub(columns / 4 + 8).max(12);
        let lines: Vec<(String, String)> = shown.rows.iter().map(|(k, v)| (k.clone(), fit(v, room).trim_end().to_string())).collect();
        // Keep the sung line in view, about a third of the way down when there is room.
        let room_rows = self.room.max(1);
        let top = shown.focus.saturating_sub((room_rows - 1) / 3).min(lines.len().saturating_sub(1));
        let mark = Some(shown.focus).filter(|at| lines.get(*at).is_some_and(|(k, _)| k.starts_with('>')));
        let changed = sheet.lines != lines || sheet.top != top || sheet.mark != mark || !state.fresh;
        (sheet.lines, sheet.top, sheet.mark) = (lines, top, mark);
        (state.page, state.revision, state.at, state.room, state.fresh) = (page, seen, at, room_rows, true);
        changed
    }
}
