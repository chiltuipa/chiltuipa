//! Editing an open local playlist: move a song up or down, take it out, rename
//! the playlist, and undo each change. On ratatui's test backend over a real
//! facade and library.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
