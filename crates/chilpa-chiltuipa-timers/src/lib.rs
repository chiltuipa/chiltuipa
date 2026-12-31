//! The sleep timer and the A-B loop as short facts for the status line.
//!
//! Invariants: the time left changes at most once a minute, so a line that
//! shows it is redrawn once a minute and is quiet in between; a timer that has
//! run out is `Left::Seconds`, never "0 min"; a clock never wraps; a speaker
//! is told to stop again only while nothing plays.

use std::time::{Duration, Instant};

/// What is left of a sleep timer, in the unit the line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Nothing left: it is about to stop.
    Seconds,
    /// A whole number of minutes, rounded up: 1 to 59.
    Minutes(u64),
    /// Hours and the minutes beyond them (minutes 0 to 59).
    Hours(u64, u64),
}

/// The time left, from whole seconds. Rounded up to the minute, so 61 s is 2 min.
pub fn left(seconds: u64) -> Left {
    if seconds == 0 {
        return Left::Seconds;
    }
    let minutes = seconds.div_ceil(60);
    if minutes < 60 { Left::Minutes(minutes) } else { Left::Hours(minutes / 60, minutes % 60) }
}

/// The listener's timer, held by the frontend beside the facade's. The facade lets its timer go whenever
/// a queue ends, is stopped or a file is opened; the listener asked for quiet at a time, whatever is chosen until
/// then, so the frontend sets it again and, when the time comes, sees to the stop itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sleep {
    until: Option<Instant>,
}

/// What the frontend does after a look at the timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Nothing: no timer, or the facade has it.
    Rest,
    /// The facade let the timer go early: set it again to this.
    Again(Duration),
    /// The time has come: playback is stopped (again), whatever the facade did.
    Stop,
}

impl Sleep {
    /// A look at the timer: `facade` is what is left of the facade's own, none when it has none.
    pub fn look(&mut self, now: Instant, facade: Option<Duration>) -> Act {
        match (facade, self.until) {
            (Some(left), _) => {
                self.until = now.checked_add(left);
                Act::Rest
            }
            (None, None) => Act::Rest,
            (None, Some(until)) if until <= now => {
                self.until = None;
                Act::Stop
            }
            (None, Some(until)) => Act::Again(until - now),
        }
    }

    /// The listener takes the timer back.
    pub fn off(&mut self) {
        self.until = None;
    }

    pub fn is_on(&self) -> bool {
        self.until.is_some()
    }
}

/// How long a stop may go unanswered before silence counts as consent. A speaker has ten seconds for its answer and
/// Chilpa asks a second time by itself, so a stop fails after 20 seconds. At the end of the timer a window sends a stop
/// after Chilpa's own; the two are worked off one after the other, and only the error of the second is heard, after 40
/// seconds. The rest is room: a question about the speaker's state that is under way takes up to ten seconds.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(50);

/// How often a speaker that refused is told again.
const TOLD_AGAIN: u8 = 2;

/// The stop a speaker was told when the sleep timer ended. The facade sends it and goes on as if it had happened; a
/// speaker that refuses it or does not answer comes back later as an error.
#[derive(Clone, Debug, Default)]
pub struct SpeakerStop {
    /// The speaker's name, when it was told, and how often it may be told again.
    told: Option<(String, Instant, u8)>,
}

/// What the frontend sees of the speaker at a look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Something plays: it was started since.
    pub playing: bool,
    /// The facade has an error.
    pub failed: bool,
    /// The speaker is gone, or takes no second stop.
    pub deaf: bool,
}

/// What the frontend does after a look at the speaker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Rest,
    /// It refused: tell it again.
    Again,
    /// This speaker never took the stop: the listener is told.
    Refused(String),
}

impl SpeakerStop {
    /// The speaker was told to stop.
    pub fn tell(&mut self, name: String, now: Instant) {
        self.told = Some((name, now, TOLD_AGAIN));
    }

    pub fn is_waiting(&self) -> bool {
        self.told.is_some()
    }

    pub fn look(&mut self, now: Instant, seen: Seen) -> Told {
        let Some((name, since, left)) = &mut self.told else { return Told::Rest };
        if seen.failed && !seen.playing {
            if seen.deaf || *left == 0 {
                let name = std::mem::take(name);
                self.told = None;
                return Told::Refused(name);
            }
            (*since, *left) = (now, *left - 1);
            return Told::Again;
        }
        if seen.playing || now.saturating_duration_since(*since) >= ANSWER_WITHIN {
            self.told = None;
        }
        Told::Rest
    }
}

