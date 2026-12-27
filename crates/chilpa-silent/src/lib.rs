//! A row of silent filler tracks before a hidden song, as one line.
//!
//! Some discs hide a last song behind dozens of silent tracks of a few
//! seconds. A track is filler when its title is `[silence]` (the name
//! MusicBrainz uses) and it is shorter than ten seconds; at least three in a
//! row are folded. Never decided by loudness, and nothing is changed in the
//! files: the fold is only how the page lists them.

/// The longest a filler track is.
pub const LONGEST_MS: u64 = 10_000;
/// The fewest filler tracks in a row that are folded.
pub const FEWEST: usize = 3;

/// The title of a filler track, as MusicBrainz names it.
const TITLE: &str = "[silence]";

/// Whether a track of this title and length is filler.
pub fn is_filler(title: &str, duration_ms: u64) -> bool {
    duration_ms < LONGEST_MS && title.trim().eq_ignore_ascii_case(TITLE)
}

/// The runs of at least `FEWEST` filler tracks in a row, as index ranges.
pub fn runs(songs: &[(&str, u64)]) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < songs.len() {
        if !is_filler(songs[start].0, songs[start].1) {
            start += 1;
            continue;
        }
        let end = start
            + songs[start..]
                .iter()
                .take_while(|(title, ms)| is_filler(title, *ms))
                .count();
        if end - start >= FEWEST {
            found.push(start..end);
        }
        start = end;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_of_three_or_more_is_found() {
        let songs = [
            ("One", 200_000),
            ("[silence]", 4_000),
            ("[silence]", 4_000),
            ("[silence]", 4_100),
            ("Hidden", 28_000),
        ];
        assert_eq!(runs(&songs), vec![1..4]);
    }

    #[test]
    fn two_in_a_row_stay_as_they_are() {
        assert!(runs(&[("[silence]", 4_000), ("[silence]", 4_000), ("Song", 90_000)]).is_empty());
    }

    #[test]
    fn a_long_track_or_another_title_ends_the_row() {
        let songs = [
            ("[silence]", 4_000),
            ("[silence]", 4_000),
            ("[silence]", 10_000),
            ("[silence]", 3_000),
            ("Silence", 3_000),
            ("[silence]", 3_000),
        ];
        assert!(runs(&songs).is_empty());
    }

    #[test]
    fn two_rows_are_two_folds() {
        let one = [("[Silence]", 1_000); 3];
        let mut songs = one.to_vec();
        songs.push(("Song", 60_000));
        songs.extend(one);
        assert_eq!(runs(&songs), vec![0..3, 4..7]);
    }

    #[test]
    fn nothing_is_nothing() {
        assert!(runs(&[]).is_empty());
    }
}
