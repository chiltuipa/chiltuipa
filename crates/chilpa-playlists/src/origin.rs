//! Whose a playlist is, and why one cannot take tracks.
//!
//! A playlist of a music server or a plugin is shown with the name its owner
//! gave that server or plugin in their own setup (never an address, a user
//! name or a token: the caller passes only the name). The name comes from a
//! server and may hold anything, so it is made plain here before it is drawn.
//!
//! Invariants: [`plain`] returns no control character and at most the given
//! number of characters; [`marked`] with no origin is its first argument
//! unchanged and with one ends with the plain origin; nothing here reads a
//! playlist or the network.

use crate::is_invisible;
use std::fmt;

/// The longest origin name that is drawn, in characters.
pub const MAX_ORIGIN: usize = 40;

/// Why a playlist cannot take tracks now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It is read only for this account, or its source keeps it read only.
    ReadOnly,
    /// Its server cannot take a change now (off, not answering, first sync, a change on its way).
    NotNow,
    /// It takes only the tracks of its own source.
    OtherSource,
    /// A plugin's playlist: changed in its own program, not from here yet.
    NotHere,
}

impl fmt::Display for Why {
    /// The English msgids; the caller translates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::ReadOnly => "read only",
            Why::NotNow => "its server cannot take changes now",
            Why::OtherSource => "takes only tracks of its own source",
            Why::NotHere => "not changed from here yet",
        })
    }
}

/// `text` without control characters and without the invisible ones that turn or hide text (the two joiners stay, because
/// some scripts are written with them), cut to `max` characters (an ellipsis closes a cut one).
pub fn plain(text: &str, max: usize) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| !c.is_control() && (!is_invisible(*c) || matches!(c, '\u{200c}' | '\u{200d}')))
        .collect();
    out = out.trim().to_string();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect::<String>() + "…";
    }
    out
}

/// A detail line with the owner at its end: `detail · origin`. No owner, no change.
pub fn marked(detail: &str, origin: &str) -> String {
    let origin = plain(origin, MAX_ORIGIN);
    if origin.is_empty() {
        detail.to_string()
    } else if detail.is_empty() {
        origin
    } else {
        format!("{detail} · {origin}")
    }
}

/// Why a playlist is not deleted from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteRefusal {
    /// It belongs to this music server or plugin (the plain name).
    Of(String),
    /// It belongs to its source, which keeps it.
    Source,
}

/// Whether a playlist may be deleted from here: only the library's own that the facade says is
/// open (`mixed` is the library's own). Everything else is refused, and a missing owner name
/// reads as "its source", never as an empty name.
pub fn delete_refusal(mixed: bool, writable: bool, origin: &str) -> Option<DeleteRefusal> {
    if mixed && writable {
        return None;
    }
    let origin = plain(origin, MAX_ORIGIN);
    Some(if mixed || origin.is_empty() {
        DeleteRefusal::Source
    } else {
        DeleteRefusal::Of(origin)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marking_and_making_plain() {
        assert_eq!(marked("3 tracks", ""), "3 tracks");
        assert_eq!(
            marked("3 tracks", "Home Navidrome"),
            "3 tracks · Home Navidrome"
        );
        assert_eq!(marked("", "Home"), "Home");
        assert_eq!(marked("3 tracks", "Ho\u{1b}[2Jme\n"), "3 tracks · Ho[2Jme");
        assert_eq!(plain("Ho\u{202e}me\u{200b}", 10), "Home");
        assert_eq!(plain(&"x".repeat(60), 10).chars().count(), 10);
        assert_eq!(Why::ReadOnly.to_string(), "read only");
    }

    #[test]
    fn only_the_librarys_own_open_playlist_is_deleted() {
        assert_eq!(delete_refusal(true, true, ""), None);
        assert_eq!(delete_refusal(true, false, ""), Some(DeleteRefusal::Source));
        assert_eq!(
            delete_refusal(false, true, "Home"),
            Some(DeleteRefusal::Of("Home".into()))
        );
        assert_eq!(
            delete_refusal(false, true, "  \u{1b}\n"),
            Some(DeleteRefusal::Source)
        );
        assert_eq!(
            delete_refusal(false, false, ""),
            Some(DeleteRefusal::Source)
        );
    }
}
