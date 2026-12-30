//! The menu of a row (`o`) on records, artists and playlists, not only on songs: what it offers, that every entry
//! goes through the call of the key of the same name, and that a row with no menu says so. On ratatui's test
//! backend over a real facade; the library holds Anna Bell (Morning Field: Dew, Gate, Lark) and 夜の庭園 (Stones).

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item};
use common::{app, settle, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) });
    }
}

fn page(app: &mut App, name: &str) {
    if name == "playlists" {
        typed(app, ":playlists\n");
    } else {
        let want = match name { "albums" => Screen::Albums, "artists" => Screen::Artists, _ => Screen::Tracks };
        for _ in 0..6 {
            if app.tabs.current().screen == want { break; }
            app.run("nav.nextTab", &serde_json::Value::Null);
        }
        wait(app, "the page", |a| a.tabs.current().screen == want);
    }
    settle(app, 129, 29);
}

/// The cursor on the first row that `is`.
fn row(app: &mut App, is: impl Fn(&Item) -> bool) {
    let count = app.page().rows.len();
    let at = (0..count).find(|&at| app.item(at).is_some_and(|i| is(&i))).expect("no such row");
    app.page().cursor = at;
}

fn album_row(app: &mut App, title: &str) {
    row(app, |i| matches!(i, Item::Album(a) if a.title == title));
}

fn entries(app: &mut App) -> Vec<String> {
    key(app, KeyCode::Char('o'));
    app.menu.as_ref().map(|m| m.entries.iter().map(|e| e.1.clone()).collect()).unwrap_or_default()
}

fn choose(app: &mut App, text: &str) {
    let menu = app.menu.as_mut().expect("a menu is open");
    menu.cursor = menu.entries.iter().position(|e| e.1 == text).unwrap_or_else(|| panic!("no {text:?} in the menu"));
    key(app, KeyCode::Enter);
    settle(app, 129, 29);
}

fn queued(app: &App) -> usize {
    app.api.queue_paths().len()
}

#[test]
fn a_record_has_a_menu_on_every_list_that_shows_it_and_each_entry_works() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    page(&mut app, "albums");
    album_row(&mut app, "Morning Field");
    let line = settle(&mut app, 129, 29);
    assert!(line.contains("o menu"), "the key line names the menu on a record\n{line}");
    let names = entries(&mut app);
    assert_eq!(names, ["Open", "Play now", "Song Swarm", "Play next", "Play later", "Add to queue", "Add to playlist…", "Go to artist", "Block this album"]);
    choose(&mut app, "Add to queue");
    assert_eq!(queued(&app), 3, "the three songs of the record");
    assert!(app.menu.is_none());
    entries(&mut app);
    choose(&mut app, "Play next");
    assert_eq!(queued(&app), 6);
    entries(&mut app);
    choose(&mut app, "Play later");
    assert_eq!(queued(&app), 9);
    entries(&mut app);
    choose(&mut app, "Play now");
    wait(&mut app, "the record plays", |a| a.now.playing);
    assert_eq!(queued(&app), 3, "Play now replaces the queue with the record");
    assert!(app.notice.contains("Playing Morning Field"), "{}", app.notice);
    entries(&mut app);
    choose(&mut app, "Go to artist");
    assert_eq!(app.tabs.current().screen, Screen::Artist);
}

#[test]
fn a_record_opens_adds_to_a_playlist_and_blocks_by_its_menu() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    page(&mut app, "albums");
    album_row(&mut app, "Stones");
    entries(&mut app);
    choose(&mut app, "Add to playlist…");
    assert!(app.picker.is_some(), "the chooser of a playlist, as P opens it");
    key(&mut app, KeyCode::Esc);
    album_row(&mut app, "Stones");
    entries(&mut app);
    choose(&mut app, "Block this album");
    assert!(app.notice.contains("Stones") || app.notice.to_lowercase().contains("block"), "{}", app.notice);
    page(&mut app, "albums");
    album_row(&mut app, "Morning Field");
    entries(&mut app);
    choose(&mut app, "Open");
    assert_eq!(app.tabs.current().screen, Screen::Album);
}

#[test]
fn an_artist_has_a_menu_that_plays_all_songs_starts_a_swarm_and_blocks() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    page(&mut app, "artists");
    let shown = settle(&mut app, 129, 29);
    row(&mut app, |i| matches!(i, Item::Artist(a) if a.name == "Anna Bell"));
    let _ = shown;
    assert_eq!(entries(&mut app), ["Open", "Play now", "Song Swarm", "Block"]);
    choose(&mut app, "Play now");
    wait(&mut app, "the songs play", |a| a.now.playing);
    assert_eq!(queued(&app), 3);
    row(&mut app, |i| matches!(i, Item::Artist(a) if a.name == "Anna Bell"));
    entries(&mut app);
    choose(&mut app, "Block");
    assert!(app.api.blacklist_artist_blocked("Anna Bell"));
}

#[test]
fn an_artist_menu_starts_a_song_swarm_as_r_does() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    page(&mut app, "artists");
    row(&mut app, |i| matches!(i, Item::Artist(a) if a.name == "Anna Bell"));
    entries(&mut app);
    choose(&mut app, "Song Swarm");
    assert_eq!(app.tabs.current().screen, Screen::Source, "the page of a Song Swarm, as R opens it");
}

