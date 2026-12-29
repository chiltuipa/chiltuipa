//! A folder that holds a record more than once.
//!
//! Chilpa keeps records in different folders apart as editions. Files of
//! several editions in one folder (a CD rip and a 24-bit copy side by side)
//! are one record to its library, and a list of it plays songs twice. They
//! are told apart here by folder and format, as copies when the same disc and
//! track number is in more than one of them, and only when that gives whole
//! runs, 1 to n, for every copy. Parts that share no track with another are
//! the discs of a set and join the copy whose folder name they resemble; the
//! same song twice in one folder and format (a disc image beside its files) is
//! one copy. Two different rips in one folder and format cannot be told apart
//! (nothing says which song is whose) and stay one record. A box set or a bonus
//! track in another format stays as it is.

use chilpa_api::TrackRow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What of a track is needed to tell editions apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// The whole folder path: copies are kept apart by it, and a part joins the
    /// copy whose path begins most like its own ("Elephant HD/Disc 2").
    pub folder: String,
    /// "FLAC 24-96": format and depth.
    pub format: String,
    /// What ranks the editions: tier, bits, rate.
    pub rank: (i32, Option<u8>, Option<u32>),
    pub disc: u16,
    pub number: u16,
    pub title: String,
    pub ms: u64,
}

impl Song {
    pub fn of(row: &TrackRow) -> Song {
        Song {
            folder: image_as_folder(std::path::Path::new(&row.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()),
            format: row.quality.brief(),
            rank: (row.quality.tier.rank(), row.quality.bits, row.quality.rate_hz),
            disc: row.disc.max(1),
            number: row.number,
            title: row.title.clone(),
            ms: row.duration_ms,
        }
    }
}

/// A disc image counts as the folder it is in: "Elephant.iso" is "Elephant".
fn image_as_folder(path: String) -> String {
    match path.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("iso") && !ext.contains('/') => stem.to_string(),
        _ => path,
    }
}

/// The songs of a record, by position, as one list per edition. One list,
/// holding everything, when there is nothing to tell apart.
pub fn split(songs: &[Song]) -> Vec<Vec<usize>> {
    let whole = || vec![(0..songs.len()).collect::<Vec<usize>>()];
    // A part is the songs of one folder in one format, and of one copy: the
    // same song twice in it with the same title and length (a disc image beside
    // the files made from it) is one copy. A different song at the same place
    // (two rips in one folder and format) cannot be assigned to either rip: the
    // files carry nothing that says which song belongs to which, and a guess by
    // arrival order mixes them. The record is then returned whole, which plays
    // songs twice but never plays a song of one copy inside another. A record in
    // more than 64 parts is returned whole too: it is not a record, and it keeps
    // the work small.
    type Key<'a> = (&'a str, &'a str, usize);
    type Seen<'a> = HashMap<(u16, u16), (&'a str, u64)>;
    let mut parts: Vec<(Key, Vec<usize>)> = Vec::new();
    let mut seen: Vec<Seen> = Vec::new();
    let mut index: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (at, song) in songs.iter().enumerate() {
        let group = index.entry((song.folder.as_str(), song.format.as_str())).or_default();
        let place = (song.disc, song.number);
        let same = |s: &Seen, song: &Song| match s.get(&place) {
            None => true,
            // A song without a number has no place: it fits anywhere.
            Some(&(title, ms)) => song.number == 0 || (title.eq_ignore_ascii_case(&song.title) && ms.abs_diff(song.ms) <= 2000),
        };
        let found = group.iter().copied().find(|&p| same(&seen[p], song));
        let p = match found {
            Some(p) => p,
            None if !group.is_empty() || parts.len() >= 64 => return whole(),
            None => {
                parts.push(((song.folder.as_str(), song.format.as_str(), 0), Vec::new()));
                seen.push(HashMap::new());
                group.push(parts.len() - 1);
                parts.len() - 1
            }
        };
        parts[p].1.push(at);
        seen[p].entry(place).or_insert((song.title.as_str(), song.ms));
    }
    if parts.len() < 2 {
        return whole();
    }
    // The order the library hands the songs over must not decide anything.
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    let places: Vec<HashSet<(u16, u16)>> = parts.iter().map(|(_, m)| m.iter().filter(|&&i| songs[i].number > 0).map(|&i| (songs[i].disc, songs[i].number)).collect()).collect();
    // Parts that share no disc and track with any other are the discs of a set
    // in folders or rates of their own: they join the copy whose folder name
    // begins most like theirs (the first by folder name on a tie). One that has
    // no beginning in common with any copy stays a line of its own.
    let alone: Vec<bool> = (0..parts.len()).map(|i| (0..parts.len()).all(|j| i == j || places[i].is_disjoint(&places[j]))).collect();
    let mut lists: Vec<Vec<usize>> = Vec::new();
    let mut at_list: Vec<Option<usize>> = vec![None; parts.len()];
    for (i, (_, members)) in parts.iter().enumerate() {
        if !alone[i] {
            at_list[i] = Some(lists.len());
            lists.push(members.clone());
        }
    }
    if lists.len() < 2 {
        // Nothing overlaps anywhere: one copy, or a box set. Not told apart.
        return whole();
    }
    for (i, (key, members)) in parts.iter().enumerate() {
        if !alone[i] {
            continue;
        }
        let mine = shown(key.0);
        let common = |j: usize| resemblance(&shown(parts[j].0 .0), &mine);
        let target = (0..parts.len()).filter(|&j| !alone[j]).max_by_key(|&j| (common(j), std::cmp::Reverse(j)));
        match target.filter(|&j| common(j) > 0).and_then(|j| at_list[j]) {
            Some(l) => lists[l].extend(members),
            None => lists.push(members.clone()),
        }
    }
    if !lists.iter().all(|members| complete(songs, members)) {
        return whole();
    }
    // The best quality first, in the order the files came otherwise.
    let best = |members: &Vec<usize>| members.iter().map(|&m| songs[m].rank).max();
    lists.sort_by_key(|members| std::cmp::Reverse(best(members)));
    for members in &mut lists {
        members.sort_unstable_by_key(|&m| {
            let s = &songs[m];
            (s.disc, s.number, m)
        });
    }
    lists
}

