//! `h` `j` `k` `l` are Left, Down, Up and Right on every page (#243): each letter is put next to its arrow,
//! on the same page in the same state, and the screen, the cursor and the page must come out equal.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::App;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
    settle(app, 100, 30);
}

/// How each page is reached from the albums page the tests open on.
const PAGES: [(&str, &[KeyCode]); 7] = [
    ("albums", &[]),
    ("artists", &[KeyCode::Char('g'), KeyCode::Char('t')]),
    ("songs", &[KeyCode::Char('g'), KeyCode::Char('t'), KeyCode::Char('g'), KeyCode::Char('t')]),
    ("a record", &[KeyCode::Enter]),
    ("a record, one song down", &[KeyCode::Enter, KeyCode::Down]),
    ("a record, then back", &[KeyCode::Enter, KeyCode::Esc]),
    ("albums, one down", &[KeyCode::Down]),
];

/// What the listener sees after `key` on the page: the screen, the cursor and which page it is.
fn after(page: &[KeyCode], key: KeyCode) -> (String, usize, Screen, String) {
    let mut app = app(false, false);
    for step in page {
        press(&mut app, *step);
    }
    app.key(KeyEvent::new(key, KeyModifiers::NONE));
    // The player's line at the bottom is not the page: what played before is not the matter here.
    let screen = settle(&mut app, 100, 30);
    let screen = screen.split("────").next().unwrap_or_default().to_string();
    (screen, app.page().cursor, app.tabs.current().screen, app.notice.clone())
}

#[test]
fn each_letter_does_what_its_arrow_does_on_every_page() {
    let _turn = turn();
    for (name, page) in PAGES {
        for (letter, arrow) in [('h', KeyCode::Left), ('j', KeyCode::Down), ('k', KeyCode::Up), ('l', KeyCode::Right)] {
            let (by_letter, by_arrow) = (after(page, KeyCode::Char(letter)), after(page, arrow));
            assert_eq!(by_letter, by_arrow, "`{letter}` is not {arrow:?} on the page of {name}");
        }
    }
}

#[test]
fn l_goes_forward_in_the_history_no_more_it_opens_the_row() {
    let _turn = turn();
    // The listener opened a record and came back: `l` on another record opens that one, not the first again.
    let mut app = app(false, false);
    press(&mut app, KeyCode::Enter);
    let first = app.tabs.current().id;
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('l'));
    assert_eq!(app.tabs.current().screen, Screen::Album);
    assert_ne!(app.tabs.current().id, first, "`l` went forward in the history to the record opened before");
}

#[test]
fn the_ways_forward_that_remain_are_alt_right_and_ctrl_i() {
    let _turn = turn();
    for key in [KeyEvent::new(KeyCode::Right, KeyModifiers::ALT), KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL)] {
        let mut app = app(false, false);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.tabs.current().screen, Screen::Albums);
        app.key(key);
        settle(&mut app, 100, 30);
        assert_eq!(app.tabs.current().screen, Screen::Album, "{key:?} does not go forward");
    }
}

#[test]
fn while_text_is_typed_the_letters_are_letters() {
    let _turn = turn();
    let mut app = app(false, false);
    for c in ":jhkl".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains(":jhkl"), "{screen}");
}

#[test]
fn a_letter_the_listener_bound_by_hand_keeps_that_meaning() {
    let _turn = turn();
    // Set in Chilpa's keymap editor (the desktop's) before this program starts: `j` is Go Back.
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.own", r#"{"nav.back":"j"}"#);
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut app = app(false, false);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.tabs.current().screen, Screen::Album);
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.tabs.current().screen, Screen::Albums, "`j` was bound to Go Back and did not go back");
}

fn key_as(app: &mut App, code: KeyCode, kind: KeyEventKind) {
    app.key(KeyEvent { code, modifiers: KeyModifiers::NONE, kind, state: KeyEventState::NONE });
    settle(app, 100, 30);
}

type Opener = fn(&mut App);

/// A page the listener opened over the albums, and what is seen after `key` on it.
fn over(open: fn(&mut App), key: KeyCode) -> String {
    let mut app = app(false, false);
    // The audio stacks answer on a thread of their own; wait so both runs see the same rows.
    common::wait(&mut app, "outputs listed", |a| a.api.outputs_listed());
    open(&mut app);
    settle(&mut app, 100, 30);
    press(&mut app, key);
    settle(&mut app, 100, 30)
}

#[test]
fn the_letters_are_the_arrows_on_the_settings_and_folders_pages() {
    let _turn = turn();
    let pages: [(&str, Opener); 2] = [("settings", |app| app.open_settings()), ("folders", |app| app.open_folders())];
    for (name, open) in pages {
        for (letter, arrow) in [('h', KeyCode::Left), ('j', KeyCode::Down), ('k', KeyCode::Up), ('l', KeyCode::Right)] {
            assert_eq!(over(open, KeyCode::Char(letter)), over(open, arrow), "`{letter}` is not {arrow:?} on the {name} page");
        }
    }
    // And the arrows do something there, so the equality above is not two equal nothings.
    assert_ne!(over(|app| app.open_folders(), KeyCode::Right), over(|app| app.open_folders(), KeyCode::Char('x')));
}

#[test]
fn a_held_letter_is_a_repeat_like_its_arrow_and_enters_nothing() {
    let _turn = turn();
    for (letter, arrow) in [('l', KeyCode::Right), ('h', KeyCode::Left)] {
        let mut by = Vec::new();
        for key in [KeyCode::Char(letter), arrow] {
            let mut app = app(false, false);
            app.open_folders();
            press(&mut app, KeyCode::Right);
            let before = settle(&mut app, 100, 30);
            key_as(&mut app, key, KeyEventKind::Repeat);
            let after = settle(&mut app, 100, 30);
            assert_eq!(before, after, "a held {key:?} moved on the folders page");
            // Not the player's line: which output it plays to fills in by itself a moment after the start.
            by.push(after.lines().filter(|l| !l.contains("volume ")).collect::<Vec<_>>().join("\n"));
        }
        assert_eq!(by[0], by[1]);
    }
}

#[test]
fn in_a_question_that_wants_y_or_n_the_letters_do_not_answer_or_move() {
    let _turn = turn();
    // `d` on the folders page asks whether to take the folder out of the library.
    let asked = |key: Option<KeyCode>| {
        let mut app = app(false, false);
        app.open_folders();
        press(&mut app, KeyCode::Char('d'));
        let question = settle(&mut app, 100, 30);
        assert!(question.contains("y yes") || question.contains("(y/n)") || question.contains("y/n"), "no question\n{question}");
        if let Some(key) = key {
            press(&mut app, key);
        }
        // The line of the player (which output it plays to) fills in by itself a moment after the start.
        let screen = settle(&mut app, 100, 30);
        screen.lines().filter(|l| !l.contains("volume ")).collect::<Vec<_>>().join("\n")
    };
    let waiting = asked(None);
    for (letter, arrow) in [('h', KeyCode::Left), ('j', KeyCode::Down), ('k', KeyCode::Up), ('l', KeyCode::Right)] {
        assert_eq!(asked(Some(KeyCode::Char(letter))), asked(Some(arrow)), "`{letter}` is not {arrow:?} in the question");
        assert_eq!(asked(Some(KeyCode::Char(letter))), waiting, "`{letter}` changed or answered the question");
    }
}
