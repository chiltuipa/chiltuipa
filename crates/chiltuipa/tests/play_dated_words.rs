//! A decade or year among the words of `--play` / `:play` / `headless --play` is a date only when the music has one:
//! a year that stands in the name of an album or a song, and an artist's name next to a decade, still find their music.
#![cfg(target_os = "linux")]

mod common;

use chiltuipa::app::play_words::{understand, Outcome};
use common::{app, long_wav, turn_with};
use std::path::Path;

fn add_dated_names(root: &Path) {
    for (artist, album, title, genre, year) in [
        ("Mira Vale", "Tour 1989", "Glass Hour", "Pop", "2012"),
        ("Old Hand", "Porch Songs", "December 1963", "Folk", "1975"),
        ("Dana Ross", "Neon Lake", "Night Drive", "Dance", "1994"),
        ("Dana Ross", "Neon Lake", "Blue Hour", "Dance", "1995"),
        ("Dana Ross", "Later On", "Sunday Call", "Dance", "2008"),
    ] {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        long_wav(
            &folder.join(format!("{title}.wav")),
            &[("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TCON", genre), ("TYER", year), ("TRCK", "1")],
        );
    }
}

fn said(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Theme(theme) => format!("theme: {}", theme.line()),
        Outcome::Seed { name, by, .. } => format!("seed: {name} / {by}"),
        Outcome::Ask(options) => format!("ask: {}", options.iter().map(|o| o.label.clone()).collect::<Vec<_>>().join(", ")),
        Outcome::Nothing(why) => format!("nothing: {why}"),
    }
}

#[test]
fn a_year_in_the_name_of_an_album_or_a_song_still_finds_it_in_another_year() {
    let _root = turn_with(add_dated_names);
    let mut app = app(false, false);

    let album = understand(&mut app.api, "Mira Vale Tour 1989");
    assert!(matches!(&album, Outcome::Seed { name, .. } if name == "Tour 1989"), "{}", said(&album));
    let album = understand(&mut app.api, "Tour 1989");
    assert!(matches!(&album, Outcome::Seed { name, .. } if name == "Tour 1989"), "{}", said(&album));

    let song = understand(&mut app.api, "December 1963");
    assert!(matches!(&song, Outcome::Seed { name, .. } if name == "December 1963"), "{}", said(&song));
}

#[test]
fn a_decade_with_an_artists_name_plays_that_artists_songs_of_the_decade() {
    let _root = turn_with(add_dated_names);
    let mut app = app(false, false);

    let outcome = understand(&mut app.api, "90s Dana Ross");
    match &outcome {
        // Two songs of the nineties; the one of 2008 is left out.
        Outcome::Theme(theme) => assert!(theme.line().contains("(1990s): 2 song"), "{}", theme.line()),
        other => panic!("expected a theme of the nineties: {}", said(other)),
    }

    // A decade in which the artist has no song is no reason to play the artist's name as a theme: nothing of 2020s.
    let none = understand(&mut app.api, "20s Dana Ross");
    assert!(!matches!(&none, Outcome::Theme(theme) if theme.line().contains("2020s")), "{}", said(&none));
}
