//! The file that holds a whole disc is left out of the play-through of its
//! copy and is a line of its own, so it stays reachable.

mod common;

use chiltuipa::app::Item;
use common::{app, settle, turn_with, whole_disc};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn a_file_with_the_whole_disc_is_a_line_of_its_own_and_stays_reachable() {
    let _turn = turn_with(whole_disc);
    let mut app = app(true, false);
    settle(&mut app, 110, 30);
    key(&mut app, KeyCode::Home);
    for _ in 0..10 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == "Whole") {
            break;
        }
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    let page = settle(&mut app, 110, 30);
    assert!(page.contains("7 songs") && page.contains("whole disc in one file"), "{page}");
    // The line opens the one file; the seven songs do not include it.
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    let page = settle(&mut app, 110, 30);
    assert!(page.contains("Whole disc") && !page.contains("Part 1"), "{page}");
}
