//! The four copies of one record: a CD, a Japanese CD without an album
//! artist, a download of two discs at two rates, and a rip at a high rate.

mod common;

use common::{app, copies, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn a_record_in_several_copies_is_one_entry_and_two_discs_are_not_two_copies() {
    let _turn = turn_with(copies);
    let mut app = app(true, false);
    let screen = settle(&mut app, 110, 30);
    assert_eq!(screen.matches("Elephant").count(), 1, "one entry in the grid\n{screen}");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 110, 30);
    // The download, both discs, is one line with its two rates; the others have a line each.
    for line in ["WAV 24-192 + WAV 24-96 · 41 songs · Elephant (HD)", "WAV 16-44.1 · 17 songs · Elephant (Japan)", "WAV 16-44.1 · 14 songs · Elephant (CD)"] {
        assert!(screen.contains(line), "{line}\n{screen}");
    }
    assert_eq!(screen.lines().filter(|l| l.contains(" songs")).count(), 3, "{screen}");
    // Opening the download plays its 41 songs and nothing of the others.
    key(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 110, 60);
    // "Song 27" is a song of the download only; the others stop at 17.
    assert!(screen.contains("Song 27") && !screen.contains("17 songs"), "{screen}");
}
