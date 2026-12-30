//! Consistent play key (`y`), navigation keys (arrows, Page Up/Down, Home/End,
//! Tab/BackTab), picker paging, and live playlist refresh across lists (#291).

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) });
    }
}

fn set_keymap(keymap: &str) {
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.keymap", keymap);
    api.remember_preference("ui.keys.own", "{}");
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
}

fn go_tab(app: &mut App, expected: Screen) {
    for _ in 0..8 {
        if app.tabs.current().screen == expected {
            break;
        }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    assert_eq!(app.tabs.current().screen, expected);
    wait(app, "tab loaded", |a| a.tabs.current().screen == expected && !a.busy());
}

fn add_smart(app: &mut App) {
    let rules = r#"{"version":1,"root":{"match_mode":"all","rules":[{"kind":"condition","field":"artist","op":"is","value":{"type":"text","value":"Anna Bell"}}]},"sort":{"field":"title"}}"#;
    let said: serde_json::Value = serde_json::from_str(&app.api.save_smart_list(0, "Anna only", "", rules)).unwrap();
    assert_eq!(said["error"], "", "{said}");
}

fn seed_lists(app: &mut App) {
    typed(app, "\n");
    settle(app, 80, 24);
    typed(app, "jP");
    settle(app, 80, 24);
    typed(app, "Evening\n");
    settle(app, 80, 24);
    typed(app, "\u{1b}");
    add_smart(app);
    typed(app, ":playlists\n");
    settle(app, 80, 24);
}

#[test]
fn y_plays_playlist_smart_album_and_artist_and_stands_in_the_key_line() {
    let _turn = turn();
    set_keymap("vi");
    let mut app = app(true, false);
    assert!(!app.config.enter_plays, "default is enter open");

    // Albums: key line shows y play, and y plays the first album without opening it.
    let albums_screen = settle(&mut app, 100, 24);
    assert_eq!(app.tabs.current().screen, Screen::Albums);
    assert!(albums_screen.contains("y play"), "{albums_screen}");
    key(&mut app, KeyCode::Char('y'));
    wait(&mut app, "album plays via y", |app| app.now.playing && app.now.title == "Dew");
    assert_eq!(app.tabs.current().screen, Screen::Albums);

    // Artists: key line shows y play, and y plays the artist's songs without opening the page.
    go_tab(&mut app, Screen::Artists);
    let artists_screen = settle(&mut app, 100, 24);
    assert!(artists_screen.contains("y play"), "{artists_screen}");
    key(&mut app, KeyCode::Char('y'));
    wait(&mut app, "artist plays via y", |app| app.now.playing);
    assert_eq!(app.tabs.current().screen, Screen::Artists);

    // Playlists (own and smart): key line shows y play, and y plays each from its first song.
    seed_lists(&mut app);
    let pl_screen = settle(&mut app, 100, 24);
    assert!(pl_screen.contains("y play"), "{pl_screen}");
    key(&mut app, KeyCode::Char('y'));
    wait(&mut app, "own playlist plays via y", |app| app.now.playing && app.now.title == "Gate");
    assert_eq!(app.tabs.current().screen, Screen::PlaylistManager);

    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char('y'));
    wait(&mut app, "smart playlist plays via y", |app| app.now.playing && app.now.title == "Dew");
    assert_eq!(app.tabs.current().screen, Screen::PlaylistManager);

    // Search: key line shows y play, and y plays a found playlist.
    typed(&mut app, "/Evening\n");
    let search_screen = settle(&mut app, 100, 24);
    assert!(search_screen.contains("y play"), "{search_screen}");
    let mut found_playlist = false;
    for at in 0..app.page().rows.len() {
        if matches!(app.item(at), Some(Item::Playlist { .. })) {
            app.page().cursor = at;
            found_playlist = true;
            break;
        }
    }
    assert!(found_playlist, "expected Evening playlist in search results");
    key(&mut app, KeyCode::Char('y'));
    wait(&mut app, "found playlist plays via y", |app| app.now.playing && app.now.title == "Gate");
    assert_eq!(app.tabs.current().screen, Screen::Search);

    // Home (lines and shelves): key line shows y play.
    go_tab(&mut app, Screen::Home);
    settle(&mut app, 100, 24);
    assert!(app.hints().contains("y play"), "home hints: {}", app.hints());
}

