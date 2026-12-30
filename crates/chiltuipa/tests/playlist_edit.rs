//! Editing an open local playlist: move a song up or down, take it out, rename
//! the playlist, and undo each change. On ratatui's test backend over a real
//! facade and library.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn alt(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::ALT));
}

fn track_ids(app: &mut App, playlist_id: i64) -> Vec<i64> {
    app.api.playlist_rows(playlist_id).into_iter().map(|r| r.id).collect()
}

fn make_playlist_with_three_tracks(app: &mut App) -> (i64, Vec<i64>) {
    press(app, "\n");
    settle(app, 80, 24);
    let rows: Vec<i64> = match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| match i {
            Item::Track { row, .. } => Some(row.id),
            _ => None,
        }).collect(),
        _ => Vec::new(),
    };
    assert!(rows.len() >= 2, "fixture album needs at least 2 tracks, got {}", rows.len());
    let mut ids: Vec<i64> = rows.iter().take(2).copied().collect();
    // Add a third track (repeat the first if the album only has 2).
    ids.push(rows.get(2).copied().unwrap_or(rows[0]));

    let pid = app.api.create_playlist("Mix").expect("create playlist");
    for id in &ids {
        app.api.add_track_ids_again(pid, &[*id]);
    }
    press(app, ":playlists\n");
    settle(app, 80, 24);
    press(app, "l");
    settle(app, 80, 24);
    (pid, ids)
}

fn cursor_track_id(app: &mut App) -> Option<i64> {
    let page = app.page();
    match &page.rows {
        Rows::Mixed(items) => match items.get(page.cursor) {
            Some(Item::Track { row, .. }) => Some(row.id),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn move_remove_rename_and_undo_local_playlist() {
    let _turn = turn();
    let mut app = app(true, false);
    let (pid, ids) = make_playlist_with_three_tracks(&mut app);
    assert_eq!(track_ids(&mut app, pid), ids);

    // Move first song up -> refused at top.
    alt(&mut app, KeyCode::Up);
    assert_eq!(app.notice, "Already the first song");
    assert_eq!(track_ids(&mut app, pid), ids);

    // Move first song down -> swaps with second, cursor stays on moved song.
    alt(&mut app, KeyCode::Down);
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Move down");
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[0], ids[2]]);
    assert_eq!(cursor_track_id(&mut app), Some(ids[0]));

    // Move down again -> now last, cursor follows.
    alt(&mut app, KeyCode::Down);
    settle(&mut app, 80, 24);
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[2], ids[0]]);
    assert_eq!(cursor_track_id(&mut app), Some(ids[0]));

    // Move past bottom -> refused.
    alt(&mut app, KeyCode::Down);
    assert_eq!(app.notice, "Already the last song");

    // Undo move -> back to [ids[1], ids[0], ids[2]].
    press(&mut app, "u");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Undo");
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[0], ids[2]]);
    assert_eq!(cursor_track_id(&mut app), Some(ids[0]));

    // Remove the middle song (ids[0]).
    press(&mut app, "d");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Remove from playlist");
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[2]]);

    // Undo removal -> puts ids[0] back at position 1.
    press(&mut app, "u");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Undo");
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[0], ids[2]]);

    // Rename with :playlist rename.
    press( &mut app, ":playlist rename Late Mix\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.api.playlist(pid).unwrap().name, "Late Mix");
    assert_eq!(app.notice, "Renamed playlist to Late Mix");

    // Undo rename -> back to "Mix".
    press(&mut app, "u");
    settle(&mut app, 80, 24);
    assert_eq!(app.api.playlist(pid).unwrap().name, "Mix");
    assert_eq!(app.notice, "Undo");

    // Undo move -> back to original order.
    press(&mut app, "u");
    settle(&mut app, 80, 24);
    assert_eq!(track_ids(&mut app, pid), ids);

    // Nothing left to undo.
    press(&mut app, "u");
    assert_eq!(app.notice, "Nothing to undo");
}

#[test]
fn undo_stops_when_playlist_changes_outside_and_sorted_refuses_edit() {
    let _turn = turn();
    let mut app = app(true, false);
    let (pid, ids) = make_playlist_with_three_tracks(&mut app);

    // Make one edit so undo stack is non-empty.
    alt(&mut app, KeyCode::Down);
    settle(&mut app, 80, 24);
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[0], ids[2]]);

    // Mutate playlist outside the editor.
    app.api.add_track_ids_again(pid, &[ids[0]]);
    press(&mut app, "u");
    assert_eq!(app.notice, "The playlist has changed, nothing to undo");

    // Sort away from own order -> moving and removing are refused.
    press(&mut app, "O");
    settle(&mut app, 80, 24);
    alt(&mut app, KeyCode::Down);
    assert_eq!(app.notice, "Press O to return to the playlist's own order");
    press(&mut app, "d");
    assert_eq!(app.notice, "Press O to return to the playlist's own order");
}

