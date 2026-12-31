//! What the mixer shall do.
use crate::check::{later, not_before, not_behind, time, within, LONGEST, ROUNDING};
use crate::line::Line;
use crate::{read, Error, Result};
use serde::{Deserialize, Serialize};

/// The version of [`MixSheet`] this crate reads and writes.
pub const SHEET_VERSION: u32 = 1;
/// The most a gain can be (12 dB).
pub const GAIN_MOST: f64 = 4.0;
/// The slowest and the fastest a song can be played. What a listener should be given is much less; that is for
/// whoever plans.
pub const SPEED_LEAST: f64 = 0.5;
pub const SPEED_MOST: f64 = 2.0;
/// The most times one piece is repeated.
pub const REPEATS_MOST: u32 = 64;
/// The longest pause between two times of one repeat, in seconds: a piece played faster than recorded is over a
/// little before its next time. Any other moment without a song is a gap.
pub const PAUSE_MOST: f64 = 0.1;

/// The songs in their order and the changes between them. The first song plays from the start of its file, the last
/// one to the end of its file.
///
/// The same sheet and the same files give the same samples: whatever the mixer has to decide is in here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixSheet {
    pub version: u32,
    pub songs: Vec<Song>,
    /// The first change is the one between the first and the second song, and so on: one fewer than the songs.
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    /// The path; one that is not absolute counts from the folder of the sheet. JSON is Unicode, so a file whose
    /// name is not cannot be in a sheet.
    pub file: String,
    /// In seconds. When it is missing, no time can be checked against the end: who opens the file fills it in and
    /// calls [`MixSheet::check`] again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// For the whole song, a factor: what brings all songs of the sheet to one loudness. The gain points of the
    /// changes are multiplied by it.
    #[serde(default = "one")]
    pub gain: f64,
}

/// From one song to the next.
///
/// A change has a clock of its own: 0 is the moment the old song reaches [`Leave::begin`], and every time that is
/// not a place in a song (`at`, `after`, `every`, `bass`) is in seconds of what is heard from then on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// A name for the listener and for not doing the same thing twice in a row. The mixer goes by the numbers.
    pub kind: Kind,
    /// Why this change, in plain words. Plain text from a file: who shows it takes out control characters.
    pub reason: String,
    pub leave: Leave,
    pub enter: Enter,
    /// When the bass changes over: until then only the old song has it, from then on only the new one. Without it
    /// both keep theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bass: Option<f64>,
    /// Pieces of the old song that are heard again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<Repeat>,
}

/// The kinds of change that need no more than loudness and beats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Kind {
    /// The songs follow each other as on the record.
    Joined,
    /// The next song starts on the last hit or under the last chord.
    LastHit,
    /// Straight over on the first beat of a bar.
    CleanCut,
    /// The last beat repeats and fades, the next song drops in.
    EchoAndDrop,
    /// A short crossfade, when there is no sure beat.
    Fade,
    /// The chorus of the next song answers a line of the old one.
    CallAndAnswer,
    /// Both play, the bass changes over once.
    BassHandover,
    /// Both play for many beats.
    LongBlend,
    /// Into a song about twice or half as fast; the beat fits as it is.
    HalfOrDouble,
    /// A few bars of beat move to the next tempo.
    SpeedingUp,
}

/// What the old song does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leave {
    /// The place in the old song where the change begins.
    pub begin: f64,
    /// The place in the old song where it is heard last; the same as `begin` for a cut.
    pub end: f64,
    /// Straight lines from point to point, from the gain the song had. After the last point it stays.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gain: Vec<Point>,
    /// The same for everything in the song but the voice, from 0 to 1 and on top of the gain: at 0 the voice is
    /// alone. A mixer that cannot take voice and music apart refuses the sheet when a value here is not 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub music: Vec<Point>,
    /// The same for the speed: 1 is as recorded, and the pitch does not change with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed: Vec<Point>,
}

/// What the new song does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enter {
    /// The time on the clock of the change when it comes in.
    pub after: f64,
    /// The place in the new song where it comes in.
    pub from: f64,
    /// It comes in with the gain of the first point and keeps that of the last; without points it is 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gain: Vec<Point>,
    /// The same for everything in the song but the voice; see [`Leave::music`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub music: Vec<Point>,
    /// The same for the speed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed: Vec<Point>,
}

/// A gain or a speed at a time on the clock of the change. A gain is a factor, not decibels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub at: f64,
    pub value: f64,
}

