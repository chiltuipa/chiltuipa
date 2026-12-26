//! What a playlist may be called.
//!
//! Invariants: a cleaned name is trimmed, not empty, has no control
//! character and no invisible format character (those are dropped) (a name typed or pasted may hold a newline or an escape that
//! would reach the terminal when drawn), and is at most [`MAX_NAME`]
//! characters. Cleaning twice gives the same name.

use std::fmt;

/// The longest name, in characters.
pub const MAX_NAME: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    Control,
}

impl fmt::Display for NameError {
    /// The English msgids; the caller translates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NameError::Empty => "A playlist needs a name",
            NameError::TooLong => "That playlist name is too long",
            NameError::Control => "A playlist name cannot hold control characters",
        })
    }
}

impl std::error::Error for NameError {}

/// A character that draws nothing and can reorder or hide text around it: the format
/// characters (zero-width, bidirectional marks and overrides, the byte-order mark, the soft hyphen, annotation and tag characters).
pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// The name as it will be kept, or why it cannot be.
pub fn clean(typed: &str) -> Result<String, NameError> {
    let stripped: String = typed.chars().filter(|c| !is_invisible(*c)).collect();
    let name = stripped.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().any(char::is_control) {
        return Err(NameError::Control);
    }
    if name.chars().count() > MAX_NAME {
        return Err(NameError::TooLong);
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed() {
        assert_eq!(clean("  Evening  ").as_deref(), Ok("Evening"));
        assert_eq!(clean("   "), Err(NameError::Empty));
        assert_eq!(clean("a\u{1b}[2Jb"), Err(NameError::Control));
        assert_eq!(clean(&"x".repeat(MAX_NAME + 1)), Err(NameError::TooLong));
        assert!(clean(&"夜".repeat(MAX_NAME)).is_ok());
        // Zero-width and bidirectional marks are dropped, so a name cannot hide or reorder text.
        assert_eq!(clean("Ev\u{200B}en\u{202E}ing").as_deref(), Ok("Evening"));
        assert_eq!(clean("\u{FEFF}"), Err(NameError::Empty));
        assert_eq!(clean("Eve\u{E0041}ning\u{FFF9}").as_deref(), Ok("Evening"));
        assert_eq!(clean("Evening"), clean(&clean("E\u{200D}vening").unwrap()));
    }
}