/// A position as `m:ss`, or `h:mm:ss` from an hour on.
pub fn clock(seconds: f64) -> String {
    let whole = if seconds.is_finite() && seconds > 0.0 { seconds as u64 } else { 0 };
    let (h, m, s) = (whole / 3600, whole % 3600 / 60, whole % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A position with its tenth of a second, cut and not rounded: `m:ss.t`.
pub fn clock_tenths(seconds: f64) -> String {
    let tenth = if seconds.is_finite() && seconds > 0.0 { (seconds.fract() * 10.0) as u8 } else { 0 };
    format!("{}.{tenth}", clock(seconds))
}

/// The loop as the facade reports it (`ab_state`): none, a start waiting for
/// its end, or both marks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marks {
    None,
    Start(f64),
    Loop(f64, f64),
}

impl Marks {
    pub fn from_state(state: (i32, f64, f64)) -> Marks {
        match state {
            (1, a, _) => Marks::Start(a),
            (2, a, b) => Marks::Loop(a, b),
            _ => Marks::None,
        }
    }

    /// The marks as they are drawn. The facade starts a loop at a whole second and ends it where it was marked, so the
    /// end has its tenth.
    pub fn clocks(self) -> Option<(String, Option<String>)> {
        match self {
            Marks::None => None,
            Marks::Start(a) => Some((clock(a), None)),
            Marks::Loop(a, b) => Some((clock(a), Some(clock_tenths(b)))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rounds_up_to_the_minute() {
        assert_eq!(left(0), Left::Seconds);
        assert_eq!(left(1), Left::Minutes(1));
        assert_eq!(left(59), Left::Minutes(1));
        assert_eq!(left(60), Left::Minutes(1));
        assert_eq!(left(61), Left::Minutes(2));
        assert_eq!(left(3540), Left::Minutes(59));
        assert_eq!(left(3541), Left::Hours(1, 0));
        assert_eq!(left(5400), Left::Hours(1, 30));
    }

    #[test]
    fn a_timer_the_facade_drops_is_set_again_and_ends_in_a_stop() {
        let (start, secs) = (Instant::now(), Duration::from_secs);
        let mut sleep = Sleep::default();
        assert_eq!(sleep.look(start, None), Act::Rest, "no timer");
        assert_eq!(sleep.look(start, Some(secs(60))), Act::Rest);
        // Another album was started: the facade has no timer any more.
        assert_eq!(sleep.look(start + secs(20), None), Act::Again(secs(40)));
        assert_eq!(sleep.look(start + secs(20), Some(secs(40))), Act::Rest);
        // It is dropped once more and the time passes before the next look (the computer slept).
        assert_eq!(sleep.look(start + secs(300), None), Act::Stop);
        assert_eq!(sleep.look(start + secs(301), None), Act::Rest, "once");
        sleep.look(start, Some(secs(60)));
        assert!(sleep.is_on());
        sleep.off();
        assert_eq!(sleep.look(start + secs(90), None), Act::Rest, "taken back");
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(f64::NAN), "0:00");
        assert_eq!(clock(-4.0), "0:00");
    }

    #[test]
    fn marks_from_the_facade() {
        assert_eq!(Marks::from_state((0, 1.0, 2.0)), Marks::None);
        assert_eq!(Marks::from_state((1, 65.4, 0.0)).clocks(), Some(("1:05".into(), None)));
        assert_eq!(Marks::from_state((2, 5.0, 70.9)).clocks(), Some(("0:05".into(), Some("1:10.9".into()))));
        assert_eq!(Marks::None.clocks(), None);
    }

    #[test]
    fn tenths_are_cut_so_a_loop_never_seems_to_end_later_than_it_does() {
        assert_eq!(clock_tenths(130.25), "2:10.2");
        assert_eq!(clock_tenths(59.99), "0:59.9");
        assert_eq!(clock_tenths(3725.0), "1:02:05.0");
        assert_eq!((clock_tenths(f64::NAN), clock_tenths(-4.5)), ("0:00.0".into(), "0:00.0".into()));
    }

    #[test]
    fn a_speaker_that_refuses_is_told_again_and_then_named() {
        let (start, secs) = (Instant::now(), Duration::from_secs);
        let refused = Seen { failed: true, ..Seen::default() };
        let mut stop = SpeakerStop::default();
        assert_eq!(stop.look(start, refused), Told::Rest, "nothing was told");
        stop.tell("Kitchen".into(), start);
        assert_eq!(stop.look(start + secs(1), Seen::default()), Told::Rest);
        assert_eq!(stop.look(start + secs(20), refused), Told::Again);
        // The time begins anew with each stop.
        assert_eq!(stop.look(start + secs(40), Seen::default()), Told::Rest);
        assert!(stop.is_waiting());
        assert_eq!(stop.look(start + secs(41), refused), Told::Again);
        assert_eq!(stop.look(start + secs(42), refused), Told::Refused("Kitchen".into()));
        assert_eq!(stop.look(start + secs(43), refused), Told::Rest, "said once");
    }

    #[test]
    fn a_speaker_that_does_not_answer_at_all_is_told_again_and_then_named() {
        let (start, secs) = (Instant::now(), Duration::from_secs);
        let (silent, failed) = (Seen::default(), Seen { failed: true, ..Seen::default() });
        let mut stop = SpeakerStop::default();
        stop.tell("Kitchen".into(), start);
        // Two stops, each asked twice with ten seconds for the answer: the error that counts comes after 40 seconds.
        for s in 1..=40 {
            assert_eq!(stop.look(start + secs(s), silent), Told::Rest);
            assert!(stop.is_waiting(), "given up after {s} s");
        }
        assert_eq!(stop.look(start + secs(41), failed), Told::Again);
        // From here on one stop at a time, perhaps behind a question about the speaker's state: 30 seconds.
        assert_eq!(stop.look(start + secs(70), silent), Told::Rest);
        assert_eq!(stop.look(start + secs(71), failed), Told::Again);
        assert_eq!(stop.look(start + secs(100), silent), Told::Rest);
        assert_eq!(stop.look(start + secs(101), failed), Told::Refused("Kitchen".into()));
    }

    #[test]
    fn a_speaker_is_let_be_when_it_took_the_stop_or_plays_something_new() {
        let (start, secs) = (Instant::now(), Duration::from_secs);
        let mut stop = SpeakerStop::default();
        stop.tell("Kitchen".into(), start);
        stop.look(start + ANSWER_WITHIN, Seen::default());
        assert!(!stop.is_waiting(), "no complaint in time");
        stop.tell("Kitchen".into(), start);
        assert_eq!(stop.look(start + secs(1), Seen { playing: true, failed: true, deaf: false }), Told::Rest);
        assert!(!stop.is_waiting(), "never stops what was started since");
        // One that is gone, or takes no second stop, is not told again.
        stop.tell("Kitchen".into(), start);
        assert_eq!(stop.look(start + secs(1), Seen { playing: false, failed: true, deaf: true }), Told::Refused("Kitchen".into()));
    }

    proptest! {
        /// Whatever the facade does with its own timer, one that was set stops playback at the first look after its time, once.
        #[test]
        fn a_timer_that_was_set_always_ends_in_one_stop(set in 1u64..5_000, looks in proptest::collection::vec((1u64..400, any::<bool>()), 1..40)) {
            let start = Instant::now();
            let mut sleep = Sleep::default();
            sleep.look(start, Some(Duration::from_secs(set)));
            let (mut at, mut stops) = (0, 0);
            for (step, dropped) in looks {
                at += step;
                // The facade stops at its own time when it still has the timer; then it has none.
                let facade = (!dropped && at < set && stops == 0).then(|| Duration::from_secs(set - at));
                match sleep.look(start + Duration::from_secs(at), facade) {
                    Act::Stop => { prop_assert!(at >= set); stops += 1; }
                    Act::Again(left) => prop_assert_eq!(left, Duration::from_secs(set - at)),
                    Act::Rest => prop_assert!(facade.is_some() || stops == 1),
                }
            }
            prop_assert_eq!(stops, usize::from(at >= set));
        }

        #[test]
        fn quiet_within_a_minute(s in 61u64..86_400) {
            // Two seconds inside the same minute give the same words.
            let base = s.div_ceil(60) * 60;
            prop_assert_eq!(left(base), left(base - 59));
        }

        #[test]
        fn never_wraps(s in any::<u64>()) {
            let _ = left(s / 2);
        }

        #[test]
        fn clock_has_two_digit_seconds(x in any::<f64>()) {
            let c = clock(x);
            let s = c.rsplit(':').next().unwrap();
            prop_assert_eq!(s.len(), 2);
        }
    }
}
