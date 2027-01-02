//! What was found out about one song.
use crate::check::{later, not_before, not_behind, time, within, LONGEST, ROUNDING};
use crate::{read, Error, Result};
use serde::{Deserialize, Serialize};

/// The version of [`SongNotes`] this crate reads and writes.
pub const NOTES_VERSION: u32 = 1;
/// One entry of [`SongNotes::level`] stands for this many seconds.
pub const LEVEL_SECONDS: f64 = 0.1;
/// The level written for digital silence, in LUFS: JSON has no minus infinity. Nothing is below it.
pub const SILENCE: f64 = -120.0;
/// Louder than any file, in LUFS.
pub const LOUDEST: f64 = 40.0;

/// What was found out about one song. All times are seconds of the file.
///
/// Every field but the version can be missing: nobody has looked. An empty list is something else: somebody looked
/// and there is nothing, such as no voices in an instrumental. Who is not sure of that leaves the field out.
///
/// What is measured (`duration`, `rate`, `loudness`, `level`) stands as it is; what is judged has a certainty from
/// 0 (a guess) to 1 (sure).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SongNotes {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// Frames a second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u32>,
    /// Of the whole song, in LUFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<f64>,
    /// In LUFS, one entry for each [`LEVEL_SECONDS`] from the start of the file; [`SILENCE`] at the least.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Vec<f64>>,
    #[serde(default)]
    pub marks: Marks,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<Ending>,
    /// In order. No fixed grid: live drummers move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Vec<Beat>>,
    /// In the order they begin; they overlap. Beats that are each quite sure do not make a sure stretch, so this is what
    /// to ask before two drum tracks are laid over each other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretches: Option<Vec<Stretch>>,
    /// Where a phrase begins, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrases: Option<Vec<Mark>>,
    /// In the order they begin. Two singers may overlap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voices: Option<Vec<Voice>>,
    /// One entry for each bar, or for each 2 s where no bars are known; in order, without overlap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<Chroma>>,
}

/// A moment, and how sure it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub time: f64,
    pub certainty: f64,
}

/// The four marks of a song, in this order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_sound: Option<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_end: Option<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outro_start: Option<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sound: Option<Mark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ending {
    pub kind: EndingKind,
    pub certainty: f64,
}

/// How a song ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndingKind {
    /// On a last hit.
    Hit,
    /// On a chord that rings.
    LongChord,
    /// It gets quieter and is gone.
    Fade,
    /// In the middle of the sound, as songs that run into the next one do.
    Cut,
    /// Looked at, and none of these.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beat {
    pub time: f64,
    /// The place in the bar: 1 is the first beat, 0 is unknown.
    pub place: u8,
    pub certainty: f64,
}

/// From one beat to a later one: every beat on the way is right, and none is missing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    pub certainty: f64,
}

/// One line that is sung or spoken without a pause.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    pub from: f64,
    pub to: f64,
    pub certainty: f64,
}

/// How strong each of the 12 notes is in a piece of the song.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chroma {
    pub from: f64,
    pub to: f64,
    /// C, C sharp, D and so on up to B, each from 0 to 1.
    pub strength: [f64; 12],
    pub certainty: f64,
}

impl Default for SongNotes {
    /// Nothing known yet, in the version of this crate.
    fn default() -> SongNotes {
        SongNotes {
            version: NOTES_VERSION,
            duration: None,
            rate: None,
            loudness: None,
            level: None,
            marks: Marks::default(),
            ending: None,
            beats: None,
            stretches: None,
            phrases: None,
            voices: None,
            notes: None,
        }
    }
}

impl SongNotes {
    /// Reads and checks the notes of a song.
    pub fn from_json(text: &str) -> Result<SongNotes> {
        let notes: SongNotes = read(text, NOTES_VERSION)?;
        notes.check()?;
        Ok(notes)
    }

    /// Checks the notes and writes them, on one line.
    pub fn to_json(&self) -> Result<String> {
        self.check()?;
        serde_json::to_string(self).map_err(|e| Error::json(&e))
    }

