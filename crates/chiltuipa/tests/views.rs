//! Each view on ratatui's test backend, over a real facade and library.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\t' => KeyCode::Tab, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn shows(screen: &str, words: &[&str]) {
    for word in words {
        assert!(screen.contains(word), "{word:?} is not on\n{screen}");
    }
}

/// The test backend gives a wide sign and then a blank cell.
fn wide(text: &str) -> String {
    text.chars().map(|c| format!("{c} ")).collect::<String>().trim_end().to_string()
}

#[test]
fn the_library_lists_albums_artists_and_tracks() {
    let _turn = turn();
    let mut app = app(true, true);
    let albums = settle(&mut app, 80, 24);
    shows(&albums, &["Albums", "Artists", "Tracks", "Morning Field", "Stones", "Anna Bell", "2020", "Nothing playing"]);
    press(&mut app, "gt");
    shows(&settle(&mut app, 80, 24), &["Anna Bell", "1 album", &wide("夜の庭園")]);
    press(&mut app, "gt");
    shows(&settle(&mut app, 80, 24), &["Dew", "Gate", "Lark", "Moss", "0:30", "WAV"]);
    press(&mut app, "gT");
    press(&mut app, "\n");
    shows(&settle(&mut app, 80, 24), &["Morning Field"]);
    press(&mut app, "h");
    shows(&settle(&mut app, 80, 24), &["1 album"]);
}

#[test]
fn a_record_opens_plays_seeks_and_moves_on() {
    let _turn = turn();
    let mut app = app(true, true);
    press(&mut app, "\n");
    let page = settle(&mut app, 80, 24);
    shows(&page, &[" 1  Dew", " 2  Gate", " 3  Lark"]);
    press(&mut app, "j\n");
    wait(&mut app, "the second track plays", |app| app.now.playing && app.now.title == "Gate" && app.now.seconds >= 1.0);
    let playing = settle(&mut app, 80, 24);
    shows(&playing, &["▶ Gate", "Anna Bell · Morning Field", "WAV", "Unchanged samples", "2/3", "0:30"]);
    assert!(app.now.bit_perfect);

    press(&mut app, " ");
    wait(&mut app, "paused", |app| app.now.paused);
    shows(&settle(&mut app, 80, 24), &["‖ Gate"]);
    press(&mut app, " ");
    press(&mut app, ":seek 20\n");
    wait(&mut app, "sought", |app| app.now.seconds >= 20.0);
    app.run("playback.volumeDown", &serde_json::Value::Null);
    wait(&mut app, "the verdict follows the volume", |app| app.verdict.status == "processed");
    shows(&settle(&mut app, 80, 24), &["volume 95%", "Processing active: Volume"]);
    // By default Back restarts a track that is past its first second.
    press(&mut app, ":set playback.backButton previous\n:vol 100\n:next\n");
    wait(&mut app, "the third track plays", |app| app.now.title == "Lark" && app.now.playing);
    app.run("playback.prev", &serde_json::Value::Null);
    wait(&mut app, "back", |app| app.now.title == "Gate" && app.now.playing);

    press(&mut app, "q");
    shows(&settle(&mut app, 80, 24), &["Queue", "Now playing", "Gate", "Up next", "Lark", "History", "Dew"]);
    press(&mut app, "q");
    press(&mut app, "z");
    shows(&settle(&mut app, 80, 24), &["Gate", "Morning Field", "Unchanged samples"]);
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.immersive);
    press(&mut app, "L");
    shows(&settle(&mut app, 80, 24), &["No lyrics"]);
    app.api.stop();
}

