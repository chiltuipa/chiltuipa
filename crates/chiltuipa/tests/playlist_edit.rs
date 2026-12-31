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

/// The titles of the songs of a playlist, one letter each.
fn order(app: &mut App, pid: i64) -> String {
    app.api.playlist_rows(pid).into_iter().map(|row| row.path.rsplit('/').next().unwrap_or_default().chars().next().unwrap_or('?')).collect()
}

/// A playlist of six songs that the library does not hold, a to f, open, with the cursor on the first.
fn letters(app: &mut App, name: &str) -> i64 {
    let pid = app.api.create_playlist(name).expect("create playlist");
    let songs: Vec<String> = "abcdef".chars().map(|c| format!("/nowhere/{c}.flac")).collect();
    assert_eq!(app.api.add_to_playlist(pid, &songs), 6);
    open_playlist(app, name);
    press(app, "gg");
    pid
}

fn down(app: &mut App, times: usize) {
    for _ in 0..times {
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
}

#[test]
fn marked_songs_move_as_a_block_and_every_step_is_undone_and_redone() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = letters(&mut app, "Block");

    // `x` marks and goes on, `v` marks up to the cursor.
    down(&mut app, 1);
    press(&mut app, "x");
    assert_eq!(app.notice, "1 song marked");
    press(&mut app, "v");
    assert_eq!(app.notice, "2 songs marked");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("*b.flac") && screen.contains("*c.flac"), "{screen}");
    assert_eq!(screen.matches('*').count(), 2, "only the marked rows carry the sign:\n{screen}");
    assert!(screen.contains("H move here"), "{screen}");

    alt(&mut app, KeyCode::Down);
    assert_eq!(app.notice, "Moved 2 songs");
    assert_eq!(order(&mut app, pid), "adbcef");
    // The marks went with the songs.
    alt(&mut app, KeyCode::Down);
    assert_eq!(order(&mut app, pid), "adebcf");
    alt(&mut app, KeyCode::Down);
    alt(&mut app, KeyCode::Down);
    assert_eq!(app.notice, "Already the last song");
    assert_eq!(order(&mut app, pid), "adefbc");

    // To the cursor: after the first song.
    settle(&mut app, 80, 24);
    press(&mut app, "ggH");
    assert_eq!(order(&mut app, pid), "abcdef");
    press(&mut app, "H");
    assert_eq!(app.notice, "The marked songs are there already");

    for wanted in ["adefbc", "adebcf", "adbcef", "abcdef"] {
        press(&mut app, "u");
        assert_eq!(app.notice, "Undo");
        assert_eq!(order(&mut app, pid), wanted);
    }
    for wanted in ["adbcef", "adebcf", "adefbc", "abcdef"] {
        press(&mut app, "U");
        assert_eq!(app.notice, "Redo");
        assert_eq!(order(&mut app, pid), wanted);
    }
    press(&mut app, "U");
    assert_eq!(app.notice, "Nothing to redo");
}

#[test]
fn marked_songs_that_stand_apart_are_taken_out_together_and_come_back_to_their_places() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = letters(&mut app, "Apart");
    press(&mut app, "x");
    down(&mut app, 1);
    press(&mut app, "x");
    down(&mut app, 1);
    press(&mut app, "xd");
    assert_eq!(app.notice, "Removed 3 songs from the playlist");
    assert_eq!(order(&mut app, pid), "bdf");
    press(&mut app, "u");
    assert_eq!(app.notice, "Undo");
    assert_eq!(order(&mut app, pid), "abcdef");
    press(&mut app, "U");
    assert_eq!(order(&mut app, pid), "bdf");

    // A new edit ends what could be made again.
    press(&mut app, "u");
    press(&mut app, "ggd");
    assert_eq!(order(&mut app, pid), "bcdef");
    press(&mut app, "U");
    assert_eq!(app.notice, "Nothing to redo");
}

#[test]
fn a_song_that_stands_twice_in_a_playlist_is_taken_out_only_where_it_is_marked() {
    let _turn = turn();
    let mut app = app(true, false);
    let (pid, ids) = make_playlist_with_three_tracks(&mut app);
    app.api.add_track_ids_again(pid, &[ids[0], ids[1]]);
    open_playlist(&mut app, "Mix");
    press(&mut app, "ggxxd");
    assert_eq!(track_ids(&mut app, pid), [ids[2], ids[0], ids[1]]);
    press(&mut app, "u");
    assert_eq!(track_ids(&mut app, pid), [ids[0], ids[1], ids[2], ids[0], ids[1]]);
}

