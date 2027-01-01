//! Tidying up a playlist (#12): songs that stand in it twice, songs whose files are gone, keeping the order that is
//! shown, merging another playlist in and splitting one in two. On ratatui's test backend over a real facade and library.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn, TempDir};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn down(app: &mut App, times: usize) {
    for _ in 0..times {
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
}

/// Types a command that is taken: the line closes.
fn command(app: &mut App, line: &str) {
    press(app, &format!(":{line}\n"));
    assert!(app.command.is_none(), ":{line} was refused: {:?}", app.command.as_ref().map(|line| &line.error));
}

/// A playlist of songs that the library does not hold, one for each letter.
fn letters(app: &mut App, name: &str, songs: &str) -> i64 {
    let pid = app.api.create_playlist(name).expect("create playlist");
    let paths: Vec<String> = songs.chars().map(|c| format!("/nowhere/{c}.flac")).collect();
    assert_eq!(app.api.add_to_playlist(pid, &paths), paths.len());
    pid
}

/// The songs of such a playlist in its own order.
fn order(app: &mut App, pid: i64) -> String {
    app.api.playlist_rows(pid).into_iter().map(|row| row.path.rsplit('/').next().unwrap_or_default().chars().next().unwrap_or('?')).collect()
}

fn ids(app: &mut App, pid: i64) -> Vec<i64> {
    app.api.playlist_rows(pid).into_iter().map(|row| row.id).collect()
}

fn named(app: &mut App, name: &str) -> Option<i64> {
    app.api.local_playlists().into_iter().find(|p| p.name == name).map(|p| p.id)
}

/// Opens the playlist of that name and puts the cursor on its first song.
fn open(app: &mut App, wanted: &str) {
    press(app, ":playlists\n");
    settle(app, 80, 24);
    let at = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::Playlist { name, .. } if name == wanted)),
        _ => None,
    };
    app.page().cursor = at.unwrap_or_else(|| panic!("{wanted} is not in the list"));
    press(app, "l");
    settle(app, 80, 24);
    press(app, "gg");
}

/// Two songs of the library.
fn two_songs(app: &mut App) -> (i64, i64) {
    let found: Vec<i64> = app.api.track_rows(&(1..200).collect::<Vec<i64>>()).into_iter().flatten().map(|row| row.id).take(2).collect();
    (found[0], found[1])
}

/// A folder that goes with the test; the music of `common` is shared and stays as it is.
fn own_folder(name: &str) -> TempDir {
    TempDir::new(common::base_temp().join(format!("chiltuipa-tidy-{}-{name}", std::process::id())))
}

