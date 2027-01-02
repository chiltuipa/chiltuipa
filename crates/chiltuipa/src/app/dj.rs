//! `:dj` in the window: DJ mode of this window's own playback, or of the player it is a window of.
//! What DJ mode does to the queue is in `crate::dj`; here are its words and the song that is shown.

use super::{App, Playing};
use crate::dj::Dj;
use chilpa_chiltuipa_remote::Cmd;

impl App {
    /// `:dj`, `:dj on`, `:dj off`.
    pub(super) fn dj_command(&mut self, rest: &str) -> Result<(), String> {
        if !matches!(rest, "" | "on" | "off") {
            return Err(chilpa_i18n::t("Use :dj, :dj on or :dj off"));
        }
        if self.is_client() {
            // The player answers with a sentence of its own.
            let value = if rest.is_empty() { "toggle" } else { rest };
            return self.tell_tracked(vec![Cmd::Set { key: crate::dj::KEY.to_string(), value: value.to_string() }]).map(|_| ());
        }
        self.notice = self.dj.switch(&mut self.api, rest)?;
        Ok(())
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
        shown.path = heard.row.path;
        shown.title = heard.row.title;
        shown.artist = heard.row.artist;
        shown.album = heard.row.album;
        shown.artwork = heard.row.artwork_path;
        shown.seconds = heard.seconds.floor();
        shown.total = heard.total.floor();
        shown.bit_perfect = false;
        (shown.index, shown.count) = (place.saturating_sub(1), songs);
    }

    /// The song that is heard, when DJ mode of this window mixed it.
    pub(super) fn dj_heard(&self) -> Option<crate::dj::Heard> {
        let now = self.api.now_playing();
        if self.is_client() { None } else { self.dj.heard(now.index, now.seconds) }
    }

    /// What stands beside the song while DJ mode of this window is on.
    pub(super) fn dj_words(&self) -> Option<String> {
        Some(self.dj.words(self.api.now_playing().index)).filter(|words| !words.is_empty())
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
