//! The home page as the first page, on ratatui's test backend over a real
//! facade and library: what it shows, what Enter does, that the choice of
//! Chilpa decides the sections, and that an idle page is not redrawn.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, text, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// Opens with the home page, which is what a profile with no setting gets.
fn home(color: bool) -> App {
    let config = chiltuipa::config::Config::path().expect("a config folder");
    // What these tests count is the library's own sections; Discover has tests/home_discover.rs.
    std::fs::write(config, "ui.home.discover = off\n").unwrap();
    app(color, false)
}

/// The rows of the page as plain lines: a heading, an album or a track each.
fn lines(app: &mut App) -> Vec<String> {
    let Rows::Mixed(items) = &app.page().rows else { panic!("the page has no rows") };
    items.iter().map(|item| match item {
        Item::Heading(title) => format!("# {title}"),
        Item::Album(album) => format!("album {}", album.title),
        Item::Track { row, .. } => format!("track {}", row.title),
        _ => "other".to_string(),
    }).collect()
}

const EXPECT_FIRST: [&str; 6] = ["# Recently added", "album Morning Field", "album Stones", "# Playlists of the week", "other", "other"];
const EXPECT_ONE: [&str; 5] = ["# Recently added", "album Morning Field", "# Playlists of the week", "other", "other"];

fn shows(screen: &str, words: &[&str]) {
    for word in words {
        assert!(screen.contains(word), "{word:?} is not on\n{screen}");
    }
}

#[test]
fn the_program_opens_on_the_home_page_with_what_came_in() {
    let _turn = turn();
    let mut app = home(true);
    assert_eq!(app.tabs.current().screen, Screen::Home);
    let screen = settle(&mut app, 80, 24);
    // Nothing was played in this library, so there is no section of plays and no empty heading.
    shows(&screen, &["Home", "Albums", "Recently added", "Morning Field", "Stones", "Anna Bell"]);
    assert!(!screen.contains("Recently played") && !screen.contains("Most played"), "{screen}");
    // The cursor is on the first album, not on the heading.
    assert_eq!(app.page().cursor, 1);
    assert!(matches!(app.item(1), Some(Item::Album(_))));
    assert_eq!(lines(&mut app), EXPECT_FIRST);
}

#[test]
fn it_works_from_80_by_24_down_to_a_narrow_pane_and_in_plain_mode() {
    let _turn = turn();
    for (colour, width, height) in [(false, 80, 24), (false, 40, 12), (true, 30, 8)] {
        let mut app = home(colour);
        let screen = settle(&mut app, width, height);
        shows(&screen, &["Recently added", "Morning Field"]);
    }
}

#[test]
fn enter_opens_the_album_under_the_cursor_and_escape_comes_back_to_the_same_row() {
    let _turn = turn();
    let mut app = home(false);
    settle(&mut app, 80, 24);
    press(&mut app, "j");
    let on = app.page().cursor;
    let Some(Item::Album(album)) = app.item(on) else { panic!("the cursor is not on an album") };
    press(&mut app, "\n");
    assert_eq!(app.tabs.current().screen, Screen::Album);
    assert_eq!(app.tabs.current().id, album.id);
    shows(&settle(&mut app, 80, 24), &[&album.title, " 1  "]);
    app.run("nav.back", &serde_json::Value::Null);
    assert_eq!(app.tabs.current().screen, Screen::Home);
    settle(&mut app, 80, 24);
    assert_eq!(app.page().cursor, on, "the cursor is where it was");
}

#[test]
fn the_cursor_of_the_terminal_is_on_the_selected_row() {
    let _turn = turn();
    let mut app = home(false);
    settle(&mut app, 80, 24);
    for _ in 0..2 {
        let mut screen = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let at = screen.get_cursor_position().unwrap();
        let rows = text(screen.backend());
        let line = rows.lines().nth(usize::from(at.y)).unwrap();
        let cursor = app.page().cursor;
        let Some(Item::Album(album)) = app.item(cursor) else { panic!("not on an album") };
        assert!(line.contains(&album.title), "the cursor is on {line:?}, not on {}", album.title);
        press(&mut app, "j");
    }
}