/// Reads two songs of this folder, "Stay" and "Leave", into the library, puts them into a playlist and takes the folder
/// out of the library again, which leaves the files alone.
fn forgotten_pair(app: &mut App, folder: &TempDir) -> i64 {
    for (number, title) in [("1", "Stay"), ("2", "Leave")] {
        common::tiny_wav(&folder.join(format!("{title}.wav")), &[("TIT2", title), ("TPE1", "Zed"), ("TPE2", "Zed"), ("TALB", "Pair"), ("TYER", "2001"), ("TRCK", number)]);
    }
    assert!(app.api.start_scan(folder), "{}", app.api.now_playing().error);
    while app.api.scan_status().running {
        app.api.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut songs: Vec<(String, i64)> =
        app.api.track_rows(&(1..200).collect::<Vec<i64>>()).into_iter().flatten().filter(|row| row.album == "Pair").map(|row| (row.title, row.id)).collect();
    songs.sort();
    assert_eq!(songs.iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Leave", "Stay"]);
    let pid = app.api.create_playlist("Forgotten").expect("create playlist");
    assert_eq!(app.api.add_track_ids_again(pid, &[songs[1].1, songs[0].1]).added, 2);
    let known = app.api.library_folders().into_iter().map(|folder| folder.path).find(|path| path.contains("chiltuipa-tidy-")).expect("the folder");
    assert!(app.api.forget_folder(&known), "{}", app.api.now_playing().error);
    assert!(app.api.playlist_rows(pid).iter().all(|row| !row.available), "the library takes none of them as there");
    settle(app, 80, 24);
    pid
}

#[test]
fn doubles_are_marked_and_taken_out_with_one_key_and_come_back() {
    let _turn = turn();
    let mut app = app(true, false);
    let (a, b) = two_songs(&mut app);
    let pid = app.api.create_playlist("Twice").expect("create playlist");
    assert_eq!(app.api.add_track_ids_again(pid, &[a, b, a, a, b]).added, 5);
    open(&mut app, "Twice");

    command(&mut app, "playlist doubles");
    assert_eq!(app.notice, "3 doubles are marked; d takes them out");
    assert_eq!(ids(&mut app, pid), [a, b, a, a, b], "nothing is changed before the key");
    let screen = settle(&mut app, 80, 24);
    assert_eq!(screen.matches('*').count(), 3, "{screen}");
    press(&mut app, "d");
    assert_eq!(app.notice, "Removed 3 songs from the playlist");
    assert_eq!(ids(&mut app, pid), [a, b]);
    command(&mut app, "playlist doubles");
    assert_eq!(app.notice, "No song stands in this playlist twice");
    press(&mut app, "u");
    assert_eq!(app.notice, "Undo");
    assert_eq!(ids(&mut app, pid), [a, b, a, a, b]);
}

#[test]
fn the_notice_of_doubles_names_no_key_that_refuses() {
    let _turn = turn();
    let mut app = app(true, false);
    let (a, b) = two_songs(&mut app);
    let pid = app.api.create_playlist("Many").expect("create playlist");
    assert_eq!(app.api.add_track_ids_again(pid, &[a, b].repeat(550)).added, 1_100);
    open(&mut app, "Many");
    command(&mut app, "playlist doubles");
    assert_eq!(app.notice, "1098 doubles are marked");
    press(&mut app, "d");
    assert_eq!(app.notice, "That is too many songs for one step; mark fewer");
    assert_eq!(app.api.playlist_rows(pid).len(), 1_100);
}

#[test]
fn songs_of_a_forgotten_folder_are_not_gone_while_their_files_are_there() {
    let _turn = turn();
    let folder = own_folder("there");
    let mut app = app(true, false);
    forgotten_pair(&mut app, &folder);
    open(&mut app, "Forgotten");
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "No file of this playlist is gone");
    assert!(app.sheet.is_none());
    assert!(app.marked_rows().is_empty());
}

#[test]
fn of_a_forgotten_folder_only_the_song_whose_file_was_deleted_is_gone() {
    let _turn = turn();
    let folder = own_folder("deleted");
    let mut app = app(true, false);
    let pid = forgotten_pair(&mut app, &folder);
    std::fs::remove_file(folder.join("Leave.wav")).unwrap();
    open(&mut app, "Forgotten");
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    let sheet = app.sheet.as_ref().expect("the list");
    assert_eq!(sheet.title, "The file of 1 song is gone");
    assert_eq!(sheet.lines, [("2".to_string(), "Zed - Leave".to_string())]);
    press(&mut app, "\u{1b}");
    press(&mut app, "d");
    let left: Vec<String> = app.api.playlist_rows(pid).into_iter().map(|row| row.title).collect();
    assert_eq!(left, ["Stay"]);
}

#[test]
fn a_track_in_an_image_or_a_sheet_goes_by_the_file_that_holds_it() {
    let _turn = turn();
    let folder = own_folder("inside");
    let mut app = app(true, false);
    let (sheet, image) = (folder.join("disc.cue"), folder.join("disc.iso"));
    std::fs::write(&sheet, "no tracks").unwrap();
    std::fs::write(&image, "no tracks").unwrap();
    let mut paths = vec![
        format!("cue:{}#1", sheet.display()),
        format!("cue:{}#1", folder.join("lost.cue").display()),
        format!("sacd:{}#2", image.display()),
        format!("sacd:{}#2", folder.join("lost.iso").display()),
    ];
    // "Not a folder" is another error than "not found" here; Windows has one answer for both.
    if cfg!(unix) {
        paths.push(format!("{}/a.flac", sheet.display()));
    }
    let pid = app.api.create_playlist("Inside").expect("create playlist");
    assert_eq!(app.api.add_to_playlist(pid, &paths), paths.len());
    open(&mut app, "Inside");
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    let places: Vec<&str> = app.sheet.as_ref().expect("the list").lines.iter().map(|(place, _)| place.as_str()).collect();
    assert_eq!(places, ["2", "4"]);
}

#[test]
fn a_folder_that_does_not_answer_holds_up_no_key() {
    let _turn = turn();
    let mut app = app(true, false);
    letters(&mut app, "Slow", "xy");
    open(&mut app, "Slow");
    let (answer, waits) = std::sync::mpsc::channel::<()>();
    assert!(app.disk.submit(move || {
        let _ = waits.recv();
    }));
    command(&mut app, "playlist gone");
    assert_eq!(app.notice, "Looking for the files of this playlist");
    let at = app.page().cursor;
    down(&mut app, 1);
    app.tick();
    assert_eq!(app.page().cursor, at + 1);
    assert!(app.sheet.is_none() && app.marked_rows().is_empty());

    // It is given up after a while, and a later look finds the songs.
    let patience = std::mem::replace(&mut app.gone_patience, std::time::Duration::ZERO);
    app.tick();
    assert_eq!(app.notice, "The files could not be looked at; a disk or network folder may not answer");
    assert!(app.sheet.is_none() && app.marked_rows().is_empty());
    app.gone_patience = patience;
    drop(answer);
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    assert_eq!(app.sheet.as_ref().expect("the list").title, "The files of 2 songs are gone");
}

#[test]
fn songs_whose_files_are_gone_are_listed_and_marked_but_not_those_of_a_server() {
    let _turn = turn();
    let mut app = app(true, false);
    let (here, _) = two_songs(&mut app);
    let pid = letters(&mut app, "Gone", "x");
    assert_eq!(app.api.add_track_ids_again(pid, &[here]).added, 1);
    assert_eq!(app.api.add_to_playlist(pid, &["remote:subsonic/abc/4242".to_string(), "/nowhere/y.flac".to_string()]), 2);
    open(&mut app, "Gone");

    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    let sheet = app.sheet.as_ref().expect("the list");
    assert_eq!(sheet.title, "The files of 2 songs are gone");
    assert_eq!(sheet.lines.iter().map(|(place, _)| place.as_str()).collect::<Vec<_>>(), ["1", "4"]);
    assert!(sheet.lines[0].1.contains('x') && sheet.lines[1].1.contains('y'), "{:?}", sheet.lines);
    press(&mut app, "\u{1b}");
    assert!(app.sheet.is_none());
    press(&mut app, "d");
    assert_eq!(app.notice, "Removed 2 songs from the playlist");
    assert_eq!(app.api.playlist_rows(pid).len(), 2, "the song that is there and the server's stay");
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "No file of this playlist is gone");
    assert!(app.sheet.is_none());
}

