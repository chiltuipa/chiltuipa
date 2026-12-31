//! The written rules, one by one.
use chilpa_chiltuipa_mix::{kind_of, mix, Alike, Context, Kind, Library, MixError, Options, Playlist, Track, Why};

fn t(id: i64, artist: &str, album: &str, title: &str, genre: &str) -> Track {
    Track {
        id,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        genres: vec![genre.into()],
        ..Track::default()
    }
}

fn ids(m: &chilpa_chiltuipa_mix::Mix) -> Vec<i64> {
    m.picks.iter().map(|p| p.id).collect()
}

#[test]
fn empty_library_and_missing_seed_are_an_error_not_a_panic() {
    assert_eq!(
        mix(1, &[], &Context::default(), &Options::default()),
        Err(MixError::SeedNotFound(1))
    );
    let lib = [t(1, "a", "x", "s", "g")];
    assert_eq!(
        mix(2, &lib, &Context::default(), &Options::default()),
        Err(MixError::SeedNotFound(2))
    );
}

#[test]
fn a_one_track_library_gives_the_seed_alone() {
    let lib = [t(1, "a", "x", "s", "g")];
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1]);
    let m = mix(
        1,
        &lib,
        &Context::default(),
        &Options {
            include_seed: false,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(m.picks.is_empty());
}

#[test]
fn caps_per_artist_and_album() {
    let lib: Vec<Track> = (0..10)
        .map(|i| {
            t(
                i,
                "same",
                &format!("alb{}", i / 5),
                &format!("s{i}"),
                "g"
            )
        })
        .collect();
    // seed 0: artist cap 2 counts the seed, album cap 1 counts the seed's album.
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            len: 10,
            loosen: false,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks.len(), 2);
    // Nothing else fits: one more song of each artist and album rather than a short list.
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            len: 10,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks.len(), 3);
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            len: 10,
            max_per_artist: 0,
            max_per_album: 0,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks.len(), 10);
}

#[test]
fn the_same_recording_twice_is_one() {
    let lib = [
        t(1, "Miles Davis", "A", "So What", "Jazz"),
        t(2, "miles davis", "A (Remastered)", "So What!", "Jazz"),
        t(3, "Other", "B", "Song", "Jazz"),
        t(4, "Other", "C", "song", "Jazz"),
    ];
    let m = mix(
        1,
        &lib,
        &Context::default(),
        &Options {
            max_per_album: 0,
            max_per_artist: 0,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks.len(), 2);
    assert!(!ids(&m).contains(&2));
}

#[test]
fn spoken_silent_and_recently_played_stay_out() {
    let mut lib: Vec<Track> = (0..5)
        .map(|i| {
            t(
                i,
                &format!("a{i}"),
                &format!("b{i}"),
                &format!("s{i}"),
                "g"
            )
        })
        .collect();
    lib[1].kind = Kind::Spoken;
    lib[2].kind = Kind::Silent;
    lib[3].hours_since_played = Some(2);
    lib[4].hours_since_played = Some(6);
    let m = mix(0, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![0, 4]);
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            min_hours_since_played: 0,
            ..Options::default()
        },
    )
    .unwrap();
    let mut got = ids(&m);
    got.sort_unstable();
    assert_eq!(got, vec![0, 3, 4]);
}

#[test]
fn likes_and_ratings_help_only_what_already_fits() {
    let mut lib = vec![
        t(0, "a", "x", "s0", "Jazz"),
        t(1, "b", "y", "s1", "Jazz"),
        t(2, "c", "z", "s2", "Rock"),
        t(3, "d", "w", "s3", "Jazz"),
    ];
    lib[2].liked = true;
    lib[2].rating = 5;
    lib[3].liked = true;
    let m = mix(0, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![0, 3, 1]);
    assert!(m.picks[1].reason.contains("you liked it"));
}

#[test]
fn skip_and_length() {
    let lib: Vec<Track> = (0..30)
        .map(|i| {
            t(
                i,
                &format!("a{i}"),
                &format!("b{i}"),
                &format!("s{i}"),
                "g"
            )
        })
        .collect();
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            len: 5,
            skip: vec![1, 2],
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks.len(), 5);
    assert!(!ids(&m).contains(&1) && !ids(&m).contains(&2));
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            len: 0,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(m.picks.is_empty());
}

