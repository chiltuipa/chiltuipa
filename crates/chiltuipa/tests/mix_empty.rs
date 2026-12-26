//! Song Swarm with an empty library: a clear message, no mix, no panic.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn nothing(root: &std::path::Path) {
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

#[test]
fn an_empty_library_says_so_and_does_not_panic() {
    let _turn = turn_with(nothing);
    let mut app = app(true, false);
    shows_no_music(&settle(&mut app, 100, 24));
    for keys in ["R", ":swarm\n", ":mix 50\n", ":swarm again\n", ":swarm save\n", "XW"] {
        press(&mut app, keys);
        press(&mut app, "\u{1b}");
        settle(&mut app, 100, 24);
    }
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Put the cursor on a song, a record, an artist or a playlist"), "{screen}");
}

fn shows_no_music(screen: &str) {
    assert!(screen.contains("No music yet"), "{screen}");
}
