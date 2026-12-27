//! Song Swarm from a song of a streaming service (#325): the same song in the library is the seed, else a song of
//! its artist (and the list says so), else one sentence says what is missing. Nothing is asked of a service. The
//! song of the service is what plays (the state of the player is set by hand: no service is reached).

mod common;

use chiltuipa::app::{App, Item, Playing, Rows};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn playing(title: &str, artist: &str) -> Playing {
    Playing { path: "service://track/1".into(), title: title.into(), artist: artist.into(), playing: true, ..Default::default() }
}

/// The artist of a made-up jazz song, read from its swarm page; the page is left again.
fn jazz_artist(app: &mut App) -> String {
    press(app, ":search Jazz song 1\n");
    settle(app, 100, 24);
    press(app, "R");
    settle(app, 100, 24);
    let Rows::Mixed(items) = &app.page().rows else { panic!("no page") };
    let artist = items.iter().find_map(|i| if let Item::Pick { row, .. } = i { Some(row.artist.clone()) } else { None }).expect("a song");
    press(app, "\u{1b}\u{1b}");
    artist
}

#[test]
fn the_same_song_in_the_library_is_the_seed_when_a_service_song_plays() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    let artist = jazz_artist(&mut app);
    press(&mut app, ":search nothing has this name\n");
    settle(&mut app, 100, 24);
    app.now = playing("Jazz song 1 (Album Version)", &artist);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    assert!(page.contains("Songs that fit Jazz song 1") && !page.contains("Only a song of the library"), "{page}");
}

#[test]
fn without_the_song_a_song_of_its_artist_starts_the_list_and_it_says_so() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    let artist = jazz_artist(&mut app);
    press(&mut app, ":search nothing has this name\n");
    settle(&mut app, 100, 24);
    app.now = playing("A Song The Library Never Had", &artist);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    assert!(page.contains("Songs that fit") && page.contains(&format!("does not have this song; the list starts from songs of {artist}")), "{page}");
}

#[test]
fn with_neither_one_sentence_says_what_is_missing() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    press(&mut app, ":search nothing has this name\n");
    settle(&mut app, 100, 24);
    app.now = playing("A Song The Library Never Had", "Nobody At All");
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    assert!(page.contains("The library has neither this song nor its artist"), "{page}");
}
