//! The grouping on fixtures that mimic real tag mess.

mod common;
use chilpa_chiltuipa_copies::{compare, group, pick, Tier};
use common::{album_of, fixture, ids};
use std::cmp::Ordering;

fn assert_each_once(rows: &[chilpa_chiltuipa_copies::Track], albums: &[chilpa_chiltuipa_copies::Album]) {
    let mut want: Vec<i64> = rows.iter().map(|t| t.id).collect();
    want.sort_unstable();
    assert_eq!(ids(albums), want);
}

#[test]
fn tag_mess_is_one_album_with_four_copies_and_the_others_stay_apart() {
    let rows = fixture("tag_mess");
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    // Kind of Blue, its live album, and two Greatest Hits by different artists.
    assert_eq!(albums.len(), 4, "{:?}", albums.iter().map(|a| &a.key).collect::<Vec<_>>());
    let kob = album_of(&albums, 101);
    assert_eq!(kob.key, "miles davis / kind of blue");
    assert_eq!(kob.title, "Kind of Blue");
    assert_eq!(kob.artist, "Miles Davis");
    for id in [201, 301, 401] {
        assert_eq!(album_of(&albums, id).key, kob.key, "track {id}");
    }
    assert_eq!(kob.copies.len(), 4);
    assert_eq!(kob.copies[0].tracks, [201, 202, 203, 204, 205], "24/96 first");
    assert_eq!(kob.copies[0].quality.tier, Tier::HiRes);
    assert_eq!(kob.copies.last().unwrap().quality.tier, Tier::Lossy, "the mp3 last");
    assert_ne!(album_of(&albums, 501).key, kob.key, "a live album is another album");
    assert_ne!(album_of(&albums, 601).key, album_of(&albums, 701).key, "same title, two artists");
    assert_eq!(album_of(&albums, 601).artist, "Queen");
}

#[test]
fn an_sacd_image_beside_its_files_is_one_copy() {
    let rows = fixture("sacd_image");
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_eq!(albums.len(), 1);
    let wall = &albums[0];
    assert_eq!(wall.copies.len(), 2, "the DSD copy and the CD rip");
    let dsd = &wall.copies[0];
    assert!(dsd.image);
    assert_eq!(dsd.quality.tier, Tier::Dsd);
    assert_eq!(dsd.tracks, [21, 22, 23, 24], "the extracted files play");
    assert_eq!(dsd.also, [11, 12, 13, 14], "the image's tracks are the same songs");
    assert_eq!(dsd.coverage, 4);
    let rip = &wall.copies[1];
    assert!(!rip.image && rip.also.is_empty());
    assert_eq!(rip.tracks, [31, 32, 33, 34]);
}

#[test]
fn a_set_whose_discs_differ_in_format_is_one_album_and_one_copy() {
    let rows = fixture("two_disc");
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_eq!(albums.len(), 1, "{:?}", albums.iter().map(|a| &a.key).collect::<Vec<_>>());
    let set = &albums[0];
    assert_eq!(set.copies.len(), 2, "the set and the rip");
    let mixed = &set.copies[0];
    assert_eq!(mixed.tracks, [11, 12, 13, 21, 22, 23]);
    assert_eq!(mixed.places.len(), 2);
    assert_eq!(mixed.discs.len(), 2);
    assert_eq!(mixed.discs[0].1.tier, Tier::HiRes);
    assert_eq!(mixed.discs[1].1.tier, Tier::Dsd);
    assert_eq!(mixed.quality.tier, Tier::HiRes, "a copy is as good as its weakest disc");
    let rip = &set.copies[1];
    assert_eq!(rip.tracks, [31, 32, 33, 41, 42, 43]);
    assert_eq!(rip.places.len(), 1, "two disc folders are one place");
}

#[test]
fn a_compilation_is_one_album_whatever_its_album_artist_says() {
    let rows = fixture("various");
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_eq!(albums.len(), 1, "{:?}", albums.iter().map(|a| &a.key).collect::<Vec<_>>());
    assert_eq!(albums[0].artist, "Various Artists");
    assert_eq!(albums[0].copies.len(), 3);
    assert_eq!(albums[0].copies[0].quality.tier, Tier::HiRes);
}