#[test]
fn search_filter_help_and_errors_come_from_the_command_line() {
    let _turn = turn();
    let mut app = app(true, true);
    press(&mut app, "/");
    assert_eq!(app.command.as_ref().unwrap().text, "search ", "vi searches from the command line, as on the desktop");
    press(&mut app, "lantern\n");
    shows(&settle(&mut app, 80, 24), &["Tracks", "Lantern"]);
    press(&mut app, ":filter artist:\"Anna Bell\"\n");
    let left = settle(&mut app, 80, 24);
    shows(&left, &["filter artist:", "Morning Field"]);
    assert!(!left.contains("Stones"), "{left}");
    press(&mut app, ":filter\n");
    shows(&settle(&mut app, 80, 24), &["Stones"]);
    press(&mut app, ":se\t");
    shows(&settle(&mut app, 80, 24), &[":search", ":seek", ":set "]);
    press(&mut app, "\u{1b}:nonsense\n");
    shows(&settle(&mut app, 80, 24), &["Unknown command; enter :help."]);
    press(&mut app, "\u{1b}:help seek\n");
    shows(&settle(&mut app, 80, 24), &[":seek seconds | +seconds | mm:ss"]);
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    press(&mut app, "?");
    shows(&settle(&mut app, 100, 40), &["Keyboard Shortcuts", "Playback", "Play / Pause", "Space", "Volume Up", "Mute / Unmute"]);
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.sheet.is_none());
}

#[test]
fn the_menu_of_a_track_queues_it() {
    let _turn = turn();
    let mut app = app(true, true);
    press(&mut app, "gtgt");
    settle(&mut app, 80, 24);
    press(&mut app, "o");
    shows(&settle(&mut app, 80, 24), &["Play now", "Song Swarm", "Add to queue", "Play next", "Go to album"]);
    press(&mut app, "jj\n");
    settle(&mut app, 80, 24);
    assert!(app.menu.is_none());
    press(&mut app, "q");
    shows(&settle(&mut app, 80, 24), &["Dew"]);
    app.api.stop();
}

#[test]
fn counts_and_jumps_move_the_cursor() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "gtgt");
    settle(&mut app, 80, 24);
    press(&mut app, "3j");
    assert_eq!(app.page().cursor, 3);
    press(&mut app, "G");
    assert_eq!(app.page().cursor, 5);
    press(&mut app, "gg");
    assert_eq!(app.page().cursor, 0);
}

#[test]
fn it_holds_without_color_or_art_and_at_any_size() {
    let _turn = turn();
    for (color, art) in [(true, true), (true, false), (false, false)] {
        let mut app = app(color, art);
        for view in ["", "gt", "gt", "q", "q", "z", "z", "?", "\u{1b}", ":", "\u{1b}"] {
            press(&mut app, view);
            for (width, height) in [(80, 24), (10, 3), (20, 8), (40, 12), (63, 20), (64, 9), (200, 60), (300, 20), (30, 100)] {
                let screen = settle(&mut app, width, height);
                assert_eq!(screen.lines().count(), usize::from(height));
            }
        }
        if !color {
            let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
            screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
            let plain = screen.backend().buffer().content.iter().all(|cell| cell.fg == ratatui::style::Color::Reset && cell.bg == ratatui::style::Color::Reset);
            assert!(plain, "a color got through NO_COLOR");
        }
    }
}

#[test]
fn a_cover_is_drawn_beside_the_list() {
    let _turn = turn();
    let mut app = app(true, true);
    settle(&mut app, 80, 24);
    let (path, at) = app.drawn.first().cloned().expect("a cover");
    assert!(!path.is_empty());
    assert_eq!((at.width, at.height), (30, 15), "square, in cells of 10x20, one row less for the key line");
    assert_eq!(at.right(), 79);
}

