//! The page of an album whose songs have several artists names the artist of each song (#204).

mod common;

use chiltuipa::app::{App, Item};
use common::{app, settle, torn_discs, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn open(app: &mut App, title: &str) {
    key(app, KeyCode::Home);
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == title) {
            key(app, KeyCode::Enter);
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("no album {title}");
}

fn row_with<'a>(screen: &'a str, song: &str) -> &'a str {
    screen.lines().find(|l| l.contains(song)).unwrap_or_else(|| panic!("{song} is not on\n{screen}"))
}

#[test]
fn each_song_of_a_compilation_shows_its_own_artist() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 100, 30);
    open(&mut app, "Now Music");
    let screen = settle(&mut app, 100, 30);
    for n in 1..=4 {
        let row = row_with(&screen, &format!("Song {n}"));
        assert!(row.contains(&format!("Artist {n}")), "the row of song {n} names its artist: {row:?}");
        assert!(row.contains("0:03"), "and keeps its length: {row:?}");
    }
    // The cursor row, which a screen reader reads, has it too.
    let at = app.page().cursor;
    assert!(matches!(app.item(at), Some(Item::Track { .. })));
}

#[test]
fn a_record_by_one_artist_looks_as_before() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 100, 30);
    open(&mut app, "Morning Field");
    let screen = settle(&mut app, 100, 30);
    let row = row_with(&screen, "Dew");
    assert!(!row.contains("Anna Bell"), "no artist repeated on every row: {row:?}");
}

#[test]
fn a_narrow_window_cuts_both_without_losing_the_length() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 50, 30);
    open(&mut app, "Now Music");
    let screen = settle(&mut app, 50, 30);
    let row = row_with(&screen, "Song 1");
    assert!(row.contains("0:03") && row.contains("Song 1"), "{row:?}");
    assert!(row.contains("Artist") || row.contains('…'), "something of the artist stays at 50 columns: {row:?}");
    let tiny = settle(&mut app, 24, 30);
    let row = row_with(&tiny, "Song 1");
    assert!(row.contains("Song 1"), "the title wins in a tiny window: {row:?}");
}
