//! 100,000 tracks under one album key, in the three shapes that made earlier
//! versions quadratic. Each must finish in a time a quadratic version cannot
//! (the bound is generous for a debug build on a slow machine; linear work
//! takes a second or two, 5e9 steps take minutes).

mod common;
use chilpa_copies::{group, Track};
use common::{ids, quality};
use std::time::{Duration, Instant};

const N: i64 = 100_000;
const BOUND: Duration = Duration::from_secs(60);

fn track(id: i64, path: String, q: &str, image: bool) -> Track {
    Track {
        id,
        album: "Big Album".into(),
        album_artist: "Artist".into(),
        artist: "Artist".into(),
        disc: 1,
        number: 1,
        title: "Song".into(),
        path,
        quality: quality(q),
        image,
    }
}

fn check(rows: Vec<Track>, copies: usize) {
    let start = Instant::now();
    let albums = group(&rows);
    let took = start.elapsed();
    assert!(took < BOUND, "took {took:?}");
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].copies.len(), copies);
    assert_eq!(ids(&albums), (1..=rows.len() as i64).collect::<Vec<_>>());
}

#[test]
fn many_folders_each_holding_disc_one() {
    check(
        (1..=N)
            .map(|i| track(i, format!("/m/{i}/1.flac"), "FLAC/16/44100", false))
            .collect(),
        N as usize,
    );
}

#[test]
fn one_folder_with_a_format_for_every_track() {
    check(
        (1..=N)
            .map(|i| track(i, "/m/one/1.x".into(), &format!("F{i}/16/44100"), false))
            .collect(),
        N as usize,
    );
}

#[test]
fn many_images_with_their_files() {
    let rows: Vec<Track> = (1..=N / 2)
        .flat_map(|i| {
            [
                track(2 * i - 1, format!("/m/{i}/a.iso"), "DSD/-/2822400", true),
                track(2 * i, format!("/m/{i}/dsf/1.dsf"), "DSD/-/2822400", false),
            ]
        })
        .collect();
    check(rows, (N / 2) as usize);
}

#[test]
fn many_titles_with_notes() {
    let start = Instant::now();
    let long = format!("Album {}", "(Deluxe Edition) [24-96] ".repeat(20_000));
    let rows = vec![Track {
        album: long,
        ..track(1, "/m/a/1.flac".into(), "FLAC/16/44100", false)
    }];
    assert_eq!(group(&rows).len(), 1);
    assert!(start.elapsed() < BOUND);
}
