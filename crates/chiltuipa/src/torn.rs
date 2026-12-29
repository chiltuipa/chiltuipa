//! A compilation a music server tore into one album for each track artist, found
//! again from the albums and their songs. The rule that decides what is one
//! compilation is `chilpa_chiltuipa_copies::compilations`; this file reads the library's
//! rows for it in small slices, and joins lists and search results by what it finds.

use chilpa_api::{Album, TrackRow};
use std::collections::{HashMap, HashSet};

/// What an entry that is a whole compilation says as its artist.
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// No compilation has more parts than this.
pub const MOST_PARTS: usize = 200;

/// A sanity bound for one group: a group of albums that claim more songs than this in all is a
/// name shared by many records, not a compilation, and its songs are not read. There is no bound
/// for the library as a whole: the reading goes on in slices until every group was met.
pub const MOST_GROUP_SONGS: usize = 20_000;

/// The song rows read in one slice, between two ticks of the window. A slice ends after the album
/// that passed it, so a slice reads at most this many rows plus those of one album.
pub const SLICE_SONGS: usize = 40;

/// What the read of one album costs at least, in song rows: most parts of a torn compilation hold one
/// song, and a slice must bound the calls into the library too.
const LEAST_COST: usize = 5;

/// Minimal fields of one album kept during a compilation hunt (no cover paths or play stats).
#[derive(Clone)]
struct Candidate {
    id: i64,
    title: String,
    year: Option<i32>,
    artist: String,
    track_count: usize,
}

impl Candidate {
    fn from_album(album: &Album) -> Self {
        Candidate {
            id: album.id,
            title: album.title.clone(),
            year: album.year,
            artist: album.artist.clone(),
            track_count: album.track_count,
        }
    }
}

/// Looks for the compilations of a library in small slices: first the albums are read a chunk at
/// a time (keeping only the fields needed to group candidate titles and dropping non-candidates as
/// soon as loading finishes), then the song rows of the albums of each candidate group (three or
/// more albums that share a title and a year, by three or more different artists), a few at a time.
/// Each call of `step` does one slice and says which compilations it completed; a group is judged
/// on its own, so the groups found are the same whatever the order or the size of the slices.
pub struct Hunt {
    ids: Vec<i64>,
    at: usize,
    by_name: std::collections::BTreeMap<(String, Option<i32>), Vec<Candidate>>,
    seen: usize,
    loaded: bool,
    queue: std::collections::VecDeque<Vec<Candidate>>,
    current: Vec<Candidate>,
    next: usize,
    parts: Vec<chilpa_chiltuipa_copies::Part>,
}

impl Hunt {
    /// A hunt that first reads the albums `ids`.
    pub fn reading(ids: Vec<i64>) -> Self {
        Hunt {
            ids,
            at: 0,
            by_name: std::collections::BTreeMap::new(),
            seen: 0,
            loaded: false,
            queue: Default::default(),
            current: Vec::new(),
            next: 0,
            parts: Vec::new(),
        }
    }

    /// A hunt over albums that are at hand.
    pub fn of(albums: &[Album]) -> Self {
        let mut hunt = Hunt::reading(Vec::new());
        hunt.ingest(albums);
        hunt
    }

    fn ingest(&mut self, albums: &[Album]) {
        for album in albums {
            self.seen += 1;
            let title = chilpa_chiltuipa_copies::title_key(&album.title);
            if !title.is_empty() && !album.artist.trim().is_empty() {
                let slot = self.by_name.entry((title, album.year)).or_default();
                if slot.len() <= MOST_PARTS {
                    slot.push(Candidate::from_album(album));
                }
            }
        }
    }

    /// How many albums the hunt has read so far.
    pub fn seen(&self) -> usize {
        self.seen
    }

    /// How many non-candidate entries are currently retained (0 once loading finishes).
    #[cfg(test)]
    fn buffered_groups(&self) -> usize {
        self.by_name.len()
    }

    /// Whether every album was read.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Whether every candidate group was met.
    pub fn finished(&self) -> bool {
        self.loaded && self.queue.is_empty() && self.next >= self.current.len() && self.parts.is_empty()
    }

