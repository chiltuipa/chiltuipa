//! Five starting songs that once gave a list that did not fit, with 20 draws for each (chiltuipa #464, #476). The songs
//! are made up and copy the tags of the real ones: a band with a namesake, a record without a genre, duets, musicians
//! named as the artist, a composer on a song of another style.
use chilpa_chiltuipa_mix::{Alike, Context, Library, Mix, Options, Playlist, Track, Why, Widened};
use std::collections::HashMap;

/// A style has the ids from its number on.
const ROCK: i64 = 10_000;
const RAP: i64 = 20_000;
const JAZZ: i64 = 30_000;
const BLUES: i64 = 40_000;
const REGGAE: i64 = 50_000;
const DANCE: i64 = 60_000;

/// The starting songs and what comes with them.
const BUSHFIRE: i64 = 1;
const TRE: i64 = 100;
const HARKER: i64 = 200;
const RHYMER: i64 = RAP + 40;
const COLBY: i64 = 300;

fn track(id: i64, artist: &str, album: &str, genres: &[&str], year: i32) -> Track {
    Track {
        id,
        title: format!("song {id}"),
        artist: artist.into(),
        album_artist: artist.into(),
        album: album.into(),
        genres: genres.iter().map(|g| g.to_string()).collect(),
        year: Some(year),
        ..Track::default()
    }
}

/// About 1,600 songs. `tre_genre` is on the other records of the rapper whose starting song has none.
fn library(tre_genre: &[&str]) -> Vec<Track> {
    let mut lib = Vec::new();
    let styles: [(i64, &str, &[&str]); 6] =
        [(ROCK, "Rock", &["Rock"]), (RAP, "Rap", &["Rap"]), (JAZZ, "Jazz", &["Jazz"]), (BLUES, "Blues", &["Blues"]), (REGGAE, "Reggae", &["Reggae"]), (DANCE, "Dance", &["Dance", "Pop"])];
    for (from, style, genres) in styles {
        for artist in 0..60i64 {
            let name = format!("{style} Act {artist}");
            for n in 0..4i64 {
                // One rapper in ten has a record tagged as rock too, and one jazz player has made a reggae record.
                let also: &[&str] = if from == RAP && artist % 10 == 0 && n == 3 { &["Rap", "Rock"] } else if (from, artist, n) == (JAZZ, 7, 3) { &["Reggae"] } else { genres };
                lib.push(track(from + artist * 10 + n, &name, &format!("{name} record {}", n / 2), also, 1988 + ((artist + n) % 14) as i32));
            }
        }
    }
    // A rock band, and a rap group of the same name with many more songs.
    for n in 0..6i64 {
        lib.push(track(BUSHFIRE + n, "Bushfire", &format!("Sixteen Rocks {}", n / 2), &["Rock", "Pop"], 1994));
    }
    for n in 0..42i64 {
        lib.push(track(20 + n, "Bushfire", &format!("Riga Nights {}", n / 14), &["Rap"], 2005));
    }
    // A rapper: the starting song is on a record without a genre.
    for n in 0..3i64 {
        lib.push(track(TRE + n, "D. Tre", "The Tonic", &[], 1992));
    }
    for n in 0..4i64 {
        lib.push(track(TRE + 10 + n, "D. Tre", &format!("Years {n}"), tre_genre, 1999));
    }
    // A blues singer with a duet on each record, each with another partner, and records where the songs name the musicians.
    for n in 0..14i64 {
        let duet = Track { album_artist: if n % 2 == 0 { format!("John Lee Harker • PARTNER {n}") } else { String::new() }, ..track(HARKER + n, &format!("John Lee Harker • PARTNER {n}"), &format!("Friends {n}"), &["Blues"], 1989) };
        lib.push(duet);
    }
    for n in 0..8i64 {
        let who = ["Dan Garnet, Steve Barrow", "Steve Barrow, Dan Garnet"][(n % 2) as usize];
        lib.push(Track { album_artist: "Jeff Bright".into(), ..track(HARKER + 20 + n, who, &format!("Bright {n}"), &["Blues"], 1989) });
    }
    // A jazz player who is named as the composer of a reggae song.
    for n in 0..4i64 {
        lib.push(Track { composers: vec!["John Colby".into()], ..track(COLBY + n, "John Colby", &format!("Supreme {n}"), &["Jazz"], 1965) });
    }
    lib.push(Track { composers: vec!["John Colby".into()], ..track(COLBY + 50, "Rob Marlow", "Leaving", &["Reggae"], 1977) });
    lib
}

/// Lists of 25 from one song, as the page asks for them.
fn draws(lib: &[Track], seed: i64, context: &Context) -> Vec<Mix> {
    let ready = Library::new(lib);
    (1..=20).map(|roll| ready.mix(seed, context, &Options { draw: Some(roll), widen: true, ..Options::default() }).unwrap()).collect()
}

