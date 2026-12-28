//! The sleep timer and the A-B loop in words: what is shown beside the
//! transport, and the notices when either is set, cleared or ends.
//!
//! Invariants: the words are made from whole minutes (rounded up) and whole
//! seconds of the marks, so `timers_tick` says "changed" at most once a
//! minute for the timer and only when a mark moves for the loop; nothing here
//! asks for a redraw while both are idle. The timer runs in the facade's
//! `poll`, which forgets it when a queue ends, is stopped or a file is opened; the
//! listener's own is kept here (`chilpa_chiltuipa_timers::Sleep`), so music chosen after
//! `:sleep` is stopped as well. The end of the timer is `Chilpa::stop`, as the
//! stop key: files being read or written are not touched, the program stays open.

use super::App;
use chilpa_chiltuipa_timers::{clock, left, Act, Left, Marks, Sleep};

/// What was last put into words, to tell when it changed.
#[derive(Clone, Debug, Default)]
pub struct Timers {
    until: Sleep,
    /// The timer ended while something was typed or asked: said when that is over.
    /// With whether something played until then.
    ended: Option<bool>,
    played: bool,
    sleep: String,
    ab: String,
}

impl App {
    /// The facts for the transport line: "sleep 12 min left", "loop 1:05 to 2:10".
    pub fn timers_text(&self) -> Vec<String> {
        [&self.timers.sleep, &self.timers.ab].into_iter().filter(|s| !s.is_empty()).cloned().collect()
    }

    /// Reads the timer and the loop. True when their words changed, or when
    /// the timer ran out (which is said in the notice line).
    pub(super) fn timers_tick(&mut self) -> bool {
        match self.timers.until.look(std::time::Instant::now(), self.api.sleep_timer_remaining()) {
            Act::Rest => {}
            Act::Again(left) => self.set_sleep_timer(Some(left)),
            // Also when the facade stopped already: something may have been started in the same moment.
            Act::Stop => {
                self.timers.ended = Some(self.timers.played || self.now.playing);
                self.stop_playing();
            }
        }
        let remaining = self.api.sleep_timer_remaining().map(|d| d.as_secs());
        let sleep = remaining.map(|s| self.sleep_words(s)).unwrap_or_default();
        let marks = Marks::from_state(self.api.ab_state());
        let ab = self.loop_words(marks);
        let (typing, loop_gone) = (self.busy_typing(), ab.is_empty() && !self.timers.ab.is_empty());
        let changed = sleep != self.timers.sleep || ab != self.timers.ab;
        self.timers.sleep = sleep;
        self.timers.ab = ab;
        self.timers.played = self.now.playing;
        if let Some(played) = self.timers.ended.take_if(|_| !typing) {
            self.notice = if played { self.api.t("Sleep timer ended, playback stopped") } else { self.api.t("Sleep timer ended") };
            return true;
        }
        // Another track, or a jump out of it, ends a loop by itself.
        if loop_gone && !typing {
            self.notice = self.api.t("Loop off");
        }
        changed
    }

    /// In a window of a background player the timer is the player's: it is set there and says nothing of its time yet.
    fn sleep_action_remote(&mut self, argument: Option<&str>) {
        match argument.map(str::trim) {
            None => self.notice = self.api.t("Use :sleep 30 to stop playback after 30 minutes, :sleep off to take it back"),
            Some("off") => {
                self.sleep_in(0);
                self.notice = self.api.t("Sleep timer off");
            }
            Some(minutes) => {
                self.sleep_in(minutes.parse().unwrap_or(0));
                self.notice = self.api.t("The background player stops the music when the time is up; its time left is not shown here yet");
            }
        }
    }

    fn sleep_words(&self, seconds: u64) -> String {
        let (api, shown) = (&self.api, |n: u64| n.to_string());
        match left(seconds) {
            Left::Seconds => api.t("sleep ending"),
            Left::Minutes(m) => api.tf("sleep {} min left", "sleep {} min left", m as i64, &[&shown(m)]),
            Left::Hours(h, m) => api.tf("sleep {} h {} min left", "sleep {} h {} min left", h as i64, &[&shown(h), &shown(m)]),
        }
    }

    fn loop_words(&self, marks: Marks) -> String {
        match marks.whole() {
            (1, a, _) => self.api.tf("loop from {}, waiting for its end", "loop from {}, waiting for its end", 1, &[&clock(a as f64)]),
            (2, a, b) => self.api.tf("loop {} to {}", "loop {} to {}", 1, &[&clock(a as f64), &clock(b as f64)]),
            _ => String::new(),
        }
    }

    /// `:sleep N`, `:sleep off`. A timer is the facade's; an unusable number was
    /// already refused by the command line.
    pub(super) fn sleep_action(&mut self, argument: Option<&str>) {
        if self.is_remote() {
            return self.sleep_action_remote(argument);
        }
        match argument.map(str::trim) {
            None if !self.timers.until.is_on() => self.notice = self.api.t("Use :sleep 30 to stop playback after 30 minutes, :sleep off to take it back"),
            None => self.notice = self.timers.sleep.clone(),
            Some("off") => {
                self.timers.until.off();
                self.set_sleep_timer(None);
                self.timers_tick();
                self.notice = self.api.t("Sleep timer off");
            }
            Some(minutes) => {
                self.sleep_in(minutes.parse().unwrap_or(0));
                self.timers_tick();
                self.notice = self.timers.sleep.clone();
            }
        }
    }

    /// The A-B loop key or `:loop a|b|off`. The facade's command line has
    /// already marked for the command; a key marks the next step here:
    /// start, end, then clear.
    pub(super) fn loop_action(&mut self, argument: Option<&str>) {
        if self.is_remote() {
            self.notice = self.api.t("The loop is not in the background player yet");
            return;
        }
        let before = self.api.ab_state().0;
        if argument.is_none() {
            match self.api.ab_state().0 {
                2 => self.loop_clear(),
                _ => self.loop_mark(),
            }
        }
        self.timers_tick();
        self.notice = match Marks::from_state(self.api.ab_state()) {
            // The facade marks nothing without a playing track of known length, or on another device; `:loop a` is refused in the command line itself.
            Marks::None if argument.is_none() && before == 0 => self.api.t("A loop needs a playing track whose length is known"),
            Marks::None => self.api.t("Loop off"),
            marks => self.loop_words(marks),
        };
    }
}

#[cfg(test)]
mod tests {
    use chilpa_chiltuipa_timers::{left, Left};

    #[test]
    fn the_last_minute_is_one_phrase() {
        assert_eq!(left(1), left(60));
        assert_eq!(left(0), Left::Seconds);
    }
}
