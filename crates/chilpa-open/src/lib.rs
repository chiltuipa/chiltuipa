//! What a launch or a command asks to open: a music link or files and folders.
//!
//! Both come from outside (a command line, a file manager, a pasted text), so
//! nothing here reads a file or the network: it only decides whether the text
//! is acceptable and says which kind it is. Paths are handed to Chilpa as one
//! text with a path on each line, so a path with a line break is refused here,
//! and a link is given back in the form the parser wrote (plain ASCII, no
//! controls, no bidirectional marks).
//!
//! Invariants: an accepted link is `https`, has a host and no user name or
//! password, and is at most `MAX_LINK` bytes; accepted paths are at most
//! `MAX_PATHS`, each at most `MAX_PATH` bytes, none empty and none with a
//! control character. Nothing here panics on any input.

use std::fmt;
use std::path::{Path, PathBuf};

/// Folders that are never read as music.
const REFUSED: [&str; 3] = ["/proc", "/sys", "/dev"];
/// The most tracks one opening may hold.
pub const MAX_TRACKS: usize = 20_000;
/// The longest text of outside origin put into a notice, in characters.
pub const MAX_NOTICE: usize = 200;

/// The longest link taken, in bytes.
pub const MAX_LINK: usize = 2048;
/// The longest path taken, in bytes.
pub const MAX_PATH: usize = 4096;
/// The most paths one launch may carry.
pub const MAX_PATHS: usize = 500;

/// Why a text was not taken. `Display` is the sentence the listener reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    Empty,
    /// A link that is not `https`.
    NotHttps,
    /// A link that is not a link, or has a name and password in it.
    BadLink,
    TooLong,
    TooMany,
    /// A control character or a line break in a path.
    BadPath,
    /// The path is not there, or is neither a file nor a folder.
    Missing,
    /// The filesystem root and the system folders are not music.
    Refused,
    /// A reader is still at work on the last request.
    Busy,
}

pub type Result<T> = std::result::Result<T, OpenError>;

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OpenError::Empty => "Nothing to open",
            OpenError::NotHttps => "Paste a valid HTTPS music link",
            OpenError::BadLink => "Chilpa cannot read this link",
            OpenError::TooLong => "That is too long to open",
            OpenError::TooMany => "That is too many files to open at once",
            OpenError::BadPath => "That path has characters that cannot be opened",
            OpenError::Missing => "That file or folder is not there",
            OpenError::Refused => "Not opened: that folder is not a place for music",
            OpenError::Busy => "Not opened: still reading the last one",
        })
    }
}

impl std::error::Error for OpenError {}

/// What was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Files and folders, as they exist now.
    Paths(Vec<PathBuf>),
    /// A link, as the parser wrote it.
    Link(String),
}

/// A link: `https`, a host, no name or password, no control characters.
pub fn check_link(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(OpenError::Empty);
    }
    if text.len() > MAX_LINK {
        return Err(OpenError::TooLong);
    }
    let url = url::Url::parse(text).map_err(|_| OpenError::BadLink)?;
    if url.scheme() != "https" {
        return Err(OpenError::NotHttps);
    }
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(OpenError::BadLink);
    }
    Ok(url.into())
}

/// One path, without looking at the disk: no control character, a size.
pub fn check_path_text(text: &str) -> Result<()> {
    if text.is_empty() {
        return Err(OpenError::Empty);
    }
    if text.len() > MAX_PATH {
        return Err(OpenError::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(OpenError::BadPath);
    }
    Ok(())
}

/// Paths as a launch brings them: each one checked, and each one there.
pub fn check_paths<S: AsRef<str>>(texts: &[S]) -> Result<Vec<PathBuf>> {
    if texts.is_empty() {
        return Err(OpenError::Empty);
    }
    if texts.len() > MAX_PATHS {
        return Err(OpenError::TooMany);
    }
    let mut paths = Vec::with_capacity(texts.len());
    for text in texts {
        let text = text.as_ref();
        check_path_text(text)?;
        let path = Path::new(text);
        // Resolved first: a link loop, a missing file, a pipe or a device is not a file or a folder.
        let real = path.canonicalize().map_err(|_| OpenError::Missing)?;
        if !real.is_file() && !real.is_dir() {
            return Err(OpenError::Missing);
        }
        if real.parent().is_none() || REFUSED.iter().any(|folder| real.starts_with(folder)) {
            return Err(OpenError::Refused);
        }
        paths.push(path.to_path_buf());
    }
    Ok(paths)
}

/// `~/` for the home folder, and quotes around the whole text, as a shell
/// would leave them in a pasted line.
pub fn unquote(text: &str, home: Option<&Path>) -> String {
    let text = text.trim();
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
        .unwrap_or(text);
    match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => text.to_string(),
    }
}

/// Whether a text is meant as a link: it begins with `https:` or `http:` (the second is refused).
pub fn looks_like_link(text: &str) -> bool {
    let text = unquote(text, None);
    let lower: String = text
        .chars()
        .take(6)
        .collect::<String>()
        .to_ascii_lowercase();
    lower.starts_with("https:") || lower.starts_with("http:")
}

/// What one typed or given text asks for: a link when it looks like one, otherwise a path.
pub fn parse(text: &str, home: Option<&Path>) -> Result<Target> {
    let text = unquote(text, home);
    if looks_like_link(&text) {
        return check_link(&text).map(Target::Link);
    }
    check_paths(&[text]).map(Target::Paths)
}

/// The text `chilpa_api::open_media::read` takes for the kind `launch`: one
/// path on each line. Paths here have no line break (`check_paths`).
pub fn launch_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| p.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether a character may not reach the screen: a control, or one that is invisible or turns the
/// text round (format characters, line and paragraph separators, fillers, variation selectors, tags).
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xAD | 0x34F | 0x61C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F
            | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164
            | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF9..=0xFFFB
            | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// A text from outside (a title, a link, a server's words) made safe for a notice: hidden
/// characters dropped, at most `max` characters, an ellipsis when it was cut.
pub fn plain(text: &str, max: usize) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| !hidden(*c))
        .take(max.saturating_add(1))
        .collect();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    out
}

/// What one typed text asks for, without looking at the disk: a link, or a path to be checked
/// by `check_paths` (on a thread that may wait for a slow disk).
pub fn lexical(text: &str, home: Option<&Path>) -> Result<Target> {
    let text = unquote(text, home);
    if looks_like_link(&text) {
        return check_link(&text).map(Target::Link);
    }
    check_path_text(&text)?;
    Ok(Target::Paths(vec![PathBuf::from(text)]))
}
