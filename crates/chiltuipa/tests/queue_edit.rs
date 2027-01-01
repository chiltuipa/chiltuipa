//! Moving, removing, playing next and undoing on the queue page, and the playing time it shows.

mod common;

use chiltuipa::app::{App, Item};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode, mods: KeyModifiers) {
    app.key(KeyEvent::new(code, mods));
}

fn titles(app: &mut App) -> Vec<String> {
    let page = app.queue.as_ref().expect("queue open");
    (0..page.rows.len()).filter_map(|i| app.item_of_queue(i)).collect()
}

/// Plays Morning Field from its first song and opens the queue.
fn queue(app: &mut App) {
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == "Morning Field") { break; }
        key(app, KeyCode::Down, KeyModifiers::NONE);
    }
    key(app, KeyCode::Enter, KeyModifiers::NONE);
    settle(app, 100, 30);
    key(app, KeyCode::Enter, KeyModifiers::NONE);
    wait(app, "playing", |a| a.now.playing);
    key(app, KeyCode::Char('q'), KeyModifiers::NONE);
    settle(app, 100, 30);
    assert_eq!(titles(app), ["Dew", "Gate", "Lark"]);
}

#[test]
fn move_remove_play_next_and_undo_keep_the_cursor_on_the_row() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("3 songs"), "the playing time is shown\n{screen}");
    // Lark up above Gate, and back.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Lark", "Gate"]);
    assert_eq!(app.queue_cursor_title(), "Lark", "the cursor stays on the moved row");
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    // The playing row does not move.
    key(&mut app, KeyCode::Up, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(titles(&mut app)[0], "Dew");
    // Remove Gate, then bring it back in its place.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Lark"]);
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    // Play next: Lark goes right after the playing song.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Char('t'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Lark", "Gate"]);
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
}

fn notice(app: &App) -> String {
    app.notice.clone()
}

#[test]
fn full_order_after_each_step_and_the_playing_row_stays() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    // The cursor on the playing row: nothing moves, and it says why.
    key(&mut app, KeyCode::Up, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    assert!(notice(&app).contains("stay where they are"), "{}", notice(&app));
    key(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"], "the playing row is not removed");
    // The first row after it cannot go further up.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    assert!(notice(&app).contains("Already the next song"), "{}", notice(&app));
    key(&mut app, KeyCode::Char('t'), KeyModifiers::NONE);
    assert!(notice(&app).contains("Already the next song"), "{}", notice(&app));
    // The last row cannot go further down.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::ALT);
    assert!(notice(&app).contains("Already the last song"), "{}", notice(&app));
}

#[test]
fn undo_with_nothing_to_undo_says_so_and_keeps_playing() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(notice(&app), "Nothing to undo");
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    assert!(app.now.playing, "a bare u does not stop playback");
}

#[test]
fn undo_after_the_queue_was_replaced_touches_nothing() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Lark", "Gate"]);
    // The queue changes behind the page: the edit no longer fits.
    app.api.listen_command("clear", "", "");
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert!(notice(&app).contains("nothing to undo"), "{}", notice(&app));
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(notice(&app), "Nothing to undo", "the stack was cleared");
}

#[test]
fn the_keymap_keys_still_reach_playback_on_the_queue_page() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    let before = titles(&mut app);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    // n is next track and J is volume down in the vi keymap; with the vi
    // keys on they must not edit the queue.
    key(&mut app, KeyCode::Char('J'), KeyModifiers::SHIFT);
    key(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT);
    assert_eq!(titles(&mut app), before, "J and K never reorder");
    assert_ne!(notice(&app), "Move down");
}

#[test]
fn an_empty_queue_says_so() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    app.api.listen_command("clear", "", "");
    key(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert_eq!(notice(&app), "The queue is empty");
    for code in [KeyCode::Char('t'), KeyCode::Delete] {
        key(&mut app, code, KeyModifiers::NONE);
        assert_eq!(notice(&app), "The queue is empty");
    }
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(notice(&app), "The queue is empty");
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert_eq!(notice(&app), "Nothing to undo");
}

#[test]
fn undo_of_a_remove_after_the_queue_was_replaced_adds_nothing() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Lark"]);
    app.api.listen_command("clear", "", "");
    key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
    assert!(notice(&app).contains("nothing to undo"), "{}", notice(&app));
    assert!(!titles(&mut app).contains(&"Gate".to_string()), "the removed song did not come back");
}

#[test]
fn next_track_still_works_on_the_queue_page_and_n_never_edits() {
    let _turn = turn();
    let mut app = app(false, false);
    app.api.keys_command("keymap", "vi");
    queue(&mut app);
    wait(&mut app, "the first song plays", |app| app.now.title == "Dew");
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"], "n is not an edit key");
    assert_ne!(notice(&app), "Play next");
    key(&mut app, KeyCode::Right, KeyModifiers::CONTROL);
    wait(&mut app, "the next track", |a| a.now.title == "Gate");
}

