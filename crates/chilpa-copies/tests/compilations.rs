//! A compilation a server made one album per artist of, and the records that
//! only look like one.

use chilpa_copies::{compilations, Part, Place};
use proptest::prelude::*;

fn song(disc: u16, number: u16, folder: &str) -> Place {
    Place {
        disc,
        number,
        path: format!("{folder}/{number:02}.flac"),
    }
}

fn part(id: i64, title: &str, artist: &str, songs: Vec<Place>) -> Part {
    Part {
        id,
        title: title.into(),
        year: Some(2003),
        album_artist: artist.into(),
        songs,
    }
}

/// One song by one artist for each number, in one folder.
fn torn(title: &str, folder: &str, count: u16) -> Vec<Part> {
    (1..=count)
        .map(|n| {
            part(
                i64::from(n),
                title,
                &format!("Artist {n}"),
                vec![song(1, n, folder)],
            )
        })
        .collect()
}

#[test]
fn fourteen_parts_become_one() {
    let parts = torn("Now Music", "/m/Now", 14);
    assert_eq!(compilations(&parts), vec![(1..=14).collect::<Vec<i64>>()]);
}

#[test]
fn two_greatest_hits_stay_two() {
    // Each artist's own record: the same title, the same year, the same numbers.
    let mut parts = Vec::new();
    for (i, artist) in ["Abba", "Queen", "Blondie"].iter().enumerate() {
        let songs = (1..=10)
            .map(|n| song(1, n, &format!("/m/{artist}/Greatest Hits")))
            .collect();
        parts.push(part(i as i64 + 1, "Greatest Hits", artist, songs));
    }
    assert!(compilations(&parts).is_empty());
    // Even with each in a folder of the same name and numbers that do not collide.
    let apart: Vec<Part> = (1..=3)
        .map(|n| {
            part(
                n,
                "Live",
                &format!("Band {n}"),
                vec![song(1, n as u16, &format!("/m/{n}/Live"))],
            )
        })
        .collect();
    assert!(
        compilations(&apart).is_empty(),
        "songs in three folders are three records"
    );
}

#[test]
fn a_real_copy_stays_a_copy() {
    // The same artist twice: a second rip, not a part of a compilation.
    let mut parts = torn("Now Music", "/m/Now", 5);
    parts.push(part(9, "Now Music", "Artist 2", vec![song(1, 6, "/m/Now")]));
    assert!(compilations(&parts).is_empty());
    // A spelling of the same artist is the same artist.
    let mut spelled = torn("Now Music", "/m/Now", 5);
    spelled.push(part(
        9,
        "Now Music",
        "ARTIST  2",
        vec![song(1, 6, "/m/Now")],
    ));
    assert!(compilations(&spelled).is_empty());
}

#[test]
fn two_discs_fill_each_disc() {
    let mut parts = Vec::new();
    for n in 1..=4u16 {
        parts.push(part(
            i64::from(n),
            "Big Hits",
            &format!("A{n}"),
            vec![song(1, n, "/m/Big Hits/CD1"), song(2, n, "/m/Big Hits/CD2")],
        ));
    }
    assert_eq!(compilations(&parts).len(), 1);
    // A gap on the second disc.
    parts[1].songs.pop();
    assert!(compilations(&parts).is_empty());
}

#[test]
fn the_rule_wants_everything_it_says() {
    let ok = torn("Now Music", "/m/Now", 4);
    assert_eq!(compilations(&ok).len(), 1);
    assert!(
        compilations(&ok[..2]).is_empty(),
        "two parts are not enough"
    );
    let mut gap = torn("Now Music", "/m/Now", 4);
    gap.remove(1);
    assert!(compilations(&gap).is_empty(), "a song is missing");
    let mut year = torn("Now Music", "/m/Now", 4);
    year[0].year = Some(2004);
    assert_eq!(
        compilations(&year).len(),
        0,
        "three parts of the year and one of another do not fill the gaps"
    );
    let mut folder = torn("Now Music", "/m/Now", 3);
    folder[2].songs[0].path = "/m/Other/03.flac".into();
    assert!(compilations(&folder).is_empty(), "another folder");
    let mut none = torn("Now Music", "/m/Now", 4);
    none[0].songs[0].number = 0;
    assert!(
        compilations(&none).is_empty(),
        "a song with no number has no place"
    );
    let mut various = torn("Now Music", "/m/Now", 4);
    various[0].album_artist = "Various Artists".into();
    assert!(compilations(&various).is_empty());
    let mut unnamed = torn("Now Music", "/m/Now", 4);
    unnamed[0].album_artist = String::new();
    assert!(compilations(&unnamed).is_empty());
}

