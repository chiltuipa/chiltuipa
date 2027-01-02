//! A record's page: its editions (copies of the same record that Chilpa
//! keeps apart or that share a folder), and the rows of the page.
//!
//! Invariants: editions are listed best first; a record with one edition
//! lists its tracks, with several a line each; the key `ed:record:part`
//! names one edition and opens only that.

use super::super::playback::item;
use super::super::{App, Item, WHOLE_DISC};
use crate::editions::{self, Song};
use chilpa_api::format::clock;

impl App {
    /// Every edition of a record, best first: those Chilpa keeps apart, and
    /// those that share a folder. Each is (record id, part, rows).
    pub(in crate::app) fn editions_of(&mut self, album: i64) -> Vec<(i64, usize, Vec<chilpa_api::TrackRow>)> {
        let mut ids = vec![album];
        self.more_folders = 0;
        if album > 0 {
            if let Some(page) = self.api.reader().and_then(|reader| reader.album_page_with_credits(album, false, false)) {
                let versions: Vec<i64> = page.versions.iter().map(|v| v.id).collect();
                if !versions.is_empty() {
                    ids = versions;
                }
            }
        }
        // The rows of the same record in other folders: same artist and title.
        if let Some(this) = self.api.album(album).filter(|_| album > 0) {
            let key = crate::copies::key(&this.artist, &this.title);
            if !key.is_empty() {
                // By the same name as the list joins by, whatever the spelling of the artist.
                let albums = self.every();
                let (all, dropped) = crate::copies::siblings(ids, crate::copies::same_record(albums, &key));
                (ids, self.more_folders) = (all, dropped);
            }
        }
        let mut found = Vec::new();
        for id in ids {
            let mut rows = self.api.album_track_rows(id);
            // The file that holds the whole disc is the disc again: not played after it, but a line of its own.
            let lengths: Vec<u64> = rows.iter().map(|row| row.duration_ms).collect();
            let whole_file = crate::copies::whole_disc_file(&lengths).map(|at| rows.remove(at));
            if rows.is_empty() {
                continue;
            }
            let songs: Vec<Song> = rows.iter().map(Song::of).collect();
            for (part, members) in editions::split(&songs).into_iter().enumerate() {
                found.push((id, part, members.into_iter().map(|at| rows[at].clone()).collect()));
            }
            // Left out of the copy, but not lost: a line of its own that plays it.
            if let Some(row) = whole_file {
                found.push((id, WHOLE_DISC, vec![row]));
            }
        }
        found
    }

    /// The rows of a record's page: its tracks when it has one edition, a
    /// line for each when it has several, and the tracks of one edition
    /// when the key names it ("ed:record:part").
    pub(in crate::app) fn album_items(&mut self, album: i64, key: &str) -> Vec<Item> {
        // The entry of a compilation, opened as such: all songs of all its parts, as one list.
        if key == "comp" {
            return self.compilation_rows(album).into_iter().map(|row| Item::Track { row, key: String::new() }).collect();
        }
        let wanted = key.strip_prefix("ed:").and_then(|k| k.split_once(':')).and_then(|(id, part)| Some((id.parse::<i64>().ok()?, part.parse::<usize>().ok()?)));
        let all = self.editions_of(wanted.map_or(album, |(id, _)| id));
        let all: Vec<_> = all.into_iter().filter(|(id, ..)| wanted.is_none_or(|(want, _)| *id == want)).collect();
        let shown = match wanted {
            Some((_, part)) => all.into_iter().find(|(_, p, _)| *p == part).into_iter().collect(),
            None => all,
        };
        if wanted.is_none() && shown.len() > 1 {
            let note = crate::copies::more_note(self.more_folders).map(Item::Heading);
            let lines = shown.iter().map(|(id, part, rows)| {
                let songs: Vec<Song> = rows.iter().map(Song::of).collect();
                let all: Vec<usize> = (0..songs.len()).collect();
                let ms: u64 = rows.iter().map(|row| row.duration_ms).sum();
                let label = if *part == WHOLE_DISC { "whole disc in one file".to_string() } else { editions::label(&songs, &all) };
                Item::Edition { album_id: *id, part: *part, label, detail: clock(ms) }
            }).chain(note).collect();
            return lines;
        }
        let Some((id, _, rows)) = shown.into_iter().next() else { return Vec::new() };
        let album_artist = self.api.album(id).map(|a| a.artist).unwrap_or_default();
        let entries = self.api.album_track_entries(id);
        super::super::silent::fold(ordered_edition_items(&rows, entries, &album_artist))
    }
}

