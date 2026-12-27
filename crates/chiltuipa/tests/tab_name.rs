//! The active tab is named in the tab row and said when it changes (#101).

mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut chiltuipa::app::App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

fn first_line(screen: &str) -> String {
    screen.lines().next().unwrap_or_default().to_string()
}

#[test]
fn the_active_tab_is_in_brackets_and_a_change_of_tab_says_its_name() {
    let _turn = turn();
    let mut app = app(false, false);
    let before = first_line(&settle(&mut app, 80, 24));
    let tabs = |line: &str| line.split_whitespace().filter(|t| t.starts_with('[')).map(String::from).collect::<Vec<_>>();
    assert_eq!(tabs(&before), ["[Albums]"], "{before}");
    press(&mut app, "gt");
    assert_eq!(app.notice, "", "only a screen reader needs it said");
    let after = first_line(&settle(&mut app, 80, 24));
    assert_eq!(tabs(&after), ["[Artists]"], "{after}");
    app.reader = chiltuipa::reader::Reader::new(chiltuipa::reader::Wanted::On);
    press(&mut app, "gt");
    assert_eq!(app.notice, "Tab Tracks, 4 of 4");
}
