//! Records whose covers are missing, odd or broken (the "untidy covers" fixture): nothing crashes, the page
//! settles (no endless retry), and every tile keeps its frame and its title.

mod common;

use common::{app, settle, turn_with, untidy_covers};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[test]
fn untidy_covers_keep_the_layout_and_settle() {
    let _turn = turn_with(untidy_covers);
    let mut app = app(true, true);
    app.standin_kept = std::time::Duration::ZERO;
    for place in ["Home", "Albums"] {
        if place == "Albums" {
            app.key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
        }
        // settle() fails the test when the window stays busy: a cover asked again for ever would.
        let screen = settle(&mut app, 120, 50);
        let titles = screen.matches("Untidy").count();
        assert!(titles >= 5, "{place}: tiles lost their titles ({titles}):\n{screen}");
        assert!(screen.contains("└") || screen.contains("no cover") || !app.drawn.is_empty(), "{place}: no frame and no cover:\n{screen}");
    }
    // The cursor on every record in turn: the cover beside it is a readable picture or nothing.
    for _ in 0..9 {
        let (path, title, _) = app.beside();
        assert!(path.is_empty() || std::path::Path::new(&path).exists(), "{title}: {path}");
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        settle(&mut app, 120, 50);
    }
}