    /// Whether the notes can be true: every number in its range, every time in order and inside the song. The end
    /// is only checked when the duration is known.
    pub fn check(&self) -> Result<()> {
        if self.version != NOTES_VERSION {
            return Err(Error::Version { found: self.version.into(), known: NOTES_VERSION });
        }
        let end = self.duration;
        if let Some(duration) = end { within(format_args!("duration"), duration, 0.0, LONGEST)?; }
        if let Some(rate) = self.rate { within(format_args!("rate"), rate.into(), 1.0, u32::MAX.into())?; }
        if let Some(loudness) = self.loudness { within(format_args!("loudness"), loudness, SILENCE, LOUDEST)?; }
        self.check_level()?;
        self.marks.check(end)?;
        if let Some(ending) = &self.ending { certain(format_args!("ending"), ending.certainty)?; }

        let mut before = None;
        for (n, beat) in self.beats.iter().flatten().enumerate() {
            let place = format!("beats[{n}]");
            moment(&place, beat.time, beat.certainty, &mut before, end)?;
        }
        let mut begun = 0.0;
        for (n, stretch) in self.stretches.iter().flatten().enumerate() {
            piece(&format!("stretches[{n}]"), (stretch.from, stretch.to), stretch.certainty, begun, end)?;
            begun = stretch.from;
        }
        let mut before = None;
        for (n, phrase) in self.phrases.iter().flatten().enumerate() {
            let place = format!("phrases[{n}]");
            moment(&place, phrase.time, phrase.certainty, &mut before, end)?;
        }
        let mut begun = 0.0;
        for (n, voice) in self.voices.iter().flatten().enumerate() {
            piece(&format!("voices[{n}]"), (voice.from, voice.to), voice.certainty, begun, end)?;
            begun = voice.from;
        }
        let mut done = 0.0;
        for (n, notes) in self.notes.iter().flatten().enumerate() {
            piece(&format!("notes[{n}]"), (notes.from, notes.to), notes.certainty, done, end)?;
            for (m, strength) in notes.strength.iter().enumerate() {
                within(format_args!("notes[{n}].strength[{m}]"), *strength, 0.0, 1.0)?;
            }
            done = notes.to;
        }
        Ok(())
    }

    fn check_level(&self) -> Result<()> {
        let Some(level) = &self.level else { return Ok(()) };
        for (n, value) in level.iter().enumerate() { within(format_args!("level[{n}]"), *value, SILENCE, LOUDEST)?; }
        let Some(last) = level.len().checked_sub(1) else { return Ok(()) };
        // The last entry may reach over the end, but it begins inside the song.
        let begins = last as f64 * LEVEL_SECONDS;
        not_behind(format_args!("level[{last}]"), begins, self.duration.unwrap_or(LONGEST), ROUNDING)
    }
}

impl Marks {
    fn check(&self, end: Option<f64>) -> Result<()> {
        let mut before = 0.0;
        let marks = [
            ("first_sound", self.first_sound),
            ("intro_end", self.intro_end),
            ("outro_start", self.outro_start),
            ("last_sound", self.last_sound),
        ];
        for (name, mark) in marks {
            let Some(mark) = mark else { continue };
            time(format_args!("marks.{name}.time"), mark.time, end)?;
            // Two marks may fall together: a song without an intro.
            not_before(format_args!("marks.{name}.time"), mark.time, before, 0.0)?;
            certain(format_args!("marks.{name}"), mark.certainty)?;
            before = mark.time;
        }
        Ok(())
    }
}

fn certain(place: core::fmt::Arguments<'_>, certainty: f64) -> Result<()> {
    within(format_args!("{place}.certainty"), certainty, 0.0, 1.0)
}

/// A moment that comes later than the one before it.
fn moment(place: &str, at: f64, certainty: f64, before: &mut Option<f64>, end: Option<f64>) -> Result<()> {
    time(format_args!("{place}.time"), at, end)?;
    if let Some(before) = *before { later(format_args!("{place}.time"), at, before)?; }
    *before = Some(at);
    certain(format_args!("{place}"), certainty)
}

/// A piece of the song that begins no earlier than `least`.
fn piece(place: &str, (from, to): (f64, f64), certainty: f64, least: f64, end: Option<f64>) -> Result<()> {
    time(format_args!("{place}.from"), from, end)?;
    time(format_args!("{place}.to"), to, end)?;
    not_before(format_args!("{place}.from"), from, least, 0.0)?;
    later(format_args!("{place}.to"), to, from)?;
    certain(format_args!("{place}"), certainty)
}
