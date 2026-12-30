//! The folders page: the folders of the library, looking into one, playing from it, adding one, reading them again
//! and taking one out, which leaves every file where and as it was.

mod common;

use chiltuipa::app::{App, FolderLine};
use chiltuipa::platform::{link_folder, real_path};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, '<' => KeyCode::Left, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn names(app: &App) -> Vec<String> {
    app.folders.as_ref().map(|page| page.lines.iter().map(|line| line.text(&app.api)).collect()).unwrap_or_default()
}

fn cursor(app: &App) -> String {
    app.folders.as_ref().map(|page| page.lines[page.cursor].text(&app.api)).unwrap_or_default()
}

/// Every file under `root` with its bytes and the time it was written.
fn files(root: &Path) -> BTreeMap<std::path::PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), (std::fs::read(&path).unwrap(), entry.metadata().unwrap().modified().unwrap()));
        }
    }
    found
}

#[test]
#[cfg_attr(windows, ignore = "a long temporary folder cuts the line the test looks for")]
fn folders_are_looked_through_added_read_again_and_taken_out_and_no_file_changes() {
    let turn = turn();
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    press(&mut app, "T");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Library folders") && screen.contains("> ") && screen.contains("6 tracks"), "{screen}");
    // Into the folder, to the record's folder, and back by Left.
    press(&mut app, "\n");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Anna Bell/") && names(&app).iter().any(|l| l.starts_with("夜の庭園/")), "{screen}");
    press(&mut app, "\n\n");
    let songs: Vec<String> = app.folders.as_ref().unwrap().lines.iter().filter_map(|l| if let FolderLine::Song(row) = l { Some(row.title.clone()) } else { None }).collect();
    assert_eq!(songs, ["Dew", "Gate", "Lark"]);
    // A song plays with the songs of its folder as the queue.
    press(&mut app, "j\n");
    wait(&mut app, "the second song plays", |app| app.now.playing && app.now.title == "Gate");
    assert_eq!((app.now.index, app.now.count), (1, 3));
    app.api.stop();
    press(&mut app, "<");
    assert!(app.folders.as_ref().unwrap().dir.ends_with("Anna Bell"));
    assert!(cursor(&app).starts_with("Morning Field/"), "the cursor is on the folder that was left");
    press(&mut app, "d");
    assert!(app.folders.as_ref().unwrap().notice.contains("Only a whole folder"), "a folder inside one cannot be taken out");
    press(&mut app, "<<");
    assert!(app.folders.as_ref().unwrap().dir.is_empty());

    // A second folder is added with a (the command line), read by Chilpa's scanner, and listed when done.
    let more = turn.join("more-music");
    common::many(&more, 3);
    let before = files(turn.as_path().join("music").as_path()).into_iter().chain(files(&more)).collect::<Vec<_>>();
    press(&mut app, "a");
    press(&mut app, &format!("{}\n", more.display()));
    assert!(app.notice.starts_with("Reading"), "{:?}", app.notice);
    // While the scan runs a second one is refused, and the facade's own words are shown.
    press(&mut app, "r");
    assert!(app.folders.as_ref().unwrap().notice.contains("already running"), "{:?}", app.folders.as_ref().unwrap().notice);
    wait(&mut app, "the scan", |a| a.notice.starts_with("Finished reading"));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("more-music") && screen.contains("3 tracks"), "the new folder is listed\n{screen}");
    // The whole library is read again, and its end is said.
    press(&mut app, "r");
    wait(&mut app, "the second reading", |a| a.notice.starts_with("The library was read again"));

    // Taking out asks; n and Escape keep it, and a held or an early y does nothing.
    let at = names(&app).iter().position(|l| l.contains("more-music")).unwrap();
    app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    press(&mut app, &"j".repeat(at));
    for no in ["n", "\u{1b}"] {
        press(&mut app, "d");
        assert!(settle(&mut app, 100, 30).contains("Take this folder out of the library?"));
        press(&mut app, no);
        assert!(!app.asks() && names(&app).len() == 2, "{no:?} keeps it");
    }
    press(&mut app, "dy");
    assert!(app.asks() && names(&app).len() == 2, "a y typed before the question was on the screen is no answer");
    let narrow = settle(&mut app, 40, 20);
    assert!(narrow.contains("Take this folder") && narrow.contains("> more-music"), "{narrow}");
    app.key(KeyEvent::new_with_kind(KeyCode::Char('y'), KeyModifiers::NONE, KeyEventKind::Repeat));
    assert!(app.asks(), "a held key is no answer");
    settle(&mut app, 100, 30);
    press(&mut app, "y");
    assert!(!names(&app).iter().any(|l| l.contains("more-music")), "{:?}", names(&app));
    assert!(app.folders.as_ref().unwrap().notice.starts_with("Out of the library"), "{:?}", app.folders.as_ref().unwrap().notice);
    press(&mut app, "\u{1b}");
    assert!(app.folders.is_none());
    let list = settle(&mut app, 100, 30);
    assert!(!list.contains("Record 01"), "the albums are gone from the list\n{list}");
    let after = files(turn.as_path().join("music").as_path()).into_iter().chain(files(&more)).collect::<Vec<_>>();
    assert!(before == after, "a file was changed, moved or removed");
}