#[test]
fn the_order_that_is_shown_is_kept_and_undone() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = letters(&mut app, "Sorted", "dacb");
    open(&mut app, "Sorted");
    command(&mut app, "playlist sort");
    assert_eq!(app.notice, "Choose an order with O first; this keeps it");

    press(&mut app, "OO");
    assert_eq!(app.notice, "Songs by title");
    assert_eq!(order(&mut app, pid), "dacb", "O alone changes nothing");
    command(&mut app, "playlist sort");
    assert_eq!(app.notice, "This is the playlist's own order now");
    assert_eq!(order(&mut app, pid), "abcd");
    // The page is back in the own order, so songs can be moved and the change undone.
    press(&mut app, "u");
    assert_eq!(app.notice, "Undo");
    assert_eq!(order(&mut app, pid), "dacb");
    press(&mut app, "U");
    assert_eq!(order(&mut app, pid), "abcd");
}

#[test]
fn another_playlist_is_merged_in_without_the_songs_that_are_there() {
    let _turn = turn();
    let mut app = app(true, false);
    let one = letters(&mut app, "One", "abc");
    let two = letters(&mut app, "Two", "xbcy");
    letters(&mut app, "Same", "q");
    letters(&mut app, "same", "r");
    app.api.create_playlist("Bare").expect("create playlist");
    open(&mut app, "One");

    command(&mut app, "playlist merge two");
    assert_eq!(app.notice, "Added 2 songs from Two; 2 were already there");
    assert_eq!(order(&mut app, one), "abcxy", "at the end, wherever the cursor is");
    assert_eq!(order(&mut app, two), "xbcy", "the other one stays as it is");
    command(&mut app, "playlist merge Two");
    assert_eq!(app.notice, "4 were already there");
    press(&mut app, "u");
    assert_eq!(order(&mut app, one), "abc");

    for (name, said) in [
        ("One", "The library has no other playlist named One"),
        ("SAME", "More than one playlist is named SAME; rename one first"),
        ("Bare", "The playlist Bare is empty"),
    ] {
        command(&mut app, &format!("playlist merge {name}"));
        assert_eq!(app.notice, said);
        assert_eq!(order(&mut app, one), "abc");
    }
    // "Same" is there too, but this is how the other one is written.
    command(&mut app, "playlist merge same");
    assert_eq!(app.notice, "Added 1 song from same");
    assert_eq!(order(&mut app, one), "abcr");
}

