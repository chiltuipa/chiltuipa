//! A list from a part of a large library: only songs that can fit are read, and a census says what the rest holds.
use chilpa_chiltuipa_mix::{same_name, spellings, Census, Context, Library, Mix, Options, Track};
use std::collections::HashMap;

fn track(id: i64, artist: &str, album: &str, genres: &[&str]) -> Track {
    Track {
        id,
        title: format!("song {id}"),
        artist: artist.into(),
        album_artist: artist.into(),
        album: album.into(),
        genres: genres.iter().map(|g| g.to_string()).collect(),
        ..Track::default()
    }
}

/// `artists` acts of a style with five songs each, ids from `from` on.
fn style(from: i64, name: &str, artists: i64, genres: &[&str]) -> Vec<Track> {
    (0..artists * 5).map(|n| track(from + n, &format!("{name} Act {}", n / 5), &format!("{name} record {}", n / 5 * 2 + n % 2), genres)).collect()
}

fn census(songs: usize, genres: &[(&str, usize)]) -> Census {
    Census { songs, genres: genres.iter().map(|(g, n)| (g.to_string(), *n)).collect(), ..Census::default() }
}

fn draws(ready: &Library, seed: i64, options: &Options) -> Vec<Mix> {
    (1..=20).map(|roll| ready.mix(seed, &Context::default(), &Options { draw: Some(roll), ..options.clone() }).unwrap()).collect()
}

fn genres(lib: &[Track], m: &Mix) -> Vec<Vec<String>> {
    let by_id: HashMap<i64, &Track> = lib.iter().map(|t| (t.id, t)).collect();
    m.picks[1..].iter().map(|p| by_id[&p.id].genres.clone()).collect()
}

#[test]
fn a_broad_genre_stays_broad_where_few_songs_of_it_were_read() {
    // Of 100,000 songs 40,000 are "Dance"; 60 of them were read, and 200 of the 900 that are blues.
    let mut lib = vec![track(1, "Seed", "Seed one", &["Blues", "Dance"])];
    lib.extend(style(1_000, "Blues", 40, &["Blues"]));
    lib.extend(style(5_000, "Dance", 12, &["Dance"]));
    let ready = Library::of_part(&lib, &census(100_000, &[("Blues", 900), ("Dance", 40_000)]));
    for m in draws(&ready, 1, &Options::default()) {
        assert_eq!(m.picks.len(), 25);
        assert!(genres(&lib, &m).iter().all(|g| *g == ["Blues"]), "{:?}", m.picks);
    }
}

#[test]
fn a_short_list_does_not_call_the_library_small() {
    let mut lib = vec![track(1, "Seed", "Seed one", &["Skiffle"])];
    lib.extend(style(1_000, "Skiffle", 3, &["Skiffle"]));
    let ready = Library::of_part(&lib, &census(100_000, &[("Skiffle", 16)]));
    for m in draws(&ready, 1, &Options { widen: true, ..Options::default() }) {
        assert!((7..=16).contains(&m.picks.len()));
        assert!(m.shortage.unfit > 90_000, "{:?}", m.shortage);
    }
}

#[test]
fn two_artists_of_one_name_stay_two_in_a_part() {
    // Two of thirty rappers have a rock song too. That these are the only rock songs read does not make rock a kind of rap.
    let mut lib: Vec<Track> = (0..4).map(|n| track(1 + n, "Twin", &format!("Loud {n}"), &["Hard Rock"])).collect();
    lib.extend((0..4).map(|n| track(10 + n, "Twin", &format!("Rhymes {n}"), &["Rap"])));
    lib.extend(style(1_000, "Rap", 30, &["Rap"]));
    lib.extend((0..2).map(|n| track(2_000 + n, &format!("Rap Act {n}"), "Loud guests", &["Hard Rock"])));
    let ready = Library::of_part(&lib, &census(100_000, &[("Rap", 154), ("Hard Rock", 9_000)]));
    for m in draws(&ready, 1, &Options { widen: true, ..Options::default() }) {
        assert!(genres(&lib, &m).iter().all(|g| *g == ["Hard Rock"]), "{:?}", m.picks);
    }
}

#[test]
fn a_census_of_what_is_there_changes_nothing() {
    let mut lib = style(1_000, "Blues", 30, &["Blues"]);
    lib.extend(style(5_000, "Rap", 30, &["Rap", "Dance"]));
    let all = census(lib.len(), &[("Blues", 150), ("Rap", 150), ("Dance", 150)]);
    let (whole, part) = (Library::new(&lib), Library::of_part(&lib, &all));
    assert_eq!(draws(&whole, 1_000, &Options::default()), draws(&part, 1_000, &Options::default()));
}

#[test]
fn a_name_is_looked_for_as_tags_write_it() {
    assert_eq!(spellings("The Clash"), ["The Clash", "Clash, The", "Clash"]);
    assert_eq!(spellings("clash, the"), ["clash, the", "The clash", "clash"]);
    assert_eq!(spellings("Iron & Wine"), ["Iron & Wine", "Iron and Wine", "The Iron & Wine"]);
    assert_eq!(spellings("Mot\u{f6}rhead"), ["Mot\u{f6}rhead", "The Mot\u{f6}rhead"]);
    assert!(spellings("  ").is_empty() && spellings("\u{e9}\u{e9}\u{e9}").len() == 2);
    assert!(same_name("Clash, The", "the clash") && !same_name("Clash", "Crash") && !same_name("", ""));
}

#[test]
fn a_census_says_which_genres_tell_something() {
    let census = census(100_000, &[("Rock", 30_000), ("Techno", 15_000), ("Techno Music", 10_000), ("Blues", 900), ("Other", 50)]);
    for (genre, tells) in [("Blues", true), ("never counted", true), ("Rock", false), ("Techno", false), ("Other", false), ("Unknown", false), ("", false)] {
        assert_eq!(census.tells(genre), tells, "{genre:?}");
    }
}
