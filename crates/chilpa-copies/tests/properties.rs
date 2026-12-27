//! Properties of the grouping on generated libraries: albums with copies in
//! several formats, spelled with the mess real tags have.

mod common;
use chilpa_copies::{group, Album, Track};
use common::{ids, quality};
use proptest::prelude::*;
use std::collections::BTreeMap;

const TITLES: [&str; 5] = [
    "Kind of Blue",
    "Abbey Road",
    "Greatest Hits",
    "The Wall",
    "Blue",
];
const ARTISTS: [&str; 4] = ["Miles Davis", "The Beatles", "Queen", "Pink Floyd"];
const FORMATS: [&str; 5] = [
    "FLAC/16/44100",
    "FLAC/24/96000",
    "FLAC/24/192000",
    "DSD/-/2822400",
    "MP3",
];

#[derive(Clone, Debug)]
struct CopySpec {
    format: usize,
    /// Which spelling of the title and the artist this copy's tags use.
    spelling: usize,
    album_artist_missing: bool,
    tracks: u8,
    two_discs: bool,
}

#[derive(Clone, Debug)]
struct AlbumSpec {
    title: usize,
    artist: usize,
    copies: Vec<CopySpec>,
}

fn spell_title(title: &str, spelling: usize) -> String {
    match spelling % 6 {
        0 => title.to_string(),
        1 => title.to_uppercase(),
        2 => format!("{title} (Deluxe Edition)"),
        3 => format!("{} [24-96]", title.to_lowercase()),
        4 => format!("{title} - Remastered 2011"),
        _ => format!("{title}!"),
    }
}

fn copy_spec() -> impl Strategy<Value = CopySpec> {
    (
        0..FORMATS.len(),
        0..6usize,
        any::<bool>(),
        3..9u8,
        any::<bool>(),
    )
        .prop_map(
            |(format, spelling, album_artist_missing, tracks, two_discs)| CopySpec {
                format,
                spelling,
                album_artist_missing,
                tracks,
                two_discs,
            },
        )
}

/// Distinct (title, artist) pairs, each with one to three copies.
fn library() -> impl Strategy<Value = Vec<AlbumSpec>> {
    let pairs: Vec<(usize, usize)> = (0..TITLES.len())
        .flat_map(|t| (0..ARTISTS.len()).map(move |a| (t, a)))
        .collect();
    proptest::sample::subsequence(pairs, 1..8)
        .prop_flat_map(|pairs| {
            let n = pairs.len();
            (
                Just(pairs),
                proptest::collection::vec(proptest::collection::vec(copy_spec(), 1..4), n),
            )
        })
        .prop_map(|(pairs, copies)| {
            pairs
                .into_iter()
                .zip(copies)
                .map(|((title, artist), copies)| AlbumSpec {
                    title,
                    artist,
                    copies,
                })
                .collect()
        })
}

/// The rows, and which album (by index) each id truly belongs to, and the true copy.
fn rows(specs: &[AlbumSpec]) -> (Vec<Track>, BTreeMap<i64, (usize, usize)>) {
    let (mut rows, mut truth, mut id) = (Vec::new(), BTreeMap::new(), 0i64);
    for (a, album) in specs.iter().enumerate() {
        for (c, copy) in album.copies.iter().enumerate() {
            for n in 1..=copy.tracks {
                id += 1;
                let disc: u8 = if copy.two_discs && n > copy.tracks / 2 {
                    2
                } else {
                    1
                };
                let number = if copy.two_discs && disc == 2 {
                    n - copy.tracks / 2
                } else {
                    n
                };
                let folder = if copy.two_discs {
                    format!("CD{disc}/")
                } else {
                    String::new()
                };
                let artist = ARTISTS[album.artist];
                rows.push(Track {
                    id,
                    album: spell_title(TITLES[album.title], copy.spelling),
                    album_artist: if copy.album_artist_missing {
                        String::new()
                    } else {
                        artist.to_string()
                    },
                    artist: artist.to_string(),
                    disc: if copy.two_discs { u16::from(disc) } else { 0 },
                    number: u16::from(number),
                    title: format!("Song {n}"),
                    path: format!("/m/{a}/{c}/{folder}{n}.x"),
                    quality: quality(FORMATS[copy.format]),
                    image: false,
                });
                truth.insert(id, (a, c));
            }
        }
    }
    (rows, truth)
}

fn album_index(albums: &[Album]) -> BTreeMap<i64, usize> {
    let mut at = BTreeMap::new();
    for (i, album) in albums.iter().enumerate() {
        for copy in &album.copies {
            for id in copy.tracks.iter().chain(&copy.also) {
                assert!(at.insert(*id, i).is_none(), "track {id} twice");
            }
        }
    }
    at
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn every_track_appears_exactly_once(specs in library()) {
        let (rows, _) = rows(&specs);
        let mut want: Vec<i64> = rows.iter().map(|t| t.id).collect();
        want.sort_unstable();
        prop_assert_eq!(ids(&group(&rows)), want);
    }

    #[test]
    fn the_order_of_the_input_does_not_matter(specs in library(), seed in any::<u64>()) {
        let (rows, _) = rows(&specs);
        let mut shuffled = rows.clone();
        // A fixed permutation from the seed: rotate, then reverse every other block.
        let n = shuffled.len();
        shuffled.rotate_left((seed as usize) % n);
        for block in shuffled.chunks_mut(2 + (seed >> 32) as usize % 5).step_by(2) {
            block.reverse();
        }
        prop_assert_eq!(group(&rows), group(&shuffled));
        prop_assert_eq!(group(&rows), group(&rows), "deterministic");
    }

    #[test]
    fn never_merges_different_albums_and_never_splits_one(specs in library()) {
        let (rows, truth) = rows(&specs);
        let albums = group(&rows);
        let at = album_index(&albums);
        let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
        for (id, (album, _)) in &truth {
            let found = at[id];
            prop_assert_eq!(*seen.entry(*album).or_insert(found), found, "album {} split", album);
        }
        let mut owners: BTreeMap<usize, usize> = BTreeMap::new();
        for (album, found) in &seen {
            prop_assert!(owners.insert(*found, *album).is_none(), "albums merged");
        }
        prop_assert_eq!(albums.len(), specs.len());
    }

    #[test]
    fn every_copy_is_found_and_the_best_is_first(specs in library()) {
        let (rows, truth) = rows(&specs);
        let albums = group(&rows);
        let at = album_index(&albums);
        for (a, spec) in specs.iter().enumerate() {
            let id = truth.iter().find(|(_, (album, _))| *album == a).map(|(id, _)| *id).unwrap();
            let album = &albums[at[&id]];
            // Copies in different folders are different copies: one for each, unless the
            // generator made two with the same slots in one folder, which it does not.
            prop_assert_eq!(album.copies.len(), spec.copies.len());
            prop_assert!(album.copies.windows(2).all(|w| chilpa_copies::compare(&w[0], &w[1]).is_lt()));
        }
    }
}
