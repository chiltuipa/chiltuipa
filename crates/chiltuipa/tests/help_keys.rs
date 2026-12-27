//! The help and the keys are one table: every key the help lists does something here, the help
//! shows each key as a terminal sends it, and every key of the table that works here is in the help.

mod common;

use chiltuipa::app::{key_rows, App, KeyRow, NOT_HERE};
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const MISSING: &str = "not in the console version";

/// The rows of the facade's table that this program has.
fn here(app: &mut App) -> Vec<KeyRow> {
    key_rows(&app.api.keys_json())
        .into_iter()
        .filter(|row| !(row.id.starts_with("mini.") || NOT_HERE.contains(&row.id.as_str()) || (row.shown.is_empty() && row.command.is_empty())))
        .collect()
}

fn esc(app: &mut App) {
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
}

#[test]
fn no_action_in_the_help_answers_that_it_is_not_in_the_console_version() {
    let _turn = turn();
    let mut app = app(true, false);
    let mut missing = Vec::new();
    for row in here(&mut app) {
        app.notice.clear();
        app.run(&row.id, &serde_json::Value::Null);
        if app.notice.contains(MISSING) {
            missing.push(format!("{} ({}) {}", row.id, row.shown, row.label));
        }
        esc(&mut app);
    }
    assert!(missing.is_empty(), "listed in the help, and not in the console version:\n{}", missing.join("\n"));
}

#[test]
fn every_letter_the_help_lists_does_what_it_says_when_it_is_typed_as_listed() {
    let _turn = turn();
    let mut app = app(true, false);
    let mut wrong = Vec::new();
    for row in here(&mut app) {
        let typed = chiltuipa::keys::typed(&row.shown);
        let mut letters = typed.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else { continue };
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        let modifiers = if letter.is_ascii_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE };
        app.notice.clear();
        app.key(KeyEvent::new(KeyCode::Char(letter), modifiers));
        if app.notice.contains(MISSING) {
            wrong.push(format!("{typed} is listed for {} and says it is {MISSING}", row.label));
        }
        esc(&mut app);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_help_lists_every_action_of_the_table_that_works_here_and_none_that_does_not() {
    let _turn = turn();
    let mut app = app(true, false);
    let wanted = here(&mut app);
    app.run("ui.showShortcuts", &serde_json::Value::Null);
    let sheet = app.sheet.take().expect("the help opens");
    for row in &wanted {
        assert!(sheet.lines.iter().any(|(keys, said)| said.starts_with(&row.label) && *keys == chiltuipa::keys::spoken(&row.shown)), "{} ({}) is not in the help", row.id, row.shown);
    }
    for row in key_rows(&app.api.keys_json()).into_iter().filter(|row| NOT_HERE.contains(&row.id.as_str())) {
        assert!(!sheet.lines.iter().any(|(_, said)| said.starts_with(&row.label)), "{} is listed, and is not here", row.label);
    }
}

#[test]
fn mute_is_listed_as_the_letter_a_terminal_sends() {
    let _turn = turn();
    let mut app = app(true, false);
    app.run("ui.showShortcuts", &serde_json::Value::Null);
    let sheet = app.sheet.take().unwrap();
    assert!(sheet.lines.iter().any(|(keys, said)| keys == "m" && said.starts_with("Mute")), "{:?}", sheet.lines);
}