#[test]
fn edits_work_while_paused() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Lark", "Gate"]);
}

/// The counter beside the volume ("2/3") is the place on the page: a row taken out no longer counts, and one that
/// came back by an undo counts once, where it stands.
#[test]
fn the_counter_follows_the_edits_of_the_queue() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    let shows = |app: &mut App, counter: &str| {
        let screen = settle(app, 100, 30);
        assert!(screen.contains(&format!("· {counter}")), "{counter} is not on\n{screen}");
    };
    shows(&mut app, "1/3");
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    for _ in 0..2 {
        key(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
        assert_eq!(titles(&mut app), ["Dew", "Lark"]);
        shows(&mut app, "1/2");
        key(&mut app, KeyCode::Char('u'), KeyModifiers::NONE);
        assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
        shows(&mut app, "1/3");
    }
    // The facade keeps the row that came back at the end of its own list; it is the second song all the same.
    key(&mut app, KeyCode::Right, KeyModifiers::CONTROL);
    wait(&mut app, "the row that came back plays", |a| a.now.title == "Gate");
    shows(&mut app, "2/3");
}

/// `:queue clear` empties the queue and stops the song, as Chilpa's own "Clear queue" does; the page then speaks of
/// the queue and not of a library without music.
#[test]
fn a_cleared_queue_stops_and_the_page_says_that_the_queue_is_empty() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    for c in ":queue clear".chars() {
        key(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let screen = settle(&mut app, 100, 30);
    assert!(app.queue.is_some(), "the queue page stays open\n{screen}");
    assert!(screen.contains("The queue is empty. Press a on a song or a record to add it."), "{screen}");
    assert!(!screen.contains("No music yet"), "{screen}");
    assert!(!app.now.playing, "{:?}", app.now);
    assert_eq!(app.queue_place(), (0, 0));
}

/// Enter on a queued song of a music server that is away gives the same notice as on a record's page (#160), and
/// Chilpa is not asked to play it.
#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn enter_on_a_queued_song_of_a_server_that_is_away_says_so() {
    fn library(at: &std::path::Path) -> Option<std::path::PathBuf> {
        std::fs::read_dir(at).ok()?.flatten().map(|e| e.path()).find_map(|path| {
            if path.is_dir() { library(&path) } else { path.file_name().is_some_and(|n| n == "library.db").then_some(path) }
        })
    }
    let turn = turn();
    // Nothing listens on port 9 here.
    let sql = "INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', '3f9c2a7be41d8056', 'Home', 'server'); \
               INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:9', 0);";
    let out = std::process::Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(library(&turn.join("data")).expect("library.db")).arg(sql).output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    let mut app = app(false, false);
    assert_eq!(app.api.servers().len(), 1, "the server is in the library");
    let id = app.api.listen_selected();
    let song = "remote:subsonic/3f9c2a7be41d8056/77";
    app.api.listen_add(id, &[song.to_string()]);
    key(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
    settle(&mut app, 100, 30);
    assert_eq!(titles(&mut app).len(), 1);
    // By its path: the library does not hold this song, so its row has no title.
    let at = app.page().cursor;
    assert!(matches!(app.item(at), Some(Item::Track { row, .. }) if row.path == song), "the cursor is on the song");
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(notice(&app), "Checking Home…");
    wait(&mut app, "the answer about the server", |a| !a.notice.starts_with("Checking"));
    assert_eq!(notice(&app), chiltuipa::reach::down_notice("Home"));
    assert_eq!(titles(&mut app).len(), 1, "the queue is as it was");
}

#[test]
fn save_queue_as_playlist_opens_picker_and_keeps_order() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    // Move Lark up above Gate so we confirm the saved order matches the edited queue.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    key(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(titles(&mut app), ["Dew", "Lark", "Gate"]);
    key(&mut app, KeyCode::Char('W'), KeyModifiers::SHIFT);
    assert!(app.picker.is_some(), "W opens the playlist picker");
    for c in "Saved Queue".chars() {
        key(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.picker.is_none(), "Enter closes the picker");
    assert!(app.queue.is_some(), "the queue page stays open");
    let playlist = app.api.playlists().into_iter().find(|p| p.name == "Saved Queue").expect("playlist was created");
    let saved: Vec<String> = app.api.playlist_rows(playlist.id).into_iter().map(|r| r.title).collect();
    assert_eq!(saved, ["Dew", "Lark", "Gate"]);
}

#[test]
fn save_empty_queue_says_so() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    app.api.listen_command("clear", "", "");
    key(&mut app, KeyCode::Char('W'), KeyModifiers::SHIFT);
    assert_eq!(notice(&app), "The queue is empty");
    assert!(app.picker.is_none());
}

