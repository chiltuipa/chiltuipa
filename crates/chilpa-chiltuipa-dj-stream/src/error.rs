//! Errors returned by `chilpa-chiltuipa-dj-stream`.
use core::fmt;

/// Result alias for this crate.
pub type Result<T> = core::result::Result<T, Error>;

/// Plain-English errors for logs and the command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Io(String),
    Decode(String),
    NoAudioTrack(String),
    Format(String),
    BadSheet(String),
    Unsupported { change: usize, field: &'static str, detail: String },
    BadRate(u32),
    BadChannels(usize),
    BadGain(f64),
    NoSongs,
    Mixer(String),
    Beats(String),
    Voices(String),
    Args(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(m) => write!(f, "file error: {m}"),
            Error::Decode(m) => write!(f, "decode error: {m}"),
            Error::NoAudioTrack(path) => write!(f, "no supported audio track in {path}"),
            Error::Format(m) => write!(f, "format error: {m}"),
            Error::BadSheet(m) => write!(f, "invalid mix sheet: {m}"),
            Error::Unsupported { change, field, detail } => {
                write!(f, "changes[{change}].{field} is not supported yet: {detail}")
            }
            Error::BadRate(r) => write!(f, "unsupported sample rate {r} Hz (expected 8000 to 768000)"),
            Error::BadChannels(c) => write!(f, "unsupported channel count {c} (expected 1 to 8)"),
            Error::BadGain(g) => write!(f, "invalid gain {g} (expected finite value in 0..=4)"),
            Error::NoSongs => f.write_str("at least one song is required"),
            Error::Mixer(m) => write!(f, "mixer error: {m}"),
            Error::Beats(m) => write!(f, "beat analysis error: {m}"),
            Error::Voices(m) => write!(f, "voice analysis error: {m}"),
            Error::Args(m) => write!(f, "{m}"),
        }
    }
}

/// Replaces control characters and invisible Unicode direction characters with `?`
/// so untrusted file names and sheet text cannot steer a terminal.
pub fn sanitize_terminal_text(s: &str) -> String {
    s.chars().map(|c| if is_terminal_control(c) { '?' } else { c }).collect()
}

fn is_terminal_control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

impl std::error::Error for Error {}
