//! The mouse on ratatui's test backend, over a real facade and library: what a click, the
//! wheel and a double click do to the window, and that the keyboard still does the same.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::time::Duration;

fn event(kind: MouseEventKind, column: u16, row: u16, modifiers: KeyModifiers) -> MouseEvent {
    MouseEvent { kind, column, row, modifiers }
}

fn click(app: &mut App, column: u16, row: u16) -> bool {
    app.mouse(event(MouseEventKind::Down(MouseButton::Left), column, row, KeyModifiers::NONE))
}

fn right_click(app: &mut App, column: u16, row: u16) -> bool {
    app.mouse(event(MouseEventKind::Down(MouseButton::Right), column, row, KeyModifiers::NONE))
}

fn wheel(app: &mut App, kind: MouseEventKind, times: usize) {
    for _ in 0..times {
        app.mouse(event(kind, 10, 5, KeyModifiers::NONE));
    }
    app.wheel();
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// The row the cursor is on, as a screen reader finds it: the window's own cursor in its list.
fn cursor(app: &mut App) -> usize {
    app.page().cursor
}

fn tracks(app: &mut App) -> String {
    for c in "gt".chars().cycle().take(4) {
        key(app, KeyCode::Char(c));
    }
    settle(app, 80, 24)
}

#[test]
fn a_click_puts_the_cursor_on_the_row_as_the_keys_do_and_a_double_click_plays_it() {
    let _turn = turn();
    let mut app = app(true, true);
    let screen = tracks(&mut app);
    assert!(screen.contains("Dew") && screen.contains("Lark"), "{screen}");
    assert_eq!(cursor(&mut app), 0);
    // The list starts under the row of tabs: screen row 1 is row 0.
    assert!(click(&mut app, 10, 4));
    assert_eq!(cursor(&mut app), 3);
    settle(&mut app, 80, 24);
    // What the keyboard does from there is the same as from a cursor put there by keys.
    key(&mut app, KeyCode::Down);
    assert_eq!(cursor(&mut app), 4);
    // A click on row 2 and a second at once on it: plays it. A busy computer may draw slowly between the two.
    app.config.double_click = 60_000;
    assert!(click(&mut app, 10, 3));
    settle(&mut app, 80, 24);
    assert!(click(&mut app, 10, 3));
    common::wait(&mut app, "the double click plays", |app| app.now.playing);
    assert_eq!(cursor(&mut app), 2);
}

#[test]
fn two_clicks_further_apart_than_the_double_click_time_only_select() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    app.config.double_click = 100;
    assert!(click(&mut app, 10, 3));
    settle(&mut app, 80, 24);
    std::thread::sleep(Duration::from_millis(200));
    assert!(click(&mut app, 10, 3));
    for _ in 0..10 {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!app.now.playing, "{:?}", app.now);
}

#[test]
fn the_wheel_moves_the_cursor_by_three_a_notch_and_stops_at_the_ends() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    wheel(&mut app, MouseEventKind::ScrollDown, 1);
    assert_eq!(cursor(&mut app), 3);
    wheel(&mut app, MouseEventKind::ScrollDown, 40);
    assert_eq!(cursor(&mut app), 5, "six tracks, the last is 5");
    wheel(&mut app, MouseEventKind::ScrollUp, 1);
    assert_eq!(cursor(&mut app), 2);
    wheel(&mut app, MouseEventKind::ScrollUp, 40);
    assert_eq!(cursor(&mut app), 0);
}

#[test]
fn a_click_on_a_tab_opens_it_and_one_off_every_area_does_nothing() {
    let _turn = turn();
    let mut app = app(true, true);
    let screen = settle(&mut app, 80, 24);
    let line = screen.lines().next().unwrap();
    // common::text emits every buffer cell, so each 2-cell sign is 1 char plus its 1-space placeholder.
    let column = line[..line.find("Artists").unwrap()].chars().count() as u16 + 1;
    assert!(click(&mut app, column, 0));
    let artists = settle(&mut app, 80, 24);
    assert!(artists.contains("1 album"), "{artists}");
    let before = cursor(&mut app);
    // Far to the right of everything, below the list, in the empty corner of the title.
    for (x, y) in [(79, 0), (1, 0), (79, 22), (200, 200), (0, 23)] {
        assert!(!click(&mut app, x, y), "({x}, {y})");
    }
    assert_eq!(cursor(&mut app), before);
}

#[test]
fn a_click_on_the_progress_line_jumps_there_and_none_before_anything_plays() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    let screen = settle(&mut app, 80, 24);
    let bar = screen.lines().find(|line| line.contains("Nothing playing")).is_some();
    assert!(bar);
    // Nothing plays: a click where the line will be does nothing.
    assert!(!click(&mut app, 40, 21));
    key(&mut app, KeyCode::Enter);
    common::wait(&mut app, "plays", |app| app.now.playing && app.now.total > 1.0);
    let screen = settle(&mut app, 80, 24);
    let (y, line) = screen.lines().enumerate().find(|(_, line)| line.contains("0:30") && line.contains('─')).expect(&screen);
    let chars: Vec<char> = line.chars().collect();
    let start = chars.iter().position(|c| *c == '━' || *c == '─').unwrap();
    let end = chars.iter().rposition(|c| *c == '─' || *c == '━').unwrap();
    // The middle of the line is about half of 30 seconds.
    assert!(click(&mut app, ((start + end) / 2) as u16, y as u16));
    common::wait(&mut app, "the seek", |app| app.now.seconds > 10.0);
    assert!(app.now.seconds < 20.0, "{}", app.now.seconds);
}

