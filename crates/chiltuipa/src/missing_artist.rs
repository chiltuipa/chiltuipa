//! Fallback artist names for songs whose own artist tag is missing.
//!
//! Some files carry placeholder text such as "Unknown Artist" instead of an
//! artist name. When showing an album page, the album's artist stands in if it
//! names one person or band (never "Various Artists"). Nothing here writes
//! tags, guesses from another song with the same title, or contacts the
//! network.

/// Whether a tag value counts as a missing artist.
pub fn is_missing(artist: &str) -> bool {
    let trimmed = artist.trim();
    if trimmed.is_empty() {
        return true;
    }
    let bare = trimmed
        .trim_matches(|c: char| matches!(c, '[' | ']' | '<' | '>' | '(' | ')'))
        .trim()
        .to_lowercase();
    matches!(
        bare.as_str(),
        "" | "unknown" | "unknown artist" | "no artist" | "none" | "n/a" | "untitled" | "?"
    )
}

/// Whether `artist` is a compilation stand-in such as "Various Artists" or "VA".
pub fn is_compilation_credit(artist: &str) -> bool {
    chilpa_chiltuipa_copies::credit_key(artist) == "various artists"
}

/// Returns `album_artist` when it names one person or band (not missing and
/// not a compilation credit).
pub fn stand_in_from_album(album_artist: &str) -> Option<&str> {
    let trimmed = album_artist.trim();
    if is_missing(trimmed) || is_compilation_credit(trimmed) {
        None
    } else {
        Some(trimmed)
    }
}

/// When `track_artist` is missing, returns the album's single artist as a
/// display stand-in; returns `None` when the track already has an artist or
/// when the album artist is missing or a compilation credit.
pub fn stand_in<'a>(track_artist: &str, album_artist: &'a str) -> Option<&'a str> {
    if is_missing(track_artist) {
        stand_in_from_album(album_artist)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_missing_artist_placeholders() {
        for value in ["", "   ", "Unknown Artist", "[Unknown Artist]", "<unknown>", "unknown", "No Artist", "N/A", "?"] {
            assert!(is_missing(value), "expected missing: {value:?}");
        }
        for value in ["Miles Davis", "The Beatles", "Unknown Mortal Orchestra", "VA"] {
            assert!(!is_missing(value), "expected present: {value:?}");
        }
    }

    #[test]
    fn album_artist_stands_in_only_for_one_person_or_band() {
        assert_eq!(stand_in("", "Miles Davis"), Some("Miles Davis"));
        assert_eq!(stand_in("[Unknown Artist]", "  Herbie Hancock  "), Some("Herbie Hancock"));
        assert_eq!(stand_in("Own Artist", "Album Artist"), None);
        assert_eq!(stand_in("", "Various Artists"), None);
        assert_eq!(stand_in("", "VA"), None);
        assert_eq!(stand_in("", "V.A."), None);
        assert_eq!(stand_in("", "Unknown Artist"), None);
        assert_eq!(stand_in("", ""), None);
    }
}
