//! The copies of a record that the library keeps as rows of their own, one
//! for each folder: a CD, a Japanese CD, a download, an SACD and its image all
//! say "Elephant" by the same artist. The list shows one entry for them, and
//! the page of that entry shows what each is (see `editions`), so different
//! records of one name stay apart there, by their songs.

use chilpa_api::Album;
use std::collections::{HashMap, HashSet};

/// What names a record: its artist and title, in lower case, with punctuation as
/// a space. A bracket is dropped only when it says what edition or copy this is
/// (`[24-96]`, "(Deluxe Edition)", `[SACD]`); "(Disc 2)", "(1)" and "(Live)" are
/// part of the name. Empty when either is empty: such a record is never joined.
pub fn key(artist: &str, title: &str) -> String {
    const EDITION: [&str; 22] = [
        "deluxe", "edition", "remaster", "remastered", "expanded", "anniversary", "bonus", "track", "tracks", "version", "sacd", "cd", "hd", "dsd", "hires", "hi", "res", "flac", "mono", "stereo", "reissue", "japan",
    ];
    let edition = |inside: &str| {
        let words: Vec<String> = inside.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
        // A number is a rate or a depth only beside its unit ("24 bit", "96 kHz") or as a pair
        // ("24-96", "16/44.1"); a lone number is a year or a part of the name: "(2001)", "(10)".
        // Exact unit words, alone or after a number ("24bit", "96khz"): not "Rabbit" or "Orbit".
        let unit = |w: &str| {
            let rest = w.trim_start_matches(|c: char| c.is_ascii_digit());
            matches!(rest, "bit" | "bits" | "khz" | "hz")
        };
        let number = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
        // A depth first (16, 20, 24, 32), then a rate: "24-96", "16/44.1"; not "1990-2000" or "1/2".
        let parts: Vec<&str> = inside.trim().split(['-', '/']).collect();
        let pair = parts.len() == 2 && ["16", "20", "24", "32"].contains(&parts[0]) && !parts[1].is_empty() && parts[1].chars().all(|c| c.is_ascii_digit() || c == '.');
        let has_unit = words.iter().any(|w| unit(w));
        !words.is_empty() && (pair || words.iter().all(|w| EDITION.contains(&w.as_str()) || unit(w) || (number(w) && has_unit)))
    };
    let plain = |text: &str| {
        let mut out = String::new();
        let mut rest = text;
        while let Some(open) = rest.find(['(', '[', '{']) {
            let (before, after) = rest.split_at(open);
            out.push_str(before);
            match after.find([')', ']', '}']) {
                Some(close) if edition(&after[1..close]) => rest = &after[close + 1..],
                _ => {
                    out.push(' ');
                    rest = &after[1..];
                }
            }
        }
        out.push_str(rest);
        let spaced: String = out.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect();
        spaced.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    // Names are never read past 256 characters: a name that long is not a record's.
    let short = |text: &str| text.chars().take(256).collect::<String>();
    let (artist, title) = (plain(&short(artist)), plain(&short(title)));
    if artist.is_empty() || title.is_empty() {
        return String::new();
    }
    format!("{artist}\u{1f}{title}")
}


/// The albums with one entry for each record, in the order of the first copy.
pub fn collapse(albums: Vec<Album>) -> Vec<Album> {
    let mut seen: HashSet<String> = HashSet::new();
    albums
        .into_iter()
        .filter(|album| {
            let key = key(&album.artist, &album.title);
            key.is_empty() || seen.insert(key)
        })
        .collect()
}

/// The artist line of an entry that stands for several folders: "Band · 2 folders".
pub fn with_count(artist: &str, rows: usize) -> String {
    format!("{artist} · {rows} folders")
}

/// The albums of `ids`, read in chunks of at most `CHUNK` so no query is
/// asked for thousands of ids at once.
pub const CHUNK: usize = 500;

pub fn read_in_chunks(ids: &[i64], read: impl FnMut(&[i64]) -> Vec<Album>) -> Vec<Album> {
    ids.chunks(CHUNK).flat_map(read).collect()
}

/// No record is in more than this many folders; more is a name, not a record.
pub const MOST_FOLDERS: usize = 32;

/// The ids of a record's rows: the first ones, then the others that are not among
/// them, at most `MOST_FOLDERS` in all.
pub fn siblings(first: Vec<i64>, others: impl IntoIterator<Item = i64>) -> (Vec<i64>, usize) {
    let mut have: HashSet<i64> = first.iter().copied().collect();
    let mut all = first;
    let mut dropped = 0;
    for id in others {
        if have.insert(id) {
            if all.len() >= MOST_FOLDERS {
                dropped += 1;
            } else {
                all.push(id);
            }
        }
    }
    let beyond = all.len().saturating_sub(MOST_FOLDERS);
    all.truncate(MOST_FOLDERS);
    (all, dropped + beyond)
}

/// What the page says when copies were left out.
pub fn more_note(dropped: usize) -> Option<String> {
    (dropped > 0).then(|| format!("{dropped} more folders not shown"))
}

/// The ids of the albums that are the record named by `key`, in whatever way the
/// artist and the title are spelled.
pub fn same_record(albums: &[Album], key: &str) -> Vec<i64> {
    albums.iter().filter(|album| self::key(&album.artist, &album.title) == key).map(|album| album.id).collect()
}

/// The ids with one entry for each record, in the order of `ids`, and for each
/// kept id how many rows it stands for (only when more than one). An id the
/// library did not return is kept as it is: a failed read must not empty a grid.
pub fn join_ids(ids: &[i64], albums: &[Album]) -> (Vec<i64>, HashMap<i64, usize>) {
    join_ids_keyed(ids, &keys(albums))
}

/// The record key of each album, which is the costly part of joining: kept by a list that is joined
/// again and again while compilations are found.
pub fn keys(albums: &[Album]) -> HashMap<i64, String> {
    albums.iter().map(|album| (album.id, key(&album.artist, &album.title))).collect()
}

/// `join_ids` with the keys of `keys` (an id without one is kept as it is).
pub fn join_ids_keyed(ids: &[i64], keys: &HashMap<i64, String>) -> (Vec<i64>, HashMap<i64, usize>) {
    let (mut kept, mut leader): (Vec<i64>, HashMap<String, i64>) = (Vec::new(), HashMap::new());
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for &id in ids {
        let key = keys.get(&id).cloned().unwrap_or_default();
        match (key.is_empty(), leader.get(&key)) {
            (false, Some(&first)) => *counts.entry(first).or_insert(1) += 1,
            (false, None) => {
                leader.insert(key, id);
                kept.push(id);
            }
            (true, _) => kept.push(id),
        }
    }
    (kept, counts)
}


/// The one file that holds the whole disc: a track as long as all the others
/// together (within 3 % or 30 s) and more than twice as long as any of them, when
/// there are at least six others. It is left out of the play-through of its copy
/// and shown as a line of its own.
pub fn whole_disc_file(lengths_ms: &[u64]) -> Option<usize> {
    let (at, longest) = lengths_ms.iter().copied().enumerate().max_by_key(|&(_, ms)| ms)?;
    // At least six others, so that a long track on a short record is a track.
    lengths_ms.len().checked_sub(1).filter(|&n| n >= 6)?;
    let sum = lengths_ms.iter().enumerate().filter(|&(i, _)| i != at).fold(0u64, |sum, (_, &ms)| sum.saturating_add(ms));
    let second = lengths_ms.iter().enumerate().filter(|&(i, _)| i != at).map(|(_, &ms)| ms).max()?;
    // As long as the others together, and much longer than any one of them.
    (longest > second.saturating_mul(2) && longest.abs_diff(sum) <= (sum / 33).max(30_000)).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(id: i64, artist: &str, title: &str) -> Album {
        Album { id, title: title.into(), artist: artist.into(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, explicit: None, ai_generated: None }
    }

    #[test]
    fn an_artist_spelled_two_ways_is_one_record_on_the_page_as_in_the_list() {
        let albums = vec![album(1, "A.B", "Duet"), album(2, "A B", "Duet [24-96]"), album(3, "A.B", "Solo")];
        assert_eq!(same_record(&albums, &key("A.B", "Duet")), vec![1, 2]);
    }

    #[test]
    fn words_that_end_like_a_unit_and_ranges_are_names() {
        assert_ne!(key("A", "Rabbit"), key("A", "Rabbit [x]"));
        for name in ["Rabbit (Rabbit)", "Orbit (Orbit)", "Exhibit (Exhibit)"] {
            assert_ne!(key("A", name), key("A", name.split(' ').next().unwrap_or("")), "{name}");
        }
        assert_ne!(key("A", "Hits (1990-2000)"), key("A", "Hits"));
        assert_ne!(key("A", "Hits [1/2]"), key("A", "Hits"));
        assert_eq!(key("A", "Hits [24bit]"), key("A", "Hits"));
        assert_eq!(key("A", "Hits (192 kHz)"), key("A", "Hits"));
    }

    #[test]
    fn a_long_name_with_many_brackets_is_read_in_short_time() {
        let name = "(".repeat(100_000);
        let start = std::time::Instant::now();
        let _ = key("A", &name);
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn years_and_numbers_are_part_of_a_name_but_rates_are_not() {
        assert_ne!(key("A", "Greatest Hits (2001)"), key("A", "Greatest Hits (2019)"));
        assert_ne!(key("A", "Untitled (10)"), key("A", "Untitled (11)"));
        for rate in ["[24-96]", "[16-44.1]", "(24/96)", "[24 bit]", "(96 kHz)", "[24bit 96kHz]"] {
            assert_eq!(key("A", &format!("Elephant {rate}")), key("A", "Elephant"), "{rate}");
        }
    }

    #[test]
    fn an_entry_for_several_folders_says_so() {
        assert_eq!(with_count("Band", 2), "Band · 2 folders");
        let albums = vec![album(1, "Band", "Live"), album(2, "Band", "Live [HD]")];
        let (kept, counts) = join_ids(&[1, 2], &albums);
        assert_eq!(kept, vec![1]);
        assert_eq!(with_count("Band", counts[&1]), "Band · 2 folders");
    }

    #[test]
    fn the_rows_of_a_record_are_capped_and_read_in_chunks() {
        let (all, dropped) = siblings(vec![1], 2..200);
        assert_eq!(all.len(), MOST_FOLDERS);
        assert_eq!(dropped, 199 - MOST_FOLDERS);
        assert_eq!(more_note(dropped), Some("167 more folders not shown".to_string()));
        assert_eq!(more_note(0), None);
        assert_eq!(siblings(vec![1, 2], [2, 3, 3]), (vec![1, 2, 3], 0));
        let ids: Vec<i64> = (0..1200).collect();
        let mut calls = Vec::new();
        let read = read_in_chunks(&ids, |chunk| {
            calls.push(chunk.len());
            Vec::new()
        });
        assert!(read.is_empty());
        assert_eq!(calls, vec![500, 500, 200]);
    }

    #[test]
    fn different_records_of_one_name_do_not_share_a_key() {
        assert_ne!(key("A", "Untitled (1)"), key("A", "Untitled (2)"));
        assert_ne!(key("A", "Live"), key("A", "Live (Disc 2)"));
        assert_ne!(key("AC/DC", "Live"), key("ACDC", "Live"));
        assert_eq!(key("A", "Elephant [SACD]"), key("A", "Elephant (Deluxe Edition) [24-96]"));
    }

    #[test]
    fn missing_ids_are_kept_and_the_order_of_the_ids_decides_the_leader() {
        let albums = vec![album(3, "W", "Elephant"), album(1, "W", "Elephant [CD]"), album(2, "X", "Other")];
        let (kept, counts) = join_ids(&[1, 9, 2, 3], &albums);
        assert_eq!(kept, vec![1, 9, 2]);
        assert_eq!(counts.get(&1), Some(&2));
    }

    #[test]
    fn spelling_brackets_and_case_do_not_tell_records_apart() {
        assert_eq!(key("The White Stripes", "Elephant"), key("the white stripes", "Elephant [24-96]"));
        assert_eq!(key("A", "Elephant (Deluxe Edition)"), key("A", "ELEPHANT"));
        assert_ne!(key("A", "Elephant"), key("B", "Elephant"));
        assert_ne!(key("A", "Elephant"), key("A", "Elephant II"));
        assert_eq!(key("", "Elephant"), "");
    }

    #[test]
    fn five_rows_of_one_record_are_one_entry_and_the_rest_keep_their_place() {
        let rows = vec![album(1, "W", "Elephant"), album(2, "X", "Other"), album(3, "W", "Elephant [SACD]"), album(4, "", ""), album(5, "", "")];
        let ids: Vec<i64> = collapse(rows).iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![1, 2, 4, 5], "records without an artist or a title are never joined");
    }

    #[test]
    fn seven_thousand_rows_are_grouped_fast() {
        let rows: Vec<Album> = (0..7000).map(|i| album(i, &format!("Artist {}", i % 1000), &format!("Title {}", i % 1000))).collect();
        let start = std::time::Instant::now();
        let kept = collapse(rows);
        let took = start.elapsed();
        assert!(kept.len() < 7000);
        assert!(took < std::time::Duration::from_secs(10), "{took:?}");
    }

    #[test]
    fn a_library_shaped_like_the_owners_is_counted() {
        // 6,726 rows; 608 names with 1,709 rows between them (up to 20 for one name); the rest alone.
        let mut rows: Vec<Album> = Vec::new();
        let mut id = 0;
        // 20 + 475 x 3 + 132 x 2 = 1,709
        for name in 0..608usize {
            let count = match name { 0 => 20, 1..=475 => 3, _ => 2 };
            for _ in 0..count {
                rows.push(album(id, "Artist", &format!("Name {name}")));
                id += 1;
            }
        }
        assert_eq!(rows.len(), 1_709);
        for i in 0..(6_726 - 1_709) {
            rows.push(album(id, &format!("Solo {i}"), &format!("Alone {i}")));
            id += 1;
        }
        assert_eq!(rows.len(), 6_726);
        let start = std::time::Instant::now();
        let kept = collapse(rows);
        let took = start.elapsed();
        assert_eq!(kept.len(), 6_726 - 1_709 + 608, "entries left");
        assert!(took < std::time::Duration::from_secs(10), "{took:?}");
    }

    #[test]
    fn the_file_with_the_whole_disc_is_found_and_a_long_track_is_not() {
        let mut songs: Vec<u64> = vec![240_000; 16];
        assert_eq!(whole_disc_file(&[u64::MAX; 8]), None);
        songs.push(240_000 * 16 + 3_000);
        assert_eq!(whole_disc_file(&songs), Some(16));
        let long: Vec<u64> = vec![240_000, 250_000, 230_000, 1_200_000];
        // Six real tracks and one long one that is not their sum stay as they are.
        assert_eq!(whole_disc_file(&[240_000, 250_000, 230_000, 200_000, 260_000, 210_000, 900_000]), None);
        assert_eq!(whole_disc_file(&long), None);
        assert_eq!(whole_disc_file(&[600_000, 600_000]), None);
    }
}