#[test]
fn a_server_that_names_no_folder_is_joined_by_the_rest() {
    let parts: Vec<Part> = torn("Now Music", "", 5)
        .into_iter()
        .map(|mut p| {
            p.songs[0].path = String::new();
            p
        })
        .collect();
    assert_eq!(compilations(&parts).len(), 1);
}

#[test]
fn two_compilations_of_one_name_in_two_folders_are_two() {
    let mut parts = torn("Now Music", "/m/A", 3);
    parts.extend(torn("Now Music", "/m/B", 3).into_iter().map(|mut p| {
        p.id += 100;
        p
    }));
    let found = compilations(&parts);
    assert_eq!(found, vec![vec![1, 2, 3], vec![101, 102, 103]]);
}

proptest! {
    /// However the songs of a compilation are dealt out to artists (each artist at least one),
    /// in any order, they are joined whole; and a copy of any part stops it.
    #[test]
    fn a_torn_compilation_is_joined_whole_in_any_order(count in 3u16..40, deal in proptest::collection::vec(0usize..8, 40), shuffle in any::<u64>()) {
        let artists = (deal.iter().take(usize::from(count)).copied().collect::<std::collections::BTreeSet<_>>()).len();
        prop_assume!(artists >= 3);
        let mut by_artist: std::collections::BTreeMap<usize, Vec<Place>> = Default::default();
        for n in 1..=count {
            by_artist.entry(deal[usize::from(n) - 1]).or_default().push(song(1, n, "/m/V"));
        }
        let mut parts: Vec<Part> = by_artist.into_iter().map(|(a, songs)| part(a as i64 + 1, "Hits", &format!("Artist {a}"), songs)).collect();
        let want: Vec<i64> = { let mut ids: Vec<i64> = parts.iter().map(|p| p.id).collect(); ids.sort_unstable(); ids };
        let forward = compilations(&parts);
        prop_assert_eq!(&forward, &vec![want]);
        let len = parts.len();
        parts.rotate_left((shuffle % len as u64) as usize);
        parts.reverse();
        prop_assert_eq!(compilations(&parts), forward);
        // A second part of one artist is a copy: nothing is joined.
        let mut copy = parts[0].clone();
        copy.id = 1000;
        copy.songs = vec![song(1, count + 1, "/m/V")];
        parts.push(copy);
        prop_assert!(compilations(&parts).is_empty());
    }

    /// Whatever the rows are: a part is in at most one list, and nothing panics.
    #[test]
    fn a_part_is_in_at_most_one_list(rows in proptest::collection::vec((0i64..12, 0u8..3, 0u8..3, 0u16..4, 0u16..8, 0u8..3), 0..40)) {
        let mut parts: std::collections::BTreeMap<i64, Part> = Default::default();
        for (id, title, artist, disc, number, folder) in rows {
            let p = parts.entry(id).or_insert_with(|| part(id, &format!("T{title}"), &format!("Artist {id} {artist}"), Vec::new()));
            p.songs.push(song(disc, number, &format!("/m/{folder}")));
        }
        let parts: Vec<Part> = parts.into_values().collect();
        let found = compilations(&parts);
        let mut all: Vec<i64> = found.iter().flatten().copied().collect();
        let before = all.len();
        all.sort_unstable();
        all.dedup();
        prop_assert_eq!(all.len(), before);
        prop_assert!(found.iter().all(|l| l.len() >= 3 && l.windows(2).all(|w| w[0] < w[1])));
    }
}