fn code(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_line(app: &mut App, text: &str) {
    press(app, ":");
    press(app, text);
    press(app, "\n");
}

#[test]
fn arrow_keys_page_keys_and_home_end_move_in_every_list() {
    let _turn = turn();
    let mut app = app(true, false);
    settle(&mut app, 80, 24);
    press(&mut app, "gtgt");
    settle(&mut app, 80, 24);
    let at = |app: &mut App| app.page().cursor;
    let first = at(&mut app);
    code(&mut app, KeyCode::Down);
    code(&mut app, KeyCode::Down);
    assert_eq!(at(&mut app), first + 2, "Down");
    code(&mut app, KeyCode::Up);
    assert_eq!(at(&mut app), first + 1, "Up");
    code(&mut app, KeyCode::End);
    assert_eq!(at(&mut app), 5, "End");
    code(&mut app, KeyCode::Home);
    assert_eq!(at(&mut app), 0, "Home");
    code(&mut app, KeyCode::PageDown);
    assert_eq!(at(&mut app), 5, "PageDown");
    code(&mut app, KeyCode::PageUp);
    assert_eq!(at(&mut app), 0, "PageUp");
}

#[test]
fn enter_opens_and_escape_and_backspace_go_back() {
    let _turn = turn();
    let mut app = app(true, false);
    let albums = settle(&mut app, 80, 24);
    code(&mut app, KeyCode::Enter);
    let record = settle(&mut app, 80, 24);
    assert_ne!(albums, record);
    code(&mut app, KeyCode::Esc);
    assert_eq!(settle(&mut app, 80, 24), albums);
    code(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    code(&mut app, KeyCode::Backspace);
    assert_eq!(settle(&mut app, 80, 24), albums);
}

#[test]
fn every_way_of_quitting_quits() {
    for line in ["q", "Q", "quit", "q!", "wq", "wq!", "x", "exit"] {
        let _turn = turn();
        let mut app = app(true, false);
        settle(&mut app, 80, 24);
        type_line(&mut app, line);
        assert!(app.quit && !app.quit_player, ":{line} did not close window only");
    }
    for line in ["qa", "QA", "qa!", "qall", "wqa", "xa"] {
        let _turn = turn();
        let mut app = app(true, false);
        settle(&mut app, 80, 24);
        type_line(&mut app, line);
        assert!(app.quit && app.quit_player, ":{line} did not quit everything");
    }
    {
        let _turn = turn();
        let mut app = app(true, false);
        settle(&mut app, 80, 24);
        press(&mut app, "ZZ");
        assert!(app.quit && !app.quit_player, "ZZ did not close window only");
    }
    {
        let _turn = turn();
        let mut app = app(true, false);
        settle(&mut app, 80, 24);
        app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(app.quit && app.quit_player, "Ctrl+Q did not quit everything");
    }
}

#[test]
fn ctrl_c_twice_quits_and_the_first_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    settle(&mut app, 80, 24);
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    app.key(ctrl_c);
    assert!(!app.quit);
    assert!(settle(&mut app, 80, 24).contains("Ctrl+C again"));
    app.key(ctrl_c);
    assert!(app.quit && app.quit_player);
}

#[test]
fn quit_stops_music_setting_changes_key_line_help_and_ctrl_c_wording() {
    let _turn = turn();
    let mut app = app(true, false);
    app.config.quit_stops_music = true;
    settle(&mut app, 80, 24);
    assert!(app.hints().contains("or :q"), "hints: {}", app.hints());
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.notice.contains("or :q") && !app.notice.contains(":qa"), "notice: {}", app.notice);
    press(&mut app, "?");
    settle(&mut app, 80, 24);
    let lines = &app.sheet.as_ref().expect("help sheet").lines;
    assert!(lines.iter().any(|(keys, text)| keys == ":q, :wq, :x, ZZ" && text == "End everything"), "help: {lines:?}");
    assert!(lines.iter().any(|(keys, text)| keys == ":qa, Ctrl+Q, Ctrl+C twice" && text == "End everything"), "help: {lines:?}");
    assert!(!lines.iter().any(|(_, text)| text.contains("Close this window; music keeps playing")), "help: {lines:?}");
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
    let end = settle(&mut app, 80, 24);
    assert!(end.contains("End everything") && end.contains("the same number again clears it"), "{end}");
}

#[test]
fn closing_help_rows_fit_at_80_columns() {
    let _turn = turn();
    let mut app = app(true, false);
    settle(&mut app, 80, 24);
    press(&mut app, "?");
    settle(&mut app, 80, 24);
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
    let end = settle(&mut app, 80, 24);
    if chiltuipa::player::AVAILABLE {
        for expected in [
            "Close this window; music keeps playing",
            "End everything when no other window is open",
            "The player reads it to the end, then ends",
            "End everything: music, player and all windows",
            "Leave the player waiting (even when paused)",
        ] {
            assert!(end.contains(expected), "missing {expected:?} in:\n{end}");
        }
    } else {
        for keys in [":q, :wq, :x, ZZ", ":qa, Ctrl+Q, Ctrl+C twice"] {
            assert!(
                end.lines().any(|line| line.contains(keys) && line.contains("End everything")),
                "missing {keys:?} -> \"End everything\" in:\n{end}",
            );
        }
    }
}

