//! `--play WORDS` with the playlists of the library: a playlist whose name holds the words is the theme or
//! joins it, and a genre and words that no song has together are said with numbers (#241). Made-up music;
//! one profile for the whole file, so each test uses names of its own.

mod common;

use chiltuipa::app::play_words::{understand, Outcome};
use chiltuipa::app::App;
use common::{app, settle, playable_wav, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

/// Hip-Hop with and without Christmas, Christmas music tagged "Ambient", "Electronic" and "Miscellaneous", rock
/// without Christmas, and a few songs for the lists made in the tests.
fn music(root: &Path) {
    let song = |artist: &str, album: &str, title: &str, genre: &str| {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        let mut tags = vec![("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TRCK", "1")];
        if !genre.is_empty() {
            tags.push(("TCON", genre));
        }
        playable_wav(&folder.join(format!("{title}.wav")), &tags);
    };
    for title in ["Frost Day", "Snow Rap", "Plain Flow"] {
        song("Rhyme Co", "Beats", title, "Hip-Hop");
    }
    song("Beat Crew", "Christmas Remix", "Jingle Beat", "Hip-Hop");
    for title in ["Cocoa One", "Cocoa Two"] {
        song("Dusty Tapes", "Cosy Christmas 3", title, "Ambient");
    }
    song("Quiet Room", "Winter Loop", "Snowfall", "Electronic");
    song("Odd Artist", "Misc Pile", "Sleigh Bell Study", "Miscellaneous");
    song("Carol Choir", "Winter", "Christmas Eve", "");
    for title in ["Granite", "Slate", "Pebble"] {
        song("Mountain", "Climb", title, "Rock");
    }
    for title in ["Open One", "Open Two"] {
        song("Gate A", "Gates", title, "Folk");
    }
    song("Gate B", "Gates", "Shut One", "Folk");
    // A guest of the blocked artist: Chilpa's own list never hides it, the ban of this program must.
    song("Gate A", "Gates", "Guest Cut (feat. Gate B)", "Soul");
    for n in 1..=22 {
        song("Long Player", "Long Play", &format!("Long {n:02}"), "Jazz");
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

fn said(app: &mut App, words: &str) -> String {
    match understand(&mut app.api, words) {
        Outcome::Theme(theme) => theme.line().to_string(),
        Outcome::Seed { name, .. } => format!("seed {name}"),
        Outcome::Ask(_) => "ask".to_string(),
        Outcome::Nothing(why) => format!("nothing {why}"),
    }
}

fn path_of(app: &mut App, title: &str) -> String {
    app.api.reader().unwrap().find(title, 5).tracks.iter().find(|t| t.title == title).unwrap_or_else(|| panic!("{title}")).path.clone()
}

/// A playlist of the library with these songs, by title.
fn playlist(app: &mut App, name: &str, titles: &[&str]) -> i64 {
    let paths: Vec<String> = titles.iter().map(|t| path_of(app, t)).collect();
    let id = app.api.create_playlist(name).expect("a playlist");
    assert_eq!(app.api.add_to_playlist(id, &paths), paths.len());
    id
}

/// What is heard in `skips` skips, by title.
fn hear(app: &mut App, skips: usize) -> Vec<String> {
    let mut heard = Vec::new();
    for _ in 0..skips {
        heard.push(app.now.path.clone());
        app.api.next_track();
        wait(app, "the next song", |app| !app.now.path.is_empty() && app.now.path != *heard.last().unwrap());
    }
    heard
}

const LONG: [&str; 22] = ["Long 01", "Long 02", "Long 03", "Long 04", "Long 05", "Long 06", "Long 07", "Long 08", "Long 09", "Long 10", "Long 11", "Long 12", "Long 13", "Long 14", "Long 15", "Long 16", "Long 17", "Long 18", "Long 19", "Long 20", "Long 21", "Long 22"];

/// The lists these tests use, made once (a list is kept between the tests of this file).
fn lists(app: &mut App) {
    let have: Vec<String> = app.api.cached_playlists().into_iter().map(|p| p.name).collect();
    for (name, titles) in [
        ("Cosy Hip Hop Christmas Tape", &["Jingle Beat", "Cocoa One", "Snowfall", "Sleigh Bell Study"][..]),
        ("Cosy Hip Hop Christmas Tape Two", &["Granite"]),
        ("Gate Tape", &["Open One", "Open Two", "Shut One"]),
        ("Guest Tape", &["Open One", "Guest Cut (feat. Gate B)"]),
        ("Porch Tape", &["Granite", "Slate"]),
        ("Long Tape", &LONG),
    ] {
        if !have.iter().any(|h| h == name) {
            playlist(app, name, titles);
        }
    }
}

fn tape(app: &mut App) -> i64 {
    lists(app);
    app.api.cached_playlists().into_iter().find(|p| p.name == "Cosy Hip Hop Christmas Tape").unwrap().id
}

#[test]
fn a_playlist_named_by_the_words_is_the_theme_and_the_exact_name_wins() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    let id = tape(&mut app);
    // The whole name, in any spelling: that playlist alone; the longer name that holds it does not join.
    for typed in ["cosy hip hop christmas tape", "Cosy-Hip-Hop CHRISTMAS tape"] {
        assert_eq!(said(&mut app, typed), "Playlist \"Cosy Hip Hop Christmas Tape\": 4 songs. They repeat soon", "{typed}");
    }
    // The list itself is as it was.
    let rows: Vec<String> = app.api.playlist_rows(id).into_iter().map(|row| row.title).collect();
    assert_eq!(rows, ["Jingle Beat", "Cocoa One", "Snowfall", "Sleigh Bell Study"]);
    // It plays, and only its songs.
    press(&mut app, ":play cosy hip hop christmas tape\n");
    let screen = settle(&mut app, 80, 24);
    println!("{screen}");
    assert!(app.notice.starts_with("Playlist \"Cosy Hip Hop Christmas Tape\": 4 songs"), "{}", app.notice);
    wait(&mut app, "it plays", |app| app.now.playing);
    let heard = hear(&mut app, 12);
    assert!(heard.iter().all(|p| ["Jingle Beat", "Cocoa One", "Snowfall", "Sleigh Bell Study"].iter().any(|t| p.contains(t))), "{heard:?}");
}

#[test]
fn a_genre_and_words_join_the_playlists_that_hold_them_and_a_song_in_both_is_there_once() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    tape(&mut app);
    // The genre with Christmas in an album has one song (it is also in the first playlist); the two playlists whose
    // names hold the words have four and one: five songs, not six.
    let line = said(&mut app, "hip hop christmas");
    assert_eq!(line, "Hip-Hop + \"christmas\" + 2 playlists: 5 songs. They repeat soon");
    // The smart playlist this made for the words is no playlist of the listener's: it does not find itself.
    assert_eq!(said(&mut app, "hip hop christmas"), line);
    // Words that are in the name of a playlist only, no genre, no title: the playlists are the theme.
    assert_eq!(said(&mut app, "gate tape"), "Playlist \"Gate Tape\": 3 songs. They repeat soon");
    // A playlist of enough songs does not say that it repeats soon, and says no length.
    assert_eq!(said(&mut app, "long tape"), "Playlist \"Long Tape\": 22 songs");
    // A playlist is not matched by a part of a word (the albums are, as the search box reads them).
    assert!(!said(&mut app, "gat").contains("Playlist"));
}

#[test]
fn a_genre_and_words_with_no_song_in_both_say_the_numbers_and_the_next_step() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    tape(&mut app);
    let said_none = said(&mut app, "rock christmas");
    assert!(said_none.starts_with("Nothing is both Rock and \"christmas\". Playing it: 4 songs, then a Song Swarm"), "{said_none}");
    assert!(said_none.chars().count() <= 80, "{said_none}");
    // The words alone play, never the whole genre.
    press(&mut app, ":play rock christmas\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    let heard = hear(&mut app, 3);
    assert!(heard.iter().all(|p| !p.contains("Mountain")), "the whole genre was played: {heard:?}");
    // Words nothing has at all: the old answer, no offer.
    assert_eq!(said(&mut app, "rock zebra"), "nothing Nothing fits Rock + \"zebra\": no song has all of it");
}

#[test]
fn songs_the_blacklist_hides_stay_out_of_a_playlist_that_plays() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    lists(&mut app);
    assert_eq!(app.api.blacklist_toggle_artist("Gate B", ""), Some(true), "{}", app.api.now_playing().error);
    press(&mut app, ":play gate tape\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    let heard = hear(&mut app, 12);
    app.api.blacklist_toggle_artist("Gate B", "");
    assert!(heard.iter().all(|p| !p.contains("Shut One")), "a blocked song was played: {heard:?}");
    assert!(heard.iter().any(|p| p.contains("Open One")) && heard.iter().any(|p| p.contains("Open Two")), "{heard:?}");
}

#[test]
fn a_song_added_to_the_playlist_later_joins_at_the_next_round() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    lists(&mut app);
    let id = app.api.cached_playlists().into_iter().find(|p| p.name == "Porch Tape").unwrap().id;
    press(&mut app, ":play porch tape\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    let pebble = path_of(&mut app, "Pebble");
    app.api.add_to_playlist(id, std::slice::from_ref(&pebble));
    let heard = hear(&mut app, 60);
    assert!(heard.contains(&pebble), "the new song never came: {} songs heard", heard.len());
}

/// The race: the artist is blocked, and `:play` follows before any tick has told the app and before the library's own
/// reader could know. What is sent to the player is looked at with the list as it is now: a guest of the blocked
/// artist (which Chilpa's list never hides) is not in the queue that was just sent.
#[test]
fn a_song_of_an_artist_blocked_a_moment_ago_is_never_sent_to_the_player() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    lists(&mut app);
    assert_eq!(app.api.blacklist_toggle_artist("Gate B", ""), Some(true), "{}", app.api.now_playing().error);
    press(&mut app, ":play guest tape\n");
    let queued = app.api.queue_paths().to_vec();
    app.api.blacklist_toggle_artist("Gate B", "");
    assert!(!queued.iter().any(|p| p.contains("Guest Cut")), "a song of a blocked artist was sent: {queued:?}");
    assert!(queued.iter().any(|p| p.contains("Open One")), "{queued:?}");
}