#[test]
fn copied_songs_are_pasted_into_another_playlist_after_the_cursor() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlists\n");
    settle(&mut app, 80, 24);
    let other = letters(&mut app, "Target");
    let (_, ids) = make_mix_of_library_songs(&mut app);
    press(&mut app, "V");
    assert_eq!(app.notice, "Nothing is copied yet; C copies the marked songs");
    press(&mut app, "ggxxC");
    assert_eq!(app.notice, "Copied 2 songs; V pastes them into a playlist or the queue");

    open_playlist(&mut app, "Target");
    press(&mut app, "gg");
    down(&mut app, 1);
    press(&mut app, "V");
    assert_eq!(app.notice, "Pasted 2 songs");
    let now = track_ids(&mut app, other);
    assert_eq!((now.len(), &now[2..4]), (8, &ids[..2]));
    assert_eq!(cursor_track_id(&mut app), Some(ids[0]), "the cursor is on the first of them");
    press(&mut app, "u");
    assert_eq!(order(&mut app, other), "abcdef");
    press(&mut app, "U");
    assert_eq!(track_ids(&mut app, other), now);

    // A song without a library entry that is there already is counted, not dropped without a word.
    press(&mut app, "ggC");
    press(&mut app, "V");
    assert_eq!(app.notice, "1 was already there");
    assert_eq!(track_ids(&mut app, other), now);
}

/// A playlist "Songs" of two songs of the library, open.
fn make_mix_of_library_songs(app: &mut App) -> (i64, Vec<i64>) {
    let ids: Vec<i64> = app.api.track_rows(&(1..200).collect::<Vec<i64>>()).into_iter().flatten().map(|row| row.id).take(2).collect();
    assert_eq!(ids.len(), 2);
    let pid = app.api.create_playlist("Songs").expect("create playlist");
    app.api.add_track_ids_again(pid, &ids);
    open_playlist(app, "Songs");
    (pid, ids)
}

#[test]
fn an_edit_is_not_made_on_a_playlist_that_changed_since_the_page_was_read() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = letters(&mut app, "Changed");
    press(&mut app, "xx");
    // Another program takes the first song out: the marked places hold other songs now.
    assert!(app.api.remove_from_playlist(pid, 0));
    press(&mut app, "d");
    assert_eq!(app.notice, "The playlist had changed and was read again; nothing was done");
    assert_eq!(order(&mut app, pid), "bcdef");
    // The page shows it now and no mark is left: the key is about the song under the cursor.
    press(&mut app, "ggd");
    assert_eq!(order(&mut app, pid), "cdef");
}

#[test]
fn undo_and_redo_take_out_no_other_song_when_songs_outside_the_library_changed_places() {
    let _turn = turn();
    let mut app = app(true, false);
    let one = app.api.create_playlist("One").expect("create playlist");
    assert_eq!(app.api.add_to_playlist(one, &["/nowhere/z.flac".to_string()]), 1);
    open_playlist(&mut app, "One");
    press(&mut app, "ggC");
    let pid = letters(&mut app, "Moved");
    press(&mut app, "V");
    assert_eq!(app.notice, "Pasted 1 song");
    assert_eq!(order(&mut app, pid), "azbcdef");
    // Another program moves the song. None of them has an id, so only the paths tell that b stands there now.
    assert!(app.api.move_in_playlist(pid, 1, 3));
    press(&mut app, "u");
    assert_eq!(app.notice, "The playlist has changed, nothing to undo");
    assert_eq!(order(&mut app, pid), "abczdef");

    open_playlist(&mut app, "Moved");
    press(&mut app, "ggdu");
    assert_eq!(app.notice, "Undo");
    assert_eq!(order(&mut app, pid), "abczdef");
    assert!(app.api.move_in_playlist(pid, 0, 2));
    press(&mut app, "U");
    assert_eq!(app.notice, "The playlist has changed, nothing to redo");
    assert_eq!(order(&mut app, pid), "bcazdef");
}

#[test]
fn escape_takes_the_marks_away_before_it_goes_back() {
    let _turn = turn();
    let mut app = app(true, false);
    letters(&mut app, "Escape");
    press(&mut app, "xx\u{1b}");
    assert_eq!(app.notice, "No song is marked now");
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Playlist);
    let screen = settle(&mut app, 80, 24);
    assert!(!screen.contains("H move here"), "{screen}");
    press(&mut app, "\u{1b}");
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::PlaylistManager);
}

#[test]
fn a_paste_that_would_hold_the_window_up_is_refused_and_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    // Each of these goes in with a write of its own, for the library does not hold them.
    let many = app.api.create_playlist("Many").expect("create playlist");
    let songs: Vec<String> = (0..1_001).map(|i| format!("/nowhere/{i}.flac")).collect();
    assert_eq!(app.api.add_to_playlist(many, &songs), songs.len());
    let empty = app.api.create_playlist("Empty").expect("create playlist");
    open_playlist(&mut app, "Many");
    press(&mut app, "ggx");
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    press(&mut app, "vC");
    assert_eq!(app.notice, "Copied 1001 songs; V pastes them into a playlist or the queue");
    open_playlist(&mut app, "Empty");
    press(&mut app, "V");
    assert_eq!(app.notice, "That is too many songs for one step; mark fewer");
    assert!(app.api.playlist_rows(empty).is_empty());
}

#[test]
fn a_marked_song_says_so_in_the_screen_reader_mode() {
    let _turn = turn();
    let mut app = app(true, false);
    letters(&mut app, "Said");
    press(&mut app, "x");
    app.reader.on = true;
    let screen = drawn(&mut app);
    assert!(line_of(&screen, "a.flac").contains("Marked"), "{screen}");
    assert!(!line_of(&screen, "b.flac").contains("Marked"), "{screen}");
}