#[test]
fn the_key_opens_it_from_a_list_but_not_inside_a_sequence_or_what_is_typed() {
    let _turn = turn();
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    let tab = app.tabs.active();
    press(&mut app, "gt");
    assert_ne!(app.tabs.active(), tab);
    press(&mut app, "gT");
    assert!(app.folders.is_none() && app.tabs.active() == tab, "gT is the previous tab");
    press(&mut app, ":T");
    assert!(app.folders.is_none() && app.command.is_some(), "typed text");
    press(&mut app, "\u{1b}T");
    assert!(app.folders.is_some());
    press(&mut app, "\u{1b}:folders\n");
    assert!(app.folders.is_some(), "the command does the same");
}

#[test]
fn the_mouse_chooses_and_opens_and_never_answers() {
    let _turn = turn();
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    press(&mut app, "T\n");
    let screen = settle(&mut app, 100, 30);
    let row = screen.lines().position(|line| line.contains("> Anna Bell/")).expect("the first folder") as u16 + 1;
    let click = |app: &mut App| app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 6, row, modifiers: KeyModifiers::NONE });
    click(&mut app);
    assert!(cursor(&app).starts_with("夜の庭園/"), "{}", cursor(&app));
    click(&mut app);
    assert!(app.folders.as_ref().unwrap().dir.ends_with("夜の庭園"), "the second click opens it: {}", app.folders.as_ref().unwrap().dir);
    press(&mut app, "<<d");
    settle(&mut app, 100, 30);
    for _ in 0..3 {
        click(&mut app);
        settle(&mut app, 100, 30);
    }
    assert!(app.asks() && names(&app).len() == 1, "a click is no answer");
}

#[test]
fn a_reading_that_was_cut_off_does_not_lock_the_library_for_ever() {
    let turn = turn();
    let more = turn.join("cut-off");
    common::many(&more, 60);
    let mut first = app(false, false);
    settle(&mut first, 100, 30);
    press(&mut first, &format!(":add {}\n", more.display()));
    // The program ends in the middle of the reading.
    drop(first);
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    if !app.api.scan_status().can_resume {
        eprintln!("the reading was over before the program ended; nothing to see here");
        return;
    }
    let other = turn.join("other");
    common::many(&other, 1);
    press(&mut app, &format!(":add {}\n", other.display()));
    let screen = settle(&mut app, 160, 30);
    assert!(screen.contains("was cut off"), "{screen}");
    press(&mut app, "\u{1b}\u{1b}Tr");
    wait(&mut app, "the reading", |a| a.notice.starts_with("The library was read again"));
    assert!(names(&app).iter().any(|line| line.contains("cut-off") && line.contains("60 tracks")), "{:?}", names(&app));
}

#[test]
#[cfg_attr(windows, ignore = "needs a sound output the runner has not")]
fn taking_out_a_folder_keeps_the_music_of_one_inside_it_that_is_in_the_library_too() {
    let turn = turn();
    let outer = turn.join("outer");
    common::many(&outer, 3);
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    // The inner one first, so that its song belongs to the outer one, which reads it last.
    for folder in [outer.join("Zed").join("Record 02"), outer.clone()] {
        press(&mut app, &format!(":add {}\n", folder.display()));
        wait(&mut app, "the scan", |a| a.notice.starts_with("Finished reading"));
    }
    press(&mut app, "T");
    let at = names(&app).iter().position(|line| line.starts_with("outer ")).expect("the outer folder");
    app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    press(&mut app, &"j".repeat(at));
    press(&mut app, "d");
    settle(&mut app, 100, 30);
    press(&mut app, "y");
    wait(&mut app, "the inner folder is read again", |a| a.notice.starts_with("The library was read again"));
    settle(&mut app, 100, 30);
    let left: Vec<String> = names(&app).into_iter().filter(|line| line.starts_with("outer") || line.starts_with("Record")).collect();
    assert_eq!(left, [format!("Record 02 · 1 track · By hand · {}", outer.join("Zed").join("Record 02").display())]);
}

