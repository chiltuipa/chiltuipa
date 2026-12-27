//! The information page while the outside service is slow: the service here accepts a connection and never
//! answers, as a network that has gone quiet does. What the listener's own library holds about the track
//! has to stand on the page at once; only what comes from outside may wait.

mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[test]
fn the_tags_of_a_file_stand_on_the_page_while_the_internet_says_nothing() {
    // A proxy that takes every connection and never says a word; Chilpa's look-ups go through it.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = silent.local_addr().unwrap();
    let held = std::thread::spawn(move || {
        let mut kept = Vec::new();
        for stream in silent.incoming().flatten() {
            kept.push(stream);
        }
    });
    for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(name, format!("http://{address}"));
    }
    std::env::remove_var("NO_PROXY");
    std::env::remove_var("no_proxy");
    let _turn = turn();
    let mut app = app(false, false);
    for c in "gtgt".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    settle(&mut app, 80, 24);
    for c in "j:info\n".chars() {
        let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
    let start = Instant::now();
    let shown = |app: &chiltuipa::app::App| app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(k, v)| k.trim() == "Title" && v == "Gate"));
    while !shown(&app) {
        app.tick();
        assert!(start.elapsed() < Duration::from_secs(3), "after 3 s the page still lacks the tags of Gate: {:?}", app.sheet.as_ref().map(|s| &s.lines));
        std::thread::sleep(Duration::from_millis(20));
    }
    let lines = &app.sheet.as_ref().unwrap().lines;
    assert!(lines.iter().any(|(k, v)| k.trim() == "Artist" && v == "Anna Bell"), "{lines:?}");
    assert!(lines.iter().any(|(_, v)| v.starts_with("Fetching more")), "the page says the rest is still coming: {lines:?}");
    let _ = held;
}
