//! The sleep timer and the A-B loop in words: what is shown beside the
//! transport, and the notices when either is set, cleared or ends.
//!
//! Invariants: the words are made from whole minutes (rounded up) and the
//! marks, so `timers_tick` says "changed" at most once a
//! minute for the timer and only when a mark moves for the loop; nothing here
//! asks for a redraw while both are idle. The timer runs in the facade's
//! `poll`, which forgets it when a queue ends, is stopped or a file is opened; the
//! listener's own is kept here (`chilpa_chiltuipa_timers::Sleep`), so music chosen after
//! `:sleep` is stopped as well. The end of the timer is `Chilpa::stop`, as the
//! stop key: files being read or written are not touched, the program stays open.
//! A network speaker may refuse that stop: it is told again, and named when it
//! never takes it ([`look_at_speaker`]).

use super::App;
use chilpa_api::Chilpa;
use chilpa_chiltuipa_timers::{left, Act, Left, Marks, Seen, Sleep, SpeakerStop, Told};
use std::time::Instant;

/// What was last put into words, to tell when it changed.
#[derive(Clone, Debug, Default)]
pub struct Timers {
    until: Sleep,
    /// The timer ended while something was typed or asked: said when that is over.
    /// The sentence for it.
    ended: Option<String>,
    /// The speaker that was told to stop at the end of the timer.
    speaker: SpeakerStop,
    played: bool,
    sleep: String,
    ab: String,
    stop_after: bool,
}

/// The facade's own stop went to this speaker, or none is chosen. From here on its answer is watched for; an error of
/// before does not count.
pub(crate) fn speaker_told(api: &mut Chilpa, stop: &mut SpeakerStop, now: Instant) -> Option<String> {
    let name = chilpa_chiltuipa_open::plain(&api.cast_destination()?, MAX_SPEAKER_NAME);
    stop.tell(name.clone(), now);
    forget_cast_error(api);
    Some(name)
}

/// A stopped speaker has no place to jump to: nothing is sent, and the facade lets its last error go.
fn forget_cast_error(api: &mut Chilpa) {
    if api.cast_destination().is_some() && !api.now_playing().playing {
        api.seek(0.0);
    }
}

/// Looks whether the speaker took the stop at the end of the timer, and tells it again when it refused. The sentence
/// for the listener when it never took it.
pub(crate) fn look_at_speaker(api: &mut Chilpa, stop: &mut SpeakerStop, now: Instant) -> Option<String> {
    if !stop.is_waiting() {
        return None;
    }
    let (playing, failed) = { let now = api.now_playing(); (now.playing, !now.error.is_empty()) };
    // Chilpa forgets what a Chromecast plays with the first stop, whatever it answered: a second one is not sent.
    let deaf = failed && (api.cast_destination().is_none() || cast_is_chromecast(api));
    match stop.look(now, Seen { playing, failed, deaf }) {
        Told::Rest => None,
        Told::Again => {
            api.stop();
            forget_cast_error(api);
            None
        }
        Told::Refused(name) => {
            forget_cast_error(api);
            Some(chilpa_i18n::t_args("The speaker \"{}\" did not confirm the stop. It may still play.", &[&name]))
        }
    }
}

fn cast_is_chromecast(api: &Chilpa) -> bool {
    serde_json::from_str::<serde_json::Value>(&api.cast_json()).is_ok_and(|cast| cast["icon"] == "cast")
}

/// The longest name of a speaker in a notice.
const MAX_SPEAKER_NAME: usize = 80;

impl App {
    /// Whether "stop after this track" is armed, in this window or in the background player.
    pub fn stop_after_on(&self) -> bool {
        if let super::Playback::Remote(r) = &self.playback {
            r.player.model().stop_after
        } else {
            crate::station::is_last(&self.api)
        }
    }

    /// The facts for the transport line: "sleep 12 min left", "loop 1:05 to 2:10", "Stop after track".
    pub fn timers_text(&self) -> Vec<String> {
        let mut out: Vec<String> = [&self.timers.sleep, &self.timers.ab].into_iter().filter(|s| !s.is_empty()).cloned().collect();
        if self.stop_after_on() {
            out.push(self.api.t("Stop after track"));
        }
        out
    }

