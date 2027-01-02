//! The page about a track and its album: tags, credits, quality, signal path and the text Chilpa
//! fetches about them, over the page as a sheet.
//!
//! Invariants: opening and refreshing only ask the facade, which answers at once and fills in
//! what needs the network on its own thread, so no key waits on a server. While an answer says
//! it is loading, each tick asks again; once it is complete nothing is asked and nothing is
//! redrawn. The facade holds even a file's own tags back until its look-ups outside are done (one
//! reading, in the order of a single queue), so the page starts with what the list or the player
//! already knows of the track and the facade's answer takes over. Every text reaches the sheet through `ui::fit`, which drops controls.

use super::{App, Item, Sheet};
use crate::ui::fit;
use chilpa_chiltuipa_info::{parse, rows, wrap_rows, Part, Path, Row};
use unicode_width::UnicodeWidthStr;

/// The track the page is about and what it was last drawn from.
pub struct Info {
    path: String,
    title: String,
    shown: Vec<Row>,
    /// An answer said it is still being filled in.
    loading: bool,
    /// Title, artist and album as the list or the player holds them, shown until the answer has its own.
    known: (String, String, String),
}

impl App {
    /// Opens the page for the track under the cursor of a list, or the one that plays.
    pub(super) fn open_info(&mut self, path: Option<String>) {
        let cursor = self.page().cursor;
        let path = path
            .or_else(|| match self.item(cursor) {
                Some(Item::Track { row, .. }) => Some(row.path),
                _ => None,
            })
            .unwrap_or_else(|| self.now.path.clone());
        if path.is_empty() {
            self.notice = crate::lang::t("Nothing to show information about");
            return;
        }
        let title = crate::lang::t("Track and album information");
        let known = self.known_of(cursor, &path);
        self.menu = None;
        self.info = Some(Info { path, title: title.clone(), shown: Vec::new(), loading: false, known });
        self.sheet = Some(Sheet { title, lines: Vec::new(), top: 0, mark: None });
        self.info_refresh();
    }

    /// What the page can say of `path` at once: the row under the cursor, or what plays.
    fn known_of(&mut self, cursor: usize, path: &str) -> (String, String, String) {
        match self.item(cursor) {
            Some(Item::Track { row, .. }) if row.path == path => (row.title, row.artist, row.album),
            _ if self.now.path == path => (self.now.title.clone(), self.now.artist.clone(), self.now.album.clone()),
            _ => Default::default(),
        }
    }

    /// Asks again while something is loading; true when the page changed.
    pub(super) fn info_tick(&mut self) -> bool {
        let open = matches!((&self.info, &self.sheet), (Some(i), Some(s)) if s.title == i.title);
        if !open {
            self.info = None;
            return false;
        }
        if !self.info.as_ref().is_some_and(|i| i.loading) {
            return false;
        }
        self.info_refresh()
    }

    fn info_refresh(&mut self) -> bool {
        let Some((path, known)) = self.info.as_ref().map(|i| (i.path.clone(), i.known.clone())) else { return false };
        let answer = |app: &mut App, album: bool| {
            let said = if album { app.api.album_about(&path) } else { app.api.track_about(&path) };
            match parse(&said) {
                Ok(part) => part,
                Err(why) => {
                    app.notice = crate::lang::translate(&why.to_string());
                    Part::default()
                }
            }
        };
        let (mut track, album) = (answer(self, false), answer(self, true));
        // Until the answer names the track itself, the page names it as the list does.
        for (said, own) in [(&mut track.title, known.0), (&mut track.artist, known.1), (&mut track.album, known.2)] {
            if said.is_empty() {
                *said = own;
            }
        }
        let signal = if path == self.now.path {
            Path { source: self.now.source.clone(), output: self.now.output.clone(), status: self.verdict.status.clone(), summary: self.verdict.summary.clone(), processing: self.verdict.processing.clone() }
        } else {
            Path::default()
        };
        let columns = usize::from(crossterm::terminal::size().map_or(80, |(w, _)| w));
        let key = |rows: &[Row]| rows.iter().map(|(k, _)| k.width()).max().unwrap_or(0).min(columns / 2);
        let raw = rows(&track, &album, &signal);
        let room = columns.saturating_sub(key(&raw) + 8).max(12);
        // The long text is cut once for this width, not once to find the keys and again to draw.
        let rows = wrap_rows(&raw, room);
        let (Some(info), Some(sheet)) = (&mut self.info, &mut self.sheet) else { return false };
        info.loading = track.loading || album.loading;
        if info.shown == rows {
            return false;
        }
        sheet.lines = sheet_lines(&rows, room);
        sheet.top = sheet.top.min(sheet.lines.len().saturating_sub(1));
        info.shown = rows;
        true
    }
}

/// What the sheet shows: every key and text of a server without controls (an
/// ESC cannot reach the terminal) and cuts to the room.
fn sheet_lines(rows: &[Row], room: usize) -> Vec<Row> {
    let clean = |k: &str| -> String {
        let said: String = k.chars().filter(|c| !c.is_control()).collect();
        // A key that was only controls stays a key (an empty key is a heading).
        if said.is_empty() && !k.is_empty() { " ".to_string() } else { said }
    };
    rows.iter().map(|(k, v)| (clean(k), fit(v, room).trim_end().to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_escape_in_a_label_or_a_value_never_reaches_the_sheet() {
        let rows = vec![("Gen\u{1b}[31mre".to_string(), "Ro\u{1b}]0;x\u{7}ck\u{9b}".to_string()), (String::new(), "Hea\u{1b}ding".to_string())];
        let lines = sheet_lines(&rows, 40);
        assert_eq!(lines, vec![("Gen[31mre".to_string(), "Ro]0;xck".to_string()), (String::new(), "Heading".to_string())]);
        assert!(lines.iter().all(|(k, v)| !k.chars().chain(v.chars()).any(char::is_control)));
    }

    #[test]
    fn a_continuation_key_and_a_key_of_controls_stay_keys() {
        assert_eq!(sheet_lines(&[(" ".to_string(), "more".to_string()), ("\u{1b}".to_string(), "x".to_string())], 10), vec![(" ".to_string(), "more".to_string()), (" ".to_string(), "x".to_string())]);
    }
}
