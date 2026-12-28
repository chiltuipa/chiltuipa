//! Made-up large library reproducing the three-song Song Swarm on a song with an odd or missing
//! genre and several copies, then checking step-by-step widening, copy deduplication, and real shortage.

use chilpa_chiltuipa_mix::{mix, Allow, Context, Kind, Library, Options, Recent, Track, Why, Widened};
use std::collections::HashSet;

fn track(id: i64, artist: &str, album: &str, title: &str, genre: &str, year: Option<i32>) -> Track {
    Track {
        id,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        genres: if genre.is_empty() { Vec::new() } else { vec![genre.into()] },
        year,
        ..Track::default()
    }
}

/// Large made-up library (~1,000 tracks):
/// - Seed (id 1): odd/rare genre "Skiffle Beat" (only on the seed and its copies), year 1974.
/// - 3 extra copies of the seed across remaster, live and compilation editions.
/// - 6 other distinct songs by the seed's artist across 3 albums (no other artist shares "Skiffle Beat").
/// - 20 tracks in the 1970s decade, and ~960 unrelated tracks.
fn large_odd_library() -> Vec<Track> {
    let mut lib = vec![
        track(1, "Harbor Five", "First Light", "Signal Fire", "Skiffle Beat", Some(1974)),
        track(2, "Harbor Five", "First Light (Deluxe Edition)", "Signal Fire (2009 Remaster)", "Skiffle Beat", Some(1974)),
        track(3, "Harbor Five", "Live at Dock", "Signal Fire - Live", "Skiffle Beat", Some(1976)),
        track(4, "Harbor Five", "Best Of", "Signal Fire [Bonus Track]", "Skiffle Beat", Some(1982)),
    ];
    for i in 0..6i64 {
        lib.push(track(10 + i, "Harbor Five", &format!("Album {}", i / 2), &format!("Harbor Song {i}"), "", Some(1975)));
    }
    for i in 0..18i64 {
        lib.push(track(100 + i, &format!("Seventies Band {i}"), &format!("Seventies LP {i}"), &format!("Seventies Track {i}"), "Synth", Some(1970 + (i % 9) as i32)));
    }
    for i in 0..960i64 {
        let genre = ["Ambient", "Techno", "Classical", "Polka"][(i % 4) as usize];
        lib.push(track(1000 + i, &format!("Other Artist {}", i / 2), &format!("Other LP {}", i / 2), &format!("Other Song {i}"), genre, Some(1990 + (i % 30) as i32)));
    }
    lib
}

#[test]
fn odd_genre_with_copies_fills_all_25_places_when_widened() {
    let lib = large_odd_library();
    // Before widening, strict caps stop at 3 songs (seed + 2 of Harbor Five).
    let strict = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(strict.picks.len(), 3, "strict caps stop at 3 songs");

    let full = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(full.picks.len(), 25, "expected 25 songs, got {}", full.picks.len());
    for copy_id in [2, 3, 4] {
        assert!(!full.picks.iter().any(|p| p.id == copy_id), "copy {copy_id} should not appear");
    }
    assert_eq!(full.widened, Some(Widened::Artist));
    assert!(full.picks.iter().any(|p| p.why.iter().any(|w| matches!(w, Why::SameDecade(1970)))));
    assert!(full.picks.iter().filter(|p| (10..16).contains(&p.id)).count() == 6);
}