#[test]
fn e_key_prefills_rename_command_and_row_menu_offers_edit_actions() {
    let _turn = turn();
    let mut app = app(true, false);
    let (_pid, _ids) = make_playlist_with_three_tracks(&mut app);

    // Pressing `e` opens the command line prefilled with `:playlist rename Mix`.
    press(&mut app, "e");
    assert_eq!(app.command.as_ref().map(|c| c.text.as_str()), Some("playlist rename Mix"));
    press(&mut app, "\u{1b}");

    // Row menu (`o`) lists Move up, Move down, Remove from playlist.
    press(&mut app, "o");
    let menu = app.menu.as_ref().expect("row menu open");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, text)| text.as_str()).collect();
    assert!(labels.contains(&"Move up"), "missing Move up in {labels:?}");
    assert!(labels.contains(&"Move down"), "missing Move down in {labels:?}");
    assert!(labels.contains(&"Remove from playlist"), "missing Remove from playlist in {labels:?}");
}

/// The screen as it is now, without a tick that could read the page again.
fn drawn(app: &mut App) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

/// The line of the screen that holds `words`.
fn line_of(screen: &str, words: &str) -> String {
    screen.lines().find(|line| line.contains(words)).unwrap_or_else(|| panic!("{words} is not on the screen:\n{screen}")).to_string()
}

/// Opens the playlist of that name from the list of playlists.
fn open_playlist(app: &mut App, wanted: &str) {
    press(app, ":playlists\n");
    settle(app, 80, 24);
    let at = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::Playlist { name, .. } if name == wanted)),
        _ => None,
    };
    app.page().cursor = at.unwrap_or_else(|| panic!("{wanted} is not in the list"));
    press(app, "l");
    settle(app, 80, 24);
}

#[test]
fn undo_on_another_playlist_keeps_the_history_of_the_edited_one() {
    let _turn = turn();
    let mut app = app(true, false);
    let (pid, ids) = make_playlist_with_three_tracks(&mut app);
    let other = app.api.create_playlist("Other").expect("create playlist");
    app.api.add_track_ids_again(other, &[ids[0]]);

    alt(&mut app, KeyCode::Down);
    settle(&mut app, 80, 24);
    assert_eq!(track_ids(&mut app, pid), vec![ids[1], ids[0], ids[2]]);

    open_playlist(&mut app, "Other");
    press(&mut app, "u");
    assert_eq!(app.notice, "Nothing to undo");
    assert_eq!(track_ids(&mut app, other), vec![ids[0]]);

    open_playlist(&mut app, "Mix");
    press(&mut app, "u");
    assert_eq!(app.notice, "Undo");
    assert_eq!(track_ids(&mut app, pid), ids);
}

#[test]
fn songs_that_cannot_be_played_say_why_in_a_playlist_and_a_removed_one_comes_back() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = app.api.create_playlist("Gone").expect("create playlist");
    // Neither is in the library: a file that is not there, and a song of a server that is not set up.
    let gone = "/nowhere/Lost Song.wav".to_string();
    let away = "remote:subsonic/abc/4242".to_string();
    assert_eq!(app.api.add_to_playlist(pid, &[gone.clone(), away.clone()]), 2);
    open_playlist(&mut app, "Gone");
    let screen = settle(&mut app, 80, 24);
    assert!(line_of(&screen, "Lost Song").contains("File not found"), "{screen}");
    // The server's song has no title here, so its row is found by the word.
    assert!(!line_of(&screen, "unavailable").contains("File not found"), "{screen}");
    assert_eq!(screen.matches("File not found").count(), 1, "only the song that is gone says so:\n{screen}");

    // Taken out and put back by its path: the library has no id for it.
    let paths = |app: &mut App| app.api.playlist_rows(pid).into_iter().map(|row| row.path).collect::<Vec<_>>();
    let before = paths(&mut app);
    let at = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::Track { row, .. } if row.path == gone)),
        _ => None,
    };
    app.page().cursor = at.expect("the row of the song that is gone");
    press(&mut app, "d");
    settle(&mut app, 80, 24);
    assert!(!paths(&mut app).contains(&gone));
    press(&mut app, "u");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Undo");
    assert_eq!(paths(&mut app), before);
}

#[test]
fn a_song_whose_file_is_gone_says_so_on_an_album_page_beside_its_artist() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\n");
    settle(&mut app, 80, 24);
    let mut title = String::new();
    if let Rows::Mixed(items) = &mut app.page().rows {
        let row = items.iter_mut().find_map(|i| if let Item::Track { row, .. } = i { Some(row) } else { None }).expect("a song");
        row.available = false;
        title = row.title.clone();
    }
    let screen = drawn(&mut app);
    assert!(line_of(&screen, &title).contains("File not found"), "{screen}");
    assert_eq!(screen.matches("File not found").count(), 1, "{screen}");

    // With several artists on the record each row names its own, and the words stay.
    if let Rows::Mixed(items) = &mut app.page().rows {
        let row = items.iter_mut().find_map(|i| if let Item::Track { row, .. } = i { Some(row) } else { None }).expect("a song");
        row.artist = "Some Guest".into();
    }
    let screen = drawn(&mut app);
    let line = line_of(&screen, &title);
    assert!(line.contains("File not found") && line.contains("Some Guest"), "{screen}");
}

#[test]
fn the_key_line_of_an_open_playlist_names_the_edits_and_the_way_back_in_80_columns() {
    let _turn = turn();
    let mut app = app(true, false);
    make_playlist_with_three_tracks(&mut app);
    let screen = settle(&mut app, 80, 24);
    let line = line_of(&screen, "Alt+↑↓ move");
    for words in ["d remove", "e rename", "u undo", "Esc back"] {
        assert!(line.contains(words), "{words} is not on the key line: {line}");
    }
}
