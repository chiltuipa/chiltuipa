//! A song that came after the library was read: put in alone, a list starts from it (chiltuipa #451).
use chilpa_chiltuipa_mix::{Context, Library, Mix, Options, Track, Why};

fn track(id: i64, artist: &str, album: &str, genre: &str) -> Track {
    Track {
        id,
        title: format!("song {id}"),
        artist: artist.into(),
        album_artist: artist.into(),
        album: album.into(),
        genres: if genre.is_empty() { Vec::new() } else { vec![genre.into()] },
        ..Track::default()
    }
}

/// Thirty artists with two songs each: ids from 100 play Skiffle, ids from 1000 Techno.
fn library() -> Vec<Track> {
    let mut lib = Vec::new();
    for n in 0..30i64 {
        for (from, genre) in [(100, "Skiffle"), (1000, "Techno")] {
            for song in 0..2 {
                let name = format!("{genre} Band {n}");
                lib.push(track(from + n * 2 + song, &name, &name, genre));
            }
        }
    }
    lib
}

fn list(lib: &Library, seed: i64) -> Mix {
    lib.mix(seed, &Context::default(), &Options { len: 12, ..Options::default() }).unwrap()
}

fn ids(mix: &Mix) -> Vec<i64> {
    mix.picks.iter().map(|p| p.id).collect()
}

#[test]
fn a_list_from_a_song_put_in_later_fits_its_genre() {
    let mut lib = Library::new(&library());
    assert!(lib.mix(1, &Context::default(), &Options::default()).is_err());
    lib.add(&track(1, "Newcomer", "Fresh", "Skiffle"));
    assert!(lib.contains(1) && lib.has_artist("Newcomer"));
    let m = list(&lib, 1);
    assert_eq!((m.picks.len(), m.picks[0].id), (12, 1));
    assert!(m.picks[1..].iter().all(|p| p.id < 1000 && p.why == [Why::SameGenre("Skiffle".into())]), "{:?}", m.picks);
}

#[test]
fn a_song_by_an_artist_that_is_there_gives_the_songs_a_new_reading_gives() {
    let mut all = library();
    let late = track(1, "Skiffle Band 3", "Fresh", "Skiffle");
    let mut lib = Library::new(&all);
    lib.add(&late);
    all.push(late);
    assert_eq!(ids(&list(&lib, 1)), ids(&list(&Library::new(&all), 1)));
}

#[test]
fn another_spelling_and_a_band_of_an_artist_are_that_artist() {
    for name in ["SKIFFLE BAND 3", "Skiffle Band 3 & The Others"] {
        let mut lib = Library::new(&library());
        lib.add(&track(1, name, "Fresh", "Polka"));
        let m = list(&lib, 1);
        assert!(m.picks.iter().any(|p| (106..108).contains(&p.id) && p.why.contains(&Why::SameArtist)), "{name}: {:?}", m.picks);
    }
}

#[test]
fn the_song_is_found_by_its_title_and_the_same_id_changes_nothing() {
    let mut lib = Library::new(&library());
    lib.add(&track(1, "Newcomer", "Fresh", "Skiffle"));
    assert_eq!(lib.same_song("song 1", "Newcomer", ""), Some(1));
    let (len, before) = (lib.len(), ids(&list(&lib, 1)));
    lib.add(&track(1, "Somebody Else", "Other", "Techno"));
    assert_eq!((lib.len(), ids(&list(&lib, 1))), (len, before));
}

#[test]
fn songs_that_say_little_or_new_things_break_nothing() {
    let mut lib = Library::new(&library());
    lib.add(&Track { id: 1, ..Track::default() });
    lib.add(&track(2, "Newcomer", "Fresh", ""));
    // Nobody has this genre yet; the second song with it finds the first.
    lib.add(&Track { composers: vec!["A. Writer".into()], label: "Small Label".into(), ..track(3, "Third", "Third", "Zydeco") });
    lib.add(&track(4, "Fourth", "Fourth", "Zydeco"));
    for seed in 1..=4 {
        assert_eq!(list(&lib, seed).picks[0].id, seed);
    }
    assert_eq!(ids(&list(&lib, 4))[1], 3);
    // Also into a library that was empty.
    let mut empty = Library::new(&[]);
    empty.add(&track(5, "Alone", "Alone", "Zydeco"));
    assert_eq!(ids(&list(&empty, 5)), [5]);
}

/// The library with a name that a Skiffle and a Techno artist share: ids 10 to 13 and 20 to 23.
fn with_namesakes() -> Vec<Track> {
    let mut lib = library();
    for song in 0..4 {
        lib.push(track(10 + song, "Twin", "Washboard", "Skiffle"));
        lib.push(track(20 + song, "Twin", "Machine", "Techno"));
    }
    lib
}

#[test]
fn a_new_name_does_not_mix_up_those_who_share_one() {
    let mut lib = Library::new(&with_namesakes());
    let before = [10, 20, 100].map(|seed| ids(&list(&lib, seed)));
    // Two names that were not there, and neither fits the lists.
    lib.add(&Track { album_artist: "Another".into(), ..track(1, "Newcomer", "Fresh", "Polka") });
    assert_eq!([10, 20, 100].map(|seed| ids(&list(&lib, seed))), before);
}

#[test]
fn a_song_put_in_later_is_by_the_one_of_two_namesakes_that_its_tags_tell() {
    // By its genre, and by its album when it has none. Then the limit for an album keeps the others of that album out,
    // and the genre of the list says whose song it is taken for.
    for (late, own, genre, named) in [
        (track(1, "Twin", "Fresh", "Techno"), 20..24, 1000..1060, true),
        (track(1, "Twin", "Fresh", "Skiffle"), 10..14, 100..160, true),
        (track(1, "Twin", "Machine", ""), 20..24, 1000..1060, false),
        (track(1, "Twin", "Washboard", ""), 10..14, 100..160, false),
    ] {
        let mut lib = Library::new(&with_namesakes());
        // Before it a name that was not there, so that the numbers have moved.
        lib.add(&track(2, "Newcomer", "Other", "Polka"));
        lib.add(&late);
        let m = list(&lib, 1);
        assert_eq!(m.picks.len(), 12, "{late:?}: {:?}", m.picks);
        assert!(ids(&m)[1..].iter().all(|id| own.contains(id) || genre.contains(id)), "{late:?}: {:?}", m.picks);
        assert!(!named || ids(&m).iter().any(|id| own.contains(id)), "{late:?}: {:?}", m.picks);
    }
}