#[test]
fn rules_widen_step_by_step_and_stop_as_soon_as_full() {
    // 1. Genre step stops at Widened::Genre when enough umbrella-genre tracks exist in a large library.
    let mut lib = vec![track(1, "Seed", "S", "Seed Song", "Rock", Some(1980))];
    for i in 2..=300i64 {
        let genre = if i <= 250 { "Rock" } else { "Techno" };
        lib.push(track(i, &format!("A{i}"), &format!("B{i}"), &format!("T{i}"), genre, Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::Genre));
    assert!(m.picks.iter().all(|p| p.id <= 250));

    // 2. Neighbouring genres step stops at Widened::NearGenre.
    let mut lib = vec![track(1, "Seed", "S", "Seed Song", "Garage Blues", Some(1980))];
    for i in 2..=40i64 {
        let genre = if i <= 30 { "Electric Blues" } else { "Classical" };
        lib.push(track(i, &format!("A{i}"), &format!("B{i}"), &format!("T{i}"), genre, Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::NearGenre));
    assert!(m.picks.iter().all(|p| p.id <= 30));
    assert!(m.picks[1..].iter().all(|p| p.why.contains(&Why::NearGenre("Electric Blues".into()))));

    // 3. Decade step stops at Widened::Decade.
    let mut lib = vec![track(1, "Seed", "S", "Seed Song", "", Some(1974))];
    for i in 2..=40i64 {
        let year = if i <= 30 { 1970 + (i % 9) as i32 } else { 2010 };
        lib.push(track(i, &format!("A{i}"), &format!("B{i}"), &format!("T{i}"), "Polka", Some(year)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::Decade));
    assert!(m.picks[1..].iter().all(|p| p.id <= 30 && p.why.contains(&Why::SameDecade(1970))));

    // 4. Artist step stops at Widened::Artist.
    let mut lib = vec![track(1, "Same Band", "A0", "Song 1", "", Some(1974))];
    for i in 2..=30i64 {
        lib.push(track(i, "Same Band", &format!("Album {i}"), &format!("Song {i}"), "", Some(1985)));
    }
    for i in 31..=50i64 {
        lib.push(track(i, &format!("Other {i}"), &format!("OA {i}"), &format!("OT {i}"), "Jazz", Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::Artist));
    assert!(m.picks.iter().all(|p| p.id <= 30));

    // 5. Rest step fills the remainder from the rest of the library.
    let mut lib = vec![track(1, "Seed", "S", "Seed Song", "", None)];
    for i in 2..=35i64 {
        lib.push(track(i, &format!("Other {i}"), &format!("OA {i}"), &format!("OT {i}"), "Jazz", Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::Rest));
    assert!(m.picks[1..].iter().all(|p| p.why.contains(&Why::FromLibrary)));
}

#[test]
fn copies_count_once_in_picks_draws_and_genre_rarity() {
    let mut lib = vec![track(1, "The Band", "Original", "Signal Fire", "Rare Style", Some(1974))];
    let editions = [
        ("Band", "Deluxe", "Signal Fire (2009 Remaster)"),
        ("The Band", "Live", "Signal Fire - Live"),
        ("The Band", "Anthology", "Signal Fire \u{2013} Remastered"),
        ("The Band feat. Guest", "Single", "Signal Fire [Bonus Track]"),
        ("Band, The", "Box Set", "Signal Fire - Anniversary Edition"),
    ];
    for (n, (artist, album, title)) in editions.iter().enumerate() {
        lib.push(track(2 + n as i64, artist, album, title, "Rare Style", Some(1974)));
    }
    // 20 copies of one other song by another artist, plus 25 distinct songs.
    for i in 0..20i64 {
        lib.push(track(100 + i, "Copy Artist", &format!("Album {i}"), &format!("Repeat Song (Edition {i})"), "Rare Style", Some(1974)));
    }
    for i in 0..25i64 {
        lib.push(track(200 + i, &format!("Real Artist {i}"), &format!("Real Album {i}"), &format!("Real Song {i}"), "Rare Style", Some(1974)));
    }
    let ready = Library::new(&lib);
    for draw in [None, Some(1), Some(42)] {
        let m = ready.mix(1, &Context::default(), &Options { widen: true, draw, ..Options::default() }).unwrap();
        assert_eq!(m.picks.len(), 25);
        assert!(m.picks.iter().all(|p| !(2..=6).contains(&p.id)), "no copy of seed");
        let repeat_copies = m.picks.iter().filter(|p| (100..120).contains(&p.id)).count();
        assert!(repeat_copies <= 1, "copy artist's song appeared {repeat_copies} times");
        let ids: HashSet<i64> = m.picks.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 25);
    }
    // A recent pick on one copy steps back all copies of the same recording in a draw.
    let recent: Vec<Recent> = vec![Recent { id: 100, days: 0, same_song: true }];
    let hits: usize = (1..=30)
        .map(|roll| {
            let m = ready.mix(1, &Context::default(), &Options { draw: Some(roll), recent: recent.clone(), ..Options::default() }).unwrap();
            usize::from(m.picks.iter().any(|p| (100..120).contains(&p.id)))
        })
        .sum();
    let baseline: usize = (1..=30)
        .map(|roll| {
            let m = ready.mix(1, &Context::default(), &Options { draw: Some(roll), ..Options::default() }).unwrap();
            usize::from(m.picks.iter().any(|p| (100..120).contains(&p.id)))
        })
        .sum();
    assert!(hits <= baseline, "recent step-back on copy: {hits} vs {baseline}");
}

#[test]
fn real_shortage_counts_copies_blocked_and_non_music() {
    struct NoBlocked;
    impl Allow for NoBlocked {
        fn may_be_chosen(&self, _: i64, artists: &[&str]) -> bool {
            !artists.contains(&"Blocked Artist")
        }
    }
    let mut lib = vec![track(1, "Seed", "S", "Seed Song", "Jazz", Some(1970))];
    for i in 2..=6i64 {
        lib.push(track(i, &format!("Good {i}"), &format!("G {i}"), &format!("Good Song {i}"), "Jazz", Some(1970)));
    }
    // 10 copies of the same recording count once, not 10 times.
    for i in 10..20i64 {
        lib.push(track(i, "Good 2", &format!("Reissue {i}"), "Good Song 2 (Remaster)", "Jazz", Some(1970)));
    }
    lib.push(track(30, "Blocked Artist", "B", "Blocked Song", "Jazz", Some(1970)));
    let mut spoken = track(31, "Speaker", "Talk", "Interview", "Spoken", Some(1970));
    spoken.kind = Kind::Spoken;
    lib.push(spoken);

    let ready = Library::new(&lib);
    let m = ready.mix_allowed(1, &Context::default(), &Options { widen: true, ..Options::default() }, &NoBlocked).unwrap();
    assert_eq!(m.picks.len(), 6, "seed + 5 distinct non-blocked recordings");
    assert_eq!(m.shortage.recordings, 5);
    assert_eq!(m.shortage.copies, 10);
    assert_eq!(m.shortage.blocked, 1);
    assert_eq!(m.shortage.other, 1);
}

#[test]
fn untagged_seed_uses_artists_genre_and_studio_precedes_editions() {
    let mut lib = vec![
        track(1, "Harbor Five", "New LP", "Untagged Seed", "", Some(1975)),
        track(2, "Harbor Five", "Old LP", "Tagged Song", "Skiffle Beat", Some(1974)),
        track(3, "Harbor Five", "Live LP", "Live Cut - Live", "Skiffle Beat", Some(1976)),
    ];
    for i in 10..=20i64 {
        lib.push(track(i, &format!("Peer {i}"), &format!("Peer LP {i}"), &format!("Peer Song {i}"), "Skiffle Beat", Some(1980)));
    }
    for i in 100..=140i64 {
        lib.push(track(i, &format!("Rock {i}"), &format!("Rock LP {i}"), &format!("Rock Song {i}"), "Rock", Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { len: 12, widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 12);
    assert_eq!(m.widened, None, "artist's genre should match peers without widening: {:?}", m.widened);
    assert!(m.picks[1..].iter().any(|p| (10..=20).contains(&p.id)), "other artists of the artist's genre pass");
    let studio_pos = m.picks.iter().position(|p| p.id == 2);
    let live_pos = m.picks.iter().position(|p| p.id == 3);
    assert!(studio_pos.is_some() && live_pos.map_or(true, |l| studio_pos.unwrap() < l), "studio comes before live: {studio_pos:?} vs {live_pos:?}");
}

#[test]
fn artist_widening_only_adds_seed_artist_not_other_artists_in_list() {
    let mut lib = vec![track(1, "Seed Band", "S1", "Seed Song", "Rare Genre", Some(1974))];
    // One other artist in the same genre with 5 songs (2 chosen in strict pass, 3 extra).
    for i in 2..=6i64 {
        lib.push(track(i, "Guest Band", &format!("G{i}"), &format!("Guest Song {i}"), "Rare Genre", Some(1985)));
    }
    // Unrelated tracks so Widened::Rest is needed if Guest Band's extra tracks aren't taken by Widened::Artist.
    for i in 10..=40i64 {
        lib.push(track(i, &format!("Other {i}"), &format!("O{i}"), &format!("Other Song {i}"), "Jazz", Some(2005)));
    }
    let m = mix(1, &lib, &Context::default(), &Options { len: 25, widen: true, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 25);
    assert_eq!(m.widened, Some(Widened::Rest));
    let guest_count = m.picks.iter().filter(|p| (2..=6).contains(&p.id)).count();
    assert_eq!(guest_count, 3, "strict loosen allows 3 of Guest Band, Widened::Artist must not add more");
}
