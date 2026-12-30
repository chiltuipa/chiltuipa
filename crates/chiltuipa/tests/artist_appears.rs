//! An artist's page lists their own records and then the records they appear on, each once, as many as the
//! search counts (#308).

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item};
use chiltuipa::reader::{Reader, Wanted};
use common::{app, playable_wav, settle, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

fn music(root: &Path) {
    let put = |folder: &str, n: u32, title: &str, artist: &str, by: &str, album: &str, year: &str| {
        let place = root.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        playable_wav(&place.join(format!("{n} {title}.wav")), &[("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TYER", year), ("TRCK", &n.to_string())]);
    };
    // Guest Only: on two compilations, no record of their own.
    put("mixa", 1, "Mix A1", "Guest Only", "Various Artists", "Mix A", "2001");
    put("mixa", 2, "Mix A2", "Someone Else", "Various Artists", "Mix A", "2001");
    put("mixb", 1, "Mix B1", "Guest Only", "Various Artists", "Mix B", "2005");
    put("mixb", 2, "Mix B2", "Both Band", "Various Artists", "Mix B", "2005");
    // Both Band: one record of their own, and the compilation above; two songs on Mix B must not repeat it.
    put("own", 1, "Own 1", "Both Band", "Both Band", "Own LP", "1999");
    put("mixb", 3, "Mix B3", "Both Band", "Various Artists", "Mix B", "2005");
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// Searches the artist, opens them from the search and returns the records of the page and the count the search gave.
fn open(app: &mut App, name: &str) -> (Vec<String>, usize) {
    for c in format!("/artist {name}\n").chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    let mut count = 0;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        settle(app, 110, 40);
        let rows = app.page().rows.len();
        if (0..rows).any(|i| app.item(i).is_some_and(|it| matches!(&it, Item::Artist(x) if x.name == name))) { break; }
        assert!(std::time::Instant::now() < end, "no {name} in the search");
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let rows = app.page().rows.len();
    let at = (0..rows).find(|&at| app.item(at).is_some_and(|i| matches!(&i, Item::Artist(a) if a.name == name))).expect("artist row");
    if let Some(Item::Artist(a)) = app.item(at) { count = a.album_count; }
    app.page().cursor = at;
    key(app, KeyCode::Enter);
    wait(app, "artist page", |a| a.tabs.current().screen == Screen::Artist);
    settle(app, 129, 29);
    let rows = app.page().rows.len();
    ((0..rows).filter_map(|i| app.item(i)).filter_map(|i| if let Item::Album(a) = i { Some(a.title) } else { None }).collect(), count)
}

#[test]
fn an_artist_only_on_compilations_has_those_records() {
    let _turn = common::turn_with(music);
    let mut app = app(true, false);
    let (rows, count) = open(&mut app, "Guest Only");
    assert_eq!(rows, ["Mix B", "Mix A"], "newest first");
    assert_eq!(rows.len(), count, "the search counts what the page shows");
}

#[test]
fn a_row_says_how_many_songs_and_names_only_another_artist_also_to_the_screen_reader() {
    let _turn = common::turn_with(music);
    for reads in [false, true] {
        let mut app = app(true, false);
        if reads {
            app.reader = Reader::new(Wanted::On);
        }
        open(&mut app, "Both Band");
        let screen = settle(&mut app, 129, 29);
        let row = |title: &str| screen.lines().find(|line| line.contains(title)).unwrap_or_else(|| panic!("no {title}\n{screen}")).to_string();
        let own = row("Own LP");
        assert!(!own.contains("Both Band"), "the page's own artist on the row, reader {reads}: {own:?}");
        assert!(own.contains("1 song"), "reader {reads}: {own:?}");
        let mix = row("Mix B");
        assert!(mix.contains("Various Artists") && mix.contains("3 songs"), "another artist is named, reader {reads}: {mix:?}");
        let hints = app.hints();
        assert!(hints.contains("Esc back"), "reader {reads}: {hints:?}");
    }
}

#[test]
fn own_records_come_first_and_no_record_twice() {
    let _turn = common::turn_with(music);
    let mut app = app(true, false);
    let (rows, count) = open(&mut app, "Both Band");
    assert_eq!(rows, ["Own LP", "Mix B"]);
    assert_eq!(rows.len(), count, "the search counts what the page shows");
}