#[test]
fn variation_gives_another_list_and_is_repeatable() {
    let lib: Vec<Track> = (0..40)
        .map(|i| {
            t(
                i,
                &format!("a{i}"),
                &format!("b{i}"),
                &format!("s{i}"),
                "g"
            )
        })
        .collect();
    let o = |v| Options {
        len: 10,
        variation: v,
        ..Options::default()
    };
    let a = mix(0, &lib, &Context::default(), &o(0)).unwrap();
    let b = mix(0, &lib, &Context::default(), &o(5)).unwrap();
    let c = mix(0, &lib, &Context::default(), &o(5)).unwrap();
    assert_eq!(b, c);
    assert_ne!(ids(&a), ids(&b));
}

#[test]
fn an_edition_is_not_another_song_and_the_is_not_another_artist() {
    let lib = [
        t(1, "The Band", "A", "Song", "Rock"),
        t(2, "Band", "B", "Song (2009 Remaster)", "Rock"),
        t(
            3,
            "The Band feat. Somebody",
            "C",
            "Song - Live at the Hall",
            "Rock"
        ),
        t(4, "The Band", "D", "Song - Another One", "Rock"),
    ];
    let m = mix(
        1,
        &lib,
        &Context::default(),
        &Options {
            max_per_album: 0,
            max_per_artist: 0,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(ids(&m), vec![1, 4]);
}

#[test]
fn various_artists_is_not_an_artist() {
    let mut lib = vec![
        t(1, "a", "x", "s1", "Jazz"),
        t(2, "b", "y", "s2", "Polka"),
    ];
    lib.iter_mut()
        .for_each(|t| t.album_artist = "Various Artists".into());
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1]);
}

#[test]
fn songs_for_christmas_stay_among_themselves() {
    let mut lib: Vec<Track> = (0..6)
        .map(|i| {
            t(
                i,
                &format!("a{i}"),
                &format!("b{i}"),
                &format!("s{i}"),
                "Pop"
            )
        })
        .collect();
    lib[1].genres.push("Christmas".into());
    lib[2].genres.push("Christmas Music".into());
    let m = mix(0, &lib, &Context::default(), &Options::default()).unwrap();
    assert!(!ids(&m).contains(&1) && !ids(&m).contains(&2));
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1, 2]);
}

#[test]
fn every_reason_is_true_and_short() {
    let mut lib = vec![
        t(0, "Seed", "x", "s0", "Punk"),
        t(1, "Comp", "Sampler", "s1", ""),
        t(2, "Seed", "Sampler", "s2", "Punk"),
        t(3, "Both", "q", "s3", "Punk"),
        t(4, "Both", "r", "s4", "Ska"),
        t(5, "Quiet", "u", "s5", ""),
        t(6, "Writer", "v", "s6", ""),
        // Two more who play both: one alone could be two artists of one name.
        t(7, "Both Too", "q", "s7", "Punk"),
        t(8, "Both Too", "r", "s8", "Ska"),
        t(9, "Both As Well", "q", "s9", "Punk"),
        t(10, "Both As Well", "r", "s10", "Ska"),
    ];
    lib[1].album_artist = "Various".into();
    lib[2].album_artist = "Various".into();
    lib[0].composers = vec!["C. Omposer".into()];
    lib[6].composers = vec!["c omposer".into()];
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            max_per_album: 0,
            ..Options::default()
        },
    )
    .unwrap();
    let why = |id: i64| {
        m.picks
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.reason.as_str())
            .unwrap_or("not in the list")
    };
    assert_eq!(why(1), "Artists share an album (Sampler)");
    assert_eq!(why(2), "Same genre (Punk), same artist");
    assert_eq!(why(3), "Same genre (Punk)");
    assert_eq!(why(4), "Related genre (Ska)");
    assert_eq!(why(5), "not in the list", "nothing is known of it");
    assert_eq!(why(6), "Same composer (C. Omposer)");
}