/// A piece of the old song that is heard again, once or more. It has the gain, the music and the speed the old song
/// had where the change begins.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// The piece, as places in the old song.
    pub from: f64,
    pub to: f64,
    /// When it is heard for the first time.
    pub at: f64,
    /// From the beginning of one time to the beginning of the next.
    pub every: f64,
    pub times: u32,
    /// How loud each time is against the one before it; the first time against the record.
    pub fade: f64,
    /// Without what is below the bass split of the mixer.
    #[serde(default)]
    pub without_bass: bool,
}

fn one() -> f64 { 1.0 }

/// What a change has to know about the old song, and what it leaves for the next one.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// The first place where the next change can begin: until there the last one is not over.
    free: f64,
    gain: f64,
    music: f64,
    speed: f64,
}

impl Song {
    /// The whole file at the gain it has.
    pub fn new(file: impl Into<String>) -> Song { Song { file: file.into(), duration: None, gain: 1.0 } }
}

impl MixSheet {
    /// A sheet in the version of this crate.
    pub fn new(songs: Vec<Song>, changes: Vec<Change>) -> MixSheet { MixSheet { version: SHEET_VERSION, songs, changes } }

    /// Reads and checks a sheet.
    pub fn from_json(text: &str) -> Result<MixSheet> {
        let sheet: MixSheet = read(text, SHEET_VERSION)?;
        sheet.check()?;
        Ok(sheet)
    }

    /// Checks the sheet and writes it, in lines a person can edit.
    pub fn to_json(&self) -> Result<String> {
        self.check()?;
        serde_json::to_string_pretty(self).map_err(|e| Error::json(&e))
    }

    /// Whether the sheet can be played: every number in its range, every time in order and inside its song, no gain,
    /// music or speed that jumps where a change begins, no change that begins before the last one is over, and no moment
    /// without a song. A song counts as heard while it plays, also at gain 0: whether it sounds good is not checked.
    pub fn check(&self) -> Result<()> {
        if self.version != SHEET_VERSION {
            return Err(Error::Version { found: self.version.into(), known: SHEET_VERSION });
        }
        let (songs, changes) = (self.songs.len(), self.changes.len());
        if songs == 0 { return Err(Error::NoSongs); }
        if changes != songs - 1 { return Err(Error::Changes { songs, changes }); }
        for (n, song) in self.songs.iter().enumerate() {
            if let Some(duration) = song.duration { within(format_args!("songs[{n}].duration"), duration, 0.0, LONGEST)?; }
            within(format_args!("songs[{n}].gain"), song.gain, 0.0, GAIN_MOST)?;
        }
        let mut held = Held { free: 0.0, gain: 1.0, music: 1.0, speed: 1.0 };
        let pairs = self.songs.iter().zip(self.songs.iter().skip(1));
        for (n, (change, (old, new))) in self.changes.iter().zip(pairs).enumerate() {
            held = change.check(&format!("changes[{n}]"), held, old.duration, new.duration)?;
        }
        Ok(())
    }
}

