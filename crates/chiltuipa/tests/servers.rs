//! The music servers page against the real facade: it opens empty, takes an
//! address in the setup, shows what Chilpa says when nothing answers, never
//! shows a password, and closing it ends the setup. No server is needed: the
//! address is a local port nothing listens on.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_in(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

fn open(app: &mut App) {
    app.run("commands.open", &serde_json::Value::Null);
    type_in(app, ":servers");
    press(app, KeyCode::Enter);
    assert!(app.servers_page.is_some(), "the servers page did not open");
}

#[test]
fn the_page_opens_empty_and_says_how_to_add_a_server() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Music servers") && screen.contains("No servers yet. Press a to add one."), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert!(app.servers_page.is_none());
}

#[test]
fn an_address_nothing_answers_at_is_said_and_the_page_stays_on_the_address() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a1");
    type_in(&mut app, "http://127.0.0.1:9");
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Address of the server: http://127.0.0.1:9"), "{screen}");
    press(&mut app, KeyCode::Enter);
    common::wait(&mut app, "the answer for the address", |app| app.servers_page.as_ref().is_some_and(|p| !p.step.error.is_empty()));
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Address of the server:") && !screen.contains("User:"), "{screen}");
    let error = app.servers_page.as_ref().unwrap().step.error.clone();
    assert!(screen.contains(error.split_whitespace().next().unwrap()), "{screen}");
}

#[test]
fn closing_the_page_ends_the_setup_and_quit_chords_pass() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a2");
    assert_eq!(app.api.server_setup().step, "address");
    assert!(app.page_passes(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    press(&mut app, KeyCode::Esc);
    assert!(app.servers_page.is_some(), "Esc in the setup goes back to the list");
    assert_eq!(app.api.server_setup().step, "idle");
    press(&mut app, KeyCode::Esc);
    assert!(app.servers_page.is_none());
}

#[test]
fn the_page_opens_over_the_immersive_view_and_a_held_key_answers_nothing() {
    use crossterm::event::{KeyEventKind, KeyEventState};
    let _turn = turn();
    let mut app = app(true, false);
    app.immersive = true;
    open(&mut app);
    assert!(!app.immersive, "the page would be drawn under the immersive view");
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Music servers"), "{screen}");
    assert!(!app.hints().contains(":q"), "{}", app.hints());
    let mut held = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
    held.kind = KeyEventKind::Repeat;
    held.state = KeyEventState::NONE;
    app.key(held);
    assert_eq!(app.servers_page.as_ref().unwrap().keys(), "↑↓ move · a add · s sync · d turn off or on · x remove · Esc close");
}

#[test]
fn the_sync_notice_asks_and_claims_no_outcome() {
    assert_eq!(chiltuipa::app::asked_to_sync("Home"), "Asked to sync \"Home\".");
}

/// What was asked for with `:open` comes back while an address or a password is typed: it waits, so the page stays
/// and the next letters are not keys of the list under it.
#[test]
fn what_arrives_by_itself_waits_while_something_is_typed() {
    let turn = turn();
    let mut app = app(false, false);
    app.open_paths(&[turn.join("music/Anna Bell/Morning Field/1 Dew.wav")]);
    open(&mut app);
    type_in(&mut app, "a1http");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < until {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(app.servers_page.as_ref().map(|p| p.field.as_str()), Some("http"));
    // Colon, question mark and the letters of the lists are text here.
    type_in(&mut app, "://q?");
    assert_eq!(app.servers_page.as_ref().map(|p| p.field.as_str()), Some("http://q?"));
    assert!(app.command.is_none() && app.sheet.is_none());
    press(&mut app, KeyCode::Esc);
    common::wait(&mut app, "the file opens after the setup", |app| app.notice == "Opened Dew, one track");
    assert!(app.servers_page.is_none());
}

/// Another page takes the place of this one: the setup ends, as with Escape.
#[test]
fn another_page_ends_the_setup() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a2");
    assert_eq!(app.api.server_setup().step, "address");
    app.open_settings();
    assert!(app.servers_page.is_none());
    assert_eq!(app.api.server_setup().step, "idle");
}

/// What is pasted goes into the field, only its first line, and nothing of it is a key.
#[test]
fn a_paste_goes_into_the_field_up_to_the_line_break() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    app.paste("aq");
    assert_eq!(app.servers_page.as_ref().map(|p| p.typing()), Some(false), "a paste is no key of the list");
    type_in(&mut app, "a1");
    app.paste("http://127.0.0.1:9\nq");
    assert_eq!(app.servers_page.as_ref().map(|p| p.field.as_str()), Some("http://127.0.0.1:9"));
    let page = app.servers_page.as_mut().unwrap();
    page.step.name = "signin".into();
    page.focus = 1;
    app.paste("S3cret\rxyq");
    let page = app.servers_page.as_ref().unwrap();
    assert_eq!((page.secret_len(), page.user.as_str()), (6, ""));
}

