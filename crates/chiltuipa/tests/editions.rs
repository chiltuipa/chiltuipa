//! A record in several editions: one line each, and only one is played.

mod common;

use common::{app, editions, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn a_record_in_three_editions_lists_them_best_first_and_opens_one() {
    let _turn = turn_with(editions);
    let mut app = app(true, false);
    settle(&mut app, 100, 30);
    // The albums grid: Morning Field, Elephant, Stones.
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("WAV 24-96 · 3 songs · Elephant [24-96]"), "{screen}");
    assert!(screen.contains("Elephant [CD 16-44.1]") && screen.contains("Elephant [one file]"), "{screen}");
    let best = screen.find("Elephant [24-96]").unwrap();
    assert!(best < screen.find("Elephant [CD 16-44.1]").unwrap(), "{screen}");
    // Enter on one opens that edition alone.
    key(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Seven Nation Army") && !screen.contains("[CD 16-44.1]"), "{screen}");
}
