//! Playlist files (#12): `:playlist import FILE` with its report, and `:playlist export FILE`, on ratatui's test
//! backend over a real facade and library. The option of the command line is in `tests/shell_control.rs`.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, playable_wav, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::{Path, PathBuf};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// A folder beside the music, empty.
fn lists(root: &Path) -> PathBuf {
    let folder = root.join("lists");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn import(app: &mut App, file: &Path) {
    press(app, &format!(":playlist import {}\n", file.display()));
    assert!(app.command.is_none(), "{:?}", app.command.as_ref().map(|line| &line.error));
    assert_eq!(app.notice, "Reading the playlist file");
    wait(app, "the import", |app| app.notice != "Reading the playlist file");
}

fn titles(app: &mut App, name: &str) -> Vec<String> {
    let id = app.api.local_playlists().into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no playlist {name}")).id;
    app.api.playlist_rows(id).into_iter().map(|row| row.title).collect()
}

fn error(app: &App) -> &str {
    app.command.as_ref().map(|line| line.error.as_str()).expect("the line stays open with its error")
}

#[test]
fn an_import_finds_songs_by_path_and_by_words_and_names_the_others() {
    let root = turn();
    let lists = lists(&root);
    let mut app = app(true, false);
    let file = lists.join("evening.m3u8");
    let text = "#EXTM3U\n#PLAYLIST:Late night\n\
        #EXTINF:30,Anna Bell - Dew\n../music/Anna Bell/Morning Field/1 Dew.wav\n\
        #EXTINF:31,Anna Bell - Lark\n/another/computer/lark.mp3\n\
        E:\\Music\\Anna Bell\\Morning Field\\02 Gate.mp3\n\
        #EXTINF:30,Nobody - Not Here\nnothere.flac\n\
        https://me:secret@example.org/stream.mp3?token=abc\n\
        #EXTINF:400,Anna Bell - Dew\nlive.flac\n\
        ../music/Anna%20Bell/Morning%20Field/1%20Dew.wav\n";
    std::fs::write(&file, text).unwrap();
    import(&mut app, &file);
    assert_eq!(app.notice, "Imported Late night: 4 of 7 songs found");
    assert_eq!(titles(&mut app, "Late night"), ["Dew", "Lark", "Gate", "Dew"], "in the order of the file, with the repeat");
    let sheet = app.sheet.as_ref().expect("the report");
    assert_eq!(sheet.title, "3 songs were not found");
    let lines: Vec<(&str, &str)> = sheet.lines.iter().map(|(n, said)| (n.as_str(), said.as_str())).collect();
    assert_eq!(lines, [("4", "Nobody - Not Here"), ("5", "https://example.org/stream.mp3 · an address, not opened"), ("6", "Anna Bell - Dew")]);
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("3 songs were not found") && screen.contains("Nobody - Not Here"), "{screen}");
    press(&mut app, "\u{1b}");
    assert!(app.sheet.is_none());

    // The same file again makes a second playlist and leaves the first one alone.
    import(&mut app, &file);
    assert_eq!(app.notice, "Imported Late night (2): 4 of 7 songs found");
    assert_eq!(titles(&mut app, "Late night").len(), 4);
}

#[test]
fn a_file_beside_the_library_is_kept_by_its_path_and_a_repeat_of_it_is_counted() {
    let root = turn();
    let lists = lists(&root);
    playable_wav(&lists.join("Loose.wav"), &[("TIT2", "Loose")]);
    std::fs::write(lists.join("notes.txt"), "no song").unwrap();
    let mut app = app(true, false);
    let file = lists.join("mixed.m3u");
    std::fs::write(&file, "Loose.wav\n../music/Anna Bell/Morning Field/1 Dew.wav\nLoose.wav\nnotes.txt\n").unwrap();
    import(&mut app, &file);
    assert_eq!(app.notice, "Imported mixed: 3 of 4 songs found; 1 repeat was left out");
    let id = app.api.local_playlists().into_iter().find(|p| p.name == "mixed").unwrap().id;
    let paths: Vec<String> = app.api.playlist_rows(id).into_iter().map(|row| row.path).collect();
    assert_eq!(paths.len(), 2);
    assert!(paths[0].ends_with("Loose.wav") && paths[1].ends_with("1 Dew.wav"), "{paths:?}");
    assert_eq!(app.sheet.as_ref().unwrap().lines, [("4".to_string(), "notes.txt".to_string())]);
}

