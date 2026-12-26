//! What the window's state does on key sequences: the command line, groups,
//! tabs and actions. Written before `app.rs` is split, to hold its behaviour.

mod common;

use chiltuipa::app::{key_rows, Item, Rows};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;

fn code(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_in(app: &mut chiltuipa::app::App, text: &str) {
    for c in text.chars() {
        code(app, KeyCode::Char(c));
    }
}

#[test]
fn the_command_line_edits_at_the_cursor_and_keeps_utf8_whole() {
    let _turn = turn();
    let mut app = app(false, false);
    code(&mut app, KeyCode::Char(':'));
    assert!(app.command.is_some());
    type_in(&mut app, "seek é");
    code(&mut app, KeyCode::Left);
    code(&mut app, KeyCode::Backspace);
    let line = app.command.as_ref().unwrap();
    assert_eq!((line.text.as_str(), line.at), ("seeké", 4));
    code(&mut app, KeyCode::Home);
    code(&mut app, KeyCode::Delete);
    assert_eq!(app.command.as_ref().unwrap().text, "eeké");
    code(&mut app, KeyCode::End);
    let line = app.command.as_ref().unwrap();
    assert_eq!(line.at, line.text.len());
    app.paste("x\ny");
    assert_eq!(app.command.as_ref().unwrap().text, "eekéxy");
    code(&mut app, KeyCode::Esc);
    assert!(app.command.is_none() && !app.quit);
    // Pasting with no line open does nothing.
    app.paste("zzz");
    assert!(app.command.is_none());
}

#[test]
fn tab_walks_the_choices_and_the_windows_own_words_are_among_them() {
    let _turn = turn();
    let mut app = app(false, false);
    code(&mut app, KeyCode::Char(':'));
    type_in(&mut app, "ke");
    let line = app.command.as_ref().unwrap();
    assert!(line.choices.iter().any(|c| c == "keyline on") && line.choices.iter().any(|c| c == "keyline off"), "{:?}", line.choices);
    assert_eq!(line.choice, None);
    code(&mut app, KeyCode::Tab);
    let first = app.command.as_ref().unwrap().text.clone();
    assert_eq!(app.command.as_ref().unwrap().choice, Some(0));
    assert_eq!(first, app.command.as_ref().unwrap().choices[0]);
    code(&mut app, KeyCode::BackTab);
    assert_eq!(app.command.as_ref().unwrap().choice, Some(app.command.as_ref().unwrap().choices.len() - 1));
    // Chilpa's own :q and :qa are not offered; the window's own are.
    let mut app2 = common::app(false, false);
    code(&mut app2, KeyCode::Char(':'));
    type_in(&mut app2, "q");
    let line = app2.command.as_ref().unwrap();
    assert!(line.choices.iter().any(|c| c == "q") && line.choices.iter().any(|c| c == "qa") && line.choices.iter().any(|c| c == "quit"));
}

#[test]
fn history_comes_back_with_up_and_the_draft_with_down() {
    let _turn = turn();
    let mut app = app(false, false);
    code(&mut app, KeyCode::Char(':'));
    type_in(&mut app, "seek 0");
    code(&mut app, KeyCode::Enter);
    assert!(app.command.is_none());
    code(&mut app, KeyCode::Char(':'));
    type_in(&mut app, "nothing here");
    code(&mut app, KeyCode::Up);
    assert_eq!(app.command.as_ref().unwrap().text, "seek 0");
    code(&mut app, KeyCode::Down);
    assert_eq!(app.command.as_ref().unwrap().text, "nothing here");
}

#[test]
fn own_commands_answer_before_chilpa_and_say_what_is_wrong() {
    let _turn = turn();
    let mut app = app(false, false);
    for (typed, error) in [("add", "add needs a folder"), ("keyline maybe", "keyline on or keyline off"), ("add /no/such/folder/here", "/no/such/folder/here")] {
        code(&mut app, KeyCode::Char(':'));
        type_in(&mut app, typed);
        code(&mut app, KeyCode::Enter);
        let line = app.command.as_ref().expect("the line stays open on an error");
        assert!(line.error.contains(error), "{typed}: {}", line.error);
        code(&mut app, KeyCode::Esc);
    }
    code(&mut app, KeyCode::Char(':'));
    let file = std::env::temp_dir().join(format!("chiltuipa-state-{}", std::process::id()));
    std::fs::write(&file, "x").unwrap();
    type_in(&mut app, &format!("add {}", file.display()));
    code(&mut app, KeyCode::Enter);
    assert!(app.command.as_ref().unwrap().error.contains("is not a folder"));
    let _ = std::fs::remove_file(&file);
    code(&mut app, KeyCode::Esc);
    code(&mut app, KeyCode::Char(':'));
    type_in(&mut app, "q");
    code(&mut app, KeyCode::Enter);
    assert!(app.quit && app.command.is_none());
}

#[test]
fn tab_in_a_search_jumps_between_groups_and_back() {
    let _turn = turn();
    let mut app = app(false, false);
    code(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "n");
    code(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    let headings = |app: &mut chiltuipa::app::App| match &app.page().rows {
        Rows::Mixed(items) => items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Heading(_))).map(|(at, _)| at).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let heads = headings(&mut app);
    assert!(heads.len() >= 2, "{heads:?}\n{}", settle(&mut app, 80, 24));
    // The cursor never rests on a heading.
    assert!(!heads.contains(&app.page().cursor));
    let start = app.page().cursor;
    code(&mut app, KeyCode::Tab);
    let next = app.page().cursor;
    assert!(next > start && !heads.contains(&next));
    code(&mut app, KeyCode::BackTab);
    assert_eq!(app.page().cursor, start);
}

#[test]
fn tabs_open_close_and_step_and_back_remembers_the_page() {
    let _turn = turn();
    let mut app = app(false, false);
    let first = app.tabs.visit();
    app.run("nav.newTab", &Value::Null);
    assert_ne!(app.tabs.visit(), first);
    app.run("nav.previousTab", &Value::Null);
    assert_eq!(app.tabs.visit(), first);
    app.run("nav.nextTab", &Value::Null);
    app.run("nav.closeTab", &Value::Null);
    assert_eq!(app.tabs.visit(), first);
    app.run("nav.settings", &Value::Null);
    // The settings page is the program's own: it opens over the tab and Escape closes it, back where it was.
    assert!(app.settings.is_some());
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Settings"), "{screen}");
    code(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none());
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Albums);
}