/// A password manager that types address, user and password in one go: what comes while the server is being asked is
/// dropped with the rest of the burst, so the password does not land in the user field, where it could be read.
#[test]
fn what_is_typed_ahead_is_dropped_to_its_end() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a1");
    app.servers_rest = std::time::Duration::from_secs(3600);
    app.servers_page.as_mut().unwrap().step.busy = true;
    type_in(&mut app, "alice");
    press(&mut app, KeyCode::Tab);
    let page = app.servers_page.as_mut().unwrap();
    page.step.busy = false;
    page.step.name = "signin".into();
    type_in(&mut app, "S3cret");
    app.paste("S3cret");
    press(&mut app, KeyCode::Enter);
    let page = app.servers_page.as_ref().unwrap();
    assert_eq!((page.user.as_str(), page.secret_len(), page.field.as_str()), ("", 0, ""));
    assert_eq!(page.notice, "Typed too early: that was not used. Type it again.");
    // After a rest typing counts again. The Tab was among what was dropped, so what comes next is the password: it
    // goes behind the dots, and a slow typist's password is not read out of the user field.
    app.servers_rest = std::time::Duration::ZERO;
    app.paste("p");
    let page = app.servers_page.as_ref().unwrap();
    assert_eq!((page.user.as_str(), page.secret_len(), page.focus, page.notice.as_str()), ("", 1, 1, ""));
}

/// Without a Tab among the dropped keys the user is still to be typed.
#[test]
fn after_a_rest_the_user_is_typed_again() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a1");
    app.servers_page.as_mut().unwrap().step.busy = true;
    type_in(&mut app, "ali");
    let page = app.servers_page.as_mut().unwrap();
    page.step.busy = false;
    page.step.name = "signin".into();
    app.servers_rest = std::time::Duration::ZERO;
    app.paste("bob");
    let page = app.servers_page.as_ref().unwrap();
    assert_eq!((page.user.as_str(), page.secret_len()), ("bob", 0));
}

/// A request to open something takes the place of a result that still waits behind a typed line.
#[test]
fn a_newer_file_takes_the_place_of_one_that_waits() {
    let turn = turn();
    let mut app = app(false, false);
    let folder = turn.join("music/Anna Bell/Morning Field");
    app.open_paths(&[folder.join("1 Dew.wav")]);
    app.run("commands.open", &serde_json::Value::Null);
    // The reader answers while the line is open; its answer waits.
    std::thread::sleep(std::time::Duration::from_secs(3));
    app.tick();
    assert_ne!(app.notice, "Opened Dew, one track");
    type_in(&mut app, &format!(":open {}", folder.join("2 Gate.wav").display()));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.notice, "Reading what was opened");
    common::wait(&mut app, "the newer file opens", |app| app.notice == "Opened Gate, one track");
}

/// A click on a tab while the user or the password is typed would close the page, and the next letters would be keys of the list.
#[test]
fn a_click_on_a_tab_does_not_end_the_typing() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    settle(&mut app, 100, 24);
    type_in(&mut app, "a1http");
    settle(&mut app, 100, 24);
    let click = MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 14, row: 0, modifiers: KeyModifiers::NONE };
    app.mouse(click);
    assert_eq!(app.servers_page.as_ref().map(|p| p.field.as_str()), Some("http"));
    assert_eq!(app.notice, "Escape ends adding the server first");
    press(&mut app, KeyCode::Esc);
    settle(&mut app, 100, 24);
    app.mouse(click);
    assert!(app.servers_page.is_none(), "on the list of servers the tab opens");
}

/// Many keyboards write `@`, `{`, `€` with AltGr. Some terminals send the bare character, others the character with
/// Ctrl and Alt held; both are text in every field, and Ctrl or Alt alone is not. (`tools/tests/daily` types a password so.)
#[test]
fn altgr_characters_are_text_in_every_field_however_they_are_reported() {
    let _turn = turn();
    let mut app = app(true, false);
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    for held in [KeyModifiers::NONE, altgr, altgr | KeyModifiers::SHIFT] {
        let write = |app: &mut App| {
            "@{€".chars().for_each(|c| app.key(KeyEvent::new(KeyCode::Char(c), held)));
            for alone in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
                app.key(KeyEvent::new(KeyCode::Char('x'), alone));
            }
        };
        app.run("commands.open", &serde_json::Value::Null);
        write(&mut app);
        assert!(app.command.as_ref().unwrap().text.ends_with("@{€"), "command line, {held:?}: {}", app.command.as_ref().unwrap().text);
        press(&mut app, KeyCode::Esc);

        open(&mut app);
        type_in(&mut app, "a1");
        write(&mut app);
        assert_eq!(app.servers_page.as_ref().unwrap().field, "@{€", "address, {held:?}");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);

        app.open_settings();
        press(&mut app, KeyCode::Char('/'));
        write(&mut app);
        assert!(settle(&mut app, 100, 24).contains("@{€"), "search of the settings, {held:?}");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        app.settings = None;
    }
}

/// The address was wrong, so the user is asked for anew: a Tab that came too early the first time counts no more.
#[test]
fn a_tab_typed_too_early_does_not_outlive_a_refused_address() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    type_in(&mut app, "a1");
    app.servers_page.as_mut().unwrap().step.busy = true;
    press(&mut app, KeyCode::Tab);
    // The facade is at the address and waits for nothing: that is the refusal, as the next tick shows it.
    app.servers_tick();
    let page = app.servers_page.as_mut().unwrap();
    assert!(!page.step.busy && page.step.name == "address", "{:?}", page.step);
    page.step.name = "signin".into();
    app.servers_rest = std::time::Duration::ZERO;
    app.paste("bob");
    let page = app.servers_page.as_ref().unwrap();
    assert_eq!((page.user.as_str(), page.focus, page.secret_len()), ("bob", 0, 0));
}