#[test]
fn the_choice_is_remembered_by_the_caller_and_applied_by_pick() {
    let albums = group(&fixture("tag_mess"));
    let kob = album_of(&albums, 101);
    assert_eq!(pick(kob, None).id, kob.copies[0].id);
    let mp3 = kob.copies.last().unwrap();
    assert_eq!(pick(kob, Some(&mp3.id)).id, mp3.id, "a chosen copy wins over the best");
    assert_eq!(pick(kob, Some("/gone#FLAC")).id, kob.copies[0].id, "a copy that is gone falls back to the best");
}

#[test]
fn copies_are_in_the_order_compare_says() {
    for name in ["tag_mess", "sacd_image", "two_disc", "various"] {
        for album in group(&fixture(name)) {
            assert!(album.copies.windows(2).all(|w| compare(&w[0], &w[1]) == Ordering::Less), "{name}");
        }
    }
}

#[test]
fn a_track_with_no_album_is_not_joined_to_others_of_its_artist() {
    let mut rows = fixture("tag_mess");
    for t in rows.iter_mut().filter(|t| t.album == "Greatest Hits") {
        t.album.clear();
    }
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_ne!(album_of(&albums, 601).key, album_of(&albums, 701).key);
}

#[test]
fn nothing_in_nothing_out() {
    assert!(group(&[]).is_empty());
}

#[test]
fn the_same_track_id_twice_counts_once() {
    let mut rows = fixture("sacd_image");
    let again = rows[0].clone();
    rows.push(again);
    let albums = group(&rows);
    let mut want: Vec<i64> = fixture("sacd_image").iter().map(|t| t.id).collect();
    want.sort_unstable();
    assert_eq!(ids(&albums), want, "a repeated id is one track");
}

#[test]
fn the_same_song_twice_in_one_folder_and_format_is_one_copy_with_an_also() {
    // Three files, one folder, one format: song 1, song 1 again, song 2.
    let row = |id: i64, number: u16, name: &str| chilpa_chiltuipa_copies::Track {
        id, album: "A".into(), album_artist: "B".into(), artist: "B".into(), disc: 1, number, title: format!("Song {number}"),
        path: format!("/m/a/{name}"), quality: common::quality("FLAC/16/44100"), image: false,
    };
    let albums = group(&[row(1, 1, "1.flac"), row(2, 1, "1 copy.flac"), row(3, 2, "2.flac")]);
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].copies.len(), 1);
    assert_eq!(albums[0].copies[0].tracks, [1, 3]);
    assert_eq!(albums[0].copies[0].also, [2]);
}

fn row(id: i64, number: u16, path: &str, q: &str, image: bool) -> chilpa_chiltuipa_copies::Track {
    chilpa_chiltuipa_copies::Track {
        id, album: "A".into(), album_artist: "B".into(), artist: "B".into(), disc: 1, number, title: format!("Song {id}"),
        path: path.into(), quality: common::quality(q), image,
    }
}

#[test]
fn keys_are_unique_and_an_untagged_folder_never_shares_a_key_with_a_title() {
    let mut tagged = row(1, 1, "/m/abc/1.flac", "FLAC/16/44100", false);
    tagged.album = "abc".into();
    let mut bare = row(2, 1, "/m/abc/2.flac", "FLAC/16/44100", false);
    bare.album.clear();
    let albums = group(&[tagged, bare]);
    assert_eq!(albums.len(), 2);
    assert_ne!(albums[0].key, albums[1].key);
    assert!(albums.iter().any(|a| a.key == "b / [untagged] /m/abc"));
}

#[test]
fn a_partial_copy_ranks_last_even_when_it_is_the_better_format() {
    let mut rows: Vec<_> = (1..=8).map(|n| row(n, n as u16, &format!("/m/cd/{n}.flac"), "FLAC/16/44100", false)).collect();
    rows.extend((1..=2).map(|n| row(10 + n, n as u16, &format!("/m/dsd/{n}.dsf"), "DSD/-/2822400", false)));
    let albums = group(&rows);
    assert_eq!(albums[0].copies.len(), 2);
    assert!(!albums[0].copies[0].partial && albums[0].copies[1].partial);
    assert_eq!(albums[0].copies[1].quality.tier, Tier::Dsd);
}

#[test]
fn tracks_with_no_number_are_kept_apart_by_title_and_come_last() {
    let mut rows = vec![row(1, 2, "/m/a/2.flac", "FLAC/16/44100", false), row(2, 0, "/m/a/x.flac", "FLAC/16/44100", false), row(3, 0, "/m/a/y.flac", "FLAC/16/44100", false)];
    rows[1].title = "Zed".into();
    rows[2].title = "Alpha".into();
    let copy = &group(&rows)[0].copies[0];
    assert_eq!(copy.tracks, [1, 3, 2]);
    assert!(copy.also.is_empty());
}