#[test]
fn the_choice_of_chilpa_decides_the_sections_and_their_size() {
    let _turn = turn();
    let mut app = home(false);
    // Desktop Chilpa keeps its choice here; the page only reads it.
    let kept = r#"[{"id":"library.recentlyAdded","enabled":true,"size":1,"mode":""}]"#;
    app.api.remember_preference(chilpa_chiltuipa_home::PREFERENCE, kept);
    drop(app);
    let mut app = app_again();
    assert_eq!(lines(&mut app), EXPECT_ONE, "one heading and one row of size 1");
    assert_eq!(app.api.preference(chilpa_chiltuipa_home::PREFERENCE).as_deref(), Some(kept), "the choice was not written to");
    // Everything off: the page says so, in words.
    let off = r#"[{"id":"library.recentlyAdded","enabled":false,"size":0,"mode":""},{"id":"library.recentlyPlayed","enabled":false,"size":0,"mode":""},{"id":"library.mostPlayed","enabled":false,"size":0,"mode":""},{"id":"library.weekly","enabled":false,"size":0,"mode":""},{"id":"library.recentPlaylists","enabled":false,"size":0,"mode":""}]"#;
    app.api.remember_preference(chilpa_chiltuipa_home::PREFERENCE, off);
    drop(app);
    let mut app = app_again();
    let screen = settle(&mut app, 80, 24);
    assert_eq!(screen.lines().nth(1).map(str::trim), Some("Nothing here"), "all sections off is the choice, not an empty library:\n{screen}");
    assert!(!screen.contains("No music yet"), "{screen}");
}

#[test]
fn a_library_with_music_and_no_home_rows_does_not_ask_to_choose_a_way() {
    let _turn = turn();
    let mut app = home(false);
    // Nothing has been played, so these two sections have no rows; Recently added would fill the page.
    let kept = r#"[{"id":"library.recentlyPlayed","enabled":true,"size":10,"mode":""},{"id":"library.mostPlayed","enabled":true,"size":10,"mode":""},{"id":"library.recentlyAdded","enabled":false,"size":0,"mode":""},{"id":"library.weekly","enabled":false,"size":0,"mode":""},{"id":"library.recentPlaylists","enabled":false,"size":0,"mode":""}]"#;
    app.api.remember_preference(chilpa_chiltuipa_home::PREFERENCE, kept);
    drop(app);
    let mut app = app_again();
    let screen = settle(&mut app, 80, 24);
    assert!(!app.library_empty(), "{screen}");
    assert!(!app.home_begin(), "{screen}");
    assert!(!screen.contains("Choose a way to begin"), "a library with music is not a first start:\n{screen}");
    assert!(!screen.contains("No music yet"), "{screen}");
    assert!(screen.contains("Nothing here"), "{screen}");
}

fn app_again() -> App {
    let mut app = app(false, false);
    settle(&mut app, 80, 24);
    app
}

#[test]
fn an_idle_page_is_not_redrawn() {
    let _turn = turn();
    let mut app = home(false);
    settle(&mut app, 80, 24);
    // The first answers of the sections may still be on their way; once they are in, it is quiet.
    // Every answer of a section comes from one read that was asked for when the page opened,
    // and a read that is slow on a busy machine still lands within a second of the last one.
    // Quiet for a whole second first: on a busy machine an answer may land late.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut quiet = std::time::Instant::now();
    while quiet.elapsed() < std::time::Duration::from_secs(1) {
        if app.tick() {
            quiet = std::time::Instant::now();
        }
        assert!(std::time::Instant::now() < until, "the page never settled");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for _ in 0..5 {
        assert!(!app.tick(), "the page changed with nothing happening");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn the_home_page_is_not_the_first_page_when_the_albums_were_chosen() {
    let _turn = turn();
    let mut app = app(false, false);
    assert_eq!(app.tabs.current().screen, Screen::Albums);
    press(&mut app, "gT");
    assert_eq!(app.tabs.current().screen, Screen::Home, "the home page is still a tab");
    shows(&settle(&mut app, 80, 24), &["Recently added"]);
}

#[test]
fn the_first_page_can_be_chosen_with_a_command_and_is_kept_in_the_own_config() {
    let _turn = turn();
    let mut app = app(false, false);
    let own = chiltuipa::config::Config::path().expect("a config folder");
    for (typed, kept, said) in [
        ("start home", "start = home", "The program opens on the home page next time"),
        ("start albums", "start = albums", "The program opens on the albums page next time"),
    ] {
        for step in [":", typed, "\n"] {
            press(&mut app, step);
        }
        settle(&mut app, 80, 24);
        assert_eq!(app.notice, said);
        let text = std::fs::read_to_string(&own).unwrap();
        assert!(text.lines().any(|l| l == kept), "{typed}: {text}");
    }
    for step in [":", "start left", "\n"] {
        press(&mut app, step);
    }
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("start home or start albums"), "{screen}");
    assert!(std::fs::read_to_string(&own).unwrap().lines().any(|l| l == "start = albums"), "a wrong word changed the choice");
}
