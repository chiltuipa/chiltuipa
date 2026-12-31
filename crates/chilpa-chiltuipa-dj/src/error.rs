//! What is refused, and where in the text it stands. `Display` is plain English for a log or a console program; a
//! window words it for the listener through the catalogs.
use core::fmt;

pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// No JSON, an unknown or missing field, or a value of the wrong type. The text says the line.
    Json(String),
    NoVersion,
    /// A version this program does not know.
    Version { found: u64, known: u32 },
    /// A number outside its range, or none at all (NaN).
    Range { place: String, value: f64, least: f64, most: f64 },
    /// A time that is not behind the one it has to follow.
    Order { place: String, value: f64, after: f64 },
    /// A time behind the end of what it belongs to.
    BehindEnd { place: String, value: f64, end: f64 },
    /// A sheet without a song.
    NoSongs,
    /// There is one change between each two songs, no more and no less.
    Changes { songs: usize, changes: usize },
    /// The gain, the music or the speed of a song would jump where a change begins.
    Jump { place: String, from: f64, to: f64 },
    /// Nothing would be heard between two songs, from one time on the clock of the change to another.
    Gap { place: String, from: f64, to: f64 },
}

impl Error {
    /// The message can quote the text it read, so what would steer a terminal is taken out.
    pub(crate) fn json(error: &serde_json::Error) -> Error {
        Error::Json(error.to_string().chars().map(|c| if steers(c) { '?' } else { c }).collect())
    }
}

/// Control characters, and those that turn the direction of the text.
fn steers(c: char) -> bool {
    c.is_control() || matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(what) => f.write_str(what),
            Error::NoVersion => f.write_str("the version is missing"),
            Error::Version { found, known } => write!(f, "version {found} is not known here, only version {known}"),
            Error::Range { place, value, least, most } => write!(f, "{place}: {value} is not between {least} and {most}"),
            Error::Order { place, value, after } => write!(f, "{place}: {value} s is out of order, it has to come after {after} s"),
            Error::BehindEnd { place, value, end } => write!(f, "{place}: {value} s is behind the end at {end} s"),
            Error::NoSongs => f.write_str("the sheet has no songs"),
            Error::Changes { songs, changes } => {
                write!(f, "{songs} songs need {} changes between them, the sheet has {changes}", songs.saturating_sub(1))
            }
            Error::Jump { place, from, to } => write!(f, "{place}: jumps from {from} to {to} where the change begins"),
            Error::Gap { place, from, to } => write!(f, "{place}: nothing is heard from {from} s to {to} s, before the next song"),
        }
    }
}

impl core::error::Error for Error {}
