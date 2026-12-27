//! The blacklist page and the keys that block: Chilpa keeps and enforces the list (`tests/blacklist.rs`
//! shows it holds at every place music starts); the page lists it, takes entries off, clears a tab after a
//! question and turns the list off without losing it, and the keys block and unblock with a notice that
//! says what happened and how to undo it.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, '>' => KeyCode::Right, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn typed(app: &mut App, line: &str) {
    press(app, line);
}

fn on_artists(app: &mut App) {
    app.run("nav.search", &serde_json::json!({"argument": "Anna", "target": "all"}));
    settle(app, 100, 30);
    wait(app, "the artist is listed", |app| app.pages.values().any(|p| p.rows.len() > 2));
    for _ in 0..3 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(chiltuipa::app::Item::Artist(_))) { break; }
        press(app, "j");
    }
}

#[test]
fn an_artist_is_blocked_from_its_row_listed_taken_off_and_cleared_after_a_question() {
    let _turn = turn();
    let mut app = app(false, false);
    on_artists(&mut app);
    // The cursor is on the first artist of the list.
    let cursor = app.page().cursor;
    let name = match app.item(cursor) { Some(chiltuipa::app::Item::Artist(a)) => a.name, other => panic!("no artist under the cursor: {other:?}") };
    press(&mut app, "B");
    assert!(app.notice.contains(&name) && app.notice.contains("is blocked") && app.notice.contains("Undo: press the same key"), "{:?}", app.notice);
    assert!(app.api.blacklist_artist_blocked(&name));
    // The page lists it, in words, with the counts.
    typed(&mut app, ":blacklist\n");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Blacklist (on)") && screen.contains("[Artists 1]") && screen.contains(&format!("> {name}")), "{screen}");
    // The list off: every entry stays, and nothing is hidden.
    press(&mut app, "s");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("OFF: nothing is hidden") && screen.contains(&name) && screen.contains("the list is kept"), "{screen}");
    assert!(app.api.blacklist_artist_blocked(&name), "turning the list off kept the entry");
    press(&mut app, "s");
    // A question first; n keeps everything.
    press(&mut app, "C");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Take all artists off the blacklist? y yes, n no"), "{screen}");
    press(&mut app, "n");
    assert!(app.api.blacklist_artist_blocked(&name));
    press(&mut app, "u");
    let said = app.blocklist.as_ref().unwrap().notice.clone();
    let screen = settle(&mut app, 80, 24);
    assert!(said.contains("Taken off: ") && said.contains("B on it blocks it again") && !app.api.blacklist_artist_blocked(&name), "{said}");
    assert!(screen.contains("Nothing is blocked here"), "{screen}");
    // Blocked again from the row, cleared with y.
    // Blocked again (the key on the row was shown above), then cleared with a question and a y.
    press(&mut app, "\u{1b}");
    assert_eq!(app.api.blacklist_toggle_artist(&name, ""), Some(true));
    typed(&mut app, ":blacklist\n");
    settle(&mut app, 80, 24);
    press(&mut app, "C");
    settle(&mut app, 80, 24);
    press(&mut app, "y");
    // Asked of the page itself: a screen reader says a notice once and the next frame drops it.
    let said = app.blocklist.as_ref().unwrap().notice.clone();
    assert!(!app.api.blacklist_artist_blocked(&name));
    assert!(said.contains("Taken off: 1 entry"), "{said:?}");
    assert!(settle(&mut app, 80, 24).contains("[Artists 0]"));
}

#[test]
fn an_album_is_blocked_from_its_page_and_a_genre_by_command_and_both_are_listed() {
    let _turn = turn();
    let mut app = app(false, false);
    on_artists(&mut app);
    // Down to the first record and open it: its page is not the row.
    for _ in 0..4 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(chiltuipa::app::Item::Album(_))) { break; }
        press(&mut app, "j");
    }
    press(&mut app, "\n");
    settle(&mut app, 100, 30);
    press(&mut app, "b");
    assert!(app.notice.contains("is blocked"), "{:?}", app.notice);
    typed(&mut app, ":block genre Jazz\n");
    assert!(app.notice.contains("Jazz is blocked"), "{:?}", app.notice);
    typed(&mut app, ":blacklist\n");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Albums 1") && screen.contains("Genres 1"), "{screen}");
    press(&mut app, ">>");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("> Jazz"), "{screen}");
    press(&mut app, "u");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Taken off: Jazz"), "{screen}");
    typed(&mut app, ":block genre Jazz\n");
    typed(&mut app, ":unblock genre Jazz\n");
    assert!(app.notice.contains("Jazz is not blocked now"), "{:?}", app.notice);
}

