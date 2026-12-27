//! The grouping: rows to albums, albums to copies. Every step reads the rows
//! sorted by id and builds its maps in sorted order, so the answer does not
//! depend on the order the rows came in.

use crate::fit::FirstFit;
use crate::key::{credit_key, place_of, title_key, words, VARIOUS};
use crate::rank::{compare, partial, weaker};
use crate::{Album, Copy, Quality, Tier, Track};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A place in the record: disc, number (`u32::MAX` when the file has none),
/// and for such a file its title.
type Slot = (u16, u32, String);

struct Row<'a> {
    track: &'a Track,
    /// The folder of the copy (the set's folder for a disc folder).
    place: String,
    disc: u16,
    slot: Slot,
}

/// One format's tracks in one folder; discs of one set join into a copy.
struct Part<'a> {
    place: String,
    id: String,
    rows: Vec<&'a Row<'a>>,
    discs: BTreeSet<u16>,
}

/// The albums of these rows, by key, each with its copies best first.
pub fn group(tracks: &[Track]) -> Vec<Album> {
    let mut sorted: Vec<&Track> = tracks.iter().collect();
    sorted.sort_by(|a, b| {
        (a.id, &a.path, &a.album, &a.title).cmp(&(b.id, &b.path, &b.album, &b.title))
    });
    sorted.dedup_by_key(|t| t.id);
    let mut buckets: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for track in sorted {
        let (place, folder_disc) = place_of(&track.path);
        let disc = folder_disc
            .or(Some(track.disc).filter(|d| *d > 0))
            .unwrap_or(1);
        let slot = if track.number > 0 {
            (disc, u32::from(track.number), String::new())
        } else {
            (disc, u32::MAX, words(&track.title))
        };
        let title = title_key(&track.album);
        // A track with no album is no album with the others of its artist: one entry for each folder.
        let bucket = if title.is_empty() {
            format!("\0{place}")
        } else {
            title
        };
        buckets.entry(bucket).or_default().push(Row {
            track,
            place,
            disc,
            slot,
        });
    }
    let mut albums = Vec::new();
    for (bucket, mut rows) in buckets {
        join_images(&mut rows);
        let credits = credits(&rows);
        let mut by_credit: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
        for (row, credit) in rows.iter().zip(&credits) {
            by_credit.entry(credit.as_str()).or_default().push(row);
        }
        for (credit, rows) in by_credit {
            let key = match bucket.strip_prefix('\0') {
                // No album tag: the folder, in a spelling no title can have (a title keeps no brackets).
                Some(place) => format!("{credit} / [untagged] {place}"),
                None => format!("{credit} / {bucket}"),
            };
            albums.push(album(key, credit, &rows));
        }
    }
    albums.sort_by(|a, b| a.key.cmp(&b.key));
    albums
}

/// The copy the listener chose when it is still there, otherwise the best.
pub fn pick<'a>(album: &'a Album, remembered: Option<&str>) -> &'a Copy {
    remembered
        .and_then(|id| album.copies.iter().find(|c| c.id == id))
        .unwrap_or_else(|| album.copies.first().expect("an album always has a copy"))
}

/// How many folders up an extracted file may be from its image.
const MAX_DEPTH: usize = 64;

/// Extracted DSD files in or under the folder of an SACD image are the
/// image's copy: they take its place. The nearest folder of an image above
/// (or at) a file's folder is found by walking up its path, once for each
/// folder.
fn join_images(rows: &mut [Row]) {
    let images: HashSet<String> = rows
        .iter()
        .filter(|r| r.track.image)
        .map(|r| r.place.clone())
        .collect();
    if images.is_empty() {
        return;
    }
    let mut found: HashMap<String, Option<String>> = HashMap::new();
    for row in rows
        .iter_mut()
        .filter(|r| !r.track.image && r.track.quality.tier == Tier::Dsd)
    {
        let image = found.entry(row.place.clone()).or_insert_with(|| {
            let mut at = row.place.as_str();
            // A deeper tree than this is no extracted disc.
            for _ in 0..MAX_DEPTH {
                if images.contains(at) {
                    return Some(at.to_string());
                }
                match at.rfind('/') {
                    Some(cut) => at = &at[..cut],
                    None => return images.contains("").then(String::new),
                }
            }
            None
        });
        if let Some(image) = image {
            row.place = image.clone();
        }
    }
}