    /// One slice: a chunk of albums while they are read, then albums of groups until `budget` song
    /// rows were read. The compilations this slice completed, as lists of ids.
    pub fn step(&mut self, read: &mut dyn FnMut(&[i64]) -> Vec<Album>, rows: &mut dyn FnMut(i64) -> Vec<TrackRow>, budget: usize) -> Vec<Vec<i64>> {
        if !self.loaded {
            if self.at < self.ids.len() {
                let end = (self.at + crate::copies::CHUNK).min(self.ids.len());
                let chunk = read(&self.ids[self.at..end]);
                self.ingest(&chunk);
                self.at = end;
                if end < self.ids.len() {
                    return Vec::new();
                }
            }
            self.loaded = true;
            let by_name = std::mem::take(&mut self.by_name);
            let distinct = |g: &Vec<Candidate>| g.iter().map(|a| chilpa_chiltuipa_copies::credit_key(&a.artist)).collect::<HashSet<_>>().len();
            self.queue = by_name
                .into_values()
                .filter(|g| g.len() <= MOST_PARTS && distinct(g) >= chilpa_chiltuipa_copies::LEAST_PARTS)
                .collect();
            return Vec::new();
        }
        let (mut spent, mut found) = (0, Vec::new());
        while spent < budget {
            if self.next >= self.current.len() {
                if !self.parts.is_empty() {
                    found.extend(chilpa_chiltuipa_copies::compilations(&self.parts));
                    self.parts.clear();
                }
                let Some(group) = self.queue.pop_front() else { break };
                // What the albums say they hold, at least one song each.
                if group.iter().map(|a| a.track_count.max(1)).sum::<usize>() > MOST_GROUP_SONGS {
                    continue;
                }
                (self.current, self.next) = (group, 0);
                continue;
            }
            let album = &self.current[self.next];
            self.next += 1;
            let rows = rows(album.id);
            spent += rows.len().max(LEAST_COST);
            let songs = rows.iter().map(|r| chilpa_chiltuipa_copies::Place { disc: r.disc, number: r.number, path: r.path.clone() }).collect();
            self.parts.push(chilpa_chiltuipa_copies::Part { id: album.id, title: album.title.clone(), year: album.year, album_artist: album.artist.clone(), songs });
        }
        // A budget spent on the last album of the last group: the group is judged now, not a slice later.
        if self.next >= self.current.len() && !self.parts.is_empty() {
            found.extend(chilpa_chiltuipa_copies::compilations(&self.parts));
            self.parts.clear();
        }
        found
    }
}

/// The compilations of `albums`, found in one go (the slices of `Hunt` run to the end).
pub fn compilation_parts(albums: &[Album], mut rows: impl FnMut(i64) -> Vec<TrackRow>) -> Vec<Vec<i64>> {
    let mut hunt = Hunt::of(albums);
    let mut found = Vec::new();
    while !hunt.finished() {
        found.extend(hunt.step(&mut |_| Vec::new(), &mut rows, usize::MAX));
    }
    merge(&mut found, Vec::new());
    found
}

/// Where the cursor and the first row on screen go when a list is joined again into `kept`: the
/// cursor stays on the album `selected` (or on the entry of the compilation that took it in), and the
/// row keeps its place on the screen. Without such an album the cursor keeps its number.
pub fn follow(kept: &[i64], selected: Option<i64>, groups: &[Vec<i64>], cursor: usize, top: usize) -> (usize, usize) {
    let entry = selected.and_then(|id| {
        let first = parts_with(groups, id).first().copied().unwrap_or(id);
        kept.iter().position(|&k| k == id || k == first)
    });
    let at = entry.unwrap_or(cursor).min(kept.len().saturating_sub(1));
    (at, at.saturating_sub(cursor.saturating_sub(top)))
}

/// Puts the groups `new` among the `known` ones: sorted by first id, none twice, so that the
/// order in which groups were found does not show in the answer. A known group that shares an album
/// with a new one is an older reading of the same compilation and makes room for it.
pub fn merge(known: &mut Vec<Vec<i64>>, new: Vec<Vec<i64>>) {
    let taken: HashSet<i64> = new.iter().flatten().copied().collect();
    known.retain(|group| !group.iter().any(|id| taken.contains(id)));
    known.extend(new);
    known.sort();
    known.dedup();
}

/// Whether a list of `albums` albums could hold a whole group.
pub fn could_hold_group(albums: usize) -> bool {
    albums >= chilpa_chiltuipa_copies::LEAST_PARTS
}

