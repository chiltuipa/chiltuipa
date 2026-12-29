//! The settings page comes from Chilpa's schema, can be searched, changes a value through the
//! facade, and asks before anything that touches playback or runs a button.

mod common;

use chilpa_chiltuipa_settings::{Caution, Kind, Mode};
use common::{app, settle, turn};
use chiltuipa::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

fn open(app: &mut App) {
    app.run("nav.settings", &serde_json::Value::Null);
    assert!(app.settings.is_some(), "the settings page did not open");
}

fn search(app: &mut App, text: &str) {
    press(app, KeyCode::Char('/'));
    typed(app, text);
    press(app, KeyCode::Enter);
}

fn key(app: &App) -> String {
    app.settings.as_ref().and_then(|page| page.current()).map(|e| e.key.clone()).unwrap_or_default()
}

#[test]
fn the_page_lists_the_schema_and_the_cursor_is_on_the_selected_row() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.settings.as_ref().unwrap().count() >= 40);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Settings") && screen.contains("> "), "{screen}");
    for word in ["gapless", "language", "rescan"] {
        search(&mut app, word);
        assert!(app.settings.as_ref().unwrap().count() >= 1, "{word} not found");
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn a_safe_toggle_changes_at_once_and_the_page_shows_it() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let count = app.settings.as_ref().unwrap().count();
    let mut at = 0;
    while at < count {
        let e = app.settings.as_ref().unwrap().current().unwrap();
        if e.kind == Kind::Toggle && e.caution == Caution::None && !e.key.starts_with("integrations.") {
            break;
        }
        press(&mut app, KeyCode::Down);
        at += 1;
    }
    assert!(at < count, "no plain toggle in the schema");
    let before = app.settings.as_ref().unwrap().current().unwrap().value.clone();
    press(&mut app, KeyCode::Enter);
    let page = app.settings.as_ref().unwrap();
    assert_ne!(page.current().unwrap().value, before, "{}", page.notice);
}

#[test]
fn a_playback_setting_asks_and_only_y_changes_it() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    assert_eq!(key(&app), "playback.gapless");
    let before = app.settings.as_ref().unwrap().current().unwrap().value.clone();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.settings.as_ref().unwrap().mode(), Mode::Ask);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Press y to change it"), "{screen}");
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.settings.as_ref().unwrap().current().unwrap().value, before);
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('y'));
    assert_ne!(app.settings.as_ref().unwrap().current().unwrap().value, before);
}

#[test]
fn a_button_asks_before_it_runs_and_escape_closes_the_page() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "rescan");
    let page = app.settings.as_ref().unwrap();
    assert_eq!(page.current().map(|e| (e.kind, e.key.as_str())), Some((Kind::Button, "library.rescan")));
    press(&mut app, KeyCode::Enter);
    assert!(app.settings.as_ref().unwrap().question().is_some_and(|q| q.contains("Press y to run it")));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none());
}

#[test]
fn an_unmapped_key_keeps_the_page_and_ctrl_c_twice_still_quits() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    for code in [KeyCode::Tab, KeyCode::F(5), KeyCode::Insert] {
        press(&mut app, code);
        assert!(app.settings.is_some(), "{code:?} dropped the page");
    }
    app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));
    assert!(app.settings.is_some());
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit, "Ctrl+C twice did not quit with the page open");
}

#[test]
fn left_on_a_toggle_leaves_it_and_an_empty_search_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    assert_eq!(key(&app), "playback.gapless");
    press(&mut app, KeyCode::Left);
    let page = app.settings.as_ref().unwrap();
    assert_eq!(page.mode(), Mode::List);
    search(&mut app, "zzqqxx");
    assert_eq!(app.settings.as_ref().unwrap().count(), 0);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("No setting matches."), "{screen}");
}

#[test]
fn space_and_backspace_change_nothing() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let before = key(&app);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Backspace);
    let page = app.settings.as_ref().unwrap();
    assert_eq!((page.mode(), page.notice.as_str()), (Mode::List, ""));
    assert_eq!(key(&app), before);
}

#[test]
fn turning_ratings_off_on_the_page_hides_the_stars_at_once() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    typed(&mut app, "*3");
    assert!(settle(&mut app, 80, 24).contains('\u{2605}'));
    open(&mut app);
    search(&mut app, "ratings");
    assert_eq!(key(&app), "library.ratings");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.settings.as_ref().unwrap().mode(), Mode::Ask, "a switch this wide asks first");
    settle(&mut app, 80, 24);
    press(&mut app, KeyCode::Char('y'));
    assert!(app.settings.as_ref().unwrap().notice.starts_with("Changed"), "{}", app.settings.as_ref().unwrap().notice);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none());
    assert!(!settle(&mut app, 80, 24).contains('\u{2605}'), "stars stayed on screen with ratings off");
}

#[test]
fn a_long_value_leaves_the_title_room_at_40_columns_and_the_instruction_stays() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 40, 20);
    assert!(screen.contains("Press y to") && screen.contains("any other key to leave it"), "{screen}");
    assert!(screen.lines().any(|l| l.starts_with("> ") && l.chars().filter(|c| c.is_alphabetic()).count() >= 6), "{screen}");
}