/// Put the tracks of an opened edition in the order of `rows`, keeping disc
/// and work headings above the right tracks without repeating or orphaning them.
fn ordered_edition_items(rows: &[chilpa_api::TrackRow], entries: Vec<chilpa_api::TrackEntry>, album_artist: &str) -> Vec<Item> {
    let keep: std::collections::HashSet<i64> = rows.iter().map(|row| row.id).collect();
    let kept_ids: Vec<i64> = entries.iter().filter_map(|entry| match entry {
        chilpa_api::TrackEntry::Track(row) if keep.contains(&row.id) => Some(row.id),
        _ => None,
    }).collect();
    let row_ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    if kept_ids == row_ids {
        let mut items = Vec::new();
        let mut header: Option<Item> = None;
        for entry in entries {
            match item(entry, String::new()) {
                Item::Track { mut row, key } if keep.contains(&row.id) => {
                    if let Some(artist) = crate::missing_artist::stand_in(&row.artist, album_artist) {
                        row.artist = artist.to_string();
                    }
                    items.extend(header.take());
                    items.push(Item::Track { row, key });
                }
                Item::Track { .. } => {}
                heading => header = Some(heading),
            }
        }
        return items;
    }

    let mut found: std::collections::HashMap<i64, std::collections::VecDeque<(Option<String>, Item)>> = std::collections::HashMap::new();
    let mut disc_labels: std::collections::HashMap<u16, String> = std::collections::HashMap::new();
    let mut disc_head: Option<String> = None;
    let mut work_head: Option<String> = None;
    for entry in entries {
        match entry {
            chilpa_api::TrackEntry::Track(mut row) if keep.contains(&row.id) => {
                let disc = row.disc.max(1);
                if let Some(label) = disc_head.clone() {
                    disc_labels.entry(disc).or_insert(label);
                }
                if let Some(artist) = crate::missing_artist::stand_in(&row.artist, album_artist) {
                    row.artist = artist.to_string();
                }
                found.entry(row.id).or_default().push_back((work_head.clone(), item(chilpa_api::TrackEntry::Track(row), String::new())));
            }
            chilpa_api::TrackEntry::Track(_) => {}
            chilpa_api::TrackEntry::Header(header) if header.work => {
                if let Item::Heading(text) = item(chilpa_api::TrackEntry::Header(header), String::new()) {
                    work_head = Some(text);
                }
            }
            chilpa_api::TrackEntry::Header(header) => {
                disc_head = Some(header.label);
                work_head = None;
            }
        }
    }

    let show_discs = rows.iter().any(|row| row.disc.max(1) != rows[0].disc.max(1));
    let mut items = Vec::new();
    let mut last_disc: Option<u16> = None;
    let mut last_work: Option<(u16, String)> = None;
    for (index, row) in rows.iter().enumerate() {
        let Some((work, track)) = found.get_mut(&row.id).and_then(std::collections::VecDeque::pop_front) else {
            continue;
        };
        let disc = row.disc.max(1);
        if show_discs && last_disc != Some(disc) {
            last_disc = Some(disc);
            last_work = None;
            let count = rows[index..].iter().take_while(|next| next.disc.max(1) == disc).count();
            let label = disc_labels
                .get(&disc)
                .map(|l| crate::lang::translate(l))
                .unwrap_or_else(|| crate::lang::t_args("Disc {}", &[&disc.to_string()]));
            let songs = crate::lang::tf("{} song", "{} songs", count as i64, &[&count.to_string()]);
            items.push(Item::Heading(format!("{label} · {songs}")));
        }
        let work_key = work.as_ref().map(|text| (disc, text.clone()));
        if work_key != last_work {
            if let Some(text) = work {
                items.push(Item::Heading(text));
            }
            last_work = work_key;
        }
        items.push(track);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, disc: u16, number: u16, title: &str) -> chilpa_api::TrackRow {
        chilpa_api::TrackRow { id, path: String::new(), title: title.into(), artist: String::new(), album: String::new(), album_id: 0, disc, number, duration_ms: 0, plays: 0, quality: Default::default(), bit_depth: None, artwork_path: String::new(), available: true, composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(), groups: None, explicit: None, ai_generated: None, credits: None, position: String::new(), root_work_id: 0, section: String::new() }
    }

    fn disc_header(label: &str, meta: &str) -> chilpa_api::TrackEntry {
        chilpa_api::TrackEntry::Header(chilpa_api::GroupHeader { label: label.into(), meta: meta.into(), ..Default::default() })
    }

    fn work_header(label: &str) -> chilpa_api::TrackEntry {
        chilpa_api::TrackEntry::Header(chilpa_api::GroupHeader { label: label.into(), work: true, ..Default::default() })
    }

    fn labels_of(items: Vec<Item>) -> Vec<String> {
        items.into_iter().map(|i| match i {
            Item::Heading(h) => format!("H:{h}"),
            Item::Track { row, .. } => format!("T:{}:{}", row.id, row.title),
            other => panic!("unexpected {other:?}"),
        }).collect()
    }

    #[test]
    fn opened_edition_follows_sorted_rows_and_keeps_headings_with_their_tracks() {
        let sorted = vec![row(1, 1, 1, "D1T1"), row(2, 1, 2, "D1T2"), row(3, 2, 1, "D2T1")];
        // Library/server returned disc 2 before disc 1 and tracks scrambled, plus an extra track from another edition.
        let scrambled = vec![
            disc_header("Disc 2", "2 songs"),
            chilpa_api::TrackEntry::Track(row(3, 2, 1, "D2T1")),
            chilpa_api::TrackEntry::Track(row(99, 2, 1, "Other")),
            disc_header("Disc 1", "2 songs"),
            chilpa_api::TrackEntry::Track(row(2, 1, 2, "D1T2")),
            chilpa_api::TrackEntry::Track(row(1, 1, 1, "D1T1")),
        ];
        assert_eq!(
            labels_of(ordered_edition_items(&sorted, scrambled, "")),
            vec!["H:Disc 1 · 2 songs", "T:1:D1T1", "T:2:D1T2", "H:Disc 2 · 1 song", "T:3:D2T1"]
        );
    }

    #[test]
    fn already_ordered_edition_keeps_entries_as_is() {
        let ordered = vec![row(1, 1, 1, "D1T1"), row(2, 1, 2, "D1T2"), row(3, 2, 1, "D2T1")];
        let entries = vec![
            disc_header("Disc 1", "2 songs"),
            chilpa_api::TrackEntry::Track(row(1, 1, 1, "D1T1")),
            chilpa_api::TrackEntry::Track(row(2, 1, 2, "D1T2")),
            disc_header("Disc 2", "1 song"),
            chilpa_api::TrackEntry::Track(row(3, 2, 1, "D2T1")),
        ];
        assert_eq!(
            labels_of(ordered_edition_items(&ordered, entries, "")),
            vec!["H:Disc 1 · 2 songs", "T:1:D1T1", "T:2:D1T2", "H:Disc 2 · 1 song", "T:3:D2T1"]
        );
    }

    #[test]
    fn reordered_multi_disc_work_heading_is_kept_on_each_disc() {
        let sorted = vec![row(1, 1, 1, "D1T1"), row(2, 1, 2, "D1T2"), row(3, 2, 1, "D2T1"), row(4, 2, 2, "D2T2")];
        let scrambled = vec![
            disc_header("Disc 2", "2 songs"),
            work_header("Symphony No. 9"),
            chilpa_api::TrackEntry::Track(row(4, 2, 2, "D2T2")),
            chilpa_api::TrackEntry::Track(row(3, 2, 1, "D2T1")),
            disc_header("Disc 1", "2 songs"),
            work_header("Symphony No. 9"),
            chilpa_api::TrackEntry::Track(row(2, 1, 2, "D1T2")),
            chilpa_api::TrackEntry::Track(row(1, 1, 1, "D1T1")),
        ];
        assert_eq!(
            labels_of(ordered_edition_items(&sorted, scrambled, "")),
            vec![
                "H:Disc 1 · 2 songs",
                "H:Symphony No. 9",
                "T:1:D1T1",
                "T:2:D1T2",
                "H:Disc 2 · 2 songs",
                "H:Symphony No. 9",
                "T:3:D2T1",
                "T:4:D2T2",
            ]
        );
    }

    #[test]
    fn interleaved_discs_rebuild_disc_headings_with_sorted_counts() {
        let sorted = vec![row(1, 1, 1, "D1T1"), row(2, 1, 2, "D1T2"), row(3, 2, 1, "D2T1"), row(4, 2, 2, "D2T2")];
        let interleaved = vec![
            disc_header("Disc 1", "1 song"),
            chilpa_api::TrackEntry::Track(row(1, 1, 1, "D1T1")),
            disc_header("Disc 2", "1 song"),
            chilpa_api::TrackEntry::Track(row(3, 2, 1, "D2T1")),
            disc_header("Disc 1", "1 song"),
            chilpa_api::TrackEntry::Track(row(2, 1, 2, "D1T2")),
            disc_header("Disc 2", "1 song"),
            chilpa_api::TrackEntry::Track(row(4, 2, 2, "D2T2")),
        ];
        assert_eq!(
            labels_of(ordered_edition_items(&sorted, interleaved, "")),
            vec!["H:Disc 1 · 2 songs", "T:1:D1T1", "T:2:D1T2", "H:Disc 2 · 2 songs", "T:3:D2T1", "T:4:D2T2"]
        );
    }

    #[test]
    fn reordered_duplicate_track_ids_keep_every_occurrence() {
        let sorted = vec![row(1, 1, 1, "First"), row(2, 1, 2, "Middle"), row(1, 1, 3, "Again")];
        let scrambled = vec![
            chilpa_api::TrackEntry::Track(row(1, 1, 3, "Again")),
            chilpa_api::TrackEntry::Track(row(2, 1, 2, "Middle")),
            chilpa_api::TrackEntry::Track(row(1, 1, 1, "First")),
        ];
        assert_eq!(
            labels_of(ordered_edition_items(&sorted, scrambled, "")),
            vec!["T:1:Again", "T:2:Middle", "T:1:First"]
        );
    }
}
