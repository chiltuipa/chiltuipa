//! Libraries of a compilation in files: the fixtures of the tests of joined compilations.

use super::{same_name, wav_as};
use std::path::Path;

/// A compilation a server tore into one album for each track artist (four songs by
/// four artists, one folder), and two different records of one name next to it.
pub fn torn_compilation(root: &Path) {
    let place = root.join("Now Music");
    std::fs::create_dir_all(&place).unwrap();
    // Written out of order, so that the order on the page is the record's, not the files'.
    for n in [3u32, 1, 4, 2] {
        let (artist, title) = (format!("Artist {n}"), format!("Song {n}"));
        wav_as(&place.join(format!("{n:02} {title}.wav")), 3, 44_100, 16,
            &[("TIT2", &title), ("TPE1", &artist), ("TPE2", &artist), ("TALB", "Now Music"), ("TYER", "2003"), ("TRCK", &n.to_string())]);
    }
    same_name(root);
}
/// A compilation of 14 songs in one folder, each file naming its own artist as album artist
/// (what a server that finds no compilation tag makes into 14 albums), and a control record.
pub fn torn(root: &Path) {
    let place = root.join("Mix").join("Now Music");
    std::fs::create_dir_all(&place).unwrap();
    for n in 1..=14u32 {
        let (title, artist) = (format!("Hit {n}"), format!("Artist {n}"));
        wav_as(&place.join(format!("{n:02} {title}.wav")), 2, 44_100, 16, &[("TIT2", &title), ("TPE1", &artist), ("TPE2", &artist), ("TALB", "Now Music"), ("TYER", "1994"), ("TRCK", &n.to_string())]);
    }
}

/// A compilation torn in two discs: song 1 and 2 of disc 1 and of disc 2, one artist each.
pub fn torn_discs(root: &Path) {
    torn_compilation(root);
    let place = root.join("Double Set");
    std::fs::create_dir_all(&place).unwrap();
    // Written with the second disc first, so that the order on the page is the record's.
    for (disc, number) in [(2u32, 2u32), (2, 1), (1, 2), (1, 1)] {
        let (artist, title) = (format!("Duo {disc}{number}"), format!("Disc {disc} Song {number}"));
        wav_as(&place.join(format!("{disc}{number} {title}.wav")), 3, 44_100, 16,
            &[("TIT2", &title), ("TPE1", &artist), ("TPE2", &artist), ("TALB", "Double Set"), ("TYER", "2010"), ("TRCK", &number.to_string()), ("TPOS", &disc.to_string())]);
    }
}
