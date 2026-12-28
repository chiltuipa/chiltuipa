//! A compilation that is really torn joins into the list while the cursor is on an album behind it, and
//! stays joined when the library changes.

mod common;

use chiltuipa::app::{App, Item};
use common::{settle, terminal, torn_discs, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// A program whose reading of compilations is slowed to `slice` song rows a tick, stopped at the
/// first tick that shows a list.
fn slow(slice: usize) -> App {
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let mut app = App::new(api, terminal(true, false), true);
    app.hunt_slice = slice;
    while app.item(0).is_none() {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app
}

fn titles(app: &mut App) -> Vec<(String, String)> {
    (0..app.page().rows.len()).filter_map(|i| app.item(i)).filter_map(|i| if let Item::Album(a) = i { Some((a.title, a.artist)) } else { None }).collect()
}

fn under_cursor(app: &mut App) -> (String, String) {
    let at = app.page().cursor;
    match app.item(at) {
        Some(Item::Album(a)) => (a.title, a.artist),
        other => panic!("no album under the cursor: {other:?}"),
    }
}

/// A compilation that is really torn here: one folder for each disc, named "... CD1" and on, which the
/// scanner of local files takes for three records and which the rule of `chilpa_chiltuipa_copies` joins. It is the
/// first album of the list, so what lies behind it moves up when it is joined.
fn three_discs(root: &std::path::Path) {
    torn_discs(root);
    for n in 1..=3u32 {
        let artist = format!("Act {n}");
        let place = root.join("Aa Box").join(format!("A Real One CD{n}"));
        std::fs::create_dir_all(&place).unwrap();
        for song in 1..=2 {
            common::tiny_wav(&place.join(format!("{song:02} Piece.wav")),
                &[("TIT2", &format!("Piece {n}{song}")), ("TPE1", &artist), ("TPE2", &artist), ("TALB", "A Real One"), ("TYER", "2001"), ("TRCK", &song.to_string()), ("TPOS", &n.to_string())]);
        }
    }
}

fn add(app: &mut App, folder: &std::path::Path) {
    for c in format!(":add {}", folder.display()).chars() {
        key(app, KeyCode::Char(c));
    }
    key(app, KeyCode::Enter);
}

fn real_ones(app: &mut App) -> Vec<String> {
    titles(app).into_iter().filter(|(t, _)| t == "A Real One").map(|(_, a)| a).collect()
}

#[test]
fn a_compilation_joins_while_the_cursor_stays_on_the_album_behind_it() {
    let _turn = turn_with(three_discs);
    let mut app = slow(1);
    assert_eq!(real_ones(&mut app).len(), 3, "the scanner left it torn: {:?}", titles(&mut app));
    key(&mut app, KeyCode::End);
    let (album, at) = (under_cursor(&mut app), app.page().cursor);
    assert_ne!(album.0, "A Real One");
    while app.hunting() {
        app.tick();
        assert_eq!(under_cursor(&mut app), album, "the cursor is on the same album after every tick");
    }
    assert_eq!(real_ones(&mut app), ["Various Artists"], "{:?}", titles(&mut app));
    assert_eq!(app.page().cursor, at - 2, "two rows above it are gone");
}

#[test]
fn a_library_that_changes_keeps_its_compilations_joined_and_the_open_one_on_its_page() {
    let turn = turn_with(three_discs);
    let (first, second) = (turn.join("more-1"), turn.join("more-2"));
    common::many(&first, 2);
    common::editions(&second);
    let mut app = slow(1000);
    settle(&mut app, 110, 30);
    assert_eq!(real_ones(&mut app), ["Various Artists"]);
    app.hunt_slice = 1;
    add(&mut app, &first);
    common::wait(&mut app, "the library was read again", |app| app.hunting());
    assert_eq!(real_ones(&mut app), ["Various Artists"], "not torn apart while it is read again");
    settle(&mut app, 110, 30);
    assert_eq!(real_ones(&mut app), ["Various Artists"]);
    key(&mut app, KeyCode::Home);
    while under_cursor(&mut app).0 != "A Real One" {
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(app.page().rows.len(), 6);
    add(&mut app, &second);
    for _ in 0..200 {
        app.tick();
        assert!(app.page().rows.len() == 6, "the songs stay on the page");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
