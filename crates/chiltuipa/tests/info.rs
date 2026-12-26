//! The information page over a real facade and library: `:info` and the track menu, the rows
//! real tags give, a file that is gone, and closing the page while it is still filling in.

mod common;

use chiltuipa::app::App;
use common::{settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

const TITLE: &str = "Track and album information";
const LOADING: &str = "Fetching more about it from the internet…";

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// The app with MusicBrainz switched off: these tests are about the rows of the files and must not wait for, or
/// be limited by, an outside service (a slow one is tests/info_slow.rs). The facade still reads on its own thread.
fn app(color: bool, art: bool) -> App {
    let mut app = common::app(color, art);
    assert!(app.api.adjust("integrations.musicbrainz.enabled", "false"));
    // Switching a service off is itself a change that Chilpa settles on its own threads; let it land before the test looks.
    let (start, mut last) = (Instant::now(), Instant::now());
    while last.elapsed() < Duration::from_millis(1500) {
        assert!(start.elapsed() < Duration::from_secs(20), "the program never becomes quiet");
        if app.tick() {
            last = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    app
}

/// The Tracks list with the cursor on row `n` (0 is Dew, 1 Gate, 2 Lantern, 3 Lark, 4 Moss, 5 Rain).
fn to_track(app: &mut App, n: usize) {
    press(app, "gtgt");
    settle(app, 80, 24);
    press(app, &"j".repeat(n));
    settle(app, 80, 24);
    assert_eq!(app.page().cursor, n);
}

fn lines(app: &App) -> Vec<(String, String)> {
    app.sheet.as_ref().map(|s| s.lines.clone()).unwrap_or_default()
}

fn has(app: &App, key: &str, value: &str) -> bool {
    lines(app).iter().any(|(k, v)| k.trim() == key && v == value)
}

/// The menu of the track under the cursor, and its last entry (Information).
fn menu_information(app: &mut App) {
    press(app, "o");
    let menu = app.menu.as_ref().expect("the track menu");
    assert_eq!(menu.entries.last().map(|(act, text)| (act.as_str(), text.as_str())), Some(("info", "Information")));
    press(app, &"j".repeat(menu.entries.len()));
    press(app, "\n");
    assert!(app.menu.is_none());
}

#[test]
fn info_with_nothing_chosen_gives_the_notice_and_no_sheet() {
    let _turn = turn();
    let mut app = app(false, false);
    assert!(app.now.path.is_empty());
    press(&mut app, ":info\n");
    let screen = settle(&mut app, 100, 30);
    assert!(app.sheet.is_none(), "{screen}");
    assert_eq!(app.notice, "Nothing to show information about");
    assert!(screen.contains("Nothing to show information about"), "{screen}");
}

#[test]
fn info_shows_real_tags_as_rows_and_closes_with_escape() {
    let _turn = turn();
    let mut app = app(false, false);
    settle(&mut app, 80, 24);
    press(&mut app, "gtgt");
    settle(&mut app, 80, 24);
    press(&mut app, ":info\n");
    assert_eq!(app.sheet.as_ref().map(|s| s.title.as_str()), Some(TITLE));
    // The track and its album are two answers of the facade, each with a thread of its own: the tags can stand on the page
    // while the other half is still being fetched, and the page says so until both are there.
    wait(&mut app, "the tags of Dew and the end of the fetching", |app| has(app, "Title", "Dew") && !lines(app).iter().any(|(_, v)| v == LOADING));
    for (key, value) in [("Title", "Dew"), ("Artist", "Anna Bell"), ("Album", "Morning Field"), ("Release date", "2020"), ("Format", "WAV"), ("Sample rate", "44.1 kHz")] {
        assert!(has(&app, key, value), "{key}: {value} is not in {:?}", lines(&app));
    }
    assert!(lines(&app).iter().any(|(k, v)| k.is_empty() && v == "Track"));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains(TITLE) && screen.lines().any(|l| l.contains("Title") && l.contains("Dew")), "{screen}");
    press(&mut app, "\u{1b}");
    let screen = settle(&mut app, 100, 30);
    assert!(app.sheet.is_none() && !screen.contains(TITLE), "{screen}");
}

#[test]
fn the_track_menu_opens_the_page_for_the_track_under_the_cursor() {
    let _turn = turn();
    let mut app = app(false, false);
    to_track(&mut app, 1);
    menu_information(&mut app);
    assert_eq!(app.sheet.as_ref().map(|s| s.title.as_str()), Some(TITLE));
    wait(&mut app, "the tags of Gate", |app| has(app, "Title", "Gate"));
    assert!(has(&app, "Artist", "Anna Bell"), "{:?}", lines(&app));
}

/// Puts a music file back when the test ends, also when it fails.
struct Moved(std::path::PathBuf, std::path::PathBuf);
impl Drop for Moved {
    fn drop(&mut self) {
        let _ = std::fs::rename(&self.1, &self.0);
    }
}

#[test]
fn a_file_that_is_gone_is_said_and_the_page_still_opens() {
    let turn = turn();
    let file = turn.join("music/Anna Bell/Morning Field/3 Lark.wav");
    let mut app = app(false, false);
    to_track(&mut app, 3);
    let _back = Moved(file.clone(), file.with_extension("moved"));
    std::fs::rename(&file, file.with_extension("moved")).unwrap();
    menu_information(&mut app);
    // The title stands there at once; the File row comes with the facade's own answer.
    wait(&mut app, "the File row of Lark", |app| lines(app).iter().any(|(k, _)| k.trim() == "File"));
    let file_row = lines(&app).into_iter().find(|(k, _)| k.trim() == "File").expect("a File row");
    // The note comes first, so a long path cannot cut it off.
    assert!(file_row.1.starts_with("Not found on disk: /"), "{file_row:?}");
}

#[test]
fn closing_while_it_is_loading_asks_and_draws_nothing_more() {
    let _turn = turn();
    let mut app = app(false, false);
    // A track no other test of this program opens, so that nothing is known of it yet.
    to_track(&mut app, 4);
    let cursor = app.page().cursor;
    let Some(chiltuipa::app::Item::Track { row, .. }) = app.item(cursor) else { panic!("a track row") };
    press(&mut app, ":info\n");
    // The first answer is the loading one: its row says so, and the page names the track as the list does (tests/info_slow.rs).
    assert!(lines(&app).iter().any(|(k, v)| k == " " && v == LOADING), "{:?}", lines(&app));
    assert!(has(&app, "Title", "Moss"));
    assert!(!has(&app, "Format", "WAV"), "the rest is not known yet: {:?}", lines(&app));
    press(&mut app, "\u{1b}");
    assert!(app.sheet.is_none());
    // The reading of the closed page goes on to its end on its own thread, and its end is one more change; how long it
    // takes depends on the machine, so the quiet is measured from there and not from a guess.
    let until = Instant::now() + Duration::from_secs(20);
    while app.api.track_about(&row.path).contains("\"loading\":true") || app.api.album_about(&row.path).contains("\"loading\":true") {
        app.tick();
        assert!(Instant::now() < until, "the reading of the closed page never ends");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Something else may still arrive (a cover, the marks). Once the program was quiet for half a second nothing may change any more.
    let (start, mut last) = (Instant::now(), Instant::now());
    while last.elapsed() < Duration::from_millis(500) {
        assert!(start.elapsed() < Duration::from_secs(20), "the program never becomes quiet");
        if app.tick() {
            last = Instant::now();
        }
        assert!(app.sheet.is_none(), "the page came back");
        std::thread::sleep(Duration::from_millis(50));
    }
    for _ in 0..40 {
        assert!(!app.tick(), "a tick redrew after the page was closed");
        assert!(app.sheet.is_none(), "the page came back");
        std::thread::sleep(Duration::from_millis(50));
    }
}