impl Change {
    fn check(&self, place: &str, held: Held, old: Option<f64>, new: Option<f64>) -> Result<Held> {
        let (leave, enter) = (&self.leave, &self.enter);
        time(format_args!("{place}.leave.begin"), leave.begin, old)?;
        time(format_args!("{place}.leave.end"), leave.end, old)?;
        not_before(format_args!("{place}.leave.begin"), leave.begin, held.free, ROUNDING)?;
        not_before(format_args!("{place}.leave.end"), leave.end, leave.begin, 0.0)?;
        time(format_args!("{place}.enter.after"), enter.after, None)?;
        time(format_args!("{place}.enter.from"), enter.from, new)?;
        points(&format!("{place}.leave.gain"), &leave.gain, 0.0, GAIN_MOST)?;
        points(&format!("{place}.leave.music"), &leave.music, 0.0, 1.0)?;
        points(&format!("{place}.leave.speed"), &leave.speed, SPEED_LEAST, SPEED_MOST)?;
        points(&format!("{place}.enter.gain"), &enter.gain, 0.0, GAIN_MOST)?;
        points(&format!("{place}.enter.music"), &enter.music, 0.0, 1.0)?;
        points(&format!("{place}.enter.speed"), &enter.speed, SPEED_LEAST, SPEED_MOST)?;
        no_jump(format!("{place}.leave.gain[0]"), held.gain, &leave.gain)?;
        no_jump(format!("{place}.leave.music[0]"), held.music, &leave.music)?;
        no_jump(format!("{place}.leave.speed[0]"), held.speed, &leave.speed)?;

        // The old song: nothing moves in it any more once it is gone.
        let gone = Line::leaving(held.speed, &leave.speed).when(leave.end - leave.begin);
        for (name, line) in [("gain", &leave.gain), ("music", &leave.music), ("speed", &leave.speed)] {
            let Some(last) = line.last() else { continue };
            not_behind(format_args!("{place}.leave.{name}[{}].at", line.len() - 1), last.at, gone, ROUNDING)?;
        }
        // The new song: nothing moves in it before it is there.
        for (name, line) in [("gain", &enter.gain), ("music", &enter.music), ("speed", &enter.speed)] {
            let Some(first) = line.first() else { continue };
            not_before(format_args!("{place}.enter.{name}[0].at"), first.at, enter.after, ROUNDING)?;
        }
        let mut heard: Vec<(f64, f64)> = Vec::new();
        for (n, repeat) in self.repeats.iter().enumerate() {
            repeat.check(&format!("{place}.repeats[{n}]"), old)?;
            heard.extend(repeat.heard(held.speed));
        }
        // When the last of the old song is over.
        let silent = heard.iter().fold(gone, |silent, &(_, to)| silent.max(to));
        // Until the new song is there something of the old one is heard. The repeats stand in any order.
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = gone;
        for (from, to) in heard.into_iter().chain([(enter.after, enter.after)]) {
            // What starts later does not fill the time before the new song.
            let next = from.min(enter.after);
            if next > covered + ROUNDING {
                return Err(Error::Gap { place: format!("{place}.enter.after"), from: covered, to: next });
            }
            covered = covered.max(to);
        }
        if let Some(bass) = self.bass {
            time(format_args!("{place}.bass"), bass, None)?;
            // One of the two has the bass at any time, so it changes over while both are there.
            not_before(format_args!("{place}.bass"), bass, enter.after, ROUNDING)?;
            not_behind(format_args!("{place}.bass"), bass, silent, ROUNDING)?;
        }

        // The change is over when the old song and its repeats are gone and the new one has come to rest.
        let last_points = [enter.gain.last(), enter.music.last(), enter.speed.last()];
        let over = last_points.into_iter().flatten().fold(silent.max(enter.after), |over, p| over.max(p.at));
        let speed = Line::entering(&enter.speed);
        let free = enter.from + speed.passed(enter.after, over);
        if let Some(end) = new { not_behind(format_args!("{place}.enter, when the change is over"), free, end, ROUNDING)?; }
        let (gain, music) = (Line::entering(&enter.gain).last(), Line::entering(&enter.music).last());
        Ok(Held { free, gain, music, speed: speed.last() })
    }
}

impl Repeat {
    fn check(&self, place: &str, old: Option<f64>) -> Result<()> {
        time(format_args!("{place}.from"), self.from, old)?;
        time(format_args!("{place}.to"), self.to, old)?;
        later(format_args!("{place}.to"), self.to, self.from)?;
        time(format_args!("{place}.at"), self.at, None)?;
        time(format_args!("{place}.every"), self.every, None)?;
        within(format_args!("{place}.times"), self.times.into(), 1.0, REPEATS_MOST.into())?;
        within(format_args!("{place}.fade"), self.fade, 0.0, 1.0)
    }

    /// From when to when each time is heard, on the clock of the change. A pause that is short enough belongs to the
    /// time before it.
    fn heard(self, speed: f64) -> impl Iterator<Item = (f64, f64)> {
        let length = (self.to - self.from) / speed;
        let step = if self.every - length <= PAUSE_MOST + ROUNDING { length.max(self.every) } else { length };
        (1..=self.times).map(move |n| {
            let from = self.at + self.every * f64::from(n - 1);
            (from, from + if n < self.times { step } else { length })
        })
    }
}

/// Points in order, each in its range.
fn points(place: &str, points: &[Point], least: f64, most: f64) -> Result<()> {
    let mut before = None;
    for (n, point) in points.iter().enumerate() {
        time(format_args!("{place}[{n}].at"), point.at, None)?;
        if let Some(before) = before { later(format_args!("{place}[{n}].at"), point.at, before)?; }
        within(format_args!("{place}[{n}].value"), point.value, least, most)?;
        before = Some(point.at);
    }
    Ok(())
}

/// A first point at the very beginning can only say again what the song has already.
fn no_jump(place: String, held: f64, points: &[Point]) -> Result<()> {
    match points.first() {
        Some(p) if p.at == 0.0 && (p.value - held).abs() > ROUNDING => Err(Error::Jump { place, from: held, to: p.value }),
        _ => Ok(()),
    }
}
