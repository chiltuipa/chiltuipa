//! Infinite play of Chilpa 0.1.6, as the command `:infinite` switches it and the transport line shows it.

mod common;

use common::{app, settle, turn};
use std::time::Duration;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Every test starts with infinite and repeat off, leaves them off, and has them on the disk before the next test.
fn own_start(app: &mut chiltuipa::app::App) {
    app.api.set_infinite(false);
    app.api.set_repeat(chilpa_api::Repeat::Off);
    settled();
}

fn settled() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
}

fn type_line(app: &mut chiltuipa::app::App, line: &str) {
    for c in line.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

#[test]
fn the_command_switches_infinite_play_and_the_line_under_the_player_says_so() {
    let _turn = turn();
    let mut app = app(false, false);
    own_start(&mut app);
    assert!(!app.api.infinite());
    type_line(&mut app, ":infinite on\n");
    assert!(app.api.infinite());
    assert!(settle(&mut app, 100, 30).contains("infinite"), "the transport line names it");
    type_line(&mut app, ":infinite\n");
    assert!(!app.api.infinite(), "without a word it switches");
    type_line(&mut app, ":infinite off\n");
    assert!(!app.api.infinite());
    assert!(!settle(&mut app, 100, 30).contains("infinite"));
    own_start(&mut app);
}

#[test]
fn the_command_says_the_same_as_the_key_and_is_truthful_while_repeat_is_on() {
    let _turn = turn();
    let mut app = app(false, false);
    own_start(&mut app);
    type_line(&mut app, ":infinite on\n");
    assert_eq!(app.notice, "Infinite play is on: chiltuipa adds songs like the last one when the queue runs out");
    app.api.set_repeat(chilpa_api::Repeat::All);
    type_line(&mut app, ":infinite off\n");
    assert_eq!(app.notice, "Infinite play is off");
    type_line(&mut app, ":infinite on\n");
    assert!(app.api.infinite());
    assert_eq!(app.notice, "Infinite play is on, but adds nothing while repeat is on");
    type_line(&mut app, ":infinite maybe\n");
    assert_eq!(app.command.as_ref().map(|line| line.error.as_str()), Some("Use :infinite, :infinite on or :infinite off"), "the line stays open and says what is allowed");
    assert!(app.api.infinite(), "a wrong word changes nothing");
    own_start(&mut app);
}
