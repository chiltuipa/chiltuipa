//! Fallback artist names for songs whose own artist tag is missing.
//!
//! Some files carry no artist tag (old rips, disc images without text).
//! When displaying such a track, the album's artist stands in if it names one
//! person or band (never "Various Artists"). With neither, the artist folder
//! in an `Artist/Album/song` layout may be shown as a guess only when most of
//! the library uses that layout. Nothing here writes tags, queries a database,
//! guesses from another song with the same title, or contacts the network.

/// Fewest known-artist tracks required before trusting a library's folder layout.
pub const MIN_LAYOUT_TRACKS: usize = 5;
/// Numerator of the majority share required for an `Artist/Album/song` layout (3/5 = 60%).
const LAYOUT_MAJORITY_NUM: usize = 3;
/// Denominator of the majority share required for an `Artist/Album/song` layout.
const LAYOUT_MAJORITY_DEN: usize = 5;

/// Where a displayed artist name came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtistSource {
    /// From the track's own artist tag.
    Tag,
    /// Borrowed from the album's single artist (not a compilation credit).
    AlbumArtist,
    /// Guessed from the `Artist/Album/song` folder path; never written back.
    FolderGuess,
    /// No artist name could be determined.
    Unknown,
}

/// The artist name chosen for display together with its origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedArtist<'a> {
    pub name: &'a str,
    pub source: ArtistSource,
}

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

fn is_disc_dir(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    for prefix in ["disc", "disk", "cd"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits = rest.trim_start_matches([' ', '-', '_']);
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_generic_container(name: &str) -> bool {
    let trimmed = name.trim();
    if is_missing(trimmed) || is_compilation_credit(trimmed) || is_disc_dir(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "music"
            | "audio"
            | "library"
            | "downloads"
            | "download"
            | "albums"
            | "album"
            | "compilations"
            | "compilation"
            | "soundtracks"
            | "soundtrack"
            | "ost"
            | "misc"
            | "other"
            | "unsorted"
            | "new"
            | "rips"
            | "flac"
            | "mp3"
            | "dsd"
            | "sacd"
            | "wav"
            | "media"
            | "home"
            | "users"
    )
}

/// Extracts the artist folder name from an `Artist/Album/song` (or
/// `Artist/Album/CD1/song`) path, handling `/` and `\`.
///
/// Rejects bare filenames, shallow paths, and generic container directories
/// such as `Music`, `Downloads`, or `Various Artists`.
pub fn folder_artist<'a>(path: &'a str, album: &str) -> Option<&'a str> {
    let parts: Vec<&'a str> = path
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 3 {
        return None;
    }
    let mut dir_idx = parts.len() - 2;
    if is_disc_dir(parts[dir_idx]) {
        let dir_key = chilpa_chiltuipa_copies::title_key(parts[dir_idx]);
        let album_key = chilpa_chiltuipa_copies::title_key(album);
        if !album_key.is_empty() && album_key == dir_key {
            return None;
        }
        if dir_idx < 2 {
            return None;
        }
        dir_idx -= 1;
    }
    let album_dir = parts[dir_idx];
    let artist_dir = parts[dir_idx - 1];
    if is_generic_container(album_dir) || is_generic_container(artist_dir) {
        return None;
    }
    if artist_dir.ends_with(':') {
        return None;
    }
    Some(artist_dir)
}

/// Whether most known-artist tracks in `tracks` (`(path, artist, album)`)
/// follow an `Artist/Album/song` folder layout.
pub fn is_artist_album_layout(tracks: &[(&str, &str, &str)]) -> bool {
    let mut known = 0usize;
    let mut matched = 0usize;
    for &(path, artist, album) in tracks {
        if is_missing(artist) || is_compilation_credit(artist) {
            continue;
        }
        known += 1;
        let artist_key = chilpa_chiltuipa_copies::credit_key(artist);
        if artist_key.is_empty() {
            continue;
        }
        if let Some(dir) = folder_artist(path, album) {
            if chilpa_chiltuipa_copies::credit_key(dir) == artist_key {
                matched += 1;
            }
        }
    }
    known >= MIN_LAYOUT_TRACKS && matched * LAYOUT_MAJORITY_DEN >= known * LAYOUT_MAJORITY_NUM
}

