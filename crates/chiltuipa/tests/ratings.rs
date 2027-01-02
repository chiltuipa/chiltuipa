//! Stars and hearts as a listener meets them: keys on a track row, on what
//! plays, and what the lists and the notice line say afterwards. The rating
//! is read back from Chilpa, and the music file is compared byte for byte.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn screen(app: &mut App) -> String {
    settle(app, 80, 24)
}

/// The line of the screen with `word` in it.
fn line_of(screen: &str, word: &str) -> String {
    screen.lines().find(|line| line.contains(word)).unwrap_or_else(|| panic!("{word:?} is not on\n{screen}")).to_string()
}

/// The stars the library holds for the track with this title.
fn stars_of(app: &mut App, title: &str) -> i32 {
    let row = app.api.track_rows(&(1..=6).collect::<Vec<_>>()).into_iter().flatten().find(|row| row.title == title).expect("the track");
    app.api.marks().expect("marks").stars("track", row.id)
}

#[test]
fn a_number_key_rates_the_track_under_the_cursor_and_the_same_number_clears_it() {
    let turn = turn();
    let root = turn.clone();
    let file = root.join("music/Anna Bell/Morning Field/1 Dew.wav");
    let before = std::fs::read(&file).unwrap();
    let mut app = app(true, false);
    press(&mut app, "\n");
    let page = screen(&mut app);
    assert!(!line_of(&page, "Dew").contains('\u{2605}'), "{page}");

    press(&mut app, "*3");
    let rated = screen(&mut app);
    assert!(rated.contains("3 stars: Dew"), "{rated}");
    assert!(line_of(&rated, " 1  Dew").contains("3\u{2605}"), "{rated}");
    assert!(!line_of(&rated, " 2  Gate").contains('\u{2605}'), "{rated}");
    assert_eq!(stars_of(&mut app, "Dew"), 3);

    press(&mut app, "*3");
    let cleared = screen(&mut app);
    assert!(cleared.contains("Unrated: Dew"), "{cleared}");
    assert!(!line_of(&cleared, " 1  Dew").contains('\u{2605}'), "{cleared}");
    assert_eq!(stars_of(&mut app, "Dew"), 0);

    press(&mut app, "j*1");
    assert!(screen(&mut app).contains("1 star: Gate"), "one star is singular");
    press(&mut app, "*5");
    assert!(line_of(&screen(&mut app), " 2  Gate").contains("5\u{2605}"));
    press(&mut app, "*0");
    let zero = screen(&mut app);
    assert!(zero.contains("Unrated: Gate"), "{zero}");
    assert_eq!(stars_of(&mut app, "Gate"), 0);

    assert_eq!(std::fs::read(&file).unwrap(), before, "a rating is never written into the music file");
}

#[test]
fn a_rating_stays_for_the_next_start() {
    let _turn = turn();
    let mut first = app(true, false);
    press(&mut first, "\n");
    screen(&mut first);
    press(&mut first, "j*4");
    assert!(screen(&mut first).contains("4 stars: Gate"));
    drop(first);
    let mut second = app(true, false);
    press(&mut second, "\n");
    assert!(line_of(&screen(&mut second), " 2  Gate").contains("4\u{2605}"));
}

#[test]
fn off_a_track_row_the_key_rates_what_plays_and_the_transport_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    // Nothing plays and the cursor is on a record: there is nothing to rate.
    press(&mut app, "*2");
    assert!(screen(&mut app).contains("Select a track to rate it"));
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "j\n");
    wait(&mut app, "the second track plays", |app| app.now.playing && app.now.title == "Gate");
    // Back to the list of records: the cursor is not on a track now.
    press(&mut app, "h");
    press(&mut app, "*2");
    let rated = screen(&mut app);
    assert!(rated.contains("2 stars: Gate"), "{rated}");
    assert!(line_of(&rated, "volume").contains("2 stars"), "the transport line says it: {rated}");
    press(&mut app, "*2");
    let cleared = screen(&mut app);
    assert!(!line_of(&cleared, "volume").contains("star"), "{cleared}");
}

#[test]
fn the_heart_is_said_and_shown() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "f");
    let liked = screen(&mut app);
    assert!(liked.contains("Favorite: Dew"), "{liked}");
    assert!(line_of(&liked, " 1  Dew").contains('\u{2665}'), "{liked}");
    press(&mut app, "f");
    let unliked = screen(&mut app);
    assert!(unliked.contains("Not a favorite: Dew"), "{unliked}");
    assert!(!line_of(&unliked, " 1  Dew").contains('\u{2665}'), "{unliked}");
    // Stars and heart together on one row, and the heart of what plays beside the transport.
    press(&mut app, "f*3\n");
    wait(&mut app, "it plays", |app| app.now.playing && app.now.title == "Dew");
    let both = screen(&mut app);
    let row = line_of(&both, " 1  Dew");
    assert!(row.contains("3\u{2605}") && row.contains('\u{2665}'), "{both}");
    assert!(line_of(&both, "volume").contains("3 stars \u{b7} Favorite"), "{both}");
}

