//! What leaves an open Song Swarm when something is blocked (#473), and what stays: a song with a blocked guest, a song
//! that a blocked genre or a blocked album artist hides while another copy of it is still there, and a copy that only
//! stands behind a better one. Its own program, because the first test of a program decides what the library holds.

mod common;

use chilpa_api::{Filter, TrackOrder};
use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::time::{Duration, Instant};

/// The four styles, a jazz song with a guest, two songs that stand on a sampler and on the artist's own record, and polkas.
fn music(root: &Path) {
    common::styles(root);
    for (artist, by, album, title, genre) in [
        ("Blue Harbor Trio feat. Gate Guest", "Blue Harbor Trio", "Guests", "Jazz with a guest", "Jazz"),
        ("Copper Lane", "Party Hosts", "Polka Party", "Twin Song", "Polka"),
        ("Copper Lane", "Copper Lane", "Copper Own", "Twin Song", "Folk"),
        ("Silver Lane", "Tape Owner", "Mixed Tape", "Mirror Song", "Folk"),
        ("Silver Lane", "Silver Lane", "Silver Own", "Mirror Song", "Folk"),
        // These fit the polka copy, and a block of "Polka" does not hide them.
        ("Barn Quartet", "Barn Quartet", "Barn Dances", "Barn Song", "Village Polka"),
        ("Mill Trio", "Mill Trio", "Mill Dances", "Mill Song", "Village Polka"),
        ("Orchard Six", "Orchard Six", "Orchard Dances", "Orchard Song", "Village Polka"),
        ("Ferry Duo", "Ferry Duo", "Ferry Dances", "Ferry Song", "Village Polka"),
    ] {
        let folder = root.join(by).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        common::long_wav(&folder.join("1 song.wav"), &[("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TCON", genre), ("TYER", "1973"), ("TRCK", "1")]);
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// The songs of the open list, in order: the id and the title.
fn songs(app: &mut App) -> Vec<(i64, String)> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some((row.id, row.title.clone())) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// Opens a list from the copy of `title` that is on `album`, and gives its songs, that very copy first.
fn open(app: &mut App, title: &str, album: &str) -> Vec<(i64, String)> {
    press(app, &format!(":search {title}\n"));
    settle(app, 100, 24);
    // The search shows one copy and keeps the others behind a row of their own.
    let more = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::More { .. })),
        _ => None,
    };
    if let Some(more) = more {
        app.page().cursor = more;
        press(app, "\n");
        settle(app, 100, 24);
    }
    let copy = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::Track { row, .. } if row.title == title && row.album == album)),
        _ => None,
    };
    app.page().cursor = copy.unwrap_or_else(|| panic!("no row for {title} on {album}"));
    press(app, ":swarm 8\n");
    settle(app, 100, 24);
    let list = songs(app);
    assert!(list.len() > 3 && list[0].1 == title, "{list:?}");
    let row = app.api.track_rows(&[list[0].0]).remove(0).unwrap();
    assert_eq!(row.album, album, "the copy that was chosen");
    list
}

/// Whether Chilpa lists the song with this id, one copy of each record.
fn shown(app: &App, id: i64) -> bool {
    app.api.reader().unwrap().snapshot(&Filter::default(), TrackOrder::Title).ids.contains(&id)
}

fn until(app: &mut App, what: &str, done: impl Fn(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        app.tick();
        assert!(Instant::now() < end, "never: {what}; the list is {:?}", songs(app));
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Reads the folder again with one more song in it, and goes on until the open list was looked through after it.
fn scan(app: &mut App, music: &Path, n: u32) {
    let title = format!("Later {n}");
    let folder = music.join("Zed").join(&title);
    std::fs::create_dir_all(&folder).unwrap();
    common::tiny_wav(&folder.join("1 Tone.wav"), &[("TIT2", &title), ("TPE1", "Zed"), ("TPE2", "Zed"), ("TALB", &title), ("TYER", "2001"), ("TRCK", "1")]);
    assert!(app.api.start_scan(music), "{}", app.api.now_playing().error);
    until(app, "the scan ends", |app| !app.api.scan_status().running);
    let quiet = Instant::now() + Duration::from_millis(1500);
    until(app, "the library is read again", |app| Instant::now() >= quiet && !app.mix_busy());
    settle(app, 100, 24);
}

/// Without the first song, now and after two more scans.
fn only_the_first_goes(app: &mut App, music: &Path, before: &[(i64, String)]) {
    until(app, "the song leaves the list", |app| songs(app) == before[1..]);
    for n in 0..2 {
        scan(app, music, n);
        assert_eq!(songs(app), before[1..], "after scan {n}");
    }
}

#[test]
fn a_song_with_a_blocked_guest_leaves_the_open_list_and_stays_out() {
    let turn = turn_with(music);
    let mut app = app(true, false);
    let before = open(&mut app, "Jazz with a guest", "Guests");
    assert_eq!(app.api.blacklist_toggle_artist("Gate Guest", ""), Some(true));
    only_the_first_goes(&mut app, &turn.join("music"), &before);
    // Unblocked it is back in its place; blocked while another page is open, it is gone when the list is opened again.
    assert_eq!(app.api.blacklist_toggle_artist("Gate Guest", ""), Some(false));
    until(&mut app, "the song is back", |app| songs(app) == before);
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    assert_eq!(app.api.blacklist_toggle_artist("Gate Guest", ""), Some(true));
    settle(&mut app, 100, 24);
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(songs(&mut app), before[1..]);
}

#[test]
fn a_song_of_a_blocked_genre_leaves_the_open_list_although_another_copy_of_it_is_there() {
    let turn = turn_with(music);
    let mut app = app(true, false);
    let before = open(&mut app, "Twin Song", "Polka Party");
    assert_eq!(app.api.blacklist_toggle_genre("Polka"), Some(true));
    only_the_first_goes(&mut app, &turn.join("music"), &before);
    assert!(!shown(&app, before[0].0), "Chilpa hides the copy with the genre");
}

#[test]
fn a_song_of_a_blocked_album_artist_leaves_the_open_list_although_another_copy_of_it_is_there() {
    let turn = turn_with(music);
    let mut app = app(true, false);
    let before = open(&mut app, "Mirror Song", "Mixed Tape");
    assert_eq!(app.api.blacklist_toggle_artist("Tape Owner", ""), Some(true));
    only_the_first_goes(&mut app, &turn.join("music"), &before);
    assert!(!shown(&app, before[0].0), "Chilpa hides the copy of the blocked album artist");
}

#[test]
fn a_song_stays_in_the_open_list_when_a_better_copy_of_its_record_comes_also_with_something_blocked() {
    let turn = turn_with(music);
    let music = turn.join("music");
    let mut app = app(true, false);
    // Somebody is on the blacklist, but nobody of this library.
    assert_eq!(app.api.blacklist_toggle_artist("Nobody Here", ""), Some(true));
    let before = open(&mut app, "Folk song 8", "Record 2");
    assert!(shown(&app, before[0].0));
    let folder = music.join("Maple Hearth").join("Record 2 again");
    std::fs::create_dir_all(&folder).unwrap();
    let tags = [("TIT2", "Folk song 8"), ("TPE1", "Maple Hearth"), ("TPE2", "Maple Hearth"), ("TALB", "Record 2"), ("TCON", "Folk"), ("TYER", "1973"), ("TRCK", "1")];
    common::level(&folder.join("1 song.wav"), 450, 1000, &tags);
    scan(&mut app, &music, 0);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(!shown(&app, before[0].0), "Chilpa prefers the copy at the higher rate now");
    assert_eq!(songs(&mut app), before);
}