#[test]
fn tabclose_closes_a_tab_and_does_not_quit() {
    let _turn = turn();
    let mut app = app(true, false);
    settle(&mut app, 80, 24);
    press(&mut app, "gt");
    type_line(&mut app, "tabclose");
    assert!(!app.quit);
}

#[test]
fn the_key_line_names_the_way_out_on_every_page_and_can_be_switched_off() {
    let _turn = turn();
    let mut app = app(true, false);
    for page in ["", "gt", "gt"] {
        press(&mut app, page);
        let screen = settle(&mut app, 80, 24);
        assert!(screen.contains("↑↓ move") && screen.contains(":q"), "{screen}");
    }
    type_line(&mut app, "keyline off");
    assert!(!settle(&mut app, 80, 24).contains("↑↓ move"));
    type_line(&mut app, "keyline on");
    assert!(settle(&mut app, 80, 24).contains("↑↓ move"));
}

#[test]
fn the_name_at_the_top_is_chiltuipa_and_a_search_tab_shows_only_the_text() {
    let _turn = turn();
    let mut app = app(true, false);
    let screen = settle(&mut app, 80, 24);
    assert!(screen.lines().next().unwrap().contains("Chiltuipa"), "{screen}");
    press(&mut app, "/");
    press(&mut app, "dew\n");
    let screen = settle(&mut app, 80, 24);
    let top = screen.lines().next().unwrap();
    assert!(top.contains("dew") && !top.contains("all"), "{top}");
}

/// Each of these leaves a track playing and wants a quiet start, whichever runs first.
fn starts_quiet_and_leaves_a_track_playing() {
    let _turn = turn();
    let mut app = app(true, true);
    shows(&settle(&mut app, 80, 24), &["Nothing playing"]);
    press(&mut app, "\n\n");
    wait(&mut app, "a track plays", |app| app.now.playing);
}

#[test]
fn isolation_one_leaves_a_track_playing() {
    starts_quiet_and_leaves_a_track_playing();
}

#[test]
fn isolation_two_leaves_a_track_playing() {
    starts_quiet_and_leaves_a_track_playing();
}

/// Draws once more and gives the terminal cursor, with the rows drawn in reverse (the chosen row, without color).
fn cursor_and_chosen(app: &mut App, width: u16, height: u16) -> ((u16, u16), Vec<u16>) {
    settle(app, width, height);
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let cursor = screen.get_cursor_position().unwrap();
    let buffer = screen.backend().buffer();
    let chosen = (0..height).filter(|&y| buffer[(3, y)].modifier.contains(ratatui::style::Modifier::REVERSED)).collect();
    ((cursor.x, cursor.y), chosen)
}

#[test]
fn the_cursor_sits_on_the_selected_row_so_a_screen_reader_follows_it() {
    let _turn = turn();
    let mut app = app(false, false);
    // The first row, then one down.
    let ((x, y), chosen) = cursor_and_chosen(&mut app, 80, 24);
    assert_eq!(chosen, vec![y], "the cursor is not on the chosen row");
    assert_eq!(x, 2, "the cursor is at the start of the name");
    code(&mut app, KeyCode::Down);
    let (at, chosen) = cursor_and_chosen(&mut app, 80, 24);
    assert_eq!(chosen, vec![at.1], "the cursor did not follow Down");
    assert_eq!(at.1, y + 1);
    // A list that scrolls: the row index is not the item index.
    press(&mut app, "gtgt");
    settle(&mut app, 80, 24);
    code(&mut app, KeyCode::End);
    let (at, chosen) = cursor_and_chosen(&mut app, 40, 9);
    assert_eq!(chosen, vec![at.1], "the cursor is not on the chosen row of a scrolled list");
    assert!(app.page().cursor > usize::from(at.1), "the list did not scroll");
    // The command line wins while it is open.
    press(&mut app, ":");
    let (at, _) = cursor_and_chosen(&mut app, 40, 9);
    assert_eq!(at, (1, 8), "the command line must hold the cursor");
}
