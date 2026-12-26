//! The setting `enter`: with `:enter play`, Enter on a playlist or a record plays it from its first song and
//! Right opens it; with the default (`open`) nothing changes. On ratatui's test backend over a real facade.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::App;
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

fn smart(app: &mut App) {
    let rules = r#"{"version":1,"root":{"match_mode":"all","rules":[{"kind":"condition","field":"artist","op":"is","value":{"type":"text","value":"Anna Bell"}}]},"sort":{"field":"title"}}"#;
    let said: serde_json::Value = serde_json::from_str(&app.api.save_smart_list(0, "Anna only", "", rules)).unwrap();
    assert_eq!(said["error"], "", "{said}");
}

/// One own playlist (Evening, with the song Gate) and one smart playlist (Anna only: Dew, Gate, Lark).
fn lists(app: &mut App) {
    typed(app, "\n");
    settle(app, 80, 24);
    typed(app, "jP");
    settle(app, 80, 24);
    typed(app, "Evening\n");
    settle(app, 80, 24);
    typed(app, "\u{1b}");
    smart(app);
    typed(app, ":playlists\n");
    settle(app, 80, 24);
}

#[test]
fn by_default_enter_opens_a_playlist_and_the_key_line_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    lists(&mut app);
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Enter open") && !screen.contains("Enter play"), "{screen}");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    assert_eq!(app.tabs.current().screen, Screen::Playlist);
    assert!(!app.now.playing);
}

#[test]
fn enter_command_says_and_keeps_the_choice() {
    let _turn = turn();
    let mut app = app(true, false);
    typed(&mut app, ":enter\n");
    assert!(app.notice.contains("Enter opens"), "{}", app.notice);
    typed(&mut app, ":enter play\n");
    assert!(app.config.enter_plays);
    assert!(app.notice.contains("Enter plays"), "{}", app.notice);
    typed(&mut app, ":enter sideways\n\u{1b}");
    assert!(app.config.enter_plays, "a wrong word changes nothing");
    typed(&mut app, ":enter open\n");
    assert!(!app.config.enter_plays);
}

#[test]
fn with_enter_play_an_own_playlist_plays_and_right_opens_it() {
    let _turn = turn();
    let mut app = app(true, false);
    lists(&mut app);
    typed(&mut app, ":enter play\n");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Enter play · → open"), "{screen}");
    // Right opens: no sound.
    key(&mut app, KeyCode::Right);
    settle(&mut app, 80, 24);
    assert_eq!(app.tabs.current().screen, Screen::Playlist);
    assert!(!app.now.playing);
    typed(&mut app, "\u{1b}");
    settle(&mut app, 80, 24);
    // Enter plays from the first song, and the page stays the list.
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the playlist plays", |app| app.now.playing && app.now.title == "Gate");
    assert_eq!(app.tabs.current().screen, Screen::PlaylistManager);
    assert!(app.notice.contains("Playing Evening"), "{}", app.notice);
}

#[test]
fn with_enter_play_a_smart_playlist_plays_from_its_first_song_and_l_opens_it() {
    let _turn = turn();
    let mut app = app(true, false);
    lists(&mut app);
    typed(&mut app, ":enter play\n");
    typed(&mut app, "j");
    typed(&mut app, "l");
    settle(&mut app, 80, 24);
    assert_eq!(app.tabs.current().screen, Screen::SmartPlaylist);
    assert!(!app.now.playing);
    typed(&mut app, "\u{1b}");
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the smart playlist plays", |app| app.now.playing && app.now.title == "Dew");
    assert_eq!(app.tabs.current().screen, Screen::PlaylistManager);
}

#[test]
fn with_enter_play_a_record_plays_from_its_first_song_and_right_opens_it() {
    let _turn = turn();
    let mut app = app(true, false);
    typed(&mut app, ":enter play\n");
    settle(&mut app, 80, 24);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the record plays", |app| app.now.playing && app.now.title == "Dew");
    assert_eq!(app.tabs.current().screen, Screen::Albums);
    key(&mut app, KeyCode::Right);
    settle(&mut app, 80, 24);
    assert_eq!(app.tabs.current().screen, Screen::Album);
}

#[test]
fn with_enter_play_a_playlist_found_by_a_search_plays() {
    let _turn = turn();
    let mut app = app(true, false);
    lists(&mut app);
    typed(&mut app, ":enter play\n");
    typed(&mut app, "/Evening\n");
    settle(&mut app, 80, 24);
    for _ in 0..8 {
        if app.on_playlist_row() {
            break;
        }
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the found playlist plays", |app| app.now.playing && app.now.title == "Gate");
}