/// The groups of which every part is in `present`: a list that lacks a part
/// does not show the group as one entry.
pub fn whole_groups(groups: &[Vec<i64>], present: &HashSet<i64>) -> Vec<Vec<i64>> {
    groups.iter().filter(|g| g.iter().all(|id| present.contains(id))).cloned().collect()
}

/// How many songs each album holds, as the library says.
pub fn song_counts(albums: &[Album]) -> HashMap<i64, usize> {
    albums.iter().map(|a| (a.id, a.track_count)).collect()
}

/// The ids with the parts of each group left as its first id, and for those
/// first ids the songs their parts have together. The artist of such an entry
/// is "Various Artists".
pub fn join_compilations(ids: &[i64], groups: &[Vec<i64>], songs: &HashMap<i64, usize>) -> (Vec<i64>, HashMap<i64, usize>) {
    let mut leader: HashMap<i64, i64> = HashMap::new();
    for group in groups {
        if let Some(&first) = group.first() {
            leader.extend(group.iter().map(|&id| (id, first)));
        }
    }
    let mut seen: HashSet<i64> = HashSet::new();
    let mut kept = Vec::new();
    let mut joined: HashMap<i64, usize> = HashMap::new();
    for &id in ids {
        match leader.get(&id) {
            None => kept.push(id),
            Some(&first) => {
                *joined.entry(first).or_insert(0) += songs.get(&id).copied().unwrap_or(0);
                // One entry, where the first of its parts met the list, named by the id of the first part.
                if seen.insert(first) {
                    kept.push(first);
                }
            }
        }
    }
    (kept, joined)
}

/// The albums found by a search with the parts of each group shown as one album: the
/// first part met, named by the first id of its group, by "Various Artists", with the songs
/// of the parts. Also which albums those are.
pub fn join_albums(found: Vec<Album>, groups: &[Vec<i64>]) -> (Vec<Album>, HashMap<i64, usize>) {
    let ids: Vec<i64> = found.iter().map(|a| a.id).collect();
    let (_, songs) = join_compilations(&ids, groups, &song_counts(&found));
    let leader = |id: i64| groups.iter().find(|g| g.contains(&id)).and_then(|g| g.first().copied());
    let mut seen: HashSet<i64> = HashSet::new();
    let mut out = Vec::new();
    for mut album in found {
        match leader(album.id) {
            None => out.push(album),
            Some(first) if seen.insert(first) => {
                album.id = first;
                album.artist = VARIOUS_ARTISTS.to_string();
                album.track_count = songs.get(&first).copied().unwrap_or(album.track_count);
                out.push(album);
            }
            Some(_) => {}
        }
    }
    (out, songs)
}

/// Every part of the group that holds `id`, or nothing when it holds none.
pub fn parts_with(groups: &[Vec<i64>], id: i64) -> Vec<i64> {
    groups.iter().find(|g| g.contains(&id)).cloned().unwrap_or_default()
}

