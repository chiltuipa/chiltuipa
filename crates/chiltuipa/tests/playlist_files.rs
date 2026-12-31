//! Playlist files (#12): `:playlist import FILE` with its report, and `:playlist export FILE`, on ratatui's test
//! backend over a real facade and library. The option of the command line is in `tests/shell_control.rs`.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, playable_wav, settle, turn, wait, TempDir};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

/// Reads the music folder again, as after a start.
fn scan_again(app: &mut App) {
    scanned(app);
    assert!(app.api.rescan(), "{}", app.api.now_playing().error);
    scanned(app);
    settle(app, 100, 24);
}

fn scanned(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(60);
    while app.api.scan_status().running {
        assert!(Instant::now() < until, "the reading never ended");
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The songs the library's search has for `words`, as number and path.
fn search(app: &mut App, words: &str) -> Vec<(i64, String)> {
    app.api.reader().expect("the library").find(words, 50).tracks.into_iter().map(|row| (row.id, row.path)).collect()
}

#[test]
fn a_song_that_is_gone_from_its_place_is_looked_for_by_words_and_else_reported() {
    let root = turn();
    let lists = lists(&root);
    // The music folder is not put back between tests: this artist's folder goes again at the end.
    let artist = TempDir::new(root.join("music").join("Zoe Hart"));
    let (old, new) = (artist.join("Tides"), artist.join("Tides moved"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&new).unwrap();
    for title in ["Ebb", "Flood"] {
        playable_wav(&old.join(format!("{title}.wav")), &[("TIT2", title), ("TPE1", "Zoe Hart"), ("TPE2", "Zoe Hart"), ("TALB", "Tides")]);
    }
    let mut app = app(true, false);
    scan_again(&mut app);
    let (before, flood) = (search(&mut app, "Zoe Hart Ebb"), search(&mut app, "Zoe Hart Flood"));
    assert_eq!((before.len(), flood.len()), (1, 1), "{before:?} {flood:?}");

    // A copy is another file, as after a move to another disk, so the row of the old place stays. "Flood" is deleted.
    std::fs::copy(old.join("Ebb.wav"), new.join("Ebb.wav")).unwrap();
    scan_again(&mut app);
    std::fs::remove_dir_all(&old).unwrap();
    scan_again(&mut app);
    let after = search(&mut app, "Zoe Hart Ebb");
    assert_eq!(after.len(), 1, "{after:?}");
    assert_ne!(before[0].0, after[0].0);
    let facts = app.api.reader().expect("the library").catalog_facts(&[before[0].1.clone(), flood[0].1.clone()]).unwrap();
    assert!(facts.contains_key(&before[0].0) && facts.contains_key(&flood[0].0), "the library keeps the rows of the old places");

    let file = lists.join("tides.m3u8");
    std::fs::write(&file, format!("#EXTINF:1,Zoe Hart - Ebb\n{}\n#EXTINF:1,Zoe Hart - Flood\n{}\n", before[0].1, flood[0].1)).unwrap();
    import(&mut app, &file);
    assert_eq!(app.notice, "Imported tides: 1 of 2 songs found");
    let id = app.api.local_playlists().into_iter().find(|p| p.name == "tides").unwrap().id;
    let ids: Vec<i64> = app.api.playlist_rows(id).into_iter().map(|row| row.id).collect();
    assert_eq!(ids, [after[0].0], "the song at its new place");
    assert_eq!(app.sheet.as_ref().expect("the report").lines, [("2".to_string(), "Zoe Hart - Flood".to_string())]);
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