#[test]
fn an_image_that_does_not_say_its_rate_takes_the_rate_of_the_files_beside_it() {
    let mut image = row(1, 1, "/m/w/w.iso", "DSD/-/2822400", true);
    image.quality.rate_hz = None;
    let rows = vec![image, row(2, 1, "/m/w/dsf/1.dsf", "DSD/-/2822400", false)];
    let copies = &group(&rows)[0].copies;
    assert_eq!(copies.len(), 1);
    assert_eq!((copies[0].tracks.clone(), copies[0].also.clone()), (vec![2], vec![1]));
}

#[test]
fn files_extracted_deep_below_an_image_and_windows_paths_still_join_it() {
    let rows = vec![
        row(1, 1, "C:\\m\\w\\w.iso", "DSD/-/2822400", true),
        row(2, 1, "C:\\m\\w\\out\\2026\\disc\\1.dsf", "DSD/-/2822400", false),
    ];
    let albums = group(&rows);
    assert_eq!(albums[0].copies.len(), 1);
    assert_eq!(albums[0].copies[0].places, ["C:/m/w"]);
}

#[test]
fn different_greatest_hits_and_self_titled_without_album_artist_do_not_merge() {
    let track = |id: i64, album: &str, artist: &str, number: u16, folder: &str| chilpa_chiltuipa_copies::Track {
        id,
        album: album.into(),
        album_artist: String::new(),
        artist: artist.into(),
        disc: 1,
        number,
        title: format!("{artist} song {number}"),
        path: format!("/m/{folder}/{number:02}.flac"),
        quality: common::quality("FLAC/16/44100"),
        image: false,
    };
    let rows = vec![
        track(1, "Greatest Hits", "Artist Alpha", 1, "alpha-gh"),
        track(2, "Greatest Hits", "Artist Alpha", 2, "alpha-gh"),
        track(3, "Greatest Hits", "Artist Beta", 1, "beta-gh"),
        track(4, "Greatest Hits", "Artist Beta", 2, "beta-gh"),
        track(5, "Debut", "Band One", 1, "one-debut"),
        track(6, "Debut", "Band One", 2, "one-debut"),
        track(7, "Debut", "Band Two", 1, "two-debut"),
        track(8, "Debut", "Band Two", 2, "two-debut"),
    ];
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_eq!(albums.len(), 4, "{:?}", albums.iter().map(|a| &a.key).collect::<Vec<_>>());
    assert_ne!(album_of(&albums, 1).key, album_of(&albums, 3).key);
    assert_ne!(album_of(&albums, 5).key, album_of(&albums, 7).key);
}

#[test]
fn subsonic_server_paths_group_copies_and_keep_different_albums_apart() {
    let srv = |id: i64, album: &str, artist: &str, number: u16, srv_album: &str, q: &str| chilpa_chiltuipa_copies::Track {
        id,
        album: album.into(),
        album_artist: artist.into(),
        artist: artist.into(),
        disc: 1,
        number,
        title: format!("Song {number}"),
        path: format!("subsonic://srv/album/{srv_album}/{number:02}"),
        quality: common::quality(q),
        image: false,
    };
    let rows = vec![
        srv(1, "Kind of Blue", "Miles Davis", 1, "a1", "FLAC/16/44100"),
        srv(2, "Kind of Blue", "Miles Davis", 2, "a1", "FLAC/16/44100"),
        srv(3, "Kind of Blue [24-96]", "Miles Davis", 1, "a2", "FLAC/24/96000"),
        srv(4, "Kind of Blue [24-96]", "Miles Davis", 2, "a2", "FLAC/24/96000"),
        srv(5, "Sketches of Spain", "Miles Davis", 1, "a3", "FLAC/16/44100"),
    ];
    let albums = group(&rows);
    assert_each_once(&rows, &albums);
    assert_eq!(albums.len(), 2, "{:?}", albums.iter().map(|a| &a.key).collect::<Vec<_>>());
    let kob = album_of(&albums, 1);
    assert_eq!(kob.copies.len(), 2);
    assert_eq!(kob.copies[0].tracks, [3, 4], "hi-res copy first");
    assert_eq!(kob.copies[1].tracks, [1, 2]);
}