/// The credit of each row. A file with an album artist has it. A file without
/// takes the one its folder's other files name; a folder that names none is
/// a compilation when its files have several artists and no place twice,
/// otherwise each file keeps its own artist.
fn credits(rows: &[Row]) -> Vec<String> {
    let mut named: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut artists: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut slots: BTreeMap<&str, (usize, HashSet<&Slot>)> = BTreeMap::new();
    for row in rows {
        let place = row.place.as_str();
        let own = credit_key(&row.track.album_artist);
        if !own.is_empty() {
            named.entry(place).or_default().insert(own);
        }
        artists
            .entry(place)
            .or_default()
            .insert(credit_key(&row.track.artist));
        let entry = slots.entry(place).or_default();
        entry.0 += 1;
        entry.1.insert(&row.slot);
    }
    rows.iter()
        .map(|row| {
            let own = credit_key(&row.track.album_artist);
            let artist = credit_key(&row.track.artist);
            if !own.is_empty() {
                return own;
            }
            let place = row.place.as_str();
            match named.get(place) {
                Some(names) if names.len() == 1 => names.iter().next().cloned().unwrap_or_default(),
                Some(_) => artist,
                None => {
                    let (count, distinct) = &slots[place];
                    if artists[place].len() > 1 && count == &distinct.len() {
                        VARIOUS.to_string()
                    } else {
                        artist
                    }
                }
            }
        })
        .collect()
}

fn signature(q: &Quality) -> String {
    let number = |n: Option<u32>| n.map_or_else(|| "-".to_string(), |n| n.to_string());
    format!(
        "{} {} {}",
        q.format,
        number(q.bits.map(u32::from)),
        number(q.rate_hz)
    )
}

fn album(key: String, credit: &str, rows: &[&Row]) -> Album {
    let title = most_common(rows.iter().map(|r| r.track.album.as_str()));
    let artist = if credit == VARIOUS {
        "Various Artists".to_string()
    } else {
        let named = most_common(
            rows.iter()
                .map(|r| r.track.album_artist.as_str())
                .filter(|a| !a.trim().is_empty()),
        );
        if named.is_empty() {
            most_common(rows.iter().map(|r| r.track.artist.as_str()))
        } else {
            named
        }
    };
    let mut places: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for row in rows {
        places.entry(row.place.as_str()).or_default().push(row);
    }
    let mut parts: Vec<(usize, Part)> = places
        .into_iter()
        .flat_map(|(place, rows)| parts_of(place, &rows))
        .map(|p| (coverage(&p.rows), p))
        .collect();
    parts.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    // Parts with no disc in common are the discs of one set.
    let mut fit: FirstFit<u16> = FirstFit::new();
    let mut sets: Vec<Vec<Part>> = Vec::new();
    for (_, part) in parts {
        let at = fit.first(part.discs.iter());
        fit.block(at, part.discs.iter());
        match sets.get_mut(at) {
            Some(set) => set.push(part),
            None => sets.push(vec![part]),
        }
    }
    let mut copies: Vec<Copy> = sets.iter().map(|set| copy_of(set)).collect();
    let fullest = copies.iter().map(|c| c.coverage).max().unwrap_or(0);
    for copy in &mut copies {
        copy.partial = partial(copy.coverage, fullest);
    }
    copies.sort_by(compare);
    Album {
        key,
        title,
        artist,
        copies,
    }
}

