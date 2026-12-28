//! A banned artist is never heard, proved at the output: every way a song can start is tried with one invented
//! artist on Chilpa's blacklist, and not one sample of that artist reaches the device, as the artist or as a guest.
//!
//! The songs are of one level each, so the output says which of them sounded. The output's file is a pipe that is
//! read all the time: every opening of the device is in what is heard, also one that lasts a moment. Without a ban the
//! same steps are heard, which shows that the ear works.

mod common;

use chiltuipa::app::{App, Item};
use common::{app as fresh, level, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The level of every song that must not sound, of the songs that may, of one with a banned guest.
const NEVER: i16 = 0x5a5a;
const MAY: i16 = 0x1111;
const GUEST: i16 = 0x2222;
const OTHER: i16 = 0x3333;

const WHO: &str = "Nebelkrähe";

fn songs(root: &Path) {
    let put = |folder: &str, number: &str, title: &str, artist: &str, album: &str, by: &str, value: i16| {
        let place = root.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        let mut tags = vec![("TIT2", title)];
        for (id, text) in [("TPE1", artist), ("TPE2", by), ("TALB", album), ("TRCK", number)] {
            if !text.is_empty() { tags.push((id, text)); }
        }
        level(&place.join(format!("{number} {title}.wav")), 12, value, &tags);
    };
    for (n, title) in ["Crow One", "Crow Two"].iter().enumerate() {
        put("crow", &(n + 1).to_string(), title, WHO, "Crow Record", WHO, NEVER);
    }
    // One record of many: five spellings of the banned one, a guest, a longer name, and others.
    for (n, (title, artist, value)) in [
        ("Mix A", "Otto Quill", MAY),
        ("Mix B", "THE NEBELKRAHE", NEVER),
        ("Mix C", "nebelkra\u{308}he feat. Otto Quill", NEVER),
        ("Mix D", "Nebelkrähenflug", OTHER),
        ("Mix E", "Otto Quill; Nebelkrähe", NEVER),
        ("Mix F", "Otto Quill feat. Nebelkrähe", GUEST),
        ("Mix G", "Nebelkrähe, The", NEVER),
        ("Mix H", "Otto Quill", MAY),
    ].iter().enumerate() {
        put("mix", &(n + 1).to_string(), title, artist, "Mixed Field", "Various Artists", *value);
    }
    put("loose", "1", "Crow Loose", WHO, "", "", NEVER);
    // The guest stands behind more than a thousand characters.
    let many = format!("{} feat. {WHO}", "Reed Oak, ".repeat(120).trim_end_matches(", "));
    put("long", "1", "Long One", &many, "Long Record", "Reed Oak", GUEST);
    put("quill", "1", "Quill One", "Otto Quill", "Quill Record", "Otto Quill", MAY);
    put("quill", "2", "Quill Two", "Otto Quill", "Quill Record", "Otto Quill", MAY);
}

/// Hears everything the output is given.
struct Ear(Arc<Mutex<Vec<u8>>>);

impl Ear {
    /// The levels heard since the last question, quiet left out.
    fn heard(&self) -> BTreeSet<i16> {
        let bytes = std::mem::take(&mut *self.0.lock().unwrap());
        // By bytes, not by samples: a level that is the same byte twice is found wherever a sample starts.
        bytes.windows(4).filter(|w| w.iter().all(|b| *b == w[0]) && w[0] != 0 && w[0] != 0xff).map(|w| i16::from_le_bytes([w[0], w[0]])).collect()
    }
}

fn ear() -> &'static Ear {
    static EAR: OnceLock<Ear> = OnceLock::new();
    EAR.get_or_init(|| {
        let pipe = std::env::temp_dir().join("chilpa-capture.raw");
        let _ = std::fs::remove_file(&pipe);
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let all = Arc::new(Mutex::new(Vec::new()));
        let into = all.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            // Open for writing too, or the pipe would end with the first song.
            let mut end = std::fs::OpenOptions::new().read(true).write(true).open(&pipe).unwrap();
            let mut piece = vec![0; 1 << 16];
            while let Ok(n) = end.read(&mut piece) {
                into.lock().unwrap().extend_from_slice(&piece[..n]);
            }
        });
        Ear(all)
    })
}