#[test]
fn a_playlist_is_split_at_the_cursor_or_by_marks() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = letters(&mut app, "Long", "abcdef");
    open(&mut app, "Long");
    command(&mut app, "playlist split Rest");
    assert_eq!(app.notice, "Mark the songs that go (x), or put the cursor on the first song of the second part");
    assert_eq!(named(&mut app, "Rest"), None);

    down(&mut app, 4);
    command(&mut app, "playlist split Rest");
    assert_eq!(app.notice, "Moved 2 songs into the new playlist Rest");
    let rest = named(&mut app, "Rest").expect("the new playlist");
    assert_eq!((order(&mut app, pid), order(&mut app, rest)), ("abcd".to_string(), "ef".to_string()));

    // Marked songs go, wherever they stand, and a name that is taken is not used twice.
    press(&mut app, "ggx");
    down(&mut app, 1);
    press(&mut app, "x");
    command(&mut app, "playlist split Rest");
    assert_eq!(app.notice, "Moved 2 songs into the new playlist Rest (2)");
    let second = named(&mut app, "Rest (2)").expect("the new playlist");
    assert_eq!((order(&mut app, pid), order(&mut app, second)), ("bd".to_string(), "ac".to_string()));

    // Undo brings the songs back and leaves the new playlists.
    press(&mut app, "uu");
    assert_eq!(order(&mut app, pid), "abcdef");
    assert_eq!((order(&mut app, rest), order(&mut app, second)), ("ef".to_string(), "ac".to_string()));
}

#[test]
fn the_words_need_an_open_playlist_and_its_own_order() {
    let _turn = turn();
    let mut app = app(true, false);
    for line in ["playlist doubles", "playlist gone", "playlist sort", "playlist merge Two", "playlist split Two"] {
        press(&mut app, &format!(":{line}\n"));
        assert_eq!(app.command.as_ref().map(|line| line.error.as_str()), Some("Open a playlist first"), "{line}");
        press(&mut app, "\u{1b}");
    }
    let pid = letters(&mut app, "Shown", "ba");
    open(&mut app, "Shown");
    press(&mut app, "O");
    for line in ["playlist doubles", "playlist merge Two", "playlist split Two"] {
        command(&mut app, line);
        assert_eq!(app.notice, "Press O to return to the playlist's own order", "{line}");
    }
    // Looking is possible in every order; marks are only where songs can be taken out.
    command(&mut app, "playlist gone");
    settle(&mut app, 80, 24);
    assert_eq!(app.sheet.as_ref().expect("the list").lines.len(), 2);
    press(&mut app, "\u{1b}");
    assert!(app.marked_rows().is_empty());
    assert_eq!(order(&mut app, pid), "ba");
}

#[test]
fn a_very_long_playlist_is_not_sorted_in_place_and_says_what_to_do() {
    let _turn = turn();
    let mut app = app(true, false);
    let pid = app.api.create_playlist("Endless").expect("create playlist");
    let paths: Vec<String> = (0..1_100).rev().map(|i| format!("/nowhere/{i:04}.flac")).collect();
    assert_eq!(app.api.add_to_playlist(pid, &paths), paths.len());
    open(&mut app, "Endless");
    press(&mut app, "OO");
    command(&mut app, "playlist sort");
    assert!(app.notice.starts_with("This playlist is too long for that"), "{}", app.notice);
    assert!(app.api.playlist_rows(pid)[0].path.ends_with("1099.flac"));
}
