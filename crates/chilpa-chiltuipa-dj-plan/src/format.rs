//! What comes in and what goes out, in the field names of the shared format of DJ mode (`SongNotes` and `MixSheet`,
//! #498). That crate is not on `main` yet; once it is, its types take the place of these and this file goes.

/// One entry of [`SongNotes::level`] stands for this many seconds.
pub const LEVEL_SECONDS: f64 = 0.1;

/// What was found out about one song. All times are seconds of the file. A field that is `None`: nobody has looked. An
/// empty list: somebody looked and there is nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongNotes {
    /// Of the whole song, in LUFS.
    pub loudness: Option<f64>,
    /// In LUFS, one entry for each [`LEVEL_SECONDS`].
    pub level: Option<Vec<f64>>,
    pub marks: Marks,
    pub ending: Option<Ending>,
    pub beats: Option<Vec<Beat>>,
    /// Where every beat is right; they overlap.
    pub stretches: Option<Vec<Stretch>>,
    /// Where a phrase begins.
    pub phrases: Option<Vec<Mark>>,
    pub voices: Option<Vec<Voice>>,
    /// The strength of the 12 notes, piece by piece.
    pub notes: Option<Vec<Chroma>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub time: f64,
    pub certainty: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Marks {
    pub first_sound: Option<Mark>,
    pub intro_end: Option<Mark>,
    pub outro_start: Option<Mark>,
    pub last_sound: Option<Mark>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ending {
    pub kind: EndingKind,
    pub certainty: f64,
}

/// How a song ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndingKind {
    Hit,
    LongChord,
    Fade,
    Cut,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub time: f64,
    /// The place in the bar: 1 is the first beat, 0 is unknown.
    pub place: u8,
    pub certainty: f64,
}

/// From one beat to a later one, and how sure it is that every beat on the way is right and none is missing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    pub certainty: f64,
}

/// One line that is sung or spoken without a pause.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    pub from: f64,
    pub to: f64,
    pub certainty: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chroma {
    pub from: f64,
    pub to: f64,
    /// C, C sharp, D and so on up to B, each from 0 to 1.
    pub strength: [f64; 12],
    pub certainty: f64,
}

/// What the mixer shall do: the songs, and one change between each two of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MixSheet {
    pub songs: Vec<SheetSong>,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetSong {
    pub file: String,
    pub duration: Option<f64>,
    /// A factor for the whole song: what brings the songs to one loudness.
    pub gain: f64,
}

/// From one song to the next. Its clock starts when the old song reaches [`Leave::begin`]; `begin`, `end` and `from`
/// are places in a song, every other time is on that clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub kind: Kind,
    /// Why, in plain English.
    pub reason: String,
    pub leave: Leave,
    pub enter: Enter,
    /// Until then only the old song has the bass, from then on only the new one.
    pub bass: Option<f64>,
    pub repeats: Vec<Repeat>,
}

/// The kinds of change of the shared format this crate chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The songs follow each other as on the record.
    Joined,
    /// The next song starts on the last hit or under the last chord.
    LastHit,
    CleanCut,
    EchoAndDrop,
    /// A short crossfade, or one song right behind the other.
    Fade,
    BassHandover,
    LongBlend,
    HalfOrDouble,
}

/// What the old song does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Leave {
    pub begin: f64,
    /// Where it is heard last.
    pub end: f64,
    /// Straight lines from point to point, from the gain the song had.
    pub gain: Vec<Point>,
}

/// What the new song does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Enter {
    pub after: f64,
    pub from: f64,
    pub gain: Vec<Point>,
    /// 1 is as recorded; the pitch does not change with it.
    pub speed: Vec<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: f64,
    pub value: f64,
}

/// A piece of the old song that is heard again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Repeat {
    pub from: f64,
    pub to: f64,
    pub at: f64,
    pub every: f64,
    pub times: u32,
    pub fade: f64,
    pub without_bass: bool,
}
