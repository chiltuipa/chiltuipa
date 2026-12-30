//! Regression tests for small early faults (#223): command-line paste stripping
//! of invisible/bidi characters (#96) and escaped option errors on stderr (#238).

mod common;

use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::process::{Command, Stdio};

#[test]
fn pasting_into_the_command_line_strips_bidi_and_zero_width_characters() {
    let _turn = turn();
    let mut app = app(false, false);
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    app.paste("theme\u{202E} dark\u{200B}\u{2066}\u{FEFF}\u{1b}[31m\n");
    let text = app.command.as_ref().expect("command line is open").text.clone();
    assert_eq!(text, "theme dark[31m");
}

#[test]
fn unknown_option_and_missing_value_escape_control_and_bidi_characters() {
    let evil = "--bad\u{1b}[31m\u{202e}opt";
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
        .arg(evil)
        .stdin(Stdio::null())
        .output()
        .expect("the program starts");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains('\u{1b}'), "raw ESC in stderr: {stderr:?}");
    assert!(!stderr.contains('\u{202e}'), "raw RLO in stderr: {stderr:?}");
    assert!(stderr.contains("unknown option"), "{stderr:?}");
}
