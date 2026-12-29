//! Integration tests for `:boss` (classic 1980s interactive spreadsheet overlay).

mod common;

use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn command(app: &mut chiltuipa::app::App, text: &str) {
    key(app, KeyCode::Char(':'));
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
    key(app, KeyCode::Enter);
}

fn screen_text(app: &mut chiltuipa::app::App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn boss_command_enters_draws_and_exits_with_esc_q_and_toggle() {
    let _turn = turn();
    let mut app = app(false, false);
    app.now.title = "Secret Track".into();
    app.now.artist = "Hidden Artist".into();
    app.now.playing = true;
    app.now.seconds = 42.5;
    let saved_now = app.now.clone();
    let saved_screen = app.tabs.current().screen;

    let before = screen_text(&mut app, 80, 24);

    // Enter :boss via command line.
    command(&mut app, "boss");
    assert!(app.boss.is_some());
    assert!(app.command.is_none());
    assert!(!app.quit);

    let boss_screen = screen_text(&mut app, 80, 24);
    assert_ne!(boss_screen, before, "boss mode replaces the entire screen");
    assert!(boss_screen.contains("F14: (C0) [W10] @SUM(F6..F12)"), "formula bar shown:\n{boss_screen}");
    assert!(boss_screen.contains("READY"), "READY pill shown");
    assert!(boss_screen.contains("Department"), "budget table header shown");
    assert!(boss_screen.contains("TOTAL"), "totals row shown");
    assert!(boss_screen.contains("3,183"), "computed @SUM total shown");
    assert!(boss_screen.contains("NUM  CAP  CALC"), "status strip shown");
    assert!(!boss_screen.contains("Secret Track"), "player bar hidden");
    assert!(!boss_screen.contains("Hidden Artist"), "artist hidden");
    assert!(!boss_screen.to_lowercase().contains("chiltuipa"), "zero chiltuipa branding");

    // Exit with Esc returns to the exact previous view.
    key(&mut app, KeyCode::Esc);
    assert!(app.boss.is_none());
    assert!(!app.quit);
    assert_eq!(app.tabs.current().screen, saved_screen);
    assert_eq!(app.now, saved_now);
    assert_eq!(screen_text(&mut app, 80, 24), before, "Esc restores exact previous view");

    // Re-enter and exit with q.
    command(&mut app, "boss");
    assert!(app.boss.is_some());
    key(&mut app, KeyCode::Char('q'));
    assert!(app.boss.is_none());
    assert!(!app.quit);
    assert_eq!(app.now, saved_now);

    // Re-enter and exit with :boss again.
    command(&mut app, "boss");
    assert!(app.boss.is_some());
    command(&mut app, "boss");
    assert!(app.boss.is_none());
    assert!(!app.quit);
    assert_eq!(app.now, saved_now);
}

#[test]
fn boss_moves_cursor_with_arrows_and_hjkl_and_edits_cells_live() {
    let _turn = turn();
    let mut app = app(false, false);
    command(&mut app, "boss");

    // Start at F14, move to B6 (Personnel Q1 = 412).
    for _ in 0..4 {
        key(&mut app, KeyCode::Left);
    }
    for _ in 0..8 {
        key(&mut app, KeyCode::Up);
    }
    let text = screen_text(&mut app, 80, 24);
    assert!(text.contains("B6: (C0) [W10] 412"), "cursor on B6:\n{text}");

    // Typing digits enters EDIT mode and replaces READY pill with EDIT.
    key(&mut app, KeyCode::Char('5'));
    key(&mut app, KeyCode::Char('1'));
    key(&mut app, KeyCode::Char('2'));
    let editing = screen_text(&mut app, 80, 24);
    assert!(editing.contains("EDIT"), "EDIT pill shown while editing:\n{editing}");

    // Pressing Esc cancels edit without leaving :boss.
    key(&mut app, KeyCode::Esc);
    assert!(app.boss.is_some(), "Esc cancels edit without exiting :boss");
    let cancelled = screen_text(&mut app, 80, 24);
    assert!(cancelled.contains("READY"), "READY restored after cancel");
    assert!(cancelled.contains("3,183"), "total unchanged after cancel");

    // Now edit B6 to 512 and press Enter: totals recalculate immediately.
    key(&mut app, KeyCode::Char('5'));
    key(&mut app, KeyCode::Char('1'));
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    let updated = screen_text(&mut app, 80, 24);
    assert!(updated.contains("READY"), "READY restored after Enter");
    assert!(updated.contains("3,283"), "grand total recalculated to 3,283:\n{updated}");

    // Move with hjkl.
    key(&mut app, KeyCode::Char('l'));
    key(&mut app, KeyCode::Char('j'));
    let moved = screen_text(&mut app, 80, 24);
    assert!(moved.contains("C7:"), "hjkl moved cursor to C7:\n{moved}");
}

#[test]
fn boss_is_safe_on_narrow_and_tiny_terminals() {
    let _turn = turn();
    let mut app = app(false, false);
    command(&mut app, "boss");

    for (w, h) in [(40, 12), (30, 10), (20, 8), (10, 4), (4, 2), (1, 1)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    }
}

#[test]
fn boss_respects_no_color() {
    let _turn = turn();
    let mut app = app(false, false);
    app.terminal.colors = None;
    command(&mut app, "boss");

    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let buf = terminal.backend().buffer();
    for y in 0..24 {
        for x in 0..80 {
            let cell = &buf[(x, y)];
            assert_eq!(cell.fg, Color::Reset, "fg color set at ({x}, {y}) under NO_COLOR");
            assert_eq!(cell.bg, Color::Reset, "bg color set at ({x}, {y}) under NO_COLOR");
        }
    }
}

#[test]
fn boss_screen_reader_announces_once_without_spamming_cells() {
    let _turn = turn();
    let mut app = app(false, false);
    app.reader.on = true;
    command(&mut app, "boss");

    let first = screen_text(&mut app, 80, 24);
    assert!(
        first.contains("Boss mode"),
        "screen reader announces entering boss mode:\n{first}"
    );

    // Moving cursor should not spam cell values into the status line.
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down);
    let second = screen_text(&mut app, 80, 24);
    let last_line = second.lines().last().unwrap_or_default();
    assert!(!last_line.contains("412"), "status line should not spam cell values: {last_line}");
}

