//! Why the music stopped when the output went away (#38).
//!
//! Chilpa pauses playback when the output it plays to disappears (a USB DAC pulled out) and, in the runs
//! made for this, said nothing about it: no routing decision and no error. A window that is open then,
//! or comes back later, saw only "Paused". This watch says why, from what the player can see itself: the
//! mode went from Playing to Paused without a command of ours, and the chosen output, which was in the
//! list of outputs before, is no longer in it.
//!
//! It guesses nothing. A pause that somebody asked for (a command of this player in the last two
//! seconds), a changed output, a list that has not answered yet, an empty list and an output the list
//! never held (a file) all say nothing. The list can lag behind the pause, so the watch looks for eight
//! seconds after the change. It never starts or moves playback: it only makes a sentence.

use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::state::Mode;

/// How long after a change from Playing to Paused the list of outputs may still catch up.
const WATCH: Duration = Duration::from_secs(8);
/// A change this soon after a command of ours is that command's.
pub const ASKED: Duration = Duration::from_secs(2);
/// Upper bound on an output label shown in the bar or log.
const MAX_LABEL: usize = 80;

/// What the engine sees at one look.
pub struct Look<'a> {
    pub now: Instant,
    pub mode: Mode,
    /// The place in the song, in whole seconds.
    pub seconds: u64,
    /// The id of the output playback goes to.
    pub chosen: &'a str,
    /// Whether the outputs have been listed at least once, and that listing is not failing.
    pub listed: bool,
    /// The outputs as listed: id and label.
    pub outputs: &'a [(String, String)],
    /// Whether a command of ours was run within [`ASKED`].
    pub asked: bool,
}

struct Gone {
    label: String,
    seconds: u64,
}

#[derive(Default)]
pub struct OutputWatch {
    chosen: String,
    /// The label of the chosen output while it was last in the list; none if it never was.
    label: Option<String>,
    before: Option<Mode>,
    paused_at: u64,
    watch_until: Option<Instant>,
    gone: Option<Gone>,
}

fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl OutputWatch {
    /// Looks once; the sentence to show while the output is gone, if there is one.
    pub fn look(&mut self, look: &Look) -> Option<String> {
        // Chilpa puts another output in the chosen one's place when the one it played to goes away (and says so
        // itself), in the very look that sees the pause or after it: that is no choice, the watch stays with the
        // output that went. A choice somebody made (a command of ours), or one made while the music plays or stands, is.
        let stand_in = look.mode == Mode::Paused && !look.asked && (self.before == Some(Mode::Playing) || self.watch_until.is_some() || self.gone.is_some());
        if look.chosen != self.chosen && (self.chosen.is_empty() || !stand_in) {
            *self = OutputWatch { chosen: look.chosen.to_string(), before: self.before, ..Default::default() };
        }
        let chosen = self.chosen.clone();
        let usable = look.listed && !look.outputs.is_empty() && !chosen.is_empty();
        let here = usable && look.outputs.iter().any(|(id, _)| *id == chosen);
        if here {
            self.label = look.outputs.iter().find(|(id, _)| *id == chosen).map(|(_, l)| chilpa_chiltuipa_open::plain(l, MAX_LABEL));
        }
        let was_playing = self.before == Some(Mode::Playing);
        self.before = Some(look.mode);
        if look.mode != Mode::Paused {
            self.watch_until = None;
            self.gone = None;
            return None;
        }
        if was_playing && !look.asked {
            self.watch_until = Some(look.now + WATCH);
            self.paused_at = look.seconds;
        }
        if let Some(until) = self.watch_until {
            if look.now > until {
                self.watch_until = None;
            } else if usable && !here && self.label.is_some() {
                let label = self.label.clone().unwrap_or_default();
                self.gone = Some(Gone { label, seconds: self.paused_at });
                self.watch_until = None;
            }
        }
        let gone = self.gone.as_ref()?;
        let time = clock(gone.seconds);
        Some(if here {
            chilpa_i18n::t_args("The output {} is back. Still paused at {}.", &[&gone.label, &time])
        } else {
            chilpa_i18n::t_args("The output {} is gone. Paused at {}.", &[&gone.label, &time])
        })
    }

    /// Whether the list of outputs should be kept current: while the watch waits for it to catch up, and
    /// while the sentence stands (to say when the output is back). The list does not look again by itself.
    pub fn watching(&self) -> bool {
        self.watch_until.is_some() || self.gone.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outs(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter().map(|i| (i.to_string(), format!("Label of {i}"))).collect()
    }

    struct Rig {
        w: OutputWatch,
        t: Instant,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { w: OutputWatch::default(), t: Instant::now() }
        }
        fn at(&mut self, ms: u64, mode: Mode, secs: u64, chosen: &str, list: (bool, &[&str]), asked: bool) -> Option<String> {
            let (listed, ids) = list;
            let o = outs(ids);
            self.w.look(&Look { now: self.t + Duration::from_millis(ms), mode, seconds: secs, chosen, listed, outputs: &o, asked })
        }
    }

    #[test]
    fn the_output_going_away_while_playing_says_so_once_with_the_place() {
        let mut r = Rig::new();
        assert_eq!(r.at(0, Mode::Playing, 130, "dac", (true, &["dac", "int"]), false), None);
        assert_eq!(r.at(250, Mode::Paused, 133, "dac", (true, &["int"]), false).as_deref(), Some("The output Label of dac is gone. Paused at 2:13."));
        // It stays while paused, and never turns into a start.
        assert_eq!(r.at(5000, Mode::Paused, 133, "dac", (true, &["int"]), false).as_deref(), Some("The output Label of dac is gone. Paused at 2:13."));
    }

    #[test]
    fn a_list_that_lags_behind_the_pause_is_waited_for() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac", "int"]), false);
        assert_eq!(r.at(250, Mode::Paused, 5, "dac", (true, &["dac", "int"]), false), None);
        assert!(r.w.watching());
        assert!(r.at(1500, Mode::Paused, 5, "dac", (true, &["int"]), false).is_some());
    }

    #[test]
    fn it_says_when_the_output_is_back_and_still_does_not_play() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 3725, "dac", (true, &["dac"]), false);
        r.at(250, Mode::Paused, 3725, "dac", (true, &["int"]), false);
        assert_eq!(r.at(9000, Mode::Paused, 3725, "dac", (true, &["dac", "int"]), false).as_deref(), Some("The output Label of dac is back. Still paused at 1:02:05."));
    }

    #[test]
    fn nothing_is_said_when_somebody_paused() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
        // The output is gone at the time of the pause, but the pause was asked for.
        assert_eq!(r.at(250, Mode::Paused, 5, "dac", (true, &["int"]), true), None);
        assert_eq!(r.at(3000, Mode::Paused, 5, "dac", (true, &["int"]), false), None);
    }

    #[test]
    fn nothing_is_said_while_the_output_is_there_or_the_list_cannot_be_trusted() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
        assert_eq!(r.at(250, Mode::Paused, 5, "dac", (true, &["dac"]), false), None);
        for (listed, ids) in [(false, vec![]), (true, vec![]), (false, vec!["int"])] {
            let mut r = Rig::new();
            r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
            assert_eq!(r.at(250, Mode::Paused, 5, "dac", (listed, &ids), false), None, "listed {listed} outputs {ids:?}");
        }
    }

    #[test]
    fn an_output_the_list_never_held_is_not_called_gone() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "file:capture", (true, &["int"]), false);
        assert_eq!(r.at(250, Mode::Paused, 5, "file:capture", (true, &["int"]), false), None);
    }

    #[test]
    fn another_output_chosen_or_playing_again_takes_the_sentence_away() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
        assert!(r.at(250, Mode::Paused, 5, "dac", (true, &["int"]), false).is_some());
        assert_eq!(r.at(500, Mode::Paused, 5, "int", (true, &["int"]), true), None);
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
        assert!(r.at(250, Mode::Paused, 5, "dac", (true, &["int"]), false).is_some());
        assert_eq!(r.at(500, Mode::Playing, 5, "dac", (true, &["int"]), false), None);
        assert_eq!(r.at(750, Mode::Paused, 6, "dac", (true, &["int"]), true), None);
    }

    #[test]
    fn chilpas_stand_in_for_the_missing_output_is_no_choice_but_a_choice_made_here_is() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac", "sys"]), false);
        assert!(r.at(250, Mode::Paused, 5, "dac", (true, &["sys"]), false).is_some());
        // Chilpa names another output in its place: the sentence stays, about the one that went.
        assert_eq!(r.at(900, Mode::Paused, 5, "sys", (true, &["sys"]), false).as_deref(), Some("The output Label of dac is gone. Paused at 0:05."));
        // The output comes back while the stand-in is chosen.
        assert!(r.at(3000, Mode::Paused, 5, "sys", (true, &["dac", "sys"]), false).unwrap().contains("is back"));
        // Somebody chooses an output: the sentence goes.
        assert_eq!(r.at(4000, Mode::Paused, 5, "sys", (true, &["dac", "sys"]), true), None);
    }

    #[test]
    fn chilpa_putting_system_in_the_place_at_the_moment_of_the_pause_keeps_the_output_that_went() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 10, "dac", (true, &["dac", "sys"]), false);
        // The same look sees the pause, the stand-in as the choice and the list without the output.
        assert_eq!(r.at(250, Mode::Paused, 10, "sys", (true, &["sys"]), false).as_deref(), Some("The output Label of dac is gone. Paused at 0:10."));
        // Chilpa lists the output a moment later than the pause.
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 10, "dac", (true, &["dac", "sys"]), false);
        assert_eq!(r.at(250, Mode::Paused, 10, "sys", (true, &["dac", "sys"]), false), None);
        assert!(r.at(1500, Mode::Paused, 10, "sys", (true, &["sys"]), false).unwrap().contains("dac is gone"));
    }

    #[test]
    fn a_change_of_output_by_the_listener_or_system_chosen_says_nothing() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 10, "dac", (true, &["dac", "sys"]), false);
        assert_eq!(r.at(250, Mode::Playing, 11, "sys", (true, &["dac", "sys"]), true), None);
        assert_eq!(r.at(500, Mode::Paused, 12, "sys", (true, &["dac", "sys"]), false), None);
        assert_eq!(r.at(9000, Mode::Paused, 12, "sys", (true, &["dac", "sys"]), false), None);
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 10, "sys", (true, &["sys"]), false);
        assert_eq!(r.at(250, Mode::Paused, 10, "sys", (true, &[]), false), None);
    }

    #[test]
    fn a_pause_long_after_the_change_is_not_blamed_on_the_output() {
        let mut r = Rig::new();
        r.at(0, Mode::Playing, 5, "dac", (true, &["dac"]), false);
        r.at(250, Mode::Paused, 5, "dac", (true, &["dac"]), false);
        // The list shows the output gone only after the eight seconds: no sentence (the user may have unplugged later).
        assert_eq!(r.at(12000, Mode::Paused, 5, "dac", (true, &["int"]), false), None);
    }

    #[test]
    fn switching_to_a_headset_and_back_while_playing_says_nothing_and_tracks_the_new_device() {
        let mut r = Rig::new();
        assert_eq!(r.at(0, Mode::Playing, 12, "speakers", (true, &["speakers", "bt"]), false), None);
        // System default moves to the Bluetooth headset while playback continues.
        assert_eq!(r.at(300, Mode::Playing, 12, "bt", (true, &["speakers", "bt"]), false), None);
        // System default moves back to the speakers while playback continues.
        assert_eq!(r.at(600, Mode::Playing, 13, "speakers", (true, &["speakers", "bt"]), false), None);
        // Moves to the headset again, then the headset disappears: the notice names `bt`, not `speakers`.
        assert_eq!(r.at(900, Mode::Playing, 14, "bt", (true, &["speakers", "bt"]), false), None);
        assert_eq!(
            r.at(1200, Mode::Paused, 14, "speakers", (true, &["speakers"]), false).as_deref(),
            Some("The output Label of bt is gone. Paused at 0:14.")
        );
        // Headset reconnects: stays paused and reports it is back.
        assert_eq!(
            r.at(2000, Mode::Paused, 14, "speakers", (true, &["speakers", "bt"]), false).as_deref(),
            Some("The output Label of bt is back. Still paused at 0:14.")
        );
    }

    #[test]
    fn control_characters_and_long_output_labels_are_sanitized() {
        let mut w = OutputWatch::default();
        let t = Instant::now();
        let hostile = vec![("bt".to_string(), format!("\u{1b}[31mHeadset\u{202e}\u{7} {}", "x".repeat(120)))];
        let stay = vec![("int".to_string(), "Speakers".to_string())];
        assert_eq!(w.look(&Look { now: t, mode: Mode::Playing, seconds: 7, chosen: "bt", listed: true, outputs: &hostile, asked: false }), None);
        let msg = w.look(&Look { now: t + Duration::from_millis(300), mode: Mode::Paused, seconds: 7, chosen: "bt", listed: true, outputs: &stay, asked: false }).unwrap();
        assert!(!msg.chars().any(char::is_control), "control char leaked: {msg:?}");
        assert!(!msg.contains('\u{202e}'), "bidi override leaked: {msg:?}");
        assert!(msg.starts_with("The output [31mHeadset "), "{msg:?}");
        assert!(msg.contains("…. Paused at 0:07.") || msg.contains("… is gone. Paused at 0:07."), "{msg:?}");
        assert!(msg.ends_with(" is gone. Paused at 0:07."), "{msg:?}");
    }
}