#[test]
fn save_queue_with_only_non_library_track_says_so() {
    let _turn = turn();
    let mut app = app(false, false);
    let id = app.api.listen_selected();
    let song = "remote:subsonic/3f9c2a7be41d8056/77";
    app.api.listen_add(id, &[song.to_string()]);
    key(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
    settle(&mut app, 100, 30);
    assert_eq!(titles(&mut app).len(), 1);
    key(&mut app, KeyCode::Char('W'), KeyModifiers::SHIFT);
    assert_eq!(notice(&app), "Only tracks in the library can be added to a playlist");
    assert!(app.picker.is_none());
}

#[test]
fn queue_save_command_without_name_prompts_and_saves() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    for c in ":queue save".chars() {
        key(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(app.command.as_ref().map(|c| c.text.as_str()), Some("queue save "));
    for c in "From Cmd".chars() {
        key(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.command.is_none());
    let playlist = app.api.playlists().into_iter().find(|p| p.name == "From Cmd").expect("playlist was created");
    let saved: Vec<String> = app.api.playlist_rows(playlist.id).into_iter().map(|r| r.title).collect();
    assert_eq!(saved, ["Dew", "Gate", "Lark"]);
}

/// With two enabled servers of the same kind, Enter on a queued song whose record belongs to the second server
/// checks that server and not nobody (#304).
#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn enter_on_a_queued_song_with_two_servers_of_one_kind_checks_its_own_server() {
    fn library(at: &std::path::Path) -> Option<std::path::PathBuf> {
        std::fs::read_dir(at).ok()?.flatten().map(|e| e.path()).find_map(|path| {
            if path.is_dir() { library(&path) } else { path.file_name().is_some_and(|n| n == "library.db").then_some(path) }
        })
    }
    let turn = turn();
    let db = library(&turn.join("data")).expect("library.db");
    let song = "remote:subsonic/bbbb2222bbbb2222/tr77";
    let sql = "INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'aaaa1111aaaa1111', 'Home', 'server'); \
               INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:9', 0); \
               INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'bbbb2222bbbb2222', 'Holiday', 'server'); \
               INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:8', 0); \
               UPDATE tracks SET source_id = (SELECT source_id FROM servers WHERE address = 'http://127.0.0.1:8'), external_id = external_id || '#srv' \
               WHERE album_id = (SELECT album_id FROM tracks WHERE title = 'Dew'); \
               UPDATE tracks SET external_id = 'remote:subsonic/bbbb2222bbbb2222/tr77' WHERE title = 'Dew';";
    let out = std::process::Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(&db).arg(sql).output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    let mut app = app(false, false);
    assert_eq!(app.api.servers().len(), 2, "both servers are in the library");
    // Open the album page of Morning Field, whose songs belong to Holiday (album_id = 1).
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == "Morning Field") { break; }
        key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut app, 100, 30);
    for _ in 0..20 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Track { row, .. }) if row.title == "Dew") { break; }
        key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    }
    let at = app.page().cursor;
    assert!(matches!(app.item(at), Some(Item::Track { row, .. }) if row.path == song), "the cursor is on Dew on Holiday");
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(notice(&app), "Checking Holiday…");
    wait(&mut app, "the answer about the server", |a| !a.notice.starts_with("Checking"));
    assert_eq!(notice(&app), chiltuipa::reach::down_notice("Holiday"));
}

#[test]
fn songs_marked_in_the_queue_are_copied_into_it_and_into_a_playlist() {
    let _turn = turn();
    let mut app = app(false, false);
    queue(&mut app);
    let press = |app: &mut App, c: char| key(app, KeyCode::Char(c), KeyModifiers::NONE);
    // Gate and Lark; an edit of the queue is refused while they are marked.
    key(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, 'x');
    press(&mut app, 'v');
    assert_eq!(app.notice, "2 songs marked");
    press(&mut app, 'd');
    assert_eq!(app.notice, "Marks in the queue are for copying (C); Esc takes them away");
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark"]);
    // `P` is about all of them too.
    for c in "PBoth".chars() { press(&mut app, c); }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let both = app.api.local_playlists().into_iter().find(|list| list.name == "Both").expect("the playlist was made").id;
    assert_eq!(app.api.playlist_rows(both).into_iter().map(|row| row.title).collect::<Vec<_>>(), ["Gate", "Lark"]);
    press(&mut app, 'C');
    press(&mut app, 'V');
    assert_eq!(app.notice, "Pasted 2 songs at the end of the queue");
    assert_eq!(titles(&mut app), ["Dew", "Gate", "Lark", "Gate", "Lark"]);

    let pid = app.api.create_playlist("From the queue").expect("create playlist");
    key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    for c in ":playlists From the queue".chars() { press(&mut app, c); }
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut app, 100, 30);
    press(&mut app, 'l');
    settle(&mut app, 100, 30);
    press(&mut app, 'V');
    assert_eq!(app.notice, "Pasted 2 songs");
    let there: Vec<String> = app.api.playlist_rows(pid).into_iter().map(|row| row.title).collect();
    assert_eq!(there, ["Gate", "Lark"]);
}
