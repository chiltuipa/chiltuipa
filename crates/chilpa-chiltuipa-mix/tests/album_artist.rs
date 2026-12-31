//! One artist does not fill a list when the songs name the musicians and only the album names the artist (chiltuipa #464).
use chilpa_chiltuipa_mix::{main_artist, Context, Library, Mix, Options, Track, Why, Widened};

/// The musicians of one band, credited in another order on each song.
const ORDERS: [&str; 6] = [
    "Dan Garnet, Steve Barrow",
    "Steve Barrow, Dan Garnet",
    "Jay Burnside, Dan Garnet, Steve Barrow",
    "Steve Barrow, Jay Burnside",
    "Barry Desmond, Jay Burnside",
    "Dan Garnet, Barry Desmond, Jay Burnside",
];

fn track(id: i64, artist: &str, album_artist: &str, album: &str, genre: &str) -> Track {
    Track {
        id,
        title: format!("song {id}"),
        artist: artist.into(),
        album_artist: album_artist.into(),
        album: album.into(),
        genres: if genre.is_empty() { Vec::new() } else { vec![genre.into()] },
        ..Track::default()
    }
}

/// Eight albums of Jeff Bright with four songs each (ids from 1000, an album every ten), and thirty others with
/// two albums of two songs each (ids from 2000).
fn library() -> Vec<Track> {
    let mut lib = Vec::new();
    for album in 0..8i64 {
        for n in 0..4i64 {
            let credit = ORDERS[((album * 4 + n) % 6) as usize];
            lib.push(track(1000 + album * 10 + n, credit, "Jeff Bright", &format!("Bright {album}"), "Blues Rock"));
        }
    }
    for artist in 0..30i64 {
        for n in 0..4i64 {
            let name = format!("Other {artist}");
            lib.push(track(2000 + artist * 10 + n, &name, &name, &format!("Other {artist} album {}", n / 2), "Blues Rock"));
        }
    }
    lib
}

/// The songs of the one artist a test is about (ids 1000 to 1999).
fn bright(m: &Mix) -> Vec<i64> {
    m.picks.iter().map(|p| p.id).filter(|id| (1000..2000).contains(id)).collect()
}

fn ids(m: &Mix) -> Vec<i64> {
    m.picks.iter().map(|p| p.id).collect()
}

fn swarm(draw: Option<u64>) -> Options {
    Options { len: 24, draw, widen: true, ..Options::default() }
}

#[test]
fn an_album_artist_has_two_songs_and_one_of_an_album_whoever_the_songs_name() {
    let ready = Library::new(&library());
    // From a song of somebody else, and from one of the artist itself, whose song counts too.
    for seed in [2000, 1000] {
        for draw in std::iter::once(None).chain((0..30).map(Some)) {
            let m = ready.mix(seed, &Context::default(), &swarm(draw)).unwrap();
            assert_eq!(m.picks.len(), 24, "seed {seed}, draw {draw:?}");
            let got = bright(&m);
            assert!(got.len() <= 2, "seed {seed}, draw {draw:?}: {got:?}");
            assert!(got.len() < 2 || got[0] / 10 != got[1] / 10, "two of one album, seed {seed}, draw {draw:?}: {got:?}");
        }
    }
}

#[test]
fn on_a_sampler_the_artist_of_the_song_counts() {
    let mut lib = vec![track(1, "Seed", "Seed", "Seed album", "Blues Rock")];
    let many = ["Various Artists", "VA", "V.A.", "Soundtrack", "Various Performers", "[Various Artists]"];
    for n in 0..12i64 {
        lib.push(track(10 + n, &format!("Band {n}"), many[n as usize % many.len()], &format!("Sampler {n}"), "Blues Rock"));
    }
    // Songs of one artist on samplers and on albums of its own: two in all.
    for n in 0..3i64 {
        lib.push(track(1000 + n * 10, "Jeff Bright", "Various Artists", &format!("Hits {n}"), "Blues Rock"));
        lib.push(track(1100 + n * 10, ORDERS[n as usize], "Jeff Bright", &format!("Bright {n}"), "Blues Rock"));
    }
    let m = Library::new(&lib).mix(1, &Context::default(), &Options { loosen: false, ..Options::default() }).unwrap();
    assert_eq!(m.picks.iter().filter(|p| (10..22).contains(&p.id)).count(), 12, "all bands of the samplers: {:?}", ids(&m));
    assert_eq!(bright(&m).len(), 2, "{:?}", ids(&m));
}

