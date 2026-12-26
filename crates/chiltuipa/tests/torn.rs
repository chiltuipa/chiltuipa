//! A compilation a server made one album for each artist of is one album:
//! one entry in the list, and one page with every song in order.

mod common;

use chiltuipa::app::Item;
use common::{app, settle, torn, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn a_torn_compilation_is_one_entry_and_one_page_of_fourteen_songs_in_order() {
    let _turn = turn_with(torn);
    let mut app = app(true, false);
    let list = settle(&mut app, 110, 30);
    // One entry, not fourteen, named by its artist "Various Artists".
    assert_eq!(list.matches("Now Music").count(), 1, "{list}");
    assert!(list.contains("Various Artists"), "{list}");
    // The way a listener goes: Enter on the entry.
    key(&mut app, KeyCode::Home);
    for _ in 0..30 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == "Now Music") {
            break;
        }
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    let page = settle(&mut app, 110, 40);
    assert!(!page.contains("1 song"), "no edition line of one song: {page}");
    // Every song, in order, with its title.
    let mut at = 0;
    for n in 1..=14 {
        let found = page[at..].find(&format!("Hit {n}")).unwrap_or_else(|| panic!("Hit {n} is missing or out of order: {page}"));
        at += found + 1;
    }
    // The page holds fourteen track rows.
    let tracks = (0..app.page().rows.len()).filter(|&i| matches!(app.item(i), Some(Item::Track { .. }))).count();
    assert_eq!(tracks, 14);
}
