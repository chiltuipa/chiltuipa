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