/// The songs of a list with what is wrong for this start.
fn wrong(lib: &[Track], m: &Mix, bad: impl Fn(&Track) -> bool) -> Vec<String> {
    let by_id: HashMap<i64, &Track> = lib.iter().map(|t| (t.id, t)).collect();
    m.picks[1..].iter().filter(|p| bad(by_id[&p.id])).map(|p| format!("{} by {} ({})", p.id, by_id[&p.id].artist, p.reason)).collect()
}

fn has(t: &Track, genre: &str) -> bool {
    t.genres.iter().any(|g| g == genre)
}

/// Tagged as rap, or by the rapper of whom one record has no genre.
fn is_rap(t: &Track) -> bool {
    has(t, "Rap") || t.artist == "D. Tre"
}

#[test]
fn a_rock_song_of_a_band_with_a_rap_namesake_gives_no_rap() {
    let lib = library(&["Rap"]);
    for (roll, m) in draws(&lib, BUSHFIRE, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| t.genres == ["Rap"]), Vec::<String>::new(), "draw {roll}");
        // What the namesakes have in common is a name: no song of the group is "Same artist".
        assert!(!m.picks.iter().any(|p| (20..62).contains(&p.id)), "draw {roll}");
    }
    // The other way round as well: from the rap group no rock.
    for (roll, m) in draws(&lib, 20, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| !is_rap(t)), Vec::<String>::new(), "draw {roll}");
    }
}

#[test]
fn a_namesake_brings_nobody_in_by_a_playlist_or_a_sampler() {
    let mut lib = library(&["Rap"]);
    // The rap group is on a small sampler and on a playlist with other rappers, the rock band is not.
    for (id, artist) in [(900, "Bushfire"), (901, "Rap Act 1"), (902, "Rap Act 2")] {
        lib.push(Track { album_artist: "Various Artists".into(), ..track(id, artist, "Rap Hits", &["Rap"], 2005) });
    }
    let context = Context { playlists: vec![Playlist { name: "Rap".into(), songs: vec![21, RAP + 30, RAP + 50] }], ..Context::default() };
    for (roll, m) in draws(&lib, BUSHFIRE, &context).iter().enumerate() {
        assert_eq!(wrong(&lib, m, |t| t.genres == ["Rap"]), Vec::<String>::new(), "draw {roll}");
    }
}

#[test]
fn a_rap_song_without_a_genre_ends_short_and_says_why() {
    // Nothing is known: no genre on any record of the artist, no playlist, nobody alike.
    let lib = library(&[]);
    for (roll, m) in draws(&lib, TRE, &Context::default()).iter().enumerate() {
        assert_eq!(wrong(&lib, m, |t| t.artist != "D. Tre"), Vec::<String>::new(), "draw {roll}");
        assert_eq!(m.picks.len(), 7, "the seven songs of the artist, draw {roll}");
        assert!(m.shortage.untagged && m.shortage.unfit > 1_000, "draw {roll}: {:?}", m.shortage);
        assert!(!m.picks.iter().any(|p| p.why.iter().any(|w| matches!(w, Why::SameDecade(_)))), "draw {roll}");
    }
}

#[test]
fn a_rap_song_without_a_genre_uses_what_else_is_known() {
    // The other records of the artist are tagged.
    let lib = library(&["Rap"]);
    for (roll, m) in draws(&lib, TRE, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| !is_rap(t)), Vec::<String>::new(), "draw {roll}");
    }
    // They are not, but a long playlist, one evening and a similar artist are there. Each says little; it is more than nothing.
    let lib = library(&[]);
    let rap = |from: i64, n: i64| (0..n).map(move |a| RAP + (from + a) * 10);
    let playlist = Context { playlists: vec![Playlist { name: "Evening".into(), songs: rap(0, 60).chain([TRE + 1]).collect() }], ..Context::default() };
    let together = Context { played_together: rap(0, 30).map(|id| (id, 1)).collect(), ..Context::default() };
    let alike = Context { alike: vec![Alike { artist: "D. Tre".into(), names: vec!["Rap Act 3".into(), "Rap Act 4".into()], source: "x".into() }], ..Context::default() };
    for (name, context, widened) in [("playlist", playlist, None), ("together", together, Some(Widened::Together)), ("alike", alike, None)] {
        for (roll, m) in draws(&lib, TRE, &context).iter().enumerate() {
            assert_eq!((m.picks.len(), m.widened), (25, widened), "{name}, draw {roll}");
            assert_eq!(wrong(&lib, m, |t| !is_rap(t)), Vec::<String>::new(), "{name}, draw {roll}");
        }
    }
}