/// The most written spelling; of equally written ones the shorter, then the smaller.
fn most_common<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for item in items {
        *counts.entry(item).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| b.0.len().cmp(&a.0.len()))
                .then_with(|| b.0.cmp(a.0))
        })
        .map(|(item, _)| item.to_string())
        .unwrap_or_default()
}

fn coverage(rows: &[&Row]) -> usize {
    rows.iter().map(|r| &r.slot).collect::<HashSet<_>>().len()
}

/// The formats in one folder. Formats that share no place of the record
/// (a bonus track in another format, the second disc in another format) are
/// one copy; formats that hold the same place are separate copies.
fn parts_of<'a>(place: &str, rows: &[&'a Row<'a>]) -> Vec<Part<'a>> {
    let loose: BTreeSet<String> = rows
        .iter()
        .filter(|r| !r.track.image && r.track.quality.tier == Tier::Dsd)
        .map(|r| signature(&r.track.quality))
        .collect();
    let mut by_format: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for row in rows {
        let q = &row.track.quality;
        // An image that does not say its rate is the rate of the one DSD format beside it.
        let sig = match (
            row.track.image && q.tier == Tier::Dsd && q.rate_hz.is_none(),
            loose.len(),
        ) {
            (true, 1) => loose.iter().next().cloned().unwrap_or_default(),
            _ => signature(q),
        };
        by_format.entry(sig).or_default().push(row);
    }
    let mut formats: Vec<(crate::Grade, String, Vec<&Row>)> = by_format
        .into_iter()
        .map(|(sig, rows)| (best_grade(&rows), sig, rows))
        .collect();
    formats.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut fit: FirstFit<Slot> = FirstFit::new();
    let mut parts: Vec<Part> = Vec::new();
    for (_, sig, rows) in formats {
        let at = fit.first(rows.iter().map(|r| &r.slot));
        fit.block(at, rows.iter().map(|r| &r.slot));
        match parts.get_mut(at) {
            Some(part) => {
                part.discs.extend(rows.iter().map(|r| r.disc));
                part.rows.extend(rows);
            }
            None => parts.push(Part {
                place: place.to_string(),
                id: format!("{place}#{sig}"),
                discs: rows.iter().map(|r| r.disc).collect(),
                rows,
            }),
        }
    }
    parts
}

fn best_grade(rows: &[&Row]) -> crate::Grade {
    rows.iter()
        .map(|r| r.track.quality.grade())
        .max()
        .unwrap_or_default()
}

fn copy_of(set: &[Part]) -> Copy {
    let rows: Vec<&Row> = set.iter().flat_map(|p| p.rows.iter().copied()).collect();
    let mut places: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for part in set {
        if seen.insert(part.place.as_str()) {
            places.push(part.place.clone());
        }
    }
    let mut discs: BTreeMap<u16, Quality> = BTreeMap::new();
    for row in &rows {
        let q = &row.track.quality;
        let weakest = discs
            .get(&row.disc)
            .map_or_else(|| q.clone(), |held| weaker(held, q));
        discs.insert(row.disc, weakest);
    }
    let quality = discs
        .values()
        .cloned()
        .reduce(|a, b| weaker(&a, &b))
        .unwrap_or_default();
    let mut slots: BTreeMap<&Slot, Vec<&Row>> = BTreeMap::new();
    for row in &rows {
        slots.entry(&row.slot).or_default().push(row);
    }
    let (mut tracks, mut also) = (Vec::new(), Vec::new());
    let coverage = slots.len();
    for mut same in slots.into_values() {
        // The extracted file plays without opening the image; then the lowest id.
        same.sort_by_key(|r| (r.track.image, r.track.id));
        tracks.push(same[0].track.id);
        also.extend(same[1..].iter().map(|r| r.track.id));
    }
    also.sort_unstable();
    Copy {
        id: set[0].id.clone(),
        places,
        quality,
        discs: discs.into_iter().collect(),
        tracks,
        also,
        image: rows.iter().any(|r| r.track.image),
        coverage,
        partial: false,
    }
}
