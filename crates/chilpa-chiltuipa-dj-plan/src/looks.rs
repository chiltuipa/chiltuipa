//! What to look at next, and what there is no time for.
use crate::song::Song;

/// The part of a song's playing time that may go into looking at songs.
pub const BUDGET: f64 = 0.25;
/// Beats and voices are looked for in this much of a song's beginning, in seconds.
pub const LOOK_START: f64 = 45.0;
/// And in this much of its end: as much as can be cut away, and a change before it.
pub const LOOK_END: f64 = 90.0;

/// What can be found out about a song, the simplest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    /// Level, marks and the kind of ending.
    Loudness,
    /// Beats, phrases and notes.
    Beats,
    Voices,
}

/// One piece of work. Only one is given out at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub song: u64,
    pub what: What,
    /// The stretches to look at, in seconds of the file.
    pub parts: Vec<(f64, f64)>,
}

impl Look {
    pub(crate) fn new(song: &Song, what: What) -> Look {
        let length = if song.length.is_finite() { song.length.max(0.0) } else { 0.0 };
        let parts = if what == What::Loudness || length <= LOOK_START + LOOK_END {
            vec![(0.0, length)]
        } else {
            vec![(0.0, LOOK_START), (length - LOOK_END, length)]
        };
        Look { song: song.id, what, parts }
    }

    fn seconds(&self) -> f64 { self.parts.iter().map(|p| p.1 - p.0).sum() }
}

/// How fast this computer is, learned from the work it has done.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pace {
    /// Seconds of work for a second of music, by [`What`].
    measured: [Option<f64>; 3],
    /// Work done while the present song plays, in seconds.
    pub spent: f64,
}

/// The same for a desktop computer, before anything was measured.
const FIRST_GUESS: [f64; 3] = [0.01, 0.1, 0.07];

impl Pace {
    pub fn learn(&mut self, look: &Look, seconds: f64) {
        let seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        self.spent += seconds;
        if look.seconds() <= 0.0 { return; }
        if let Some(measured) = self.measured.get_mut(look.what as usize) { *measured = Some(seconds / look.seconds()); }
    }

    /// How long a look will probably take, in seconds.
    pub fn expect(&self, look: &Look) -> f64 {
        let what = look.what as usize;
        let rate = self.measured.get(what).copied().flatten().unwrap_or_else(|| {
            // What is slow at one thing is slow at the others.
            let slower = self.measured.iter().zip(FIRST_GUESS).filter_map(|(m, guess)| Some((*m)? / guess));
            FIRST_GUESS.get(what).copied().unwrap_or(1.0) * slower.fold(None, |most: Option<f64>, s| Some(most.map_or(s, |m| m.max(s)))).unwrap_or(1.0)
        });
        rate * look.seconds()
    }
}