/// A room of its own for each test: the temporary folder holds the pipe.
fn room() -> std::sync::MutexGuard<'static, PathBuf> {
    static OWN: OnceLock<()> = OnceLock::new();
    OWN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("chiltuipa-ear-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("TMPDIR", dir);
    });
    let turn = turn_with(songs);
    records();
    ear().heard();
    turn
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn command(app: &mut App, line: &str) {
    app.run("commands.open", &serde_json::Value::Null);
    line.chars().for_each(|c| key(app, KeyCode::Char(c)));
    key(app, KeyCode::Enter);
    assert!(app.command.is_none(), "{line}: {}", app.command.as_ref().unwrap().error);
}

fn see(app: &mut App) -> String {
    settle(app, 110, 40)
}

/// Runs the window's loop until nothing plays, or for that long.
fn listen(app: &mut App, for_ms: u64) {
    let until = Instant::now() + Duration::from_millis(for_ms);
    let mut quiet = 0;
    while Instant::now() < until && quiet < 15 {
        app.tick();
        quiet = if app.now.playing && !app.now.paused { 0 } else { quiet + 1 };
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn quiet(app: &mut App) {
    app.api.stop();
    listen(app, 400);
    app.api.clear_queue();
    app.tick();
    ear().heard();
}

/// To the page of the records, the cursor on the one with that title.
fn stand(app: &mut App, title: &str) -> bool {
    app.run("nav.go", &serde_json::json!({"argument": "albums"}));
    see(app);
    on_row(app, title)
}

fn title_of(app: &mut App, at: usize) -> String {
    match app.item(at) {
        Some(Item::Track { row, .. }) => row.title,
        Some(Item::Album(album)) => album.title,
        Some(Item::Artist(artist)) => artist.name,
        Some(Item::Source { title, .. } | Item::Hit { title, .. }) => title,
        Some(Item::Playlist { name, .. }) => name,
        _ => String::new(),
    }
}

/// Puts the cursor on that row. False when the page does not have it.
fn on_row(app: &mut App, title: &str) -> bool {
    let count = app.page().rows.len();
    let at = (0..count).find(|&at| title_of(app, at) == title);
    if let Some(at) = at { app.page().cursor = at; }
    at.is_some()
}

fn row(app: &mut App, title: &str) {
    assert!(on_row(app, title), "no row {title:?} in {:?}", (0..app.page().rows.len()).map(|at| title_of(app, at)).collect::<Vec<_>>());
}

/// The number of every record, read before anything is banned.
fn records() -> &'static Vec<(String, i64)> {
    static ALL: OnceLock<Vec<(String, i64)>> = OnceLock::new();
    ALL.get_or_init(|| chiltuipa::services::new_facade().albums(100, 0).into_iter().map(|a| (a.title, a.id)).collect())
}


/// The page of a record, also of one that no list shows any more.
fn album(app: &mut App, title: &str) {
    let id = records().iter().find(|(t, _)| t == title).unwrap_or_else(|| panic!("no record {title}")).1;
    app.tabs.go(chilpa_api::navigation::Route { screen: chilpa_api::navigation::Screen::Album, id, key: String::new() });
    // The window reads a page when it comes to its tab.
    app.run("nav.nextTab", &serde_json::Value::Null);
    app.run("nav.previousTab", &serde_json::Value::Null);
    see(app);
}


fn tracks(app: &mut App) {
    for _ in 0..6 {
        if app.tabs.current().screen == chilpa_api::navigation::Screen::Tracks { break; }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    wait(app, "the tracks", |a| matches!(a.tabs.current().screen, chilpa_api::navigation::Screen::Tracks));
    see(app);
}

/// Until Chilpa's own thread has written the list and what it hides, and the window has read it.
fn landed(app: &mut App) {
    let until = Instant::now() + Duration::from_millis(1_500);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Every way to start or queue songs, by name. Each begins with an empty queue.
type Way = (&'static str, fn(&mut App));

fn ways() -> Vec<Way> {
    vec![
        ("Enter on a banned song", |a| { album(a, "Crow Record"); row(a, "Crow One"); key(a, KeyCode::Enter); }),
        ("Enter before banned songs of a record of many", |a| { album(a, "Mixed Field"); row(a, "Mix A"); key(a, KeyCode::Enter); }),
        ("Enter on another spelling", |a| { album(a, "Mixed Field"); row(a, "Mix C"); key(a, KeyCode::Enter); }),
        ("Enter on the page of all tracks", |a| { tracks(a); if on_row(a, "Crow Loose") { key(a, KeyCode::Enter); } }),
        ("Enter on another of all tracks", |a| { tracks(a); row(a, "Mix A"); key(a, KeyCode::Enter); }),
        ("Enter in a search", |a| { command(a, "search Crow"); see(a); see(a); if on_row(a, "Crow Two") { key(a, KeyCode::Enter); } }),
        ("a record added to the queue", |a| { if stand(a, "Mixed Field") { a.run("list.queue", &serde_json::Value::Null); } }),
        ("a banned record added to the queue", |a| { if stand(a, "Crow Record") { a.run("list.queue", &serde_json::Value::Null); } }),
        ("the menu: play, next, later, queue", |a| {
            for act in ["Play next", "Play later", "Add to queue", "Play now"] {
                album(a, "Crow Record");
                row(a, "Crow One");
                a.run("list.menu", &serde_json::Value::Null);
                let menu = a.menu.as_mut().expect("a menu");
                let names: Vec<String> = menu.entries.iter().map(|e| e.1.clone()).collect();
                menu.cursor = menu.entries.iter().position(|e| e.1 == act).unwrap_or_else(|| panic!("{act} in {names:?}"));
                a.run("list.play", &serde_json::Value::Null);
            }
        }),
        ("songs added while one plays", |a| {
            album(a, "Quill Record"); row(a, "Quill One"); key(a, KeyCode::Enter);
            for title in ["Crow Record", "Mixed Field"] { if stand(a, title) { a.run("list.queue", &serde_json::Value::Null); } }
        }),
        ("shuffle and repeat all", |a| {
            a.run("playback.shuffle", &serde_json::Value::Null);
            a.run("playback.repeat", &serde_json::Value::Null);
            album(a, "Mixed Field"); row(a, "Mix H"); key(a, KeyCode::Enter);
        }),
        ("next, previous and the media keys", |a| {
            album(a, "Mixed Field"); row(a, "Mix D"); key(a, KeyCode::Enter);
            for command in [chilpa_chiltuipa_media::Command::Next, chilpa_chiltuipa_media::Command::Previous, chilpa_chiltuipa_media::Command::PlayPause, chilpa_chiltuipa_media::Command::Play, chilpa_chiltuipa_media::Command::Previous, chilpa_chiltuipa_media::Command::Next, chilpa_chiltuipa_media::Command::Next] {
                listen(a, 150);
                let (name, args) = chiltuipa::media::action(&command).unwrap();
                a.run(name, &args);
            }
        }),
        ("a playlist", |a| {
            let ids: Vec<i64> = { tracks(a); (0..a.page().rows.len()).filter_map(|at| match a.item(at) { Some(Item::Track { row, .. }) => Some(row.id), _ => None }).collect() };
            let list = a.api.create_playlist("Everything").expect("a playlist");
            a.api.add_track_ids_to_playlist(list, &ids);
            command(a, "playlists");
            see(a);
            row(a, "Everything");
            command(a, "playlist play");
        }),
        ("the folders page", |a| {
            a.open_folders();
            let enter = |a: &mut App, name: &str| {
                let at = { let api = &a.api; a.folders.as_ref().unwrap().lines.iter().position(|line| line.text(api).starts_with(name)) }.unwrap_or_else(|| panic!("no line {name}"));
                a.folders.as_mut().unwrap().cursor = at;
                key(a, KeyCode::Enter);
            };
            enter(a, "music");
            enter(a, "mix/");
            for title in ["Mix B", "Mix A"] {
                let there = { let api = &a.api; a.folders.as_ref().unwrap().lines.iter().any(|line| line.text(api).starts_with(title)) };
                if there { enter(a, title); listen(a, 300); }
            }
        }),
        ("files from outside", |a| {
            let folder = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()).with_file_name("outside");
            songs(&folder);
            a.open_paths(&[folder]);
            wait(a, "the files", |a| a.tabs.current().screen == chilpa_api::navigation::Screen::OpenMedia);
            see(a);
            for title in ["Crow One", "Mix G", "Mix A"] { row(a, title); key(a, KeyCode::Enter); listen(a, 300); }
        }),
        ("the queue page", |a| {
            album(a, "Mixed Field"); row(a, "Mix A"); key(a, KeyCode::Enter);
            a.run("ui.queue", &serde_json::Value::Null);
            let count = a.page().rows.len();
            for at in 0..count {
                if let Some(Item::Track { .. }) = a.item(at) { a.page().cursor = at; key(a, KeyCode::Enter); listen(a, 120); a.run("ui.queue", &serde_json::Value::Null); a.run("ui.queue", &serde_json::Value::Null); }
                if a.queue.is_none() { a.run("ui.queue", &serde_json::Value::Null); }
            }
            a.run("ui.queue", &serde_json::Value::Null);
        }),
    ]
}

fn paced(on: bool) {
    if on { std::env::set_var("CHILPA_CAPTURE_REALTIME", "1") } else { std::env::remove_var("CHILPA_CAPTURE_REALTIME") }
}

/// Each in a window of its own, so that also the start of the program is in it.
fn try_every_way() -> Vec<(&'static str, BTreeSet<i16>)> {
    let mut heard = Vec::new();
    for (name, way) in ways() {
        let mut window = fresh(true, false);
        let app = &mut window;
        quiet(app);
        app.api.set_shuffle(false);
        app.api.set_repeat(chilpa_api::Repeat::Off);
        way(app);
        listen(app, 2_500);
        app.api.stop();
        listen(app, 200);
        heard.push((name, ear().heard()));
    }
    heard
}

/// Puts the artist on Chilpa's list, as the list page does, and waits until Chilpa's own thread has written it.
fn ban(app: &mut App) {
    assert_eq!(app.api.blacklist_toggle_artist(WHO, ""), Some(true));
    landed(app);
}

/// Writes the setting `ban_strict` as the file has it.
fn strict(on: bool) {
    let path = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::write(path, format!("start = albums\nban_strict = {}\n", if on { "on" } else { "off" })).unwrap();
}

fn banned_world() {
    // The list is written as a program closes: another window comes up with it.
    let mut app = fresh(true, false);
    ban(&mut app);
    drop(app);
}

fn queued(app: &mut App) -> Vec<String> {
    let id = app.api.listen_selected();
    app.api.listen_paths(id).into_iter().map(|path| Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned()).collect()
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn no_way_to_start_a_song_lets_one_sample_of_a_banned_artist_out() {
    let _turn = room();
    paced(false);
    strict(true);
    // First without a list: every way is heard to play the artist, so the ear and the ways work.
    for (name, levels) in &try_every_way() {
        assert!(levels.contains(&NEVER), "{name}: without a list the artist must be heard, or this test shows nothing; heard {levels:x?}");
    }
    banned_world();
    let mut others = BTreeSet::new();
    for (name, levels) in &try_every_way() {
        assert!(!levels.contains(&NEVER), "{name}: a banned song reached the output; heard {levels:x?}");
        assert!(!levels.contains(&GUEST), "{name}: a song with the banned one as a guest reached the output; heard {levels:x?}");
        others.extend(levels.iter().copied());
    }
    assert!([MAY, OTHER].iter().all(|level| others.contains(level)), "the others still play, the longer name too: {others:x?}");
    paced(true);
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn as_chilpa_does_it_the_guest_and_the_other_spellings_play() {
    let _turn = room();
    paced(false);
    strict(false);
    banned_world();
    let mut all = BTreeSet::new();
    for (_, levels) in &try_every_way() {
        all.extend(levels.iter().copied());
    }
    strict(true);
    paced(true);
    assert!(all.contains(&GUEST), "the switch is off, so Chilpa alone decides, and it plays a guest: {all:x?}");
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn what_was_left_out_is_said_once_in_words() {
    let _turn = room();
    strict(true);
    banned_world();
    let mut app = fresh(true, false);
    album(&mut app, "Mixed Field");
    row(&mut app, "Mix A");
    key(&mut app, KeyCode::Enter);
    assert!(app.notice.contains("by a banned artist left out") && app.notice.starts_with(|c: char| c.is_ascii_digit()), "{:?}", app.notice);
    assert!(!queued(&mut app).contains(&"6 Mix F".to_string()), "{:?}", queued(&mut app));
    app.api.stop();
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn a_ban_while_songs_wait_takes_them_out_and_the_one_that_sounds_gives_way_without_a_gap() {
    let _turn = room();
    paced(true);
    strict(true);
    let mut app = fresh(true, false);
    album(&mut app, "Mixed Field");
    row(&mut app, "Mix B");
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the banned one to sound", |a| a.now.playing && a.now.title == "Mix B" && a.now.total > 0.0);
    listen(&mut app, 200);
    assert!(ear().heard().contains(&NEVER), "it was not banned yet");
    // As the listener does it: B on the artist.
    for _ in 0..6 {
        if app.tabs.current().screen == chilpa_api::navigation::Screen::Artists { break; }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    wait(&mut app, "the artists", |a| a.tabs.current().screen == chilpa_api::navigation::Screen::Artists);
    see(&mut app);
    row(&mut app, WHO);
    key(&mut app, KeyCode::Char('B'));
    assert!(app.api.blacklist_artist_blocked(WHO));
    app.tick();
    wait(&mut app, "the next song", |a| a.now.playing && !a.now.title.is_empty() && a.now.title != "Mix B");
    // What was in the device's buffer when the ban fell is out of reach; from the next song on nothing of it may sound.
    ear().heard();
    listen(&mut app, 6_000);
    let levels = ear().heard();
    assert!(!levels.contains(&NEVER) && !levels.contains(&GUEST) && levels.contains(&OTHER), "{levels:x?}");
    assert!(app.notice.contains("by a banned artist left out"), "{:?}", app.notice);
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn a_song_that_waits_in_a_queue_made_before_the_ban_goes_when_the_ban_falls() {
    let _turn = room();
    paced(true);
    strict(true);
    let mut app = fresh(true, false);
    album(&mut app, "Quill Record");
    row(&mut app, "Quill One");
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the first song", |a| a.now.playing);
    // Chilpa itself adds a song of its choice, as infinite play does, here one that names the artist as a guest.
    let guest = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()).with_file_name("music/mix/6 Mix F.wav").display().to_string();
    app.api.enqueue_here(&[guest]);
    let place = |app: &App| app.api.queue_paths().iter().position(|path| path.ends_with("6 Mix F.wav"));
    let at = place(&app).expect("the song is in the queue before anybody looks");
    assert!(!app.api.queue_removed()[at]);
    assert_eq!(app.api.blacklist_toggle_artist(WHO, ""), Some(true));
    listen(&mut app, 600);
    assert!(app.api.queue_removed()[at], "the song that names the banned artist was taken out of the queue");
    app.api.stop();
}

#[test]
#[cfg_attr(windows, ignore = "needs mkfifo, which Windows has not")]
fn the_rest_of_a_long_list_is_looked_at_a_piece_at_a_time_and_nothing_of_it_is_heard() {
    let _turn = room();
    paced(false);
    strict(true);
    banned_world();
    let mut app = fresh(true, false);
    // A window of one song and pieces of two: everything behind the first song is for the pieces.
    app.ban_pieces(1, 2);
    tracks(&mut app);
    app.page().cursor = 0;
    key(&mut app, KeyCode::Enter);
    let all = queued(&mut app).len();
    listen(&mut app, 400);
    let left = queued(&mut app);
    assert!(left.len() < all, "the guests were taken out of the rest of the list: {all} before, {left:?} after");
    assert!(!left.iter().any(|name| name.contains("Mix F") || name.contains("Long One")), "{left:?}");
    assert!(app.notice.contains("by a banned artist left out"), "{:?}", app.notice);
    app.api.stop();
    paced(true);
}
