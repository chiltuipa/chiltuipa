//! A compilation a server has torn apart. A server that finds neither an
//! album artist nor a compilation flag makes one album for each track artist:
//! 14 songs by 14 artists become 14 albums of the same name with one song each.
//! [`compilations`] finds such parts again and says which belong together.
//!
//! The rule is strict, because joining two records that only share a title
//! ("Greatest Hits", "Live") is worse than leaving a compilation in pieces:
//! parts are joined only when all of this holds.
//!
//! - same title (as [`title_key`] reads it) and same year;
//! - at least [`LEAST_PARTS`] parts, each with another album artist (a credit
//!   twice is a copy of a record, not a part of one);
//! - the songs of all parts have a number each and no (disc, number) twice,
//!   and together fill each disc from 1 to its last number with no gap;
//! - every song of every part is in one folder (the folder of a disc counts as
//!   the folder of its set), when the server names folders at all.
//!
//! Nothing is read or written but the rows given.

use crate::key::{credit_key, place_of, title_key, VARIOUS};
use std::collections::{BTreeMap, BTreeSet};

/// Fewer parts than this are never joined: two albums of one name by two
/// artists are two records.
pub const LEAST_PARTS: usize = 3;

/// An album as the server lists it, with its songs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The server's own id of the album. Unique among the parts given.
    pub id: i64,
    pub title: String,
    pub year: Option<i32>,
    /// What the server names as the album's artist.
    pub album_artist: String,
    pub songs: Vec<Place>,
}

/// One song of a [`Part`]: where it sits in the record and where its file is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Zero when the file does not say; counts as disc 1.
    pub disc: u16,
    /// Zero when the file does not say.
    pub number: u16,
    /// Empty when the server does not name the file's folder.
    pub path: String,
}

/// The parts that are one compilation, as lists of ids, each list sorted; the
/// lists sorted by their first id. A part that is in no compilation is in no
/// list. The same answer in any order of `parts`.
pub fn compilations(parts: &[Part]) -> Vec<Vec<i64>> {
    let mut sorted: Vec<&Part> = parts.iter().collect();
    sorted.sort_by_key(|p| p.id);
    sorted.dedup_by_key(|p| p.id);
    // Title, year and folder: what a compilation's parts share.
    let mut buckets: BTreeMap<(String, Option<i32>, String), Vec<&Part>> = BTreeMap::new();
    for part in sorted {
        let title = title_key(&part.title);
        if title.is_empty() {
            continue;
        }
        if let Some(folder) = folder_of(part) {
            buckets
                .entry((title, part.year, folder))
                .or_default()
                .push(part);
        }
    }
    let mut found: Vec<Vec<i64>> = buckets
        .into_values()
        .filter(|b| one_record(b))
        .map(|b| b.iter().map(|p| p.id).collect())
        .collect();
    found.sort();
    found
}

/// The folder all songs of the part share ("" when none is named); `None`
/// when the part has no song or its songs are in several folders.
fn folder_of(part: &Part) -> Option<String> {
    let mut folders: BTreeSet<String> = BTreeSet::new();
    for song in &part.songs {
        folders.insert(if song.path.is_empty() {
            String::new()
        } else {
            place_of(&song.path).0
        });
    }
    let mut all = folders.into_iter();
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

fn one_record(parts: &[&Part]) -> bool {
    if parts.len() < LEAST_PARTS {
        return false;
    }
    let mut credits: BTreeSet<String> = BTreeSet::new();
    for part in parts {
        let credit = credit_key(&part.album_artist);
        // Nobody named, or "Various Artists": not the case this rule is for.
        if credit.is_empty() || credit == VARIOUS || !credits.insert(credit) {
            return false;
        }
    }
    let mut discs: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    for song in parts.iter().flat_map(|p| &p.songs) {
        if song.number == 0
            || !discs
                .entry(song.disc.max(1))
                .or_default()
                .insert(song.number)
        {
            return false;
        }
    }
    // Together they fill each disc: 1 to the last number.
    discs.values().all(|numbers| {
        numbers
            .last()
            .is_some_and(|&last| usize::from(last) == numbers.len())
    })
}
