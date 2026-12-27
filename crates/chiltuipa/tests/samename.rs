//! Records of one name: copies in two folders are one entry, and two different
//! records of one name are two lines on their page, never mixed.

mod common;

use chiltuipa::app::Item;
use common::{app, same_name, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn select(app: &mut chiltuipa::app::App, title: &str) {
    key(app, KeyCode::Home);
    for _ in 0..20 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == title) {
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("no record {title}");
}

#[test]
fn copies_in_two_folders_are_one_entry_and_different_records_of_one_name_stay_apart() {
    let _turn = turn_with(same_name);
    let mut app = app(true, false);
    let list = settle(&mut app, 110, 30);
    assert_eq!(list.matches("Live").count(), 1, "the two folders of Live are one entry\n{list}");
    assert_eq!(list.matches("Greatest Hits").count(), 1, "two records of one name share an entry in the list\n{list}");
    select(&mut app, "Live");
    key(&mut app, KeyCode::Enter);
    let page = settle(&mut app, 110, 30);
    assert!(page.contains("WAV 24-96") && page.contains("WAV 16-44.1"), "a line for each copy\n{page}");
    key(&mut app, KeyCode::Esc);
    select(&mut app, "Greatest Hits");
    key(&mut app, KeyCode::Enter);
    let page = settle(&mut app, 110, 30);
    // Two lines, one for each record, and not one list of six songs.
    assert_eq!(page.lines().filter(|l| l.contains("3 songs")).count(), 2, "{page}");
    assert!(!page.contains("Old A") && !page.contains("New A"), "{page}");
}

