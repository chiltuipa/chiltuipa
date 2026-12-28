//! The stars and the heart of the track the listener is on: shown in the
//! lists and beside the transport, set and cleared with the number keys,
//! and said in the notice line when they change.
//!
//! The rule for a key is `chilpa_chiltuipa_ratings`'s; the rating itself is Chilpa's,
//! read with `Chilpa::marks` and written with `Chilpa::rate_as`, so it goes
//! wherever Chilpa keeps it (and to a server that keeps its own) and never
//! into a music file.
//!
//! Invariants: nothing about ratings shows, sets or is said while Chilpa has
//! ratings turned off (`ratings_shown`), but a heart does; a number key does
//! nothing while a menu or the keys sheet is open; the key rates the track
//! under the cursor, and the playing track only when the cursor is not on a
//! track row; every change is said once in the notice with the track's name.

use super::{App, Item};
use chilpa_chiltuipa_ratings::Stars;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What this file remembers between keys.
pub(super) struct RatingState {
    /// Whether Chilpa shows ratings at all, read when the marks are.
    shown: bool,
    /// The playing track's library id, looked up once for each path (none when the library has no row for it).
    playing: Option<(String, Option<i64>)>,
    /// The star key was pressed and a number is awaited.
    pub(super) waiting: bool,
    /// When the marks were last read again to follow the desktop.
    followed: Option<std::time::Instant>,
    /// How often they are.
    every: std::time::Duration,
}

/// How often the marks are read again, so a rating or heart set by the desktop Chilpa shows while this window is open.
const FOLLOW: std::time::Duration = std::time::Duration::from_secs(3);
/// How many rows either side of the cursor are compared to tell that a redraw is due (more than a screen holds).
const WATCHED: usize = 60;

impl App {
    /// Reads the marks again every few seconds, because Chilpa tells no one that another program changed
    /// them, and says whether a mark of the rows drawn or of the playing track differs, so an idle
    /// window is drawn again only when something shown changed. A read that fails keeps the old marks.
    pub(super) fn follow_marks(&mut self) -> bool {
        if self.rating.followed.is_some_and(|at| at.elapsed() < self.rating.every) {
            return false;
        }
        self.rating.followed = Some(std::time::Instant::now());
        // Nothing is shown from marks that were never read, and reading them here, before the window
        // asked, could keep a state of a library that is still opening.
        if self.marks.is_none() {
            return false;
        }
        let ids = self.drawn_tracks();
        let before = self.signature(&ids);
        let Some(fresh) = self.api.marks() else { return false };
        self.rating.shown = self.api.ratings_shown();
        self.marks = Some(fresh);
        before != self.signature(&ids)
    }

    /// Sets how often the marks are followed (the tests shorten it).
    pub fn follow_marks_every(&mut self, every: std::time::Duration) {
        self.rating.every = every;
    }

    /// The track rows near the cursor, which is as far as a screen reaches, and the playing track.
    fn drawn_tracks(&mut self) -> Vec<i64> {
        let page = self.page();
        let (len, cursor) = (page.rows.len(), page.cursor);
        let (from, to) = (cursor.saturating_sub(WATCHED), (cursor + WATCHED).min(len));
        let mut ids: Vec<i64> = (from..to).filter_map(|at| match self.item(at) { Some(Item::Track { row, .. } | Item::Pick { row, .. }) => Some(row.id), _ => None }).collect();
        ids.extend(self.playing_track().map(|(id, _)| id));
        ids
    }

    /// The switch and each track's stars and heart, as the marks held now say.
    fn signature(&mut self, ids: &[i64]) -> Vec<(i64, i32, bool)> {
        let mut seen = vec![(-1, i32::from(self.rating.shown), false)];
        for id in ids {
            seen.push((*id, self.stars(*id).count().into(), self.favorite(*id)));
        }
        seen
    }

    /// Reads the marks and the switch again after a change.
    pub(super) fn marks_now(&mut self) {
        if self.marks.is_none() {
            self.marks = self.api.marks();
            self.rating.shown = self.api.ratings_shown();
        }
    }

    /// The rating of a track; none while ratings are off.
    pub fn stars(&mut self, id: i64) -> Stars {
        self.marks_now();
        if !self.rating.shown {
            return Stars::NONE;
        }
        self.marks.as_ref().map_or(Stars::NONE, |marks| Stars::from_chilpa(marks.stars("track", id)))
    }

    /// The words for a rating: "3 stars", "1 star", "Unrated".
    fn said(&self, stars: Stars) -> String {
        let n = i64::from(stars.count());
        if stars.is_none() { self.api.t("Unrated") } else { self.api.tf("{} star", "{} stars", n, &[&n.to_string()]) }
    }

    /// The stars of a track in words, nothing when unrated: what the screen reader mode writes in a list.
    pub fn stars_said(&mut self, id: i64) -> String {
        let stars = self.stars(id);
        if stars.is_none() { String::new() } else { self.said(stars) }
    }

    /// The playing track's id and title, when the library has it.
    fn playing_track(&mut self) -> Option<(i64, String)> {
        if self.now.path.is_empty() {
            return None;
        }
        if self.rating.playing.as_ref().is_none_or(|(path, _)| *path != self.now.path) {
            let path = self.now.path.clone();
            let id = self.playing_id(&path);
            self.rating.playing = Some((self.now.path.clone(), id));
        }
        let id = self.rating.playing.as_ref().and_then(|(_, id)| *id)?;
        Some((id, self.now.title.clone()))
    }

