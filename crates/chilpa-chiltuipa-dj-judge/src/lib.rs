//! Listens to a finished change from one song to the next and says whether it is good enough.
//!
//! The judge gets three sounds: the change as it was rendered, and the records of the old and the new song. It
//! finds both songs in the change by itself, measures how fast and how loud each of them plays there, and from that
//! it checks what a listener would mind. It uses no code and no figure of the parts that find beats, plan and mix,
//! so a mistake of theirs is not repeated here. A mix sheet, if there is one, only says where to look.
//!
//! The limits were set with made-up music. Which of them are right for real songs is for people to say: the blind
//! test in [`blind`] asks them, and [`limits`] lays their answers beside the figures.
#![forbid(unsafe_code)]

pub mod blind;
mod checks;
mod drums;
mod error;
mod fft;
mod heard;
pub mod limits;
mod notes;
mod share;
mod sheet;
pub mod speech;
mod take;
mod track;
mod voice;
pub mod wav;

pub use checks::Check;
pub use error::{Error, Result};
pub use sheet::Hint;
pub use take::Take;
pub use voice::Stretch;

use core::fmt;
use heard::{Heard, Rises};
use share::{Laid, Shares, Song};
use track::Place;
use voice::Voices;

/// The seconds a change can be long, with what is heard before and after it.
pub const CHANGE_SECONDS: (f64, f64) = (6.0, 180.0);
/// The seconds a song can be long.
pub const SONG_SECONDS: (f64, f64) = (4.0, 1_800.0);

/// What one check found.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub check: Check,
    /// The figure, in the unit of the check. None when there was nothing to measure, as with the drums of a song
    /// that has none.
    pub figure: Option<f64>,
    /// The second of the change where it is worst.
    pub at: Option<f64>,
}

impl Line {
    pub fn passed(&self) -> bool { self.figure.is_none_or(|f| f <= self.check.limit()) }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}  {:<18}", if self.passed() { "ok  " } else { "FAIL" }, self.check.name())?;
        let (unit, limit) = (self.check.unit(), self.check.limit());
        match self.figure {
            Some(figure) => write!(f, "{figure:>8.2} {unit:<8} limit {limit}")?,
            None => write!(f, "{:>8} {unit:<8} limit {limit}", "-")?,
        }
        if let Some(aim) = self.check.aim() { write!(f, ", aim {aim}")?; }
        if let Some(at) = self.at { write!(f, ", at {at:.1} s")?; }
        write!(f, "  ({})", self.check.about())
    }
}

/// Where the judge heard the songs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heading {
    /// The second of the old song at the beginning of the change.
    pub old: f64,
    /// The second of the new song at the end of the change.
    pub new: f64,
    /// From when to when both are heard, in seconds of the change.
    pub both: Option<(f64, f64)>,
}

/// All that was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub heading: Heading,
    /// One line for each check, in the order of [`Check::ALL`], and [`Check::Understood`] when a recogniser listened.
    pub lines: Vec<Line>,
}

impl Verdict {
    pub fn passed(&self) -> bool { self.lines.iter().all(Line::passed) }

    pub fn line(&self, check: Check) -> Option<&Line> { self.lines.iter().find(|l| l.check == check) }

    pub fn failed(&self) -> Vec<Check> { self.lines.iter().filter(|l| !l.passed()).map(|l| l.check).collect() }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Heading { old, new, both } = self.heading;
        write!(f, "The old song is at {old:.2} s when the change begins, the new one at {new:.2} s when it ends")?;
        match both {
            Some((from, to)) => writeln!(f, "; both are heard from {from:.1} to {to:.1} s.")?,
            None => writeln!(f, "; they are never heard together.")?,
        }
        for line in &self.lines { writeln!(f, "{line}")?; }
        let failed = self.failed().len();
        if failed == 0 { write!(f, "Good enough: no check failed.") } else { write!(f, "Not good enough: {failed} of {} checks failed.", self.lines.len()) }
    }
}

/// Everything the checks look at.
struct Case<'a> {
    change: &'a Take,
    heard: Heard,
    /// The pieces of the records that can be in the change, at their own rate.
    records: [Take; 2],
    songs: [Song; 2],
    laid: Laid,
    voices: [Voices; 2],
    shares: Vec<Shares>,
}