#[test]
fn an_action_the_console_lacks_says_so_by_its_label() {
    let _turn = turn();
    let mut app = app(false, false);
    app.run("no.such.action", &Value::Null);
    assert!(app.notice.contains("is not in the console version"), "{}", app.notice);
    app.run("settings.set", &serde_json::json!({"key": "no.such.key", "argument": "1"}));
    assert!(app.notice.contains("cannot be changed from the console version"), "{}", app.notice);
}

#[test]
fn the_keys_sheet_lists_groups_and_scrolls_within_its_lines() {
    let _turn = turn();
    let mut app = app(false, false);
    app.run("ui.showShortcuts", &Value::Null);
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(sheet.title, "Keyboard Shortcuts");
    assert!(sheet.lines.iter().all(|(shown, said)| !(shown.is_empty() && said.is_empty())));
    assert!(sheet.lines.iter().all(|(_, said)| !said.contains("mini.")));
    let lines = sheet.lines.len();
    app.run("list.last", &Value::Null);
    assert_eq!(app.sheet.as_ref().unwrap().top, lines - 1);
    app.run("list.first", &Value::Null);
    assert_eq!(app.sheet.as_ref().unwrap().top, 0);
    app.run("ui.escape", &Value::Null);
    assert!(app.sheet.is_none());
    let table = r#"{"col1":[{"label":"Playback","rows":[{"id":"playback.toggle","label":"Play","shortcut":"Space","command":"play"}]}],"col2":[{"label":"Go","rows":[{"id":"nav.back","label":"Back","shortcut":"","command":""}]}]}"#;
    let rows = key_rows(table);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].group.as_str(), rows[0].id.as_str(), rows[0].label.as_str(), rows[0].shown.as_str(), rows[0].command.as_str()), ("Playback", "playback.toggle", "Play", "Space", "play"));
    assert_eq!((rows[1].group.as_str(), rows[1].shown.as_str()), ("Go", ""));
    assert!(key_rows("not json").is_empty());
}

#[test]
fn the_cursor_stays_on_the_list_and_the_queue_toggles() {
    let _turn = turn();
    let mut app = app(false, false);
    app.run("list.last", &Value::Null);
    let last = app.page().cursor;
    app.run("list.down", &Value::Null);
    assert_eq!(app.page().cursor, last);
    app.run("list.first", &Value::Null);
    app.run("list.up", &Value::Null);
    assert_eq!(app.page().cursor, 0);
    app.run("ui.queue", &Value::Null);
    assert!(app.queue.is_some());
    app.run("ui.queue", &Value::Null);
    assert!(app.queue.is_none());
    app.run("ui.focusMode", &Value::Null);
    assert!(app.immersive);
    app.run("ui.escape", &Value::Null);
    assert!(!app.immersive);
}

#[test]
fn the_sheet_the_queue_and_the_immersive_view_are_drawn() {
    let _turn = turn();
    let mut app = app(true, false);
    let list = settle(&mut app, 80, 24);
    assert!(list.contains("Albums") && list.contains("Artists") && list.contains("Morning Field"), "{list}");
    app.run("ui.showShortcuts", &Value::Null);
    let sheet = settle(&mut app, 100, 40);
    assert!(sheet.contains("Keyboard Shortcuts") && sheet.contains("Playback"), "{sheet}");
    app.run("ui.escape", &Value::Null);
    app.run("ui.queue", &Value::Null);
    let queue = settle(&mut app, 80, 24);
    assert!(queue.contains("Queue"), "{queue}");
    app.run("ui.queue", &Value::Null);
    app.run("ui.focusMode", &Value::Null);
    let immersive = settle(&mut app, 80, 24);
    assert!(!immersive.contains("Artists") && !immersive.contains("Morning Field"), "{immersive}");
}

#[test]
fn the_terminal_cursor_stands_after_the_text_in_cells() {
    let _turn = turn();
    let mut app = app(false, false);
    assert_eq!(app.focus().command_column, None);
    code(&mut app, KeyCode::Char(':'));
    assert_eq!(app.focus().command_column, Some(0));
    type_in(&mut app, "ab夜é");
    // a, b, a wide sign of two cells, and one cell for é.
    assert_eq!(app.focus().command_column, Some(5));
    code(&mut app, KeyCode::Left);
    assert_eq!(app.focus().command_column, Some(4));
    code(&mut app, KeyCode::Left);
    assert_eq!(app.focus().command_column, Some(2));
    code(&mut app, KeyCode::Home);
    assert_eq!(app.focus().command_column, Some(0));
    code(&mut app, KeyCode::Esc);
    assert_eq!(app.focus().command_column, None);
}