    /// The track a rating key is for: the one under the cursor, else the one that plays.
    fn rated_track(&mut self) -> Option<(i64, String)> {
        let cursor = self.page().cursor;
        if let Some(Item::Track { row, .. } | Item::Pick { row, .. }) = self.item(cursor) {
            return Some((row.id, row.title));
        }
        self.playing_track()
    }

    /// The two-key way to rate, which works in every keymap: `*`, then `0` to `5`. Chilpa's vi keymap
    /// takes the digits for counts ("5j"), so a lone digit never reaches a rating there. True when the key
    /// was used here and goes no further.
    pub(super) fn rating_chord(&mut self, event: &KeyEvent) -> bool {
        let plain = (event.modifiers - KeyModifiers::SHIFT).is_empty();
        if std::mem::take(&mut self.rating.waiting) {
            // The prompt is over whatever comes: a rating key rates, Escape only cancels, and any other key
            // cancels and then acts as itself (it is never swallowed; none of them can do harm that the key
            // would not do without the star before it).
            self.notice.clear();
            return match event.code {
                KeyCode::Esc => true,
                KeyCode::Char(key) => plain && self.rate_key(key),
                _ => false,
            };
        }
        if event.code == KeyCode::Char('*') && plain && self.menu.is_none() && self.sheet.is_none() {
            self.rating.waiting = true;
            self.notice = self.api.t("0 to 5 stars, Esc cancels");
            return true;
        }
        false
    }

    /// Whether the star key was pressed and a number is awaited: the prompt is on the notice line and
    /// the terminal cursor stands on it, which is where a screen reader looks.
    pub fn rating_waits(&self) -> bool {
        self.rating.waiting
    }

    /// Whether a question stands alone on the notice line with the cursor on it: the rating prompt, or the question
    /// about a player that does not answer (#38). The line is drawn whole, with its keys, even in 40 columns.
    pub fn question_waits(&self) -> bool {
        self.rating.waiting || self.hang_asks() || self.play.asking_words()
    }

    /// The keys line's words for the rating keys, with the separator, or nothing while ratings are off.
    pub(super) fn rating_hint(&mut self) -> &'static str {
        self.marks_now();
        if self.rating.shown { "* 0-5 stars · " } else { "" }
    }

    /// A number key. False when the key is not one for ratings here, so the caller can leave it alone.
    pub(super) fn rate_key(&mut self, key: char) -> bool {
        let Some(pressed) = Stars::from_key(key) else { return false };
        if self.menu.is_some() || self.sheet.is_some() || self.page_over() {
            return false;
        }
        self.marks_now();
        if !self.rating.shown {
            self.notice = self.api.t("Ratings are turned off in the settings");
            return true;
        }
        let Some((id, title)) = self.rated_track() else {
            self.notice = self.api.t("Select a track to rate it");
            return true;
        };
        if id == 0 {
            // A file opened from outside (`:open`) has no row in the library to hold the stars.
            self.notice = self.api.t("Only tracks in the library can be rated");
            return true;
        }
        let want = self.stars(id).after(pressed);
        if self.api.rate_as("track", id, i32::from(want.count())) {
            self.marks = None;
            self.notice = format!("{}: {title}", self.said(want));
        } else {
            self.notice = self.api.t("The rating could not be saved");
        }
        true
    }

    /// Says a track was marked or unmarked as a favorite.
    pub(super) fn say_favorite(&mut self, title: &str, on: bool) {
        self.notice = format!("{}: {title}", if on { self.api.t("Favorite") } else { self.api.t("Not a favorite") });
    }

    /// The favorite key for what plays, with the answer said.
    pub(super) fn like_playing_said(&mut self) {
        if self.now.path.is_empty() && !self.radio_active() && !self.now.live {
            self.notice = self.api.t("Nothing is playing");
            return;
        }
        if self.radio_active() || self.now.live || (self.is_remote() && self.playing_id("").is_none()) {
            self.notice = self.api.t("Only tracks in the library can be marked");
            return;
        }
        let (done, was) = self.like_playing_now();
        if done {
            self.marks = None;
            let title = self.now.title.clone();
            self.say_favorite(&title, !was);
        } else if !self.now.path.is_empty() {
            self.notice = self.api.t("The favorite could not be saved");
        }
    }

    /// What the transport line says of the playing track: "3 stars · Favorite", empty when it is neither.
    pub fn playing_marks(&mut self) -> String {
        let Some((id, _)) = self.playing_track() else { return String::new() };
        self.marks_now();
        let mut parts = Vec::new();
        let stars = self.stars(id);
        if !stars.is_none() {
            parts.push(self.said(stars));
        }
        if self.marks.as_ref().is_some_and(|marks| marks.favorite("track", &id.to_string())) {
            parts.push(self.api.t("Favorite"));
        }
        parts.join(" \u{b7} ")
    }

    /// The rows the keys sheet adds for the rating keys, which are this program's and not in Chilpa's table.
    pub(super) fn rating_help(&mut self, lines: &mut Vec<(String, String)>) {
        self.marks_now();
        if self.rating.shown {
            lines.push((String::new(), self.api.t("Ratings")));
            lines.push(("* 0-5".into(), self.api.t("Set the rating; the same number again clears it")));
        }
    }
}

impl Default for RatingState {
    fn default() -> Self {
        RatingState { shown: false, playing: None, waiting: false, followed: None, every: FOLLOW }
    }
}