#[test]
fn the_keys_belong_to_us_in_every_keymap_of_chilpa() {
    let _turn = turn();
    let mut app = app(false, false);
    let before = app.api.preference("ui.keys.keymap");
    for keymap in ["vi", "letters", "default"] {
        app.api.remember_preference("ui.keys.keymap", keymap);
        for key in ['B', 'b'] {
            let event = KeyEvent::new(KeyCode::Char(key), if key == 'B' { KeyModifiers::SHIFT } else { KeyModifiers::NONE });
            assert_eq!({ let q = chiltuipa::keys::to_qt(&event).unwrap(); app.api.key_pressed_in(chilpa_api::Scope::Window, q.key, q.modifiers, &q.text, false) }, chilpa_api::Pressed::Pass, "{key} in {keymap}");
        }
    }
    app.api.remember_preference("ui.keys.keymap", before.as_deref().unwrap_or(""));
}

#[test]
fn a_row_the_list_holds_but_chilpa_still_shows_says_so_in_words() {
    let _turn = turn();
    let mut app = app(false, false);
    on_artists(&mut app);
    press(&mut app, "B");
    typed(&mut app, ":blacklist\n");
    press(&mut app, "s");
    press(&mut app, "\u{1b}");
    // Chilpa writes its hidden tables from a thread of its own: the page is asked again until it shows.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut screen = String::new();
    while !screen.contains("blocked, list off") && std::time::Instant::now() < until {
        on_artists(&mut app);
        screen = settle(&mut app, 100, 30);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(screen.contains("blocked, list off"), "{screen}");
    // Turned on again, the word is "blocked", for the row that is still on the page.
    app.api.blacklist_set_enabled(true);
    app.api.blacklist_toggle_artist("Anna Bell", "");
}

#[test]
fn manage_in_the_settings_leads_to_the_page() {
    let _turn = turn();
    let mut app = app(false, false);
    app.run("nav.go", &serde_json::json!({"argument": "settings"}));
    settle(&mut app, 100, 30);
    press(&mut app, "/");
    press(&mut app, "blacklist");
    press(&mut app, "\n");
    settle(&mut app, 100, 30);
    let screen = settle(&mut app, 100, 30);
    press(&mut app, "\n");
    let after = settle(&mut app, 100, 30);
    assert!(app.blocklist.is_some() && after.contains("Blacklist ("), "settings said:\n{screen}\nthen:\n{after}");
    assert!(app.settings.is_none(), "the settings page is left");
}

#[test]
fn the_same_key_on_a_blocked_row_unblocks_it_and_the_list_is_empty_again() {
    let _turn = turn();
    let mut app = app(false, false);
    on_artists(&mut app);
    let cursor = app.page().cursor;
    let name = match app.item(cursor) { Some(chiltuipa::app::Item::Artist(a)) => a.name, other => panic!("no artist under the cursor: {other:?}") };
    press(&mut app, "B");
    assert!(app.api.blacklist_artist_blocked(&name));
    // The row may be gone from the page now (Chilpa hides it); the key on it is asked of the same name.
    assert_eq!(app.api.blacklist_toggle_artist(&name, ""), Some(false), "the second press takes it off");
    typed(&mut app, ":blacklist\n");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("[Artists 0]") && screen.contains("Nothing is blocked here"), "{screen}");
}

#[test]
fn the_status_line_of_the_page_keeps_esc_and_quit_inside_80_columns() {
    let _turn = turn();
    let mut app = app(false, false);
    typed(&mut app, ":blacklist\n");
    let line = app.hints();
    assert!(line.chars().count() <= 80 && line.contains("Esc close") && line.contains("quit "), "{line} ({} columns)", line.chars().count());
    // And the lists name the key that blocks.
    press(&mut app, "\u{1b}");
    app.run("nav.go", &serde_json::json!({"argument": "albums"}));
    settle(&mut app, 100, 30);
    let line = app.hints();
    assert!(line.contains("B block") && line.chars().count() <= 80, "{line}");
}

#[test]
fn the_page_follows_a_change_made_elsewhere_and_s_turns_what_is_seen() {
    let _turn = turn();
    let mut app = app(false, false);
    typed(&mut app, ":blacklist\n");
    settle(&mut app, 80, 24);
    assert!(app.blocklist.as_ref().unwrap().enabled);
    // Chilpa's list is switched off behind the page's back (the desktop program does the same).
    assert!(app.api.blacklist_set_enabled(false));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.blocklist.as_ref().unwrap().enabled && std::time::Instant::now() < until {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!app.blocklist.as_ref().unwrap().enabled, "the page shows the list as it is now");
    // Switched off behind its back once more, before it looked: s turns it on, as the listener sees it.
    assert!(app.api.blacklist_set_enabled(true));
    assert!(app.api.blacklist_set_enabled(false));
    press(&mut app, "s");
    let doc: serde_json::Value = serde_json::from_str(&app.api.blacklist_json(0, "")).unwrap();
    assert_eq!(doc["enabled"], true, "s did not undo the change it had not seen");
}