#[test]
fn what_a_track_is() {
    let g = |s: &str| vec![s.to_string()];
    assert_eq!(kind_of("Chapter 1", &g("Audiobook"), 900_000), Kind::Spoken);
    assert_eq!(kind_of("[Silence]", &g("Rock"), 60_000), Kind::Silent);
    assert_eq!(kind_of("Skit", &g("Rap"), 12_000), Kind::Fragment);
    assert_eq!(
        kind_of("Silence Is Golden", &g("Pop"), 180_000),
        Kind::Music
    );
    assert_eq!(kind_of("No length", &[], 0), Kind::Music);
}

#[test]
fn one_person_under_many_spellings_is_one_artist() {
    let names = [
        "Joe Doe",
        "Joe Doe & The Doers",
        "JOE DOE AND THE DOERS",
        "Joe Doe Quintet",
        "Joe Doe, Ann Other",
        "Joe Doerr",
        "Ann & Bert",
    ];
    let lib: Vec<Track> = (0i64..)
        .zip(names)
        .map(|(i, n)| t(i, n, &format!("b{i}"), &format!("s{i}"), "Jazz"))
        .collect();
    let m = mix(
        0,
        &lib,
        &Context::default(),
        &Options {
            loosen: false,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(
        m.picks.len(),
        4,
        "the seed, one more of Joe Doe, and the two others"
    );
    assert!(ids(&m).contains(&5) && ids(&m).contains(&6));
}

#[test]
fn a_song_for_christmas_is_known_by_its_title_too() {
    let lib = [
        t(0, "a", "x", "s", "Punk"),
        t(1, "b", "y", "Merry Christmas Baby", "Punk"),
    ];
    assert_eq!(
        ids(&mix(0, &lib, &Context::default(), &Options::default()).unwrap()),
        vec![0]
    );
}

#[test]
fn a_variation_does_not_show_in_the_points() {
    let lib: Vec<Track> = (0..9)
        .map(|i| {
            t(
                i,
                &format!("a{i}"),
                &format!("b{i}"),
                &format!("s{i}"),
                "g"
            )
        })
        .collect();
    let points = |variation| {
        let m = mix(
            0,
            &lib,
            &Context::default(),
            &Options {
                variation,
                ..Options::default()
            },
        )
        .unwrap();
        m.picks
            .iter()
            .skip(1)
            .map(|p| p.score)
            .collect::<Vec<u32>>()
    };
    assert_eq!(points(0), points(7));
}

/// What is tagged reaches the listener's terminal in the end: no reason may steer it or turn text around.
#[test]
fn a_reason_carries_no_control_or_direction_character() {
    let evil = |s: &str| format!("{s}\u{1b}[31m\u{7}\u{202e}x\u{200b}\n\u{9b}y");
    let row = |id: i64| Track {
        id,
        title: format!("t{id}"),
        artist: format!("a{id}"),
        genres: vec![evil("Jazz")],
        composers: vec![evil("Comp")],
        label: evil("Label"),
        ..Track::default()
    };
    let mut same_album = [row(3), row(4), row(5)];
    same_album[0].artist = "a1".into();
    for t in &mut same_album {
        t.album = evil("Album");
        t.album_artist = "Various Artists".into();
        t.genres.clear();
        t.composers.clear();
    }
    let mut lib = vec![row(1), row(2)];
    lib.extend(same_album);
    let mut only_composer = row(6);
    only_composer.genres.clear();
    lib.push(only_composer);
    let mix = chilpa_chiltuipa_mix::mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    let seen: String = mix.picks.iter().map(|p| p.reason.clone() + &p.why.iter().map(Why::plain).collect::<String>()).collect();
    for part in ["Jazz [31m x y", "Comp [31m x y", "Album [31m x y"] {
        assert!(seen.contains(part), "{part:?} is not in {seen:?}");
    }
    let bad: Vec<char> = seen.chars().filter(|c| c.is_control() || matches!(c, '\u{200b}' | '\u{202e}')).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Whoever keeps a rule about songs or artists is asked for each one, the seed too.
#[test]
fn a_song_that_may_not_be_chosen_is_not() {
    struct Not(&'static str);
    impl chilpa_chiltuipa_mix::Allow for Not {
        fn may_be_chosen(&self, id: i64, artists: &[&str]) -> bool {
            id != 3 && !artists.contains(&self.0)
        }
    }
    let row = |id: i64, artist: &str| Track { id, title: format!("t{id}"), artist: artist.into(), genres: vec!["Jazz".into()], ..Track::default() };
    let lib = Library::new(&[row(1, "One"), row(2, "Two feat. Bad"), row(3, "Three"), row(4, "Four"), row(5, "Bad")]);
    let ids = |seed: i64| -> Vec<i64> {
        let mix = lib.mix_allowed(seed, &Context::default(), &Options::default(), &Not("Bad")).unwrap();
        mix.picks.iter().map(|p| p.id).collect()
    };
    assert_eq!(ids(1), [1, 4]);
    let mut from_bad = ids(5);
    from_bad.sort_unstable();
    assert_eq!(from_bad, [1, 4], "a refused seed says what fits and is not in the list");
    // One song asked for by itself gets the same answer.
    let let_in: Vec<i64> = (1..=6).filter(|&id| lib.lets_in(id, &Not("Bad"))).collect();
    assert_eq!(let_in, [1, 4], "a guest counts, and a song that is not there is not let in");
}

#[test]
fn a_song_is_credited_to_its_guests_and_to_the_album_artist_only_when_it_names_nobody() {
    use chilpa_chiltuipa_mix::credited;
    assert_eq!(credited("One feat. Two", "Three"), ["One", "Two"]);
    assert_eq!(credited("One; Two", ""), ["One", "Two"]);
    assert_eq!(credited("", "Three"), ["Three"]);
    assert_eq!(credited("Various Artists", "Three"), ["Three"]);
    assert!(credited("", "Various Artists").is_empty());
}

/// 4,000 songs, a third of them "Rock Music"; ten artists of four songs carry "Garage Rock".
fn broad() -> Vec<Track> {
    let mut lib = Vec::new();
    for i in 0..4000i64 {
        let genre = match i {
            0..40 => "Garage Rock",
            _ if i % 3 == 0 => "Rock Music",
            _ if i % 3 == 1 => "Rock",
            _ => "Jazz",
        };
        lib.push(t(100 + i, &format!("band {}", i / 4), &format!("record {}", i / 2), &format!("s{i}"), genre));
    }
    lib
}

#[test]
fn a_genre_that_half_the_library_has_brings_nobody_in() {
    let mut lib = broad();
    lib.push(t(1, "Seed", "x", "one", "Rock Music"));
    lib.push(t(2, "Seed", "y", "two", "Rock Music"));
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1, 2], "a short list, not a filled one");
    // One exact tag among the songs of the artist is enough to find the others.
    lib[4001].genres = vec!["Garage Rock".into()];
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert!(m.picks.len() > 20 && ids(&m).iter().all(|&id| id < 140), "{:?}", ids(&m));
}

#[test]
fn unknown_and_various_artists_and_what_is_no_song_stay_out() {
    let mut lib = vec![t(1, "Seed", "x", "one", "Ska")];
    let nobody = ["", "[Unknown Artist]", "<unknown>", "Various Artists", "VA", "various"];
    lib.extend((2i64..).zip(nobody).map(|(i, n)| t(i, n, &format!("b{i}"), &format!("s{i}"), "Ska")));
    lib.push(t(50, "Known", "z", "good", "Ska"));
    let m = mix(1, &lib, &Context::default(), &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1, 50]);
    for title in ["Intro", "Applause", "Band Introductions", "[Outro]"] {
        assert_ne!(kind_of(title, &[], 90_000), Kind::Music, "{title}");
    }
    assert_ne!(kind_of("Speech in the hall", &[], 53_000), Kind::Music);
    assert_eq!(kind_of("Speech", &[], 200_000), Kind::Music, "a song may be called so");
}

fn says(artist: &str, names: &[&str]) -> Alike {
    Alike { artist: artist.into(), names: names.iter().map(|n| n.to_string()).collect(), source: "Last.fm".into() }
}

#[test]
fn similar_artists_come_first_and_theirs_after_them() {
    let mut lib = broad();
    lib.push(t(1, "The White Lines", "x", "one", "Rock Music"));
    lib.push(t(2, "Motorhouse, The", "y", "two", "Rock"));
    lib.push(t(3, "BJÖRN", "z", "three", ""));
    lib.push(t(4, "Far & Away", "w", "four", "Jazz"));
    let ctx = Context {
        alike: vec![says("White Lines", &["Nobody Here", "The Motorhouse", "Bjorn"]), says("Björn", &["Far and Away", "The White Lines"])],
        ..Context::default()
    };
    let m = mix(1, &lib, &ctx, &Options::default()).unwrap();
    assert_eq!(ids(&m), vec![1, 3, 2, 4]);
    assert_eq!(m.picks[1].reason, "Similar to The White Lines (Last.fm)");
    assert_eq!(m.picks[3].reason, "Similar to BJÖRN, who is similar to The White Lines (Last.fm)");
}

/// Blues of 1960, heirs of 2005 and the early records of a band, but not its late ones: no year pushes
/// anybody out, and what the similar artists play picks the songs.
#[test]
fn roots_and_heirs_come_in_and_early_records_before_late_ones() {
    let mut lib = broad();
    lib.push(t(1, "Seed", "x", "one", "Rock Music"));
    lib.push(t(2, "Heirs", "2005", "a", "Blues Rock"));
    lib.push(t(3, "Old Wolf", "1960", "b", "Blues Rock"));
    for (at, (album, genre)) in (10i64..).zip([("I", "Blues Rock"), ("II", "Blues Rock"), ("Late", "Hard Rock"), ("Last", "Rock"), ("End", "Hard Rock")]) {
        lib.push(t(at, "Big Band", album, &format!("c{at}"), genre));
    }
    let ctx = Context { alike: vec![says("Seed", &["Heirs", "Big Band", "Old Wolf"])], ..Context::default() };
    let m = mix(1, &lib, &ctx, &Options { loosen: false, ..Options::default() }).unwrap();
    let mut first = ids(&m);
    first.truncate(5);
    first.sort_unstable();
    assert_eq!(first, vec![1, 2, 3, 10, 11]);
}

#[test]
fn what_the_listener_puts_together_belongs_together() {
    let mut lib = broad();
    lib.push(t(1, "Seed", "x", "one", "Rock Music"));
    lib.push(t(2, "Other", "y", "two", "Jazz"));
    lib.push(t(3, "Loved", "q", "three", "Garage Rock"));
    lib.push(t(4, "Seed", "r", "four", "Garage Rock"));
    lib[4002].plays = 40;
    let ctx = Context { playlists: vec![Playlist { name: "Evening".into(), songs: vec![4, 2] }], ..Context::default() };
    let m = mix(1, &lib, &ctx, &Options::default()).unwrap();
    assert_eq!(m.picks.iter().find(|p| p.id == 2).unwrap().reason, "Both artists are on your playlist Evening");
    let at = |id: i64| ids(&m).iter().position(|&x| x == id).unwrap();
    assert!((100..140).all(|id| !ids(&m).contains(&id) || at(3) < at(id)), "the one that is played most comes first");
}

#[test]
fn spellings_that_differ_by_an_apostrophe_or_a_dot_are_one_artist_for_the_limit() {
    let mut lib = vec![t(1, "Seed Band", "s", "seed", "Garage Rock")];
    let spellings = ["Jane's Addiction", "Jane\u{2019}s Addiction", "Jane\u{2019}s Addiction.", "JANES ADDICTION"];
    for (n, name) in spellings.iter().cycle().take(12).enumerate() {
        lib.push(t(10 + n as i64, name, &format!("a{n}"), &format!("song {n}"), "Garage Rock"));
    }
    lib.push(t(100, "Other Band", "o", "other", "Garage Rock"));
    let m = mix(1, &lib, &Context::default(), &Options { max_per_artist: 3, loosen: false, ..Options::default() }).unwrap();
    let janes = m.picks.iter().filter(|p| (10..22).contains(&p.id)).count();
    assert_eq!(janes, 3, "{:?}", ids(&m));
}