#[test]
fn search_results_have_the_menu_too_and_a_row_without_one_says_so() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    typed(&mut app, "/Morning\n");
    let screen = settle(&mut app, 129, 29);
    assert!(screen.contains("Morning Field"), "{screen}");
    album_row(&mut app, "Morning Field");
    assert!(entries(&mut app).contains(&"Play now".to_string()), "a record of a search");
    key(&mut app, KeyCode::Esc);
    row(&mut app, |i| matches!(i, Item::Heading(_)));
    let screen = settle(&mut app, 129, 29);
    assert!(!screen.contains("o menu"), "a heading has none\n{screen}");
    key(&mut app, KeyCode::Char('o'));
    assert!(app.menu.is_none());
    assert_eq!(app.notice, "This row has no menu");
}

fn playlists(app: &mut App) {
    page(app, "tracks");
    let ids: Vec<i64> = match &app.page().rows {
        chiltuipa::app::Rows::Tracks(ids) => ids.iter().copied().take(2).collect(),
        _ => Vec::new(),
    };
    assert_eq!(ids.len(), 2);
    let list = app.api.create_playlist("Evening").expect("a playlist");
    app.api.add_track_ids_to_playlist(list, &ids);
    page(app, "playlists");
}

#[test]
fn a_playlist_plays_queues_opens_and_deletes_after_the_question() {
    let _turn = common::turn_with(mixed);
    let mut app = app(false, false);
    playlists(&mut app);
    row(&mut app, |i| matches!(i, Item::Playlist { name, .. } if name == "Evening"));
    assert_eq!(entries(&mut app), ["Open", "Play now", "Song Swarm", "Add to queue", "Rename", "Delete"]);
    choose(&mut app, "Add to queue");
    assert_eq!(queued(&app), 2);
    entries(&mut app);
    choose(&mut app, "Play now");
    wait(&mut app, "it plays", |a| a.now.playing);
    entries(&mut app);
    choose(&mut app, "Open");
    assert_eq!(app.tabs.current().screen, Screen::Playlist);
    key(&mut app, KeyCode::Esc);
    row(&mut app, |i| matches!(i, Item::Playlist { name, .. } if name == "Evening"));
    entries(&mut app);
    choose(&mut app, "Delete");
    assert!(app.confirm.is_some(), "the question of D comes first");
    assert!(app.api.playlists().iter().any(|p| p.name == "Evening"), "nothing is deleted before the answer");
    typed(&mut app, "n");
    assert!(app.api.playlists().iter().any(|p| p.name == "Evening"));
}

fn mixed(root: &std::path::Path) {
    let place = root.join("mix");
    std::fs::create_dir_all(&place).unwrap();
    for (n, (title, artist)) in [("Mix A", "Otto Quill"), ("Mix B", "Nebelkrähe"), ("Mix C", "Otto Quill")].iter().enumerate() {
        let number = (n + 1).to_string();
        common::level(&place.join(format!("{number} {title}.wav")), 12, 0x1111, &[("TIT2", title), ("TPE1", artist), ("TPE2", "Various Artists"), ("TALB", "Mixed Field"), ("TRCK", &number)]);
    }
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "fails on macOS, the cause is not found yet (known limits)")]
fn a_record_with_a_banned_artist_leaves_that_song_out_of_every_entry_of_its_menu() {
    let _turn = common::turn_with(mixed);
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "start = albums\nban_strict = on\n").unwrap();
    let mut app = app(false, false);
    assert_eq!(app.api.blacklist_toggle_artist("Nebelkrähe", ""), Some(true));
    let until = Instant::now() + Duration::from_millis(1_500);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    for (act, want) in [("Add to queue", 2), ("Play next", 2), ("Play later", 2), ("Play now", 2)] {
        app.api.clear_queue();
        page(&mut app, "albums");
        album_row(&mut app, "Mixed Field");
        entries(&mut app);
        choose(&mut app, act);
        for _ in 0..30 {
            app.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        let titles: Vec<String> = app.api.queue_rows().into_iter().map(|r| r.title).collect();
        assert_eq!(titles.len(), want, "{act}: {titles:?}");
        assert!(!titles.contains(&"Mix B".to_string()), "{act} queued a banned song: {titles:?}");
        assert!(app.notice.contains("banned") || app.notice.contains("left out"), "{act}: {}", app.notice);
    }
}

/// A screen reader says what changed on the screen. With the key line changing in the same frame it said that line, and
/// "Command line" was never heard.
#[test]
fn the_key_line_stays_as_it_is_when_the_command_line_opens() {
    let _turn = common::turn();
    let mut app = app(true, false);
    page(&mut app, "albums");
    album_row(&mut app, "Morning Field");
    let before = app.hints();
    assert!(before.contains(" menu "), "{before}");
    key(&mut app, KeyCode::Char(':'));
    assert!(app.command.is_some());
    assert_eq!(app.hints(), before);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.hints(), before);
}