    /// Reads the timer and the loop. True when their words changed, or when
    /// the timer ran out (which is said in the notice line).
    pub(super) fn timers_tick(&mut self) -> bool {
        match self.timers.until.look(Instant::now(), self.api.sleep_timer_remaining()) {
            Act::Rest => {}
            Act::Again(left) => self.set_sleep_timer(Some(left)),
            // Also when the facade stopped already: something may have been started in the same moment.
            Act::Stop => {
                // A station has a session of its own with the speaker, which ends with it.
                let (played, station) = (self.timers.played || self.now.playing, self.radio.cast_active());
                self.stop_playing();
                let speaker = if station { None } else { speaker_told(&mut self.api, &mut self.timers.speaker, Instant::now()) };
                self.timers.ended = Some(match speaker {
                    Some(name) => self.api.t_args("Sleep timer ended, \"{}\" was told to stop", &[&name]),
                    None if played => self.api.t("Sleep timer ended, playback stopped"),
                    None => self.api.t("Sleep timer ended"),
                });
            }
        }
        if self.timers.speaker.is_waiting() {
            let refused = look_at_speaker(&mut self.api, &mut self.timers.speaker, Instant::now());
            let error = self.api.now_playing().error.clone();
            // The speaker is told again, or named: the engine's own sentence would stand before that.
            if refused.is_some() || error.is_empty() {
                self.chilpa_said = error;
                self.now.error.clear();
            }
            self.timers.ended = refused.or(self.timers.ended.take());
        }
        let remaining = self.api.sleep_timer_remaining().map(|d| d.as_secs());
        let sleep = remaining.map(|s| self.sleep_words(s)).unwrap_or_default();
        let marks = Marks::from_state(self.api.ab_state());
        let ab = self.loop_words(marks);
        let stop_after = self.stop_after_on();
        let (typing, loop_gone) = (self.busy_typing(), ab.is_empty() && !self.timers.ab.is_empty());
        let stop_after_done = !stop_after && self.timers.stop_after && !self.now.playing && self.timers.played;
        let changed = sleep != self.timers.sleep || ab != self.timers.ab || stop_after != self.timers.stop_after;
        self.timers.sleep = sleep;
        self.timers.ab = ab;
        self.timers.stop_after = stop_after;
        self.timers.played = self.now.playing;
        if let Some(said) = self.timers.ended.take_if(|_| !typing) {
            self.notice = said;
            return true;
        }
        if stop_after_done && !typing {
            self.notice = self.api.t("Stopped after track");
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
            Some("end") => self.stop_after_action(Some("on")),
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
        match marks.clocks() {
            Some((a, None)) => self.api.tf("loop from {}, waiting for its end", "loop from {}, waiting for its end", 1, &[&a]),
            Some((a, Some(b))) => self.api.tf("loop {} to {}", "loop {} to {}", 1, &[&a, &b]),
            None => String::new(),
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
            Some("end") => self.stop_after_action(Some("on")),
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

    /// Usage message for `:stopafter`, shared with command parsing.
    pub(super) fn stop_after_usage(&self) -> String {
        self.api.t("Use :stopafter, :stopafter on or :stopafter off")
    }

    /// `:stopafter [on|off]`, `:sleep end`, or `playback.stopAfter`: stops cleanly after the current
    /// track finishes, keeps the queue intact, and resets automatically once stopped.
    pub(super) fn stop_after_action(&mut self, argument: Option<&str>) {
        let on = match argument.map(str::trim) {
            None | Some("") => !self.stop_after_on(),
            Some("on") => true,
            Some("off") => false,
            Some(_) => {
                self.notice = self.stop_after_usage();
                return;
            }
        };
        if self.is_remote() {
            if on && !self.now.playing {
                self.notice = chilpa_i18n::t("Nothing is playing");
                return;
            }
            self.tell(vec![chilpa_chiltuipa_remote::Cmd::StopAfter { on }]);
            self.timers.stop_after = on;
            self.notice = if on { self.api.t("Stop after track on") } else { self.api.t("Stop after track off") };
            return;
        }
        if on {
            let now = self.api.now_playing();
            if !now.playing {
                self.notice = chilpa_i18n::t("Nothing is playing");
                return;
            }
            self.api.set_stop_after(Some(now.index));
            self.timers.stop_after = true;
            self.notice = self.api.t("Stop after track on");
        } else {
            self.api.set_stop_after(None);
            self.timers.stop_after = false;
            self.notice = self.api.t("Stop after track off");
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