/// What a listener has put into the library about a song and its record, and cannot get back from the files.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    song: (i32, bool, usize),
    record: (i32, bool),
    /// The songs of the playlist by id, in its order.
    playlist: Vec<i64>,
}

/// The song, its record and the playlist the marks were put on.
#[derive(Clone, Copy)]
struct Marked {
    song: i64,
    record: i64,
    playlist: i64,
}

fn entries(app: &mut App, marked: Marked) -> Vec<chilpa_api::TrackRow> {
    let (entries, _) = app.api.timed_playlist_entries(marked.playlist, "", true, "");
    entries.into_iter().filter_map(|entry| if let chilpa_api::TrackEntry::Track(row) = entry { Some(row) } else { None }).collect()
}

fn kept(app: &mut App, marked: Marked) -> Kept {
    let marks = app.api.marks().expect("the marks are read");
    let (song, record) = (marked.song.to_string(), marked.record.to_string());
    let plays = app.api.track_rows(&[marked.song]).into_iter().flatten().map(|row| row.plays).next().expect("the library knows the song");
    Kept {
        song: (marks.stars("track", marked.song), marks.favorite("track", &song), plays),
        record: (marks.stars("album", marked.record), marks.favorite("album", &record)),
        playlist: entries(app, marked).into_iter().map(|row| row.id).collect(),
    }
}

/// Which songs of the playlist can be played.
fn playable(app: &mut App, marked: Marked) -> Vec<bool> {
    entries(app, marked).into_iter().map(|row| row.available).collect()
}

fn add(app: &mut App, folder: &Path) {
    app.notice.clear();
    press(app, &format!(":add {}\n", folder.display()));
    wait(app, "the folder is read", |app| app.notice.starts_with("Finished reading"));
}