/// The songs in the order of the record: by disc, then by number, the path as the last tie.
pub fn in_record_order(rows: &mut [TrackRow]) {
    rows.sort_by(|a, b| (a.disc.max(1), a.number, &a.path).cmp(&(b.disc.max(1), b.number, &b.path)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(id: i64, artist: &str, title: &str) -> Album {
        Album { id, title: title.into(), artist: artist.into(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, explicit: None, ai_generated: None }
    }

    fn row(id: i64, number: u16, path: &str) -> TrackRow {
        TrackRow { id, path: path.into(), title: format!("Song {number}"), artist: String::new(), album: String::new(), album_id: 0, disc: 1, number, duration_ms: 0, plays: 0, quality: Default::default(), bit_depth: None, artwork_path: String::new(), available: true, composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(), groups: None, explicit: None, ai_generated: None, credits: None, position: String::new(), root_work_id: 0, section: String::new() }
    }
    #[test]
    fn a_torn_compilation_is_one_entry_named_various_artists_and_other_albums_keep_theirs() {
        let mut albums: Vec<Album> = (1..=14).map(|n| Album { year: Some(2003), track_count: 1, ..album(n, &format!("Artist {n}"), "Now Music") }).collect();
        albums.push(Album { year: Some(1999), ..album(20, "Solo", "Other") });
        let groups = compilation_parts(&albums, |id| vec![row(id * 10, id as u16, "/m/Now/x.flac")]);
        assert_eq!(groups, vec![(1..=14).collect::<Vec<i64>>()]);
        let ids: Vec<i64> = vec![5, 20, 3, 14, 1, 2, 4, 6, 7, 8, 9, 10, 11, 12, 13];
        let present: HashSet<i64> = ids.iter().copied().collect();
        let whole = whole_groups(&groups, &present);
        let (listed, various) = join_compilations(&ids, &whole, &song_counts(&albums));
        assert_eq!(listed, vec![1, 20]);
        assert_eq!(various, HashMap::from([(1, 14)]), "the songs of all parts");
        assert_eq!(parts_with(&groups, 9).len(), 14);
        assert!(parts_with(&groups, 20).is_empty());
        // A list with two of the parts, or thirteen, shows them apart.
        for few in [vec![1, 2], (1..=13).collect::<Vec<i64>>()] {
            let present: HashSet<i64> = few.iter().copied().collect();
            assert!(whole_groups(&groups, &present).is_empty());
        }
    }

    #[test]
    fn a_new_reading_of_a_compilation_takes_the_place_of_the_old_one() {
        // A rescan found a fourth part of the first compilation; the second is as it was.
        let mut known = vec![vec![1, 2, 3], vec![7, 8, 9]];
        merge(&mut known, vec![vec![1, 2, 3, 4]]);
        assert_eq!(known, vec![vec![1, 2, 3, 4], vec![7, 8, 9]]);
    }

    #[test]
    fn two_albums_of_one_name_ask_for_no_songs() {
        let albums: Vec<Album> = (1..=2).map(|n| album(n, &format!("A{n}"), "Greatest Hits")).collect();
        let groups = compilation_parts(&albums, |_| panic!("no songs are read for two albums"));
        assert!(groups.is_empty());
    }

    #[test]
    fn five_albums_of_one_artist_and_name_ask_for_no_songs() {
        let albums: Vec<Album> = (1..=5).map(|n| album(n, "Band", "Greatest Hits")).collect();
        assert!(compilation_parts(&albums, |_| panic!("no songs are read for one artist")).is_empty());
    }

    fn songs(count: usize) -> Vec<Album> {
        (1..=count as i64).map(|n| Album { year: Some(2003), track_count: 1, ..album(n, &format!("Artist {n}"), "Now Music") }).collect()
    }

    #[test]
    fn a_list_shorter_than_a_group_is_not_asked_for_groups() {
        assert!(!could_hold_group(0) && !could_hold_group(2) && could_hold_group(3));
    }

    #[test]
    fn a_search_shows_a_whole_group_as_one_album_and_keeps_the_others_in_place() {
        let mut found = songs(14);
        found.insert(3, album(50, "Solo", "Other"));
        found.push(album(51, "Solo", "Another"));
        let groups = vec![(1..=14).collect::<Vec<i64>>()];
        let (albums, various) = join_albums(found, &groups);
        let ids: Vec<i64> = albums.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![1, 50, 51], "one entry where the first part met the list, the others where they were");
        let entry = albums.iter().find(|a| a.id == 1).unwrap();
        assert_eq!((entry.artist.as_str(), entry.track_count), (VARIOUS_ARTISTS, 14));
        assert_eq!(various, HashMap::from([(1, 14)]));
    }

    #[test]
    fn a_list_with_one_album_of_a_compilation_leaves_it_as_it_is() {
        // The albums of one artist, or a filter: only one part is there.
        let groups = vec![(1..=14).collect::<Vec<i64>>()];
        let present: HashSet<i64> = HashSet::from([7, 50]);
        let whole = whole_groups(&groups, &present);
        assert!(whole.is_empty());
        let (listed, various) = join_compilations(&[7, 50], &whole, &song_counts(&songs(14)));
        assert_eq!(listed, vec![7, 50]);
        assert!(various.is_empty());
    }

    #[test]
    fn two_discs_are_in_the_order_of_the_record_and_a_number_missing_counts_as_disc_one() {
        let at = |disc: u16, number: u16, path: &str| TrackRow { disc, ..row(0, number, path) };
        let mut rows = vec![at(2, 2, "/m/d2-2"), at(2, 1, "/m/d2-1"), at(0, 2, "/m/d1-2"), at(1, 1, "/m/d1-1")];
        in_record_order(&mut rows);
        let order: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(order, ["/m/d1-1", "/m/d1-2", "/m/d2-1", "/m/d2-2"]);
    }

    /// Compilations "Alpha", "Mid" and "Zulu" of 14 one-song parts each, and decoys: many names shared by
    /// three artists whose song numbers do not fit, which are read and found to be none.
    fn library(decoys: i64) -> Vec<Album> {
        let mut albums = Vec::new();
        for (name, first) in [("Alpha", 1000i64), ("Mid", 2000), ("Zulu", 3000)] {
            albums.extend((1..=14).map(|n| Album { year: Some(2003), track_count: 1, ..album(first + n, &format!("Artist {n}"), name) }));
        }
        for d in 0..decoys {
            albums.extend((0..3).map(|n| Album { year: Some(1990), track_count: 1, ..album(10_000 + d * 3 + n, &format!("Band {n}"), &format!("Decoy {d:04}")) }));
        }
        albums
    }

    fn rows_of(id: i64) -> Vec<TrackRow> {
        // Song numbers fill the gaps for the parts of a compilation; every decoy part claims number 1.
        vec![row(id * 10, if id < 10_000 { (id % 100) as u16 } else { 1 }, if id < 10_000 { "/m/x/x.flac" } else { "/m/y/y.flac" })]
    }

    #[test]
    fn a_group_beyond_the_old_budget_of_3000_songs_is_found() {
        // 1,500 decoy names read 4,500 rows before "Zulu", which the old limit never reached.
        let albums = library(1500);
        let mut read = 0;
        let found = compilation_parts(&albums, |id| { read += 1; rows_of(id) });
        assert_eq!(found.iter().map(|g| g[0]).collect::<Vec<_>>(), [1001, 2001, 3001]);
        assert!(read > 3000, "{read} rows were read");
    }

    #[test]
    fn slices_are_small_and_their_size_does_not_change_the_answer() {
        let albums = library(40);
        let whole = compilation_parts(&albums, rows_of);
        for budget in [1usize, 7, 50] {
            let mut hunt = Hunt::of(&albums);
            let (mut found, mut longest, mut slices) = (Vec::new(), 0, 0);
            while !hunt.finished() {
                let mut read = 0;
                found.extend(hunt.step(&mut |_| Vec::new(), &mut |id| { read += 1; rows_of(id) }, budget));
                (longest, slices) = (longest.max(read), slices + 1);
            }
            merge(&mut found, Vec::new());
            assert_eq!(found, whole, "budget {budget}");
            assert!(longest <= budget.max(1), "a slice read {longest} rows for a budget of {budget}");
            assert!(slices > 1);
        }
    }

    #[test]
    fn the_order_in_which_groups_arrive_does_not_change_the_result() {
        let groups = vec![vec![1001, 1002], vec![2001, 2002], vec![3001, 3002]];
        let mut forward = Vec::new();
        for g in &groups { merge(&mut forward, vec![g.clone()]); }
        let mut backward = Vec::new();
        for g in groups.iter().rev() { merge(&mut backward, vec![g.clone()]); }
        merge(&mut backward, vec![vec![2001, 2002]]);
        assert_eq!(forward, backward);
        assert_eq!(forward, groups);
    }

    #[test]
    fn a_group_that_claims_more_songs_than_the_sanity_bound_is_not_read() {
        let albums: Vec<Album> = (1..=14).map(|n| Album { year: Some(2003), track_count: MOST_GROUP_SONGS, ..album(n, &format!("Artist {n}"), "Huge") }).collect();
        assert!(compilation_parts(&albums, |_| panic!("not read")).is_empty());
    }

    #[test]
    fn the_albums_are_read_a_chunk_at_a_time_before_any_song() {
        let albums = songs(1200);
        let ids: Vec<i64> = albums.iter().map(|a| a.id).collect();
        let mut hunt = Hunt::reading(ids);
        let mut asked = Vec::new();
        let mut steps = 0;
        while !hunt.loaded() {
            hunt.step(&mut |chunk| { asked.push(chunk.len()); albums.iter().filter(|a| chunk.contains(&a.id)).cloned().collect() }, &mut |_| panic!("no songs yet"), 10);
            steps += 1;
        }
        assert_eq!(asked, [500, 500, 200]);
        assert_eq!(steps, 3);
        assert_eq!(hunt.seen(), 1200);
        assert_eq!(hunt.buffered_groups(), 0, "non-candidate buffer is released once loaded");
    }

    #[test]
    fn non_candidate_albums_are_dropped_once_loaded() {
        let mut albums: Vec<Album> = (1..=50).map(|n| Album { year: Some(2000), track_count: 10, ..album(n, &format!("Solo {n}"), &format!("Unique Album {n}")) }).collect();
        albums.extend((100..=103).map(|n| Album { year: Some(2005), track_count: 1, ..album(n, &format!("Artist {n}"), "Shared Comp") }));
        let ids: Vec<i64> = albums.iter().map(|a| a.id).collect();
        let mut hunt = Hunt::reading(ids);
        let found = hunt.step(&mut |chunk| albums.iter().filter(|a| chunk.contains(&a.id)).cloned().collect(), &mut |_| Vec::new(), 10);
        assert!(found.is_empty());
        assert!(hunt.loaded());
        assert_eq!(hunt.seen(), 54);
        assert_eq!(hunt.buffered_groups(), 0);
        assert_eq!(hunt.queue.len(), 1);
        assert_eq!(hunt.queue[0].len(), 4);
    }


    #[test]
    fn a_compilation_whose_parts_are_read_in_different_slices_joins_once_and_whole() {
        // 14 parts of 3 songs each, among decoys; with a budget of 4 rows no slice holds more than a few
        // parts, so the compilation is met in many slices, with decoy groups between its albums' reading
        // (the groups are read in the order of their names: "Alpha", then the decoys).
        let mut albums = library(5);
        albums.retain(|a| a.id < 2000 || a.id >= 10_000);
        for a in albums.iter_mut().filter(|a| a.id < 2000) {
            a.track_count = 3;
        }
        let rows = |id: i64| -> Vec<TrackRow> { if id >= 10_000 { return rows_of(id) } (1..=3).map(|n| row(id * 10 + n, ((id % 100) * 3 + n - 3) as u16, "/m/x/x.flac")).collect() };
        let mut hunt = Hunt::of(&albums);
        let (mut known, mut slices_with_news) = (Vec::new(), 0);
        while !hunt.finished() {
            let mut read = Vec::new();
            let news = hunt.step(&mut |_| Vec::new(), &mut |id| { read.push(id); rows(id) }, 4);
            slices_with_news += usize::from(!news.is_empty());
            assert!(read.len() <= 4, "{read:?}");
            merge(&mut known, news);
        }
        assert_eq!(known, vec![(1001..=1014).collect::<Vec<i64>>()]);
        assert!(slices_with_news >= 1);
        // The list shows the compilation once, with all 42 songs, wherever its parts lie in the list.
        let mut ids: Vec<i64> = albums.iter().map(|a| a.id).collect();
        ids.reverse();
        let present: HashSet<i64> = ids.iter().copied().collect();
        let (listed, joined) = join_compilations(&ids, &whole_groups(&known, &present), &song_counts(&albums));
        assert_eq!(listed.iter().filter(|&&id| id == 1001).count(), 1);
        assert!(listed.iter().all(|&id| !(1002..=1014).contains(&id)), "no part is left apart");
        assert_eq!(joined, HashMap::from([(1001, 42)]));
        // A search that finds the parts shows one album as well, complete.
        let found: Vec<Album> = albums.iter().filter(|a| a.id < 2000).cloned().collect();
        let (shown, songs) = join_albums(found, &known);
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].id, shown[0].artist.as_str(), shown[0].track_count, songs[&1001]), (1001, VARIOUS_ARTISTS, 42, 42));
        // The same albums with the parts in two lists (half now, half later) are not joined until whole.
        let half: HashSet<i64> = (1001..=1007).collect();
        assert!(whole_groups(&known, &half).is_empty());
    }
    #[test]
    fn the_cursor_follows_its_album_when_parts_join_above_it() {
        // 1..=5 were five rows; 2, 3 and 4 become the entry 2 and the album 9 moves from row 5 to row 2.
        let groups = vec![vec![2, 3, 4]];
        assert_eq!(follow(&[1, 2, 9], Some(9), &groups, 5, 3), (2, 0));
        // On a part that joined: on its entry, wherever the entry is.
        assert_eq!(follow(&[1, 2, 9], Some(4), &groups, 3, 1), (1, 0));
        // The album is still where it was: nothing moves.
        assert_eq!(follow(&[1, 2, 9], Some(1), &groups, 0, 0), (0, 0));
        // Nothing selected: the number is kept, within the list.
        assert_eq!(follow(&[1, 2, 9], None, &groups, 7, 7), (2, 2));
    }
}