#[test]
fn with_ratings_off_nothing_shows_and_the_key_says_why() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "*3");
    assert!(line_of(&screen(&mut app), " 1  Dew").contains("3\u{2605}"));
    press(&mut app, ":set library.ratings false\n");
    let off = screen(&mut app);
    assert!(!line_of(&off, " 1  Dew").contains('\u{2605}'), "{off}");
    press(&mut app, "*4");
    assert!(screen(&mut app).contains("Ratings are turned off in the settings"));
    assert_eq!(stars_of(&mut app, "Dew"), 3, "turning them off keeps what was given, and the key changes nothing");
    press(&mut app, ":set library.ratings true\n");
    assert!(line_of(&screen(&mut app), " 1  Dew").contains("3\u{2605}"), "back as it was");
}

#[test]
fn the_keys_sheet_names_the_rating_keys_and_a_number_there_rates_nothing() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n?");
    let sheet = screen(&mut app);
    assert!(sheet.contains("Keyboard Shortcuts"), "{sheet}");
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    let end = screen(&mut app);
    assert!(end.contains("0-5") && end.contains("the same number again clears it"), "{end}");
    press(&mut app, "*3");
    press(&mut app, "\u{1b}");
    let after = screen(&mut app);
    assert!(!line_of(&after, " 1  Dew").contains('\u{2605}'), "{after}");
    assert_eq!(stars_of(&mut app, "Dew"), 0);
}

#[test]
fn the_keys_sheet_fits_rating_row_at_80_columns_when_quit_stops_music_is_on() {
    let _turn = turn();
    let mut app = app(true, false);
    app.config.quit_stops_music = true;
    press(&mut app, "\n?");
    screen(&mut app);
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    let end = screen(&mut app);
    assert!(end.contains("0-5") && end.contains("the same number again clears it"), "{end}");
}

#[test]
fn where_the_keymap_leaves_the_digits_free_a_lone_digit_rates() {
    let _turn = turn();
    let mut app = app(true, false);
    app.api.keys_command("keymap", "letters");
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "4");
    let rated = screen(&mut app);
    assert!(rated.contains("4 stars: Dew"), "{rated}");
    app.api.keys_command("keymap", "vi");
}

const PROMPT: &str = "0 to 5 stars, Esc cancels";

/// Draws once and gives the screen with the place of the terminal cursor.
fn drawn(app: &mut App) -> (String, (u16, u16)) {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let at = terminal.get_cursor_position().unwrap();
    (common::text(terminal.backend()), (at.x, at.y))
}

#[test]
fn the_star_key_asks_for_a_number_and_escape_cancels_it() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "*");
    assert!(screen(&mut app).contains(PROMPT));
    // Escape only cancels: it does not go back a page and rates nothing.
    press(&mut app, "\u{1b}");
    let dropped = screen(&mut app);
    assert!(!dropped.contains(PROMPT) && dropped.contains(" 1  Dew"), "{dropped}");
    assert_eq!(stars_of(&mut app, "Dew"), 0);
}

#[test]
fn the_star_key_then_a_number_rates_and_the_prompt_goes() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    press(&mut app, "*3");
    let rated = screen(&mut app);
    assert!(rated.contains("3 stars: Dew") && !rated.contains(PROMPT), "{rated}");
    assert_eq!(stars_of(&mut app, "Dew"), 3);
}

#[test]
fn another_key_cancels_the_prompt_and_acts_as_itself() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    let before = app.page().cursor;
    press(&mut app, "*j");
    let after = screen(&mut app);
    assert!(!after.contains(PROMPT), "{after}");
    assert_ne!(app.page().cursor, before, "the key moved the cursor as it does without the star");
    // A number after that is not a rating: the wait is over.
    press(&mut app, "3");
    assert!(!screen(&mut app).contains('\u{2605}'));
    assert_eq!(stars_of(&mut app, "Dew"), 0);
    assert_eq!(stars_of(&mut app, "Gate"), 0);
    // A key that is not a character (an arrow) cancels too.
    press(&mut app, "*");
    app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert!(!screen(&mut app).contains(PROMPT));
}

