//! A folder added with `:add` says when it is done, and is drawn then, without a key.

mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

fn type_line(app: &mut chiltuipa::app::App, text: &str) {
    for c in format!(":{text}").chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

#[test]
fn the_bar_stops_saying_reading_when_the_folder_is_read_and_redraws_by_itself() {
    let turn = turn();
    let mut app = app(true, false);
    let more = turn.join("more-music");
    common::library(&more);
    type_line(&mut app, &format!("add {}", more.display()));
    assert!(app.notice.starts_with("Reading"), "{:?}", app.notice);
    // What the window's loop does with no key: tick, and draw when told to.
    let until = Instant::now() + Duration::from_secs(30);
    let mut drawn_after_the_end = false;
    while Instant::now() < until {
        let redraw = app.tick();
        if !app.notice.starts_with("Reading") {
            drawn_after_the_end = redraw || drawn_after_the_end;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!app.notice.starts_with("Reading"), "still {:?}", app.notice);
    assert!(app.notice.starts_with("Finished reading"), "{:?}", app.notice);
    assert!(drawn_after_the_end, "the end of the scan did not ask for a redraw");
    // And the screen says it.
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("Finished reading"), "{screen}");
}
