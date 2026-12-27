//! A compilation is one album in the list, on its page and in a search, and a page, play and
//! queue follow the entry that was opened. Each test starts from the list entry, as a listener
//! does, and not from the id of a part. The scanner of the library joins these files itself, so
//! the tearing a music server does is covered by the unit tests of `copies` and by the live
//! bench against Navidrome (see the pull request).

mod common;

use chiltuipa::app::{App, Item};
use common::{app, settle, torn_discs, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_line(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
}

/// Moves the cursor to the album called `title` by `artist` ("" for any).
fn to_album(app: &mut App, title: &str, artist: &str) {
    key(app, KeyCode::Home);
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == title && (artist.is_empty() || a.artist == artist)) {
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("no album {title}");
}

fn items(app: &mut App) -> Vec<Item> {
    (0..app.page().rows.len()).filter_map(|i| app.item(i)).collect()
}

/// The titles of the songs of the page, in order, and whether any row is an edition line.
fn songs(app: &mut App) -> (Vec<String>, bool) {
    let all = items(app);
    let editions = all.iter().any(|i| matches!(i, Item::Edition { .. }));
    (all.into_iter().filter_map(|i| if let Item::Track { row, .. } = i { Some(row.title) } else { None }).collect(), editions)
}

#[test]
fn the_list_shows_one_album_and_its_page_lists_every_song_in_order() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    let list = settle(&mut app, 110, 30);
    assert_eq!(list.matches("Now Music").count(), 1, "one entry\n{list}");
    assert_eq!(list.matches("Various Artists").count(), 2, "one entry for each compilation\n{list}");
    to_album(&mut app, "Now Music", "Various Artists");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    let (titles, editions) = songs(&mut app);
    assert!(!editions, "no edition line");
    assert_eq!(titles, ["Song 1", "Song 2", "Song 3", "Song 4"]);
    // Enter on the first song plays it, and the rest follow in order.
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the first song plays", |app| app.now.title == "Song 1" && app.now.playing);
    key(&mut app, KeyCode::Char('q'));
    let queue = settle(&mut app, 110, 30);
    let at: Vec<usize> = (2..=4).filter_map(|n| queue.find(&format!("Song {n}"))).collect();
    assert!(at.len() == 3 && at.windows(2).all(|w| w[0] < w[1]), "the rest is up next, in order\n{queue}");
    app.api.stop();
}

#[test]
fn two_discs_are_in_the_order_of_the_record() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 110, 30);
    to_album(&mut app, "Double Set", "Various Artists");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    let (titles, editions) = songs(&mut app);
    assert!(!editions);
    assert_eq!(titles, ["Disc 1 Song 1", "Disc 1 Song 2", "Disc 2 Song 1", "Disc 2 Song 2"]);
}

#[test]
fn queue_on_the_joined_entry_takes_all_songs_in_order_and_other_albums_are_left_alone() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 110, 30);
    // A second album of another name is its own entry, next to the compilations.
    to_album(&mut app, "Greatest Hits", "");
    to_album(&mut app, "Now Music", "Various Artists");
    app.run("list.queue", &serde_json::Value::Null);
    key(&mut app, KeyCode::Char('q'));
    let queue = settle(&mut app, 110, 30);
    let at: Vec<usize> = (1..=4).filter_map(|n| queue.find(&format!("Song {n}"))).collect();
    assert!(at.len() == 4 && at.windows(2).all(|w| w[0] < w[1]), "all songs queued in order\n{queue}");
    assert!(!queue.contains("Disc 1"), "nothing of the other compilation\n{queue}");
}

#[test]
fn a_search_shows_the_compilation_as_one_album() {
    let _turn = turn_with(torn_discs);
    let mut app = app(true, false);
    settle(&mut app, 110, 30);
    type_line(&mut app, "/Now Music\n");
    let screen = settle(&mut app, 110, 40);
    let albums = items(&mut app).into_iter().filter(|i| matches!(i, Item::Album(a) if a.title == "Now Music")).count();
    assert_eq!(albums, 1, "{screen}");
    assert!(screen.contains("Various Artists"), "{screen}");
}