#[test]
fn a_rap_song_without_a_genre_goes_on_with_those_who_sing_on_it() {
    // No record of the artist has a genre and nobody is known to be alike. Three rappers and a singer of dance music are guests.
    let mut lib = library(&[]);
    for (n, guest) in (0i64..).zip(["Rap Act 3", "Rap Act 4", "Rap Act 5", "Dance Act 1"]) {
        lib.push(Track { artist: format!("D. Tre feat. {guest}"), ..track(TRE + 50 + n, "D. Tre", "The Tonic", &[], 1992) });
    }
    for (roll, m) in draws(&lib, TRE, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| !is_rap(t) && !t.artist.starts_with("D. Tre")), Vec::<String>::new(), "draw {roll}");
    }
    // Guests of three styles tell nothing: the list stays with the artist.
    let mut lib = library(&[]);
    for (n, guest) in (0i64..).zip(["Rap Act 3", "Blues Act 4", "Dance Act 1"]) {
        lib.push(Track { artist: format!("D. Tre feat. {guest}"), ..track(TRE + 50 + n, "D. Tre", "The Tonic", &[], 1992) });
    }
    for (roll, m) in draws(&lib, TRE, &Context::default()).iter().enumerate() {
        assert_eq!(wrong(&lib, m, |t| !t.artist.starts_with("D. Tre")), Vec::<String>::new(), "draw {roll}");
    }
}

#[test]
fn a_blues_song_of_many_duets_gives_two_of_its_singer() {
    let lib = library(&["Rap"]);
    for (roll, m) in draws(&lib, HARKER, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        let by = |ids: std::ops::Range<i64>| m.picks.iter().filter(|p| ids.contains(&p.id)).count();
        assert!(by(HARKER..HARKER + 14) <= 2, "draw {roll}: {:?}", m.picks);
        assert!(by(HARKER + 20..HARKER + 28) <= 2, "draw {roll}: {:?}", m.picks);
        assert_eq!(wrong(&lib, m, |t| !has(t, "Blues")), Vec::<String>::new(), "draw {roll}");
    }
}

#[test]
fn a_rap_song_with_a_genre_stays_rap() {
    let lib = library(&["Rap"]);
    for (roll, m) in draws(&lib, RHYMER, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| !is_rap(t)), Vec::<String>::new(), "draw {roll}");
    }
}

#[test]
fn a_jazz_song_stays_jazz_whoever_wrote_a_reggae_song() {
    let lib = library(&["Rap"]);
    for (roll, m) in draws(&lib, COLBY, &Context::default()).iter().enumerate() {
        assert_eq!(m.picks.len(), 25, "draw {roll}");
        assert_eq!(wrong(&lib, m, |t| !has(t, "Jazz")), Vec::<String>::new(), "draw {roll}");
    }
    // Also when the library has little jazz: the list ends, and the one player with a reggae record brings no reggae in.
    let few: Vec<Track> = lib.into_iter().filter(|t| !(JAZZ + 100..JAZZ + 1000).contains(&t.id)).collect();
    for (roll, m) in draws(&few, COLBY, &Context::default()).iter().enumerate() {
        assert!(m.picks.len() > 10, "draw {roll}");
        assert_eq!(wrong(&few, m, |t| !has(t, "Jazz")), Vec::<String>::new(), "draw {roll}");
        assert!(m.picks.len() == 25 || m.shortage.unfit > 0 && !m.shortage.untagged, "draw {roll}: {:?}", m.shortage);
    }
}

#[test]
fn an_artist_of_several_styles_stays_one_where_others_play_both() {
    // "Rock" and "Metal" on records of their own: as four others have both, it is one band, and its rock song finds metal.
    let mut lib = vec![track(1, "Seed Band", "Loud", &["Rock"], 1990), track(2, "Seed Band", "Louder", &["Metal"], 1992)];
    for n in 0..12i64 {
        let name = format!("Metal Act {n}");
        lib.push(track(100 + n * 10, &name, &format!("{name} one"), &["Metal"], 1990));
        lib.push(track(101 + n * 10, &name, &format!("{name} two"), &[if n < 4 { "Rock" } else { "Metal" }], 1992));
    }
    let list = |lib: &[Track]| Library::new(lib).mix(1, &Context::default(), &Options::default()).unwrap();
    let m = list(&lib);
    assert!(m.picks.iter().any(|p| p.id == 2 && p.why.contains(&Why::SameArtist)), "{:?}", m.picks);
    assert!(m.picks.iter().filter(|p| p.id >= 100).count() >= 10, "{:?}", m.picks);
    // Where nobody else has both, the tags cannot tell a band of two styles from two bands. That is the price.
    lib.iter_mut().filter(|t| t.id >= 100).for_each(|t| t.genres = vec!["Metal".into()]);
    assert_eq!(list(&lib).picks.len(), 1);
    // A kind of rock needs no witness.
    lib.iter_mut().filter(|t| t.id != 1).for_each(|t| t.genres = vec!["Hard Rock".into()]);
    assert!(list(&lib).picks.iter().any(|p| p.id == 2));
}