/// Every disc of these songs counts 1, 2, 3 up to its last track.
fn complete(songs: &[Song], members: &[usize]) -> bool {
    let mut discs: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
    for &m in members {
        discs.entry(songs[m].disc).or_default().push(songs[m].number);
    }
    discs.values_mut().all(|numbers| {
        numbers.sort_unstable();
        numbers.dedup();
        numbers.iter().enumerate().all(|(at, &number)| usize::from(number) == at + 1)
    })
}

/// The folder a file is in, by its name.
pub fn folder(path: &str) -> String {
    let parent = std::path::Path::new(path).parent();
    parent.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// How many characters two folder names share at their start, in whole words: 0 when
/// that is under 4 (a shared letter is no resemblance: "Extra" and "Elephant").
fn resemblance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let goes_on = |w: &[char]| w.get(n).is_some_and(|c| c.is_alphanumeric());
    if goes_on(&a) || goes_on(&b) {
        while n > 0 && a[n - 1].is_alphanumeric() {
            n -= 1;
        }
    }
    if n >= 4 { n } else { 0 }
}

/// The folder as it is shown: its name, with the one above it for "Disc 2" and the like.
fn shown(path: &str) -> String {
    let p = std::path::Path::new(path);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_lowercase();
    // "Disc 2", "CD1", "cd 02": the word and then a number.
    let numbered = |word: &str| lower.strip_prefix(word).is_some_and(|rest| rest.trim_start_matches([' ', '-', '_', '.']).starts_with(|c: char| c.is_ascii_digit()));
    if numbered("disc") || numbered("cd") {
        if let Some(up) = p.parent().and_then(|u| u.file_name()) {
            return format!("{}/{name}", up.to_string_lossy());
        }
    }
    name
}

