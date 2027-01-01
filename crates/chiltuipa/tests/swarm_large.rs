//! A library of more than 3,000 songs is not read whole for a Song Swarm (#466). A song whose tags do not say what it is
//! must still bring in what its similar artists or its guests play: one without a genre, one tagged "Other", one tagged
//! only "Rock" where much of the library is rock, one tagged "Unknown" with guests.
//! Its own program, because the first test of a program decides what the library holds.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, keep_similar, library_file, settle, tiny_wav, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

/// The songs a list starts from, by the artist; the first word of a title says whose song it is.
const SEEDS: [(&str, &str); 4] = [("Bare Hollow", ""), ("Odd Hollow", "Other"), ("Broad Hollow", "Rock"), ("Lost Hollow", "Unknown")];

/// 1,600 songs of rock and 1,600 of techno; 120 of blues and 120 of rap, by thirty artists each; three songs of each seed's
/// artist. Three rappers sing with "Lost Hollow".
fn music(root: &Path) {
    let song = |artist: &str, by: &str, album: &str, title: &str, genre: &str| {
        let folder = root.join(by).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        let mut tags = vec![("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TYER", "1992")];
        if !genre.is_empty() {
            tags.push(("TCON", genre));
        }
        tiny_wav(&folder.join(format!("{title}.wav")), &tags);
    };
    for (style, artists, songs) in [("Rock", 160, 10), ("Techno", 160, 10), ("Blues", 30, 4), ("Rap", 30, 4)] {
        for n in 1..=artists {
            let name = format!("{style} Act {n:03}");
            for part in 1..=songs {
                song(&name, &name, &format!("{style} Record {n:03} {}", part % 2), &format!("{style} {n:03} {part:02}"), style);
            }
        }
    }
    for (artist, genre) in SEEDS {
        let word = artist.split(' ').next().unwrap();
        for n in 1..=3 {
            let credit = if word == "Lost" { format!("{artist} feat. Rap Act {n:03}") } else { artist.to_string() };
            song(&credit, artist, &format!("{word} Record"), &format!("{word} Seedling {n:02}"), genre);
        }
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

fn titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn a_song_of_no_telling_genre_brings_in_what_similar_artists_or_guests_play() {
    let root = turn_with(music);
    // The files last a moment, and what is so short is in no list.
    let db = library_file(&root.join("data")).expect("the library file");
    let done = std::process::Command::new("sqlite3").arg(&db).arg("UPDATE tracks SET duration_ms = 200000;").status().expect("the sqlite3 program is needed for this test");
    assert!(done.success());
    for (artist, _) in &SEEDS[..3] {
        keep_similar(&root, artist, &["Nobody Here", "Blues Act 001", "Blues Act 002", "Blues Act 003"]);
    }
    let mut app = app(true, false);
    let all = app.api.reader().unwrap().snapshot(&chilpa_api::Filter::default(), chilpa_api::TrackOrder::Title).ids.len();
    assert!(all > 3_400, "only {all} songs: a library so small is read whole");
    for (artist, _) in SEEDS {
        let word = artist.split(' ').next().unwrap();
        let style = if word == "Lost" { "Rap" } else { "Blues" };
        press(&mut app, &format!(":search {word} Seedling 01\n"));
        settle(&mut app, 100, 24);
        press(&mut app, ":swarm 25\n");
        let page = settle(&mut app, 100, 24);
        let list = titles(&mut app);
        assert_eq!((list.len(), list.first().map(String::as_str)), (25, Some(format!("{word} Seedling 01").as_str())), "{artist}: {list:?}\n{page}");
        assert!(list.iter().all(|t| t.starts_with(word) || t.starts_with(style)), "{artist}: {list:?}");
        // By others than the three that are named: their songs come only when the genre was looked for.
        let named = ["001", "002", "003"].map(|n| format!("{style} {n}"));
        let others = list.iter().filter(|t| t.starts_with(style) && !named.iter().any(|name| t.starts_with(name.as_str()))).count();
        assert!(others >= 10, "{artist}: {others} songs by others than {style} Act 001 to 003: {list:?}");
    }
}