/// Judges a change. It has to begin with the old song alone and to end with the new one alone, some seconds each.
pub fn judge(change: &Take, old: &Take, new: &Take, hint: Option<Hint>) -> Result<Verdict> { judge_with(change, old, new, hint, None) }

/// The same, and a speech recogniser says whether a voice over the other song can be understood.
pub fn judge_with(change: &Take, old: &Take, new: &Take, hint: Option<Hint>, recogniser: Option<&mut dyn speech::Recogniser>) -> Result<Verdict> {
    let fits = |what, take: &Take, (least, most): (f64, f64)| {
        let seconds = take.seconds();
        if (least..=most).contains(&seconds) { Ok(()) } else { Err(Error::Length { what, seconds, least, most }) }
    };
    fits("the change", change, CHANGE_SECONDS)?;
    fits("the old song", old, SONG_SECONDS)?;
    fits("the new song", new, SONG_SECONDS)?;

    let heard = Heard::new(change);
    let half = (heard.seconds / 5.0).min(4.0);
    let most = heard.seconds * 1.25;
    let first = Place {
        around: half, half,
        from: hint.map_or(0.0, |h| h.leave.0 - most),
        // At the beginning it has not begun to leave.
        to: hint.map_or(f64::MAX, |h| h.leave.0 + half),
    };
    let last = Place {
        around: heard.seconds - half, half,
        from: hint.map_or(0.0, |h| h.enter),
        to: hint.map_or(f64::MAX, |h| h.enter + most),
    };
    let (old, old_record, old_begin) = song(&heard, old, first).ok_or(Error::NotThere { song: "old", place: "beginning" })?;
    let (new, new_record, new_begin) = song(&heard, new, last).ok_or(Error::NotThere { song: "new", place: "end" })?;
    let mut songs = [old, new];
    // Each song again, now in what the other one leaves unexplained.
    for turn in [1, 0, 1, 0] {
        let (this, other) = (&songs[turn], &songs[1 - turn]);
        let track = track::again(&heard.rises.rows, &this.heard.rises.rows, &this.track, (&other.heard.rises.rows, &other.track));
        songs[turn].track = track;
    }

    let laid = Laid::new(&heard, &songs);
    let shares = share::measure(&heard, &laid);
    let both = |k: &usize| shares[*k].heard(0) && shares[*k].heard(1);
    let first = (0..shares.len()).find(both);
    let last = (0..shares.len()).rev().find(both);
    let heading = Heading {
        old: old_begin + songs[0].track.at(0.0),
        new: new_begin + songs[1].track.at(heard.seconds),
        both: first.zip(last).map(|(a, b)| (a as f64 * share::STEP, (b + 1) as f64 * share::STEP)),
    };
    let voices = [Voices::find(&songs[0].heard), Voices::find(&songs[1].heard)];
    let case = Case { change, heard, records: [old_record, new_record], songs, laid, voices, shares };
    let mut lines = checks::all(&case);
    if let Some(recogniser) = recogniser {
        let found = speech::lost(&case, recogniser)?;
        lines.push(Line { check: Check::Understood, figure: found.map(|f| f.0), at: found.and_then(|f| f.1) });
    }
    Ok(Verdict { heading, lines })
}

/// Where the judge hears a voice on a record: the words, or what it takes for them.
pub fn words(record: &Take) -> Vec<Stretch> { Voices::find(&Heard::new(record)).words }

/// Finds a song, and keeps of it only what can be in the change: the song, its samples, and where that piece begins.
fn song(change: &Heard, take: &Take, place: Place) -> Option<(Song, Take, f64)> {
    let mono = take.mono();
    let track = track::find(&change.rises, &Rises::new(&mono), &mono, &place)?;
    let (from, to) = (track.at(0.0).min(track.at(change.seconds)), track.at(change.seconds).max(track.at(0.0)));
    // To a whole number of frames, so that no time is lost.
    let begin = ((from - 6.0).max(0.0) * f64::from(take.rate())).floor() / f64::from(take.rate());
    let piece = take.piece(begin + 0.25 / f64::from(take.rate()), to + 6.0).to_vec();
    let record = Take::new(take.rate(), take.channels(), piece).ok()?;
    Some((Song { heard: Heard::new(&record), track: track.cut(begin) }, record, begin))
}