/// "FLAC 24-192 · 14 songs · folder".
pub fn label(songs: &[Song], members: &[usize]) -> String {
    let first = &songs[members[0]];
    let mut formats: Vec<&str> = Vec::new();
    for &m in members {
        if !formats.contains(&songs[m].format.as_str()) {
            formats.push(songs[m].format.as_str());
        }
    }
    let count = if members.len() == 1 { "1 song".to_string() } else { format!("{} songs", members.len()) };
    [formats.join(" + "), count, shown(&first.folder)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(folder: &str, format: &str, rank: u8, number: u16, disc: u16, title: &str) -> Song {
        Song { folder: folder.into(), format: format.into(), rank: (3, Some(rank), None), disc, number, title: title.into(), ms: u64::from(number) * 1000 }
    }

    fn album(n: u16, format: &str, rank: u8) -> Vec<Song> {
        (1..=n).map(|i| song("Elephant", format, rank, i, 1, &format!("Song {i}"))).collect()
    }

    fn alternate(a: Vec<Song>, b: Vec<Song>) -> Vec<Song> {
        a.into_iter().zip(b).flat_map(|(x, y)| [x, y]).collect()
    }

    #[test]
    fn two_editions_in_one_folder_come_apart_best_first() {
        let rows = alternate(album(14, "FLAC 16-44.1", 16), album(14, "FLAC 24-192", 24));
        let parts = split(&rows);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].len(), 14);
        assert!(parts[0].iter().all(|&i| rows[i].format == "FLAC 24-192"), "24-192 first");
        assert!(parts[1].iter().all(|&i| rows[i].format == "FLAC 16-44.1"));
        assert_eq!(label(&rows, &parts[0]), "FLAC 24-192 · 14 songs · Elephant");
        // Each edition keeps the record's order.
        assert!(parts[0].windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_name_that_shares_one_letter_is_not_alike() {
        assert_eq!(resemblance("Extra", "Elephant"), 0);
        assert_eq!(resemblance("Elephant HD", "Elephant CD"), 9);
        assert_eq!(resemblance("Elephants", "Elephant"), 0);
    }

    #[test]
    fn songs_without_a_disc_number_overlap_with_disc_one() {
        // Disc 0 (untagged) counts as disc 1, so two copies of one record do overlap.
        let mut a: Vec<Song> = (1..=3).map(|n| song("A", "FLAC 16-44.1", 16, n, 0, &format!("S{n}"))).collect();
        let b: Vec<Song> = (1..=3).map(|n| song("B", "FLAC 24-96", 24, n, 1, &format!("S{n}"))).collect();
        a.iter_mut().for_each(|s| s.disc = s.disc.max(1));
        a.extend(b);
        assert_eq!(split(&a).len(), 2);
    }

    #[test]
    fn two_rips_in_one_folder_and_format_are_not_told_apart_in_any_order() {
        // B is 40 s longer at every place. Nothing says which song of place 2 is A's:
        // whatever the order, the record stays whole and no song is put in the wrong copy.
        let song_at = |n: u16, extra: u64| { let mut s = song("Elephant", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}")); s.ms += extra; s };
        let (a, b): (Vec<Song>, Vec<Song>) = ((1..=6).map(|n| song_at(n, 0)).collect(), (1..=6).map(|n| song_at(n, 40_000)).collect());
        let all: Vec<usize> = (0..12).collect();
        let sorted = alternate(a.clone(), b.clone());
        let mut swapped = sorted.clone();
        swapped.swap(2, 3);
        let mut shuffled = sorted.clone();
        shuffled.reverse();
        shuffled.swap(1, 6);
        for rows in [sorted, swapped, shuffled] {
            assert_eq!(split(&rows), vec![all.clone()]);
        }
    }

    #[test]
    fn the_same_song_at_the_same_length_twice_stays_one_copy_and_that_is_the_trade_off() {
        // A disc image beside its files cannot be told from a second identical rip; it is one copy.
        let parts = split(&alternate(album(14, "FLAC 16-44.1", 16), album(14, "FLAC 16-44.1", 16)));
        assert_eq!(parts.len(), 1);
    }

    #[test]
    fn a_record_in_64_parts_is_looked_at_and_in_65_it_is_left_whole() {
        let rows = |n: usize| -> Vec<Song> { (0..n).flat_map(|f| (1..=3).map(move |i| song(&format!("copy {f:03}"), "FLAC 16-44.1", 16, i, 1, &format!("Song {i}")))).collect() };
        assert_eq!(split(&rows(64)).len(), 64);
        assert_eq!(split(&rows(65)).len(), 1);
    }

    #[test]
    fn copies_in_other_folders_in_one_format_come_apart() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("CD one", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=14).map(|n| song("CD two", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))));
        assert_eq!(split(&rows).len(), 2);
    }

    #[test]
    fn an_image_and_its_files_are_one_copy_beside_a_cd_in_another_folder() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Elephant SACD", "DSD 1-bit", 1, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=14).map(|n| song("Elephant SACD", "DSD 1-bit", 1, n, 1, &format!("Song {n}"))));
        rows.extend((1..=14).map(|n| song("Elephant CD", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))));
        let parts = split(&rows);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts.iter().any(|p| p.len() == 28) && parts.iter().any(|p| p.len() == 14));
    }

    #[test]
    fn different_albums_of_one_name_with_other_songs_are_not_told_apart_here() {
        // No song of one is the position of another in two runs: nothing overlapping, no split.
        let mut rows: Vec<Song> = (1..=10).map(|n| song("Live", "FLAC 16-44.1", 16, n, 1, &format!("Live {n}"))).collect();
        rows.extend((11..=20).map(|n| song("Studio", "FLAC 16-44.1", 16, n, 1, &format!("Studio {n}"))));
        assert_eq!(split(&rows).len(), 1);
    }

    #[test]
    fn a_hundred_thousand_songs_in_many_folders_are_left_whole() {
        let rows: Vec<Song> = (0..100_000u32).map(|i| song(&format!("folder {i}"), "FLAC 16-44.1", 16, (i % 60) as u16 + 1, 1, "x")).collect();
        assert_eq!(split(&rows).len(), 1);
    }

    #[test]
    fn a_part_with_nothing_in_common_stays_its_own_line_and_the_order_decides_nothing() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Elephant CD", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=14).map(|n| song("Elephant HD", "FLAC 24-96", 24, n, 1, &format!("Song {n}"))));
        // A disc 2 whose folder is named like the HD copy joins it; one named otherwise is a line of its own.
        let mut with_disc = rows.clone();
        with_disc.extend((1..=5).map(|n| song("Elephant HD disc 2", "FLAC 24-96", 24, n, 2, "x")));
        assert_eq!(split(&with_disc).iter().map(Vec::len).collect::<Vec<_>>(), vec![19, 14]);
        let mut reversed = with_disc.clone();
        reversed.reverse();
        let sizes = |r: &[Song]| { let mut s: Vec<Vec<(String, u16, u16)>> = split(r).iter().map(|p| { let mut v: Vec<_> = p.iter().map(|&i| (r[i].folder.clone(), r[i].disc, r[i].number)).collect(); v.sort(); v }).collect(); s.sort(); s };
        assert_eq!(sizes(&with_disc), sizes(&reversed));
        let mut stray = rows;
        stray.extend((1..=5).map(|n| song("Bonus", "FLAC 24-96", 24, n, 2, "x")));
        assert_eq!(split(&stray).len(), 3);
    }

    #[test]
    fn a_stray_folder_beside_copies_with_a_shared_parent_stays_its_own_line() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Stripes/Elephant CD", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=14).map(|n| song("Stripes/Elephant HD", "FLAC 24-96", 24, n, 1, &format!("Song {n}"))));
        rows.extend((1..=3).map(|n| song("Stripes/Bonus", "MP3", 0, n, 2, &format!("Extra {n}"))));
        let mut members: Vec<usize> = split(&rows).iter().map(Vec::len).collect();
        members.sort_unstable();
        assert_eq!(members, vec![3, 14, 14]);
    }

    #[test]
    fn only_folders_named_disc_or_cd_with_a_number_count_as_discs() {
        assert_eq!(shown("a/Elephant HD/Disc 2"), "Elephant HD/Disc 2");
        assert_eq!(shown("a/Elephant/CD1"), "Elephant/CD1");
        assert_eq!(shown("a/Discovery"), "Discovery");
        assert_eq!(shown("a/Cdr rips"), "Cdr rips");
        assert_eq!(shown("a/Elephant/CD one"), "CD one");
        assert_eq!(shown("a/Elephant/CD - Remastered"), "CD - Remastered");
    }

    #[test]
    fn discs_in_folders_named_disc_join_the_copy_above_them() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Stripes/Elephant CD", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=17).map(|n| song("Stripes/Elephant Japan", "FLAC 16-44.1", 16, n, 1, &format!("Song {n}"))));
        rows.extend((1..=14).map(|n| song("Stripes/Elephant HD/Disc 1", "FLAC 24-192", 24, n, 1, &format!("Song {n}"))));
        rows.extend((1..=27).map(|n| song("Stripes/Elephant HD/Disc 2", "FLAC 24-96", 24, n, 2, &format!("Song {n}"))));
        let mut members: Vec<usize> = split(&rows).iter().map(Vec::len).collect();
        members.sort();
        assert_eq!(members, vec![14, 17, 41]);
    }

    #[test]
    fn a_disc_image_counts_as_its_folder_and_a_dot_in_a_name_is_not_an_extension() {
        assert_eq!(image_as_folder("a/Elephant.iso".into()), "a/Elephant");
        assert_eq!(image_as_folder("a/Elephant.ISO".into()), "a/Elephant");
        assert_eq!(image_as_folder("a.b/Elephant".into()), "a.b/Elephant");
        assert_eq!(image_as_folder("a/Vol. 2".into()), "a/Vol. 2");
    }

    #[test]
    fn the_same_songs_twice_in_one_folder_and_format_are_one_copy() {
        // A disc image beside the files it was made into.
        let rows = alternate(album(14, "DSD", 64), album(14, "DSD", 64));
        assert_eq!(split(&rows), vec![(0..28).collect::<Vec<_>>()]);
    }

    #[test]
    fn two_discs_at_two_rates_in_folders_of_their_own_are_one_copy() {
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Elephant (HD)", "FLAC 24-192", 24, n, 1, &format!("Song {n}"))).collect();
        rows.extend((1..=27).map(|n| song("Elephant (HD) disc 2", "FLAC 24-96", 24, n, 2, &format!("Other {n}"))));
        assert_eq!(split(&rows), vec![(0..41).collect::<Vec<_>>()]);
        let all: Vec<usize> = (0..41).collect();
        assert_eq!(label(&rows, &all), "FLAC 24-192 + FLAC 24-96 · 41 songs · Elephant (HD)");
    }

    #[test]
    fn a_bonus_track_in_another_format_does_not_split_the_record() {
        let mut rows = album(12, "FLAC 16-44.1", 16);
        rows.push(song("Elephant", "MP3", 0, 13, 1, "Bonus"));
        assert_eq!(split(&rows), vec![(0..13).collect::<Vec<_>>()]);
    }

    #[test]
    fn a_box_set_with_discs_in_one_format_stays_whole() {
        let rows: Vec<Song> = (1..=2).flat_map(|d| (1..=5).map(move |i| song("Box", "FLAC 16-44.1", 16, i, d, &format!("Song {d}.{i}")))).collect();
        assert_eq!(split(&rows).len(), 1);
    }

    #[test]
    fn two_formats_that_do_not_run_from_one_stay_whole() {
        let mut rows = album(6, "FLAC 16-44.1", 16);
        rows.extend((7..=12).map(|i| song("Elephant", "MP3", 0, i, 1, &format!("Song {i}"))));
        assert_eq!(split(&rows).len(), 1);
    }

    #[test]
    fn editions_in_folders_of_their_own_are_not_mixed_up() {
        let mut rows = album(3, "FLAC 16-44.1", 16);
        rows.extend((1..=3).map(|i| song("Elephant (2)", "FLAC 16-44.1", 16, i, 1, &format!("Song {i}"))));
        assert_eq!(split(&rows).len(), 2);
    }

    #[test]
    fn one_edition_is_one_list_and_nothing_is_nothing() {
        let rows = album(9, "FLAC 16-44.1", 16);
        assert_eq!(split(&rows), vec![(0..9).collect::<Vec<_>>()]);
        assert_eq!(split(&[]), vec![Vec::<usize>::new()]);
    }

    #[test]
    fn joined_alone_part_keeps_the_order_of_the_files() {
        let mut s0 = song("Elephant", "FLAC 16-44.1", 16, 1, 0, "Song 1");
        s0.rank = (0, None, None);
        let mut s1 = song("Elephant", "FLAC 24-96", 24, 1, 2, "Song 1");
        s1.rank = (0, None, None);
        let mut s2 = song("Elephant (2)", "FLAC 16-44.1", 16, 1, 2, "Song 1");
        s2.rank = (0, None, None);
        let lists = split(&[s0, s1, s2]);
        assert!(lists.iter().all(|list| list.windows(2).all(|pair| pair[0] < pair[1])), "{lists:?}");
        assert_eq!(lists, vec![vec![0, 1], vec![2]]);
    }

    #[test]
    fn editions_sort_by_disc_then_track_number_not_input_order() {
        // Two editions handed over scrambled: disc 2 before disc 1, track 3 before track 1.
        let rows = vec![
            song("z/Elephant CD", "FLAC 16-44.1", 16, 2, 2, "CD D2T2"),
            song("a/Elephant HD", "FLAC 24-96", 24, 3, 1, "HD D1T3"),
            song("z/Elephant CD", "FLAC 16-44.1", 16, 1, 1, "CD D1T1"),
            song("a/Elephant HD", "FLAC 24-96", 24, 1, 2, "HD D2T1"),
            song("z/Elephant CD", "FLAC 16-44.1", 16, 2, 1, "CD D1T2"),
            song("a/Elephant HD", "FLAC 24-96", 24, 1, 1, "HD D1T1"),
            song("z/Elephant CD", "FLAC 16-44.1", 16, 3, 1, "CD D1T3"),
            song("a/Elephant HD", "FLAC 24-96", 24, 2, 1, "HD D1T2"),
            song("z/Elephant CD", "FLAC 16-44.1", 16, 1, 2, "CD D2T1"),
            song("a/Elephant HD", "FLAC 24-96", 24, 2, 2, "HD D2T2"),
        ];
        let parts = split(&rows);
        assert_eq!(parts.len(), 2, "{parts:?}");
        let keys = |p: &[usize]| -> Vec<(u16, u16)> { p.iter().map(|&i| (rows[i].disc, rows[i].number)).collect() };
        assert_eq!(keys(&parts[0]), vec![(1, 1), (1, 2), (1, 3), (2, 1), (2, 2)], "HD order");
        assert_eq!(keys(&parts[1]), vec![(1, 1), (1, 2), (1, 3), (2, 1), (2, 2)], "CD order");
    }

    #[test]
    fn split_edition_reorders_disc_two_before_disc_one() {
        let rows = vec![
            song("Elephant (2)", "FLAC 16-44.1", 16, 1, 2, "D2T1"),
            song("Elephant (2)", "FLAC 16-44.1", 16, 1, 1, "D1T1"),
            song("Elephant (1)", "FLAC 16-44.1", 16, 1, 1, "Other D1T1"),
        ];
        let parts = split(&rows);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert_eq!(parts[1], vec![1, 0]);
    }

    #[test]
    fn mixed_24_192_and_96_set_in_one_folder_is_not_split_by_format() {
        // Disc 1 in 24-192 and disc 2 in 24-96 sharing one folder: no repeated (disc, number), so one copy.
        let mut rows: Vec<Song> = (1..=14).map(|n| song("Elephant HD", "FLAC 24-192", 24, n, 1, &format!("D1 {n}"))).collect();
        rows.extend((1..=27).map(|n| song("Elephant HD", "FLAC 24-96", 24, n, 2, &format!("D2 {n}"))));
        let parts = split(&rows);
        assert_eq!(parts.len(), 1, "one two-disc set, not split by format");
        assert_eq!(parts[0].len(), 41);
    }

    #[test]
    fn subsonic_style_paths_stay_apart_and_in_album_order() {
        // Server tracks often hide local folders behind opaque URIs.
        let rows = vec![
            song("subsonic://srv/album/10", "FLAC 16-44.1", 16, 2, 1, "B"),
            song("subsonic://srv/album/20", "FLAC 24-96", 24, 2, 1, "B"),
            song("subsonic://srv/album/10", "FLAC 16-44.1", 16, 1, 1, "A"),
            song("subsonic://srv/album/20", "FLAC 24-96", 24, 1, 1, "A"),
        ];
        let parts = split(&rows);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts[0].iter().all(|&i| rows[i].format == "FLAC 24-96"));
        assert_eq!(parts[0].iter().map(|&i| rows[i].number).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(parts[1].iter().map(|&i| rows[i].number).collect::<Vec<_>>(), vec![1, 2]);
    }
}