#[test]
fn the_cursor_stands_on_the_prompt_while_it_waits_and_returns_to_the_row_after() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    screen(&mut app);
    // The name of the output comes from a thread of its own, once, and the source picture revision may move once
    // while Chilpa starts: wait for both and draw them before checking that an idle tick does not redraw.
    wait(&mut app, "the outputs to be listed", |a| a.api.outputs_listed());
    let was = app.pictures_every;
    app.pictures_every = std::time::Duration::ZERO;
    screen(&mut app);
    app.pictures_every = was;
    let (_, on_row) = drawn(&mut app);
    press(&mut app, "*");
    let (waiting, at) = drawn(&mut app);
    let line = waiting.lines().nth(usize::from(at.1)).unwrap();
    assert!(line.contains(PROMPT), "the cursor is on {line:?}\n{waiting}");
    // Nothing is on its way, so an idle tick draws nothing again.
    assert!(!app.tick(), "an idle tick must not redraw");
    press(&mut app, "\u{1b}");
    let (_, back) = drawn(&mut app);
    assert_eq!(back, on_row, "the cursor is on the selected row again");
}

#[test]
fn the_keys_line_names_the_star_key() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    assert!(screen(&mut app).contains("* 0-5 stars"));
}

#[test]
fn the_prompt_comes_first_on_its_line_and_fits_in_40_columns() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    press(&mut app, "\n");
    for width in [40u16, 80] {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        app.tick();
        terminal.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        press(&mut app, "*");
        terminal.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let shown = common::text(terminal.backend());
        assert!(shown.lines().any(|line| line.trim() == PROMPT), "{width}: {shown}");
        press(&mut app, "\u{1b}");
    }
}

#[test]
fn in_the_vi_keymap_a_lone_digit_is_a_count_and_the_star_key_is_free_in_every_keymap() {
    let _turn = turn();
    let mut app = app(true, false);
    for keymap in ["vi", "letters", "default"] {
        app.api.keys_command("keymap", keymap);
        let taken: Vec<_> = chiltuipa::app::key_rows(&app.api.keys_json()).into_iter().filter(|row| row.shown.trim() == "*").collect();
        assert!(taken.is_empty(), "{keymap}: Chilpa binds * to {:?}", taken.iter().map(|row| row.id.clone()).collect::<Vec<_>>());
    }
    app.api.keys_command("keymap", "vi");
    press(&mut app, "\n");
    screen(&mut app);
    let start = app.page().cursor;
    press(&mut app, "3");
    assert!(!screen(&mut app).contains("3 stars"));
    assert_eq!(stars_of(&mut app, "Dew"), 0, "a lone 3 rates nothing in vi");
    press(&mut app, "2j");
    screen(&mut app);
    assert_eq!(app.page().cursor, start + 2, "2j still moves two rows");
    assert_eq!(stars_of(&mut app, "Lark"), 0);
}

#[test]
fn a_rating_set_by_another_program_shows_while_the_window_is_open() {
    let _turn = turn();
    let mut app = app(true, false);
    app.follow_marks_every(std::time::Duration::from_millis(100));
    press(&mut app, "\n");
    let page = screen(&mut app);
    assert!(!line_of(&page, " 1  Dew").contains('\u{2605}'), "{page}");
    // The name of the output comes from a thread of its own, once, and is drawn: the window is idle only after it.
    wait(&mut app, "the name of the output", |a| a.device.0 == "Write to a file");
    // The picture revision of the sources may move once while Chilpa starts, and is then drawn once.
    app.pictures_every = std::time::Duration::ZERO;
    app.tick();
    // Nothing changed: after the interval a tick says nothing is to be drawn again.
    std::thread::sleep(std::time::Duration::from_millis(150));
    app.tick();
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(!app.tick(), "an idle window is not drawn again");
    // The desktop Chilpa rates the track: written through the library, not through this window's keys.
    let id = app.api.track_rows(&(1..=6).collect::<Vec<_>>()).into_iter().flatten().find(|row| row.title == "Dew").expect("the track").id;
    assert!(app.api.rate_as("track", id, 4));
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(app.tick(), "a changed mark is drawn");
    let shown = screen(&mut app);
    assert!(line_of(&shown, " 1  Dew").contains("4\u{2605}"), "{shown}");

    // Heart set by another program shows in the list as well.
    assert!(app.api.set_favorite("track", &id.to_string(), true));
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(app.tick(), "a changed heart is drawn");
    let hearted = screen(&mut app);
    assert!(line_of(&hearted, " 1  Dew").contains('\u{2665}'), "{hearted}");

    // Playing track: marks changed externally update the transport line too.
    press(&mut app, "\n");
    wait(&mut app, "Dew plays", |a| a.now.playing && a.now.title == "Dew");
    let playing = screen(&mut app);
    assert!(line_of(&playing, "volume").contains("4 stars \u{b7} Favorite"), "{playing}");
    assert!(app.api.rate_as("track", id, 2));
    assert!(app.api.set_favorite("track", &id.to_string(), false));
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(app.tick(), "a changed mark on the playing track is drawn");
    let updated = screen(&mut app);
    let transport = line_of(&updated, "volume");
    assert!(transport.contains("2 stars") && !transport.contains("Favorite"), "{updated}");
    assert!(!line_of(&updated, " 1  Dew").contains('\u{2665}'), "{updated}");
}