#[test]
fn a_guest_on_one_song_makes_no_other_album_where_the_album_names_nobody() {
    let lib = [
        track(1, "Seed", "", "Seed album", "Blues Rock"),
        track(2, "Band", "", "Record", "Blues Rock"),
        track(3, "Band feat. Guest", "", "Record", "Blues Rock"),
    ];
    let m = Library::new(&lib).mix(1, &Context::default(), &Options { loosen: false, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 2, "{:?}", ids(&m));
}

#[test]
fn a_stray_comma_makes_no_other_artist() {
    let mut lib = vec![track(1, "Seed", "Seed", "Seed album", "Blues Rock")];
    for (n, name) in (0i64..).zip(["Eric Clayton", "Eric Clayton ,", "Eric Clayton,", " Eric Clayton , "]) {
        lib.push(track(10 + n, name, "", &format!("Own {n}"), "Blues Rock"));
        lib.push(track(20 + n, ORDERS[n as usize], name, &format!("Band {n}"), "Blues Rock"));
    }
    let m = Library::new(&lib).mix(1, &Context::default(), &Options { loosen: false, ..Options::default() }).unwrap();
    assert_eq!(m.picks.len(), 3, "the seed and two of one artist: {:?}", ids(&m));
    assert_eq!(main_artist("Eric Clayton ,"), "Eric Clayton");
}

/// A music server joins the artists of a duet with a dot, and may give the album the same credit.
#[test]
fn duets_with_a_dozen_partners_count_for_their_main_artist() {
    for joint in [" • ", "•", "; ", " feat. "] {
        let mut lib = vec![track(1, "Seed", "Seed", "Seed album", "Blues Rock")];
        for n in 0..12i64 {
            let credit = format!("John Lee Harker{joint}PARTNER {n}");
            let album_artist = if n % 2 == 0 { credit.as_str() } else { "" };
            lib.push(track(1000 + n * 10, &credit, album_artist, &format!("Duets {n}"), "Blues Rock"));
        }
        for n in 0..30i64 {
            let name = format!("Other {n}");
            lib.push(track(2000 + n, &name, &name, &name, "Blues Rock"));
        }
        let ready = Library::new(&lib);
        for seed in [1, 1000] {
            for draw in std::iter::once(None).chain((0..20).map(Some)) {
                let m = ready.mix(seed, &Context::default(), &swarm(draw)).unwrap();
                assert_eq!(m.picks.len(), 24, "{joint:?}, seed {seed}, draw {draw:?}");
                assert!(bright(&m).len() <= 2, "{joint:?}, seed {seed}, draw {draw:?}: {:?}", ids(&m));
            }
        }
    }
    assert_eq!(main_artist("John Lee Harker • VAN MORTON"), "John Lee Harker");
}

#[test]
fn no_limit_is_lifted_while_other_artists_of_the_genre_or_the_decade_are_left() {
    let year = |mut t: Track, year: i32| {
        t.year = Some(year);
        t
    };
    let mut lib = vec![year(track(1, "Seed", "Seed", "Seed album", "Skiffle Beat"), 1974)];
    for n in 0..5i64 {
        lib.push(year(track(10 + n, "Guest", "Guest", &format!("Guest {n}"), "Skiffle Beat"), 1995));
    }
    for n in 0..30i64 {
        let name = format!("Seventies {n}");
        lib.push(year(track(100 + n, &name, &name, &name, "Polka"), 1970 + (n % 9) as i32));
    }
    let ready = Library::new(&lib);
    let guests = |m: &Mix| m.picks.iter().filter(|p| (10..15).contains(&p.id)).count();
    for draw in [None, Some(1), Some(2), Some(3)] {
        let m = ready.mix(1, &Context::default(), &Options { len: 12, ..swarm(draw) }).unwrap();
        assert_eq!((m.picks.len(), guests(&m), m.widened), (12, 2, Some(Widened::Decade)), "draw {draw:?}: {:?}", ids(&m));
        // More than the decade has: now a third one comes, before the rest of the library.
        let m = ready.mix(1, &Context::default(), &Options { len: 34, ..swarm(draw) }).unwrap();
        assert_eq!((m.picks.len(), guests(&m), m.widened), (34, 3, Some(Widened::Decade)), "draw {draw:?}: {:?}", ids(&m));
    }
}

#[test]
fn a_seed_without_genre_and_year_takes_what_its_album_artist_plays() {
    let mut lib = library();
    // An image of a disc: no genre, no year, and a credit that no other song has.
    lib.push(track(1500, "Max Midland, Jeff Bright", "Jeff Bright", "Bright on disc", ""));
    for n in 0..60i64 {
        let name = format!("Machine {n}");
        lib.push(track(5000 + n, &name, &name, &name, "Techno"));
    }
    let ready = Library::new(&lib);
    for draw in [None, Some(1), Some(2), Some(3)] {
        let m = ready.mix(1500, &Context::default(), &swarm(draw)).unwrap();
        assert_eq!((m.picks.len(), m.widened), (24, None), "draw {draw:?}: {:?}", ids(&m));
        assert!(m.picks.iter().all(|p| p.id < 5000), "draw {draw:?}: {:?}", ids(&m));
        assert!(bright(&m).len() <= 2, "draw {draw:?}: {:?}", ids(&m));
        assert!(m.picks[1..].iter().filter(|p| p.id >= 2000).all(|p| p.why == [Why::SameGenre("Blues Rock".into())]), "{:?}", m.picks);
    }
}