#[test]
fn boss_is_in_completion_and_help() {
    let _turn = turn();
    let mut app = app(false, false);
    key(&mut app, KeyCode::Char(':'));
    for c in "bo".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    let line = app.command.as_ref().expect("command line open");
    assert!(line.choices.iter().any(|c| c == "boss"), "choices: {:?}", line.choices);
    key(&mut app, KeyCode::Esc);

    command(&mut app, "help");
    let sheet = app.sheet.as_ref().expect("help sheet open");
    assert!(sheet.lines.iter().any(|(cmd, _)| cmd == ":boss"), ":boss listed in :help");
}

#[test]
fn boss_alt_b_toggles_globally_and_ignores_ctrl_alt() {
    let _turn = turn();
    let mut app = app(false, false);
    let before = screen_text(&mut app, 80, 24);
    let saved_screen = app.tabs.current().screen;

    // Ctrl+Alt+B (AltGr) must NOT trigger boss mode.
    app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL | KeyModifiers::ALT));
    assert!(app.boss.is_none(), "Ctrl+Alt+b must be ignored");

    // Alt+b toggles boss mode on.
    app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT));
    assert!(app.boss.is_some(), "Alt+b enters boss mode");
    assert!(!app.quit);

    // Alt+B toggles boss mode off and restores the exact previous view.
    app.key(KeyEvent::new(KeyCode::Char('B'), KeyModifiers::ALT));
    assert!(app.boss.is_none(), "Alt+B exits boss mode");
    assert!(!app.quit);
    assert_eq!(app.tabs.current().screen, saved_screen);
    assert_eq!(screen_text(&mut app, 80, 24), before);

    // Alt+b toggles on even while typing on the command line, and toggles off even while editing a cell.
    key(&mut app, KeyCode::Char(':'));
    key(&mut app, KeyCode::Char('x'));
    assert!(app.command.is_some());
    app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT));
    assert!(app.boss.is_some(), "Alt+b enters boss mode globally");
    // Move to B6 and start editing a numeric cell.
    for _ in 0..4 {
        key(&mut app, KeyCode::Left);
    }
    for _ in 0..8 {
        key(&mut app, KeyCode::Up);
    }
    key(&mut app, KeyCode::Char('9'));
    assert!(app.boss.as_ref().unwrap().is_editing());
    app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT));
    assert!(app.boss.is_none(), "Alt+b exits boss mode even while editing");
}