#[test]
fn what_is_no_playlist_file_makes_no_playlist_and_says_why() {
    let root = turn();
    let lists = lists(&root);
    let mut app = app(true, false);
    let before = app.api.local_playlists().len();
    for (name, text, said) in [
        ("none.m3u8", "#EXTM3U\nnothere.flac\n", "None of the songs of none was found, so no playlist was made"),
        ("empty.m3u8", "#EXTM3U\n", "That playlist file names no songs"),
        ("binary.m3u8", "RIFF\0\0\0\0", "That is not a playlist file"),
        ("song.flac", "x", "Only .m3u and .m3u8 files can be imported"),
    ] {
        let file = lists.join(name);
        std::fs::write(&file, text).unwrap();
        import(&mut app, &file);
        assert_eq!(app.notice, said, "{name}");
        assert_eq!(app.sheet.is_some(), name == "none.m3u8", "{name}");
    }
    import(&mut app, &lists.join("gone.m3u8"));
    assert!(app.notice.starts_with("The playlist file could not be read: "), "{}", app.notice);
    assert_eq!(app.api.local_playlists().len(), before);

    press(&mut app, ":playlist import https://example.org/list.m3u8\n");
    assert_eq!(error(&app), "Only files on this computer can be imported or exported, not an address");
    press(&mut app, "\u{1b}:playlist import\n");
    assert_eq!(error(&app), "Name a playlist file, for example :playlist import ~/mix.m3u8");
}

#[test]
fn an_export_is_read_back_and_writes_over_nothing_unasked() {
    let root = turn();
    let lists = lists(&root);
    let mut app = app(true, false);
    press(&mut app, ":playlist export x.m3u8\n");
    assert_eq!(error(&app), "Open a playlist, or put the cursor on one, to export it");
    press(&mut app, "\u{1b}\n");
    settle(&mut app, 100, 24);
    let ids: Vec<i64> = match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|item| match item { Item::Track { row, .. } => Some(row.id), _ => None }).collect(),
        _ => Vec::new(),
    };
    assert!(ids.len() >= 2, "{ids:?}");
    let id = app.api.create_playlist("Mine").unwrap();
    assert_eq!(app.api.add_track_ids_again(id, &ids).added, ids.len());
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    press(&mut app, "l");
    settle(&mut app, 100, 24);

    // The ending is added, and the songs are named in full because the file does not lie over them.
    let file = lists.join("mine.m3u8");
    press(&mut app, &format!(":playlist export {}\n", lists.join("mine").display()));
    assert!(app.command.is_none(), "{:?}", app.command.as_ref().map(|line| &line.error));
    assert!(app.notice.starts_with(&format!("Exported {} songs to ", ids.len())), "{}", app.notice);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Mine\n"), "{text}");
    assert_eq!(text.lines().filter(|line| !line.starts_with('#')).count(), ids.len());

    // A file that is there, and a music folder, only when that is said.
    std::fs::write(&file, "kept").unwrap();
    press(&mut app, &format!(":playlist export {}\n", file.display()));
    assert_eq!(error(&app), "That file is there already; :playlist export! FILE writes over it");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
    press(&mut app, &format!("\u{1b}:playlist export! {}\n", file.display()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let inside = root.join("music").join("mine.m3u8");
    press(&mut app, &format!(":playlist export {}\n", inside.display()));
    assert_eq!(error(&app), "That is a music folder of the library; :playlist export! FILE writes there");
    assert!(!inside.exists());
    press(&mut app, "\u{1b}");

    let songs = titles(&mut app, "Mine");
    import(&mut app, &file);
    assert_eq!(app.notice, format!("Imported Mine (2): {n} of {n} songs found", n = ids.len()));
    assert!(app.sheet.is_none(), "nothing to report");
    assert_eq!(titles(&mut app, "Mine (2)"), songs);
}