/// Resolves the artist name to display for a track without writing tags or
/// consulting other songs of the same title.
pub fn resolve<'a>(
    track_artist: &'a str,
    album_artist: &'a str,
    path: &'a str,
    album: &str,
    folder_layout_trusted: bool,
) -> ResolvedArtist<'a> {
    if !is_missing(track_artist) {
        return ResolvedArtist { name: track_artist.trim(), source: ArtistSource::Tag };
    }
    if let Some(name) = stand_in_from_album(album_artist) {
        return ResolvedArtist { name, source: ArtistSource::AlbumArtist };
    }
    if folder_layout_trusted {
        if let Some(name) = folder_artist(path, album) {
            return ResolvedArtist { name, source: ArtistSource::FolderGuess };
        }
    }
    ResolvedArtist { name: "", source: ArtistSource::Unknown }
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

    #[test]
    fn extracts_artist_from_folder_layout_and_skips_generic_dirs() {
        assert_eq!(folder_artist("/music/Miles Davis/Kind of Blue/01 So What.flac", "Kind of Blue"), Some("Miles Davis"));
        assert_eq!(folder_artist(r"D:\Music\John Coltrane\Blue Train\01.flac", "Blue Train"), Some("John Coltrane"));
        assert_eq!(folder_artist("/lib/Pink Floyd/The Wall/CD1/01.flac", "The Wall"), Some("Pink Floyd"));
        assert_eq!(folder_artist("/lib/Pink Floyd/The Wall/Disc 02/01.flac", "The Wall"), Some("Pink Floyd"));
        assert_eq!(folder_artist("01 Track.flac", ""), None);
        assert_eq!(folder_artist("/Artist/song.flac", ""), None);
        assert_eq!(folder_artist("/Music/Kind of Blue/01.flac", "Kind of Blue"), None);
        assert_eq!(folder_artist("/lib/Various Artists/Now 1/01.flac", "Now 1"), None);
        assert_eq!(folder_artist("/lib/Miles Davis/CD1/01.flac", "CD1"), None);
        assert_eq!(folder_artist("C:\\Album\\01.flac", "Album"), None);
    }

    #[test]
    fn trusts_folder_layout_only_when_most_of_library_matches() {
        let laid_out = [
            ("/m/The Beatles/Abbey Road/01.flac", "Beatles", "Abbey Road"),
            ("/m/Miles Davis/Kind of Blue/01.flac", "Miles Davis", "Kind of Blue"),
            ("/m/John Coltrane/A Love Supreme/01.flac", "John Coltrane", "A Love Supreme"),
            ("/m/Nina Simone/Pastel Blues/01.flac", "Nina Simone", "Pastel Blues"),
            ("/m/Bill Evans/Sunday at the Village Vanguard/01.flac", "Bill Evans", "Sunday at the Village Vanguard"),
            ("/m/Various Artists/Sampler/01.flac", "Various Artists", "Sampler"),
            ("/m/Unknown/Loose/01.flac", "", "Loose"),
        ];
        assert!(is_artist_album_layout(&laid_out));

        let messy = [
            ("/m/unsorted/folder1/01.flac", "Artist A", "Album 1"),
            ("/m/unsorted/folder2/02.flac", "Artist B", "Album 2"),
            ("/m/unsorted/folder3/03.flac", "Artist C", "Album 3"),
            ("/m/Artist D/Album 4/04.flac", "Artist D", "Album 4"),
            ("/m/Artist E/Album 5/05.flac", "Artist E", "Album 5"),
        ];
        assert!(!is_artist_album_layout(&messy));

        let too_few = [
            ("/m/Miles Davis/Kind of Blue/01.flac", "Miles Davis", "Kind of Blue"),
            ("/m/John Coltrane/Blue Train/01.flac", "John Coltrane", "Blue Train"),
        ];
        assert!(!is_artist_album_layout(&too_few));
    }

    #[test]
    fn resolves_in_precedence_order_and_never_uses_title_matches() {
        let from_tag = resolve("Billie Holiday", "Miles Davis", "/m/Other/Album/01.flac", "Album", true);
        assert_eq!(from_tag, ResolvedArtist { name: "Billie Holiday", source: ArtistSource::Tag });

        let from_album = resolve("", "Miles Davis", "/m/Other/Album/01.flac", "Album", true);
        assert_eq!(from_album, ResolvedArtist { name: "Miles Davis", source: ArtistSource::AlbumArtist });

        let from_folder = resolve("", "Various Artists", "/m/Nina Simone/Sampler/01.flac", "Sampler", true);
        assert_eq!(from_folder, ResolvedArtist { name: "Nina Simone", source: ArtistSource::FolderGuess });

        let untrusted = resolve("", "Various Artists", "/m/Nina Simone/Sampler/01.flac", "Sampler", false);
        assert_eq!(untrusted, ResolvedArtist { name: "", source: ArtistSource::Unknown });
    }
}