#[test]
fn a_press_with_a_modifier_a_release_and_motion_do_nothing() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    for modifiers in [KeyModifiers::SHIFT, KeyModifiers::CONTROL, KeyModifiers::ALT] {
        assert!(!app.mouse(event(MouseEventKind::Down(MouseButton::Left), 10, 4, modifiers)));
        assert!(!app.mouse(event(MouseEventKind::Down(MouseButton::Right), 10, 4, modifiers)));
    }
    for kind in [MouseEventKind::Up(MouseButton::Left), MouseEventKind::Up(MouseButton::Right), MouseEventKind::Down(MouseButton::Middle), MouseEventKind::Moved, MouseEventKind::ScrollLeft] {
        assert!(!app.mouse(event(kind, 10, 4, KeyModifiers::NONE)));
    }
    assert!(!app.wheel());
    assert_eq!(cursor(&mut app), 0);
}

#[test]
fn nothing_is_read_while_a_line_is_typed_a_sheet_is_open_or_the_mouse_is_off() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    key(&mut app, KeyCode::Char(':'));
    assert!(!click(&mut app, 10, 4));
    wheel(&mut app, MouseEventKind::ScrollDown, 3);
    key(&mut app, KeyCode::Esc);
    assert_eq!(cursor(&mut app), 0);
    key(&mut app, KeyCode::Char('?'));
    settle(&mut app, 80, 24);
    assert!(!click(&mut app, 10, 4));
    key(&mut app, KeyCode::Esc);
    settle(&mut app, 80, 24);
    app.config.mouse = false;
    assert!(!click(&mut app, 10, 4));
    assert!(!right_click(&mut app, 10, 4));
    wheel(&mut app, MouseEventKind::ScrollDown, 3);
    assert_eq!(cursor(&mut app), 0);
}

#[test]
fn the_mouse_command_switches_it_and_says_what_it_takes() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    for c in ":mouse off\n".chars() {
        key(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    assert!(!app.config.mouse);
    assert!(!click(&mut app, 10, 4));
    assert!(!right_click(&mut app, 10, 4));
    for c in ":mouse maybe\n".chars() {
        key(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("mouse on or mouse off"), "{screen}");
}

#[test]
fn a_double_click_near_the_edge_of_a_long_list_hits_the_same_row_twice() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    // Eight lines: the list is shorter than the six rows plus the chrome, so the margin would scroll it.
    settle(&mut app, 80, 9);
    let list = app.pointer.map.list.expect("the list was drawn");
    assert!(list.count > usize::from(list.area.height), "the list is longer than its room");
    let last = list.area.y + list.area.height - 1;
    // A busy computer may draw slowly between the two clicks.
    app.config.double_click = 60_000;
    assert!(click(&mut app, 10, last));
    let (cursor_then, top_then) = (cursor(&mut app), app.page().top);
    settle(&mut app, 80, 9);
    assert_eq!(app.page().top, top_then, "a click does not scroll the list under the pointer");
    assert!(click(&mut app, 10, last));
    assert_eq!(cursor(&mut app), cursor_then, "the second click lands on the row of the first");
    common::wait(&mut app, "the double click plays", |app| app.now.playing);
}

#[test]
fn a_click_cancels_the_rating_prompt() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    key(&mut app, KeyCode::Char('*'));
    assert!(app.rating_waits());
    assert!(click(&mut app, 10, 3));
    assert!(!app.rating_waits());
}

#[test]
fn a_right_click_opens_the_menu_at_the_pointer_inside_the_window() {
    let _turn = turn();
    let mut app = app(true, true);
    tracks(&mut app);
    assert!(right_click(&mut app, 10, 4));
    assert_eq!(cursor(&mut app), 3);
    assert!(app.menu.is_some());
    assert_eq!(app.menu.as_ref().unwrap().at, Some((10, 4)));
    settle(&mut app, 80, 24);
    let area = app.pointer.menu_area.expect("menu was drawn");
    assert_eq!((area.x, area.y), (10, 4));

    // Close by clicking outside the menu.
    assert!(click(&mut app, 0, 1));
    assert!(app.menu.is_none());

    // Near the right/bottom edge of the list: clamped inside the list area.
    let list = app.pointer.map.list.expect("list was drawn");
    let list_right = list.area.x + list.area.width;
    let list_bottom = list.area.y + list.area.height;
    let edge_x = list_right.saturating_sub(1);
    let edge_y = list.area.y + 4;
    assert!(right_click(&mut app, edge_x, edge_y));
    settle(&mut app, 80, 24);
    let clamped = app.pointer.menu_area.expect("clamped menu was drawn");
    assert!(clamped.x + clamped.width <= list_right, "{clamped:?} vs {list:?}");
    assert!(clamped.y + clamped.height <= list_bottom, "{clamped:?} vs {list:?}");

    // Clicking on the border does not close it.
    assert!(click(&mut app, clamped.x, clamped.y));
    assert!(app.menu.is_some());

    // Wheel moves inside the menu.
    wheel(&mut app, MouseEventKind::ScrollDown, 1);
    assert!(app.menu.as_ref().unwrap().cursor > 0);
    wheel(&mut app, MouseEventKind::ScrollUp, 1);
    assert_eq!(app.menu.as_ref().unwrap().cursor, 0);

    // Left-clicking the first entry ("Play now") runs it and closes the menu.
    let inside = app.pointer.menu_inside.expect("menu inside was drawn");
    assert!(click(&mut app, inside.x + 1, inside.y));
    assert!(app.menu.is_none());
    common::wait(&mut app, "menu click plays the row", |app| app.now.playing);
}