#[test]
fn arrows_page_home_end_work_across_lists_and_keymaps() {
    let _turn = turn();
    for keymap in ["vi", "default", "letters"] {
        set_keymap(keymap);
        let mut app = app(true, false);
        for (label, expected) in [("tracks", Screen::Tracks), ("albums", Screen::Albums), ("artists", Screen::Artists)] {
            go_tab(&mut app, expected);
            settle(&mut app, 80, 10);
            let len = app.page().rows.len();
            if len == 0 {
                continue;
            }
            let last = len - 1;
            key(&mut app, KeyCode::End);
            assert_eq!(app.page().cursor, last, "{keymap} {label}: End");
            key(&mut app, KeyCode::Home);
            assert_eq!(app.page().cursor, 0, "{keymap} {label}: Home");
            key(&mut app, KeyCode::Down);
            let after_down = app.page().cursor;
            if len > 1 {
                assert_eq!(after_down, 1, "{keymap} {label}: Down");
            }
            key(&mut app, KeyCode::Up);
            assert_eq!(app.page().cursor, 0, "{keymap} {label}: Up");
            key(&mut app, KeyCode::PageDown);
            assert!(app.page().cursor <= last, "{keymap} {label}: PageDown bounds");
            key(&mut app, KeyCode::PageUp);
            assert_eq!(app.page().cursor, 0, "{keymap} {label}: PageUp");
        }
    }
}

#[test]
fn tab_and_backtab_jump_between_groups_in_search() {
    let _turn = turn();
    set_keymap("vi");
    let mut app = app(true, false);
    seed_lists(&mut app);
    typed(&mut app, "/Anna\n");
    settle(&mut app, 80, 24);
    let heads: Vec<usize> = match &app.page().rows {
        Rows::Mixed(items) => items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Heading(_))).map(|(at, _)| at).collect(),
        _ => Vec::new(),
    };
    assert!(heads.len() >= 2, "need at least two groups in search results, got {heads:?}");
    app.page().cursor = 0;
    key(&mut app, KeyCode::Tab);
    let first_jump = app.page().cursor;
    assert!(heads.contains(&first_jump) || first_jump > 0, "Tab moved to {first_jump} (heads={heads:?})");
    key(&mut app, KeyCode::Tab);
    let second_jump = app.page().cursor;
    assert!(second_jump > first_jump, "second Tab moved from {first_jump} to {second_jump} (heads={heads:?})");
    app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    let back = app.page().cursor;
    assert!(back < second_jump, "BackTab moved back from {second_jump} to {back} (heads={heads:?})");
}

#[test]
fn playlist_picker_supports_page_home_and_end() {
    let _turn = turn();
    set_keymap("vi");
    let mut app = app(true, false);
    for i in 0..14 {
        typed(&mut app, &format!(":playlist new List {i:02}\n"));
    }
    typed(&mut app, "\n");
    settle(&mut app, 80, 10);
    typed(&mut app, "P");
    settle(&mut app, 80, 10);
    let picker = app.picker.as_ref().expect("picker open").0.rows().len();
    assert!(picker >= 14, "expected at least 14 picker rows, got {picker}");
    key(&mut app, KeyCode::End);
    assert_eq!(app.picker.as_ref().unwrap().0.cursor(), picker - 1);
    key(&mut app, KeyCode::Home);
    assert_eq!(app.picker.as_ref().unwrap().0.cursor(), 0);
    key(&mut app, KeyCode::PageDown);
    let paged = app.picker.as_ref().unwrap().0.cursor();
    assert!(paged > 0 && paged < picker, "PageDown cursor={paged}");
    key(&mut app, KeyCode::PageUp);
    assert_eq!(app.picker.as_ref().unwrap().0.cursor(), 0);
    key(&mut app, KeyCode::Esc);
    assert!(app.picker.is_none());
}

#[test]
fn open_playlists_list_refreshes_when_another_program_adds_a_playlist() {
    let _turn = turn();
    set_keymap("vi");
    let mut app = app(true, false);
    typed(&mut app, ":playlist new First\n:playlists\n");
    let before = settle(&mut app, 80, 24);
    assert!(before.contains("First"), "{before}");
    assert!(!before.contains("FromElsewhere"), "{before}");

    // Idle tick must not request a redraw.
    assert!(!app.tick(), "idle tick requested redraw");

    // Simulate another program writing directly through a second facade handle on the same DB.
    let mut other = chiltuipa::services::new_facade();
    let created = other.create_playlist("FromElsewhere");
    assert!(created.is_some(), "second facade created playlist");
    drop(other);

    // Wait past the 1-second refresh interval.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(app.tick(), "open playlist manager should notice playlist made elsewhere");
    let after = settle(&mut app, 80, 24);
    assert!(after.contains("First") && after.contains("FromElsewhere"), "{after}");
}