/// Waits for the end of a reading that was not started from the page or the command line, which say nothing of it.
fn scanned(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(60);
    while app.api.scan_status().running {
        assert!(Instant::now() < until, "the reading never ended");
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_again(app: &mut App) {
    if app.folders.is_none() {
        press(app, "T");
    }
    app.notice.clear();
    press(app, "r");
    wait(app, "the library is read again", |app| app.notice.starts_with("The library was read again"));
}

fn songs_in(app: &mut App, folder: &Path) -> Vec<chilpa_api::TrackRow> {
    app.api.reader().expect("the library").folder(&folder.to_string_lossy()).tracks
}

/// A folder of two records in the library: a song of the first one was played, rated 4 stars and hearted, its
/// record 5 stars and hearted, and it stands in a playlist behind the song of the second.
fn marked_folder(app: &mut App, folder: &Path) -> (Marked, Kept) {
    common::many(folder, 2);
    add(app, folder);
    let row = songs_in(app, &folder.join("Zed").join("Record 01")).remove(0);
    let other = songs_in(app, &folder.join("Zed").join("Record 02")).remove(0);
    app.start_song(std::slice::from_ref(&row), 0);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.api.track_rows(&[row.id]).into_iter().flatten().all(|row| row.plays == 0) {
        assert!(std::time::Instant::now() < until, "the song was played to its end and is not counted");
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(app.api.rate_as("track", row.id, 4) && app.api.rate_as("album", row.album_id, 5));
    assert!(app.api.set_favorite("track", &row.id.to_string(), true) && app.api.set_favorite("album", &row.album_id.to_string(), true));
    let playlist = app.api.create_playlist("Kept").expect("a playlist");
    app.api.add_track_ids_to_playlist(playlist, &[other.id, row.id]);
    let marked = Marked { song: row.id, record: row.album_id, playlist };
    let before = kept(app, marked);
    assert_eq!(before, Kept { song: (4, true, 1), record: (5, true), playlist: vec![other.id, row.id] });
    assert_eq!(playable(app, marked), [true, true]);
    (marked, before)
}

/// Taking a folder out loses nothing the listener made: stars, hearts, plays and the places in a playlist stay in
/// the library (the songs cannot be played meanwhile, and the lists do not show them), also when the library is
/// read again and the program is started again in between, and are those of the same songs when it is added again.
#[test]
#[cfg_attr(windows, ignore = "needs a sound output the runner has not")]
fn a_folder_taken_out_and_added_again_has_its_stars_hearts_plays_and_playlist_places() {
    let turn = turn();
    let folder = turn.join("marked");
    let mut first = app(false, false);
    settle(&mut first, 100, 30);
    let (marked, before) = marked_folder(&mut first, &folder);

    press(&mut first, "T");
    let at = names(&first).iter().position(|line| line.starts_with("marked ")).expect("the folder");
    first.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    press(&mut first, &"j".repeat(at));
    press(&mut first, "d");
    settle(&mut first, 100, 30);
    press(&mut first, "y");
    assert!(first.folders.as_ref().unwrap().notice.starts_with("Out of the library"));
    assert_eq!(kept(&mut first, marked), before, "right after it was taken out");
    assert_eq!(playable(&mut first, marked), [false, false], "its songs stay in the playlist and cannot be played");
    read_again(&mut first);
    assert_eq!(kept(&mut first, marked), before, "after the rest of the library was read again");
    drop(first);

    let mut app = app(false, false);
    let list = settle(&mut app, 100, 30);
    // The other record: the song that was played last is on the line at the bottom.
    assert!(!list.contains("Record 02") && list.contains("Morning Field"), "the lists do not show it\n{list}");
    assert_eq!(kept(&mut app, marked), before, "after the program was started again");
    add(&mut app, &folder);
    let back = songs_in(&mut app, &folder.join("Zed").join("Record 01")).remove(0);
    assert_eq!((back.id, back.album_id), (marked.song, marked.record), "the same song and record, not new ones");
    assert_eq!(kept(&mut app, marked), before, "after it was added again");
    assert_eq!(playable(&mut app, marked), [true, true]);
}

/// A music share that is away, gone altogether or an empty mount point: reading again drops nothing, the folder
/// says that it is not found, and all is as before when it is back.
#[test]
#[cfg_attr(windows, ignore = "needs a sound output the runner has not")]
fn reading_again_while_a_folder_cannot_be_reached_drops_nothing() {
    let turn = turn();
    let (folder, away) = (turn.join("marked"), turn.join("away"));
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    let (marked, before) = marked_folder(&mut app, &folder);
    let gone = |app: &mut App, what: &str| {
        assert_eq!(kept(app, marked), before, "{what}");
        assert_eq!(playable(app, marked), [false, false], "{what}");
        assert!(names(app).iter().any(|line| line.starts_with("marked · Not found on disk")), "{what}: {:?}", names(app));
        assert_eq!(songs_in(app, &folder.join("Zed").join("Record 01")).len(), 1, "{what}: its songs are still in the library");
    };

    std::fs::rename(&folder, &away).unwrap();
    read_again(&mut app);
    gone(&mut app, "the folder is gone");
    std::fs::create_dir(&folder).unwrap();
    read_again(&mut app);
    gone(&mut app, "the mount point is there and empty");

    std::fs::remove_dir(&folder).unwrap();
    std::fs::rename(&away, &folder).unwrap();
    read_again(&mut app);
    assert_eq!(kept(&mut app, marked), before, "the folder is back");
    assert_eq!(playable(&mut app, marked), [true, true]);
    assert!(names(&app).iter().any(|line| line.starts_with("marked · 2 tracks")), "{:?}", names(&app));
}

#[test]
fn schedule_cycles_and_saves_and_r_reads_one_folder_while_capital_r_reads_all() {
    let turn = turn();
    let other = turn.join("other-music");
    common::many(&other, 1);
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    add(&mut app, &other);

    press(&mut app, "T");
    let at = names(&app).iter().position(|line| line.starts_with("other-music ")).expect("the other folder");
    app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    press(&mut app, &"j".repeat(at));
    assert!(cursor(&app).contains("· By hand ·"), "default schedule: {}", cursor(&app));

    for expected in ["At start", "Every 12 hours", "Every 24 hours", "Weekly", "By hand"] {
        press(&mut app, "s");
        assert!(cursor(&app).contains(&format!("· {expected} ·")), "expected {expected}: {}", cursor(&app));
        assert!(app.folders.as_ref().unwrap().notice.contains(expected));
    }

    // `r` on one folder scans only that folder.
    app.notice.clear();
    press(&mut app, "r");
    assert!(app.folders.as_ref().unwrap().notice.contains("Reading this folder again"), "{:?}", app.folders.as_ref().unwrap().notice);
    // A folder is added under its real path; the temporary folder of a test may be a link or a short name of Windows.
    assert_eq!(Path::new(&app.api.scan_status().root), real_path(&other).unwrap());
    wait(&mut app, "one folder is read again", |a| a.notice.starts_with("The library was read again"));

    // `R` reads all folders of the library.
    app.notice.clear();
    press(&mut app, "R");
    assert!(app.folders.as_ref().unwrap().notice.contains("Reading the folders of the library again"), "{:?}", app.folders.as_ref().unwrap().notice);
    assert!(app.api.scan_status().root.is_empty(), "all-folder rescan has no single root");
    wait(&mut app, "all folders are read again", |a| a.notice.starts_with("The library was read again"));

    // Inside a folder, `s` explains that only a whole library folder has a schedule.
    press(&mut app, "\n");
    press(&mut app, "s");
    assert!(app.folders.as_ref().unwrap().notice.contains("Only a whole folder"), "{:?}", app.folders.as_ref().unwrap().notice);
}

/// Chilpa keeps a folder as it was given, here by a link. The same folder added by its real path, by the link or with
/// `--add` is that folder, not a second one with every song twice.
#[test]
fn a_folder_the_library_has_under_another_name_is_not_added_a_second_time() {
    let turn = turn();
    let (folder, link) = (turn.join("behind-the-link"), turn.join("linked-music"));
    common::many(&folder, 1);
    link_folder(&folder, &link).unwrap();
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    assert!(app.api.start_scan(&link), "{}", app.api.now_playing().error);
    scanned(&mut app);
    let roots = |app: &mut App| app.api.library_folders().into_iter().map(|f| f.path).collect::<Vec<_>>();
    let before = roots(&mut app);
    assert!(before.iter().any(|path| Path::new(path) == link), "{before:?}");

    for name in [&folder, &link] {
        add(&mut app, name);
        assert_eq!(roots(&mut app), before, "added as {}", name.display());
    }
    let mut waiting = std::collections::VecDeque::from([folder.clone()]);
    assert!(chiltuipa::adding::next(&mut app.api, &mut waiting));
    assert_eq!(Path::new(&app.api.scan_status().root), link);
    scanned(&mut app);
    assert_eq!(roots(&mut app), before, "added with --add");
    assert_eq!(songs_in(&mut app, &link.join("Zed").join("Record 01")).len(), 1);
}

#[test]
fn missing_song_line_and_enter_say_to_press_r() {
    let _turn = turn();
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    press(&mut app, "T\n\n\n");
    let page = app.folders.as_mut().expect("folders open");
    let at = page.lines.iter().position(|line| matches!(line, FolderLine::Song(_))).expect("a song line");
    page.cursor = at;
    if let FolderLine::Song(row) = &mut page.lines[at] {
        row.available = false;
    }
    let text = cursor(&app);
    assert!(text.contains("File not found. r reads this folder again"), "{text}");
    press(&mut app, "\n");
    assert_eq!(app.folders.as_ref().unwrap().notice, "File not found. r reads this folder again");
}

/// Replacing a song file with a copy under a different extension keeps marks
/// and playlist membership on the original row.
#[test]
#[cfg_attr(windows, ignore = "needs a sound output the runner has not")]
fn replacing_a_file_under_another_extension_reports_what_is_kept() {
    let turn = turn();
    let folder = turn.join("replace");
    let mut app = app(false, false);
    settle(&mut app, 100, 30);
    let (marked, before) = marked_folder(&mut app, &folder);
    let dir = folder.join("Zed").join("Record 01");
    let old_row = songs_in(&mut app, &dir).remove(0);
    let old_path = std::path::PathBuf::from(&old_row.path);
    let new_ext = if old_path.extension().and_then(|e| e.to_str()) == Some("flac") { "wav" } else { "flac" };
    let new_path = old_path.with_extension(new_ext);
    std::fs::rename(&old_path, &new_path).unwrap();
    read_again(&mut app);
    let after_kept = kept(&mut app, marked);
    assert_eq!(after_kept.song.0, before.song.0, "track stars stay on the original row");
    assert_eq!(after_kept.song.1, before.song.1, "track heart stays on the original row");
    assert_eq!(after_kept.song.2, before.song.2, "track plays stay on the original row");
    assert_eq!(after_kept.record, before.record, "album stars and heart stay");
    assert_eq!(after_kept.playlist, before.playlist, "playlist entries stay");
}
