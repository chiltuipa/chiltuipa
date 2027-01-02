//! DJ mode in the window: `:dj` and its page, for this window's own playback or for the player it is a window of.
//! What DJ mode does to the queue is in `crate::dj`; here are the words, the page and the song that is shown.
//!
//! Invariants: the page only reads (`Coming`) and asks (`Dj::switch`, or the same word to the player); each line of it is a
//! row that the cursor can stand on, so a screen reader can read it again; nothing on it counts down for a screen reader.

use super::{App, Playing};
use crate::dj::{Coming, Dj, Wish};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use chilpa_chiltuipa_remote::Cmd;
use chilpa_chiltuipa_timers::clock;

/// The open page.
#[derive(Default)]
pub struct DjPage {
    pub coming: Coming,
    /// The lines as they were drawn: a long sentence takes more than one.
    pub lines: Vec<String>,
    pub cursor: usize,
    pub top: usize,
}

impl App {
    /// `:dj` switches DJ mode on and opens its page; with a word it switches or says what the listener wants of the next change.
    pub(super) fn dj_command(&mut self, rest: &str) -> Result<(), String> {
        match rest {
            "" => {
                self.open_dj();
                if !self.dj_coming().on {
                    if let Err(why) = self.dj_ask("on") {
                        self.notice = why;
                    }
                    self.dj_page_tick();
                }
                Ok(())
            }
            "on" | "off" => self.dj_ask(rest),
            _ if Wish::named(rest).is_some() => self.dj_ask(rest),
            _ => Err(crate::dj::usage()),
        }
    }

    /// Asks this window's DJ mode or the player's.
    fn dj_ask(&mut self, value: &str) -> Result<(), String> {
        if self.is_client() {
            // The player answers with a sentence of its own.
            return self.tell_tracked(vec![Cmd::Set { key: crate::dj::KEY.to_string(), value: value.to_string() }]).map(|_| ());
        }
        self.notice = self.dj.switch(&mut self.api, value)?;
        Ok(())
    }

    /// What DJ mode does next, here or in the player.
    fn dj_coming(&self) -> Coming {
        match self.remote_sound() {
            Some(sound) => Coming::from(*sound.dj),
            None => self.dj.coming(&self.api),
        }
    }

    pub fn open_dj(&mut self) {
        if self.dj_page.is_some() && self.sheet.is_none() {
            return;
        }
        self.close_pages();
        self.notice.clear();
        self.dj_page = Some(DjPage { coming: self.dj_coming(), ..DjPage::default() });
    }

    /// Reads again what comes while the page is open. True when it is something else now.
    pub(super) fn dj_page_tick(&mut self) -> bool {
        if self.dj_page.is_none() {
            return false;
        }
        let coming = self.dj_coming();
        let Some(page) = &mut self.dj_page else { return false };
        let changed = page.coming != coming;
        page.coming = coming;
        changed
    }

    /// What the page says, a sentence each.
    pub(crate) fn dj_sentences(&self) -> Vec<String> {
        let Some(DjPage { coming, .. }) = &self.dj_page else { return Vec::new() };
        if !coming.on {
            return vec![chilpa_i18n::t("DJ mode is off. :dj switches it on.")];
        }
        if !self.now.playing {
            return vec![chilpa_i18n::t("Nothing is playing")];
        }
        let song = |title: &str, artist: &str| if artist.is_empty() { title.to_string() } else { chilpa_i18n::t_args("{} by {}", &[title, artist]) };
        let mut said = vec![chilpa_i18n::t_args("Playing: {}", &[&song(&self.now.title, &self.now.artist)])];
        if coming.title.is_empty() {
            said.push(chilpa_i18n::t("Nothing is planned. There may be no next song, or one that cannot be mixed."));
            return said;
        }
        said.push(chilpa_i18n::t_args("Next: {}", &[&song(&coming.title, &coming.artist)]));
        if coming.preparing {
            said.push(chilpa_i18n::t("The next song is being prepared."));
        } else if let Some(at) = coming.at {
            let left = at - self.now.seconds;
            // A line that counts down would be read out again and again.
            said.push(if self.reader.on || left <= 0.0 {
                chilpa_i18n::t_args("Change at {}: {}", &[&clock(at), &coming.how])
            } else {
                chilpa_i18n::t_args("Change at {}, in {}: {}", &[&clock(at), &clock(left), &coming.how])
            });
        } else {
            said.push(coming.how.clone());
        }
        if !coming.why.is_empty() {
            said.push(chilpa_i18n::t_args("Why: {}", &[&coming.why]));
        }
        said
    }

    pub(super) fn dj_key(&mut self, event: KeyEvent) {
        let room = self.room.max(1);
        let Some(page) = &mut self.dj_page else { return };
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        let last = page.lines.len().saturating_sub(1);
        let word = match event.code {
            KeyCode::Down => return page.cursor = (page.cursor + 1).min(last),
            KeyCode::Up => return page.cursor = page.cursor.saturating_sub(1),
            KeyCode::PageDown => return page.cursor = (page.cursor + room).min(last),
            KeyCode::PageUp => return page.cursor = page.cursor.saturating_sub(room),
            KeyCode::Home => return page.cursor = 0,
            KeyCode::End => return page.cursor = last,
            _ if event.kind != KeyEventKind::Press => return,
            KeyCode::Esc => return self.dj_page = None,
            KeyCode::Char('o') => if page.coming.on { "off" } else { "on" },
            KeyCode::Char('c') => "now",
            KeyCode::Char('w') => "later",
            KeyCode::Char('a') => "other",
            KeyCode::Char('x') => "skip",
            _ => return,
        };
        self.notice.clear();
        if let Err(why) = self.dj_ask(word) {
            self.notice = why;
        }
        self.dj_page_tick();
    }

    /// One look of DJ mode, after the facade was polled. True when the rows of the queue changed.
    pub(super) fn dj_tick(&mut self) -> bool {
        if self.is_client() {
            return false;
        }
        let turn = self.dj.tick(&mut self.api);
        if let Some(said) = turn.said {
            self.notice = said;
        }
        turn.changed
    }

    /// Shows the song that is heard instead of the file DJ mode made of it.
    pub(super) fn dj_shown(&self, shown: &mut Playing) {
        let Some(heard) = self.dj_heard() else { return };
        let (place, songs) = self.queue_place();
        heard.show(shown);
        (shown.index, shown.count) = (place.saturating_sub(1), songs);
    }

    /// The song that is heard, when DJ mode of this window mixed it.
    pub(super) fn dj_heard(&self) -> Option<crate::dj::Heard> {
        let now = self.api.now_playing();
        if self.is_client() { None } else { self.dj.heard(now.index, now.seconds) }
    }

    /// What stands beside the song while DJ mode is on, here or in the player.
    pub(super) fn dj_words(&self) -> Option<String> {
        let words = match self.remote_sound() {
            Some(sound) => Coming::from(*sound.dj).words(),
            None => self.dj.words(self.api.now_playing().index, self.api.now_playing().seconds),
        };
        Some(words).filter(|words| !words.is_empty())
    }

    /// DJ mode for the player this window leaves its music to.
    pub fn take_dj(&mut self) -> Dj {
        std::mem::take(&mut self.dj)
    }

    /// Before the window ends with its music: the queue that is saved has the listener's songs in it.
    pub fn leave_dj(&mut self) {
        self.dj.leave(&mut self.api);
    }
}
