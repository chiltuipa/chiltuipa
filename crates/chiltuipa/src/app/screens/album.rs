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
        let entries: Vec<Item> = self.api.album_track_entries(id).into_iter().map(|entry| item(entry, String::new())).collect();
        super::super::silent::fold(ordered_edition_items(&rows, entries))
    }
}

/// Put the tracks of an opened edition in the order of `rows`, keeping disc
/// and work headings above the right tracks without repeating or orphaning them.
fn ordered_edition_items(rows: &[chilpa_api::TrackRow], entries: Vec<Item>) -> Vec<Item> {
    let keep: std::collections::HashSet<i64> = rows.iter().map(|row| row.id).collect();
    let mut found: std::collections::HashMap<i64, (Option<String>, Item)> = std::collections::HashMap::new();
    let mut heading: Option<String> = None;
    for entry in entries {
        match entry {
            Item::Track { row, key } if keep.contains(&row.id) => {
                found.insert(row.id, (heading.clone(), Item::Track { row, key }));
            }
            Item::Track { .. } => {}
            Item::Heading(text) => heading = Some(text),
            _ => {}
        }
    }
    let mut items = Vec::new();
    let mut last_heading: Option<String> = None;
    for row in rows {
        if let Some((head, track)) = found.remove(&row.id) {
            if head.is_some() && head != last_heading {
                last_heading.clone_from(&head);
                if let Some(text) = head {
                    items.push(Item::Heading(text));
                }
            }
            items.push(track);
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, disc: u16, number: u16, title: &str) -> chilpa_api::TrackRow {
        chilpa_api::TrackRow { id, path: String::new(), title: title.into(), artist: String::new(), album: String::new(), album_id: 0, disc, number, duration_ms: 0, plays: 0, quality: Default::default(), bit_depth: None, artwork_path: String::new(), available: true, composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(), groups: None, explicit: None, ai_generated: None, credits: None, position: String::new(), root_work_id: 0, section: String::new() }
    }

    #[test]
    fn opened_edition_follows_sorted_rows_and_keeps_headings_with_their_tracks() {
        let sorted = vec![row(1, 1, 1, "D1T1"), row(2, 1, 2, "D1T2"), row(3, 2, 1, "D2T1")];
        // Library/server returned disc 2 before disc 1 and tracks scrambled, plus an extra track from another edition.
        let scrambled = vec![
            Item::Heading("Disc 2".into()),
            Item::Track { row: row(3, 2, 1, "D2T1"), key: String::new() },
            Item::Track { row: row(99, 2, 1, "Other"), key: String::new() },
            Item::Heading("Disc 1".into()),
            Item::Track { row: row(2, 1, 2, "D1T2"), key: String::new() },
            Item::Track { row: row(1, 1, 1, "D1T1"), key: String::new() },
        ];
        let items = ordered_edition_items(&sorted, scrambled);
        let labels: Vec<String> = items.into_iter().map(|i| match i {
            Item::Heading(h) => format!("H:{h}"),
            Item::Track { row, .. } => format!("T:{}:{}", row.id, row.title),
            other => panic!("unexpected {other:?}"),
        }).collect();
        assert_eq!(labels, vec!["H:Disc 1", "T:1:D1T1", "T:2:D1T2", "H:Disc 2", "T:3:D2T1"]);
    }
}
