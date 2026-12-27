//! The home page on a library with no music: it says there is no music yet
//! and offers four ways to begin, each one key and one click.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::settle;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static TURN: Mutex<()> = Mutex::new(());

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            '\t' => KeyCode::Tab,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn empty_profile() -> (std::sync::MutexGuard<'static, ()>, PathBuf, App) {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("chiltuipa-test-{}-empty", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("TMPDIR", "tmp"), ("TMP", "tmp"), ("TEMP", "tmp")] {
        std::env::set_var(name, root.join(folder));
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let config = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(config, "").unwrap();
    let mut app = common::app(false, false);
    app.api.start_servers();
    app.api.use_output("file:capture", false);
    (turn, root, app)
}

fn ways(app: &App) -> Vec<(char, String)> {
    let Rows::Mixed(items) = &app.pages.get(&app.tabs.visit()).expect("the home page").rows else { panic!("no rows") };
    items.iter().filter_map(|item| match item {
        Item::Begin { key, label } => Some((*key, label.clone())),
        _ => None,
    }).collect()
}

fn click(app: &mut App, row: u16) {
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
}

/// What the screen reader wrote in its place after the first look.
fn spoken(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let text = common::text(screen.backend());
    let place = app.reader.place;
    text.lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).collect::<Vec<_>>().join(" ")
}

fn wait_capture(app: &mut App, root: &Path) {
    common::wait(app, "the first sound", |app| app.now.playing || !app.now.path.is_empty());
    let capture = root.join("tmp").join("chilpa-capture.raw");
    let until = Instant::now() + Duration::from_secs(10);
    while std::fs::metadata(&capture).map(|m| m.len()).unwrap_or(0) == 0 && Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::metadata(&capture).map(|m| m.len()).unwrap_or(0) > 0, "nothing was written to the capture file");
}

#[cfg(target_os = "linux")] // only the plugin plays from it
/// Serves one file over HTTP, with the ranges a player asks for.
fn serve(file: PathBuf) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/song.wav", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let body = std::fs::read(file).unwrap();
        for stream in listener.incoming().flatten() {
            let body = body.clone();
            std::thread::spawn(move || answer_file(stream, &body));
        }
    });
    url
}

#[cfg(target_os = "linux")]
fn answer_file(stream: std::net::TcpStream, body: &[u8]) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut head, mut range) = (String::new(), None);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() { break; }
        if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
            let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
            range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
        }
        head.push_str(&line);
    }
    write_wav(stream, body, range, head.starts_with("HEAD"));
}

fn write_wav(mut stream: std::net::TcpStream, body: &[u8], range: Option<(usize, Option<usize>)>, head_only: bool) {
    let total = body.len();
    let (status, from, to) = match range {
        Some((a, b)) => ("206 Partial Content", a.min(total), b.map_or(total, |b| (b + 1).min(total))),
        None => ("200 OK", 0, total),
    };
    let slice = &body[from..to.max(from)];
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{total}\r\nConnection: close\r\n\r\n", slice.len(), to.saturating_sub(1));
    if !head_only { let _ = stream.write_all(slice); }
}

fn json_ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// A local OpenSubsonic server with one record and one song.
fn subsonic(wav: PathBuf) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let body = std::fs::read(wav).unwrap();
        for stream in listener.incoming().flatten() {
            let body = body.clone();
            std::thread::spawn(move || answer_subsonic(stream, &body));
        }
    });
    address
}

fn answer_subsonic(stream: std::net::TcpStream, wav: &[u8]) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = reader.read_line(&mut first);
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() { break; }
        if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
            let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
            range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
        }
    }
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
    if endpoint == "stream" || endpoint == "download" {
        write_wav(stream, wav, range, first.starts_with("HEAD"));
        return;
    }
    let mut stream = stream;
    let reply = match endpoint {
        "ping" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#),
        "getMusicFolders" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#),
        "getAlbumList2" | "getAlbumList" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al1","name":"Fixture Record","artist":"Fixture Band","songCount":1,"duration":1}]}}}"#),
        "getAlbum" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al1","name":"Fixture Record","artist":"Fixture Band","song":[{"id":"tr1","title":"Streamed Song","album":"Fixture Record","artist":"Fixture Band","albumId":"al1","duration":1,"track":1,"suffix":"wav"}]}}}"#),
        "getArtists" | "getIndexes" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artists":{"index":[{"name":"F","artist":[{"id":"ar1","name":"Fixture Band","albumCount":1}]}]},"indexes":{"index":[{"name":"F","artist":[{"id":"ar1","name":"Fixture Band"}]}]}}}"#),
        "getArtist" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artist":{"id":"ar1","name":"Fixture Band","album":[{"id":"al1","name":"Fixture Record","artist":"Fixture Band","songCount":1}]}}}"#),
        "getPlaylists" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[]}}}"#),
        "getScanStatus" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":1}}}"#),
        "getOpenSubsonicExtensions" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#),
        "getCoverArt" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        "getLicense" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#),
        _ => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#),
    };
    let _ = stream.write_all(reply.as_bytes());
}

#[cfg(target_os = "linux")]
const PLUGIN: &str = "com.test.search";

#[cfg(target_os = "linux")] // a program as a plugin runs only on Linux: Chilpa's sandbox, and bash
fn plugin(url: &str) {
    use std::os::unix::fs::PermissionsExt;
    let folder = chilpa_api::Chilpa::plugins_dir().join(PLUGIN);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{PLUGIN}","name":"Search fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Search fixture"}}' ;;
 search) result='{{"tracks":[{{"kind":"track","ref":"track:one","title":"Streamed Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}}],"albums":[{{"kind":"album","ref":"album:one","title":"Fixture Record","artist":"Fixture Band"}}],"playlists":[{{"kind":"playlist","ref":"playlist:one","title":"Fixture List"}}]}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"wav"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn song(root: &Path) -> PathBuf {
    let path = root.join("song.wav");
    common::playable_wav(&path, &[("TIT2", "Streamed Song"), ("TPE1", "Fixture Band"), ("TPE2", "Fixture Band"), ("TALB", "Fixture Record"), ("TYER", "2020"), ("TRCK", "1")]);
    path
}

fn servers_ready(app: &mut App, step: &str) {
    common::wait(app, step, |app| app.servers_page.as_ref().is_some_and(|page| page.step.name == step && !page.step.busy));
    // Keys typed while the server is being asked, or in the rest after it, are dropped.
    std::thread::sleep(Duration::from_millis(800));
}

#[test]
fn an_empty_library_on_the_home_page_says_how_to_add_music() {
    let (_turn, root, mut app) = empty_profile();
    assert_eq!(app.tabs.current().screen, Screen::Home);
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("No music yet"), "{screen}");
    assert!(screen.contains("Add a folder of music"), "{screen}");
    assert!(screen.contains("Connect a music server"), "{screen}");
    assert!(screen.contains("Add a service or another plugin"), "{screen}");
    assert!(screen.contains("Play a radio"), "{screen}");
    assert!(!screen.contains("Nothing here"), "{screen}");
    assert!(!screen.contains("Type :add"), "{screen}");
    assert_eq!(ways(&app), [
        ('a', "Add a folder of music".into()),
        ('s', "Connect a music server".into()),
        ('p', "Add a service or another plugin".into()),
        ('r', "Play a radio".into()),
    ]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn each_way_opens_its_page_and_comes_back() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    press(&mut app, "a");
    assert!(app.folders.is_some(), "a opens the folders page");
    press(&mut app, "\u{1b}");
    assert!(app.folders.is_none() && app.home_begin(), "Esc comes back to the four ways");
    press(&mut app, "s");
    assert!(app.servers_page.is_some(), "s opens the servers page");
    press(&mut app, "\u{1b}");
    assert!(app.servers_page.is_none() && app.home_begin());
    press(&mut app, "p");
    assert!(app.plugins.is_some(), "p opens the plugins page");
    press(&mut app, "\u{1b}");
    assert!(app.plugins.is_none() && app.home_begin());
    press(&mut app, "r");
    if app.home_begin() {
        assert!(app.notice.contains("Radio"), "radio is checked: {}", app.notice);
    } else {
        press(&mut app, "\u{1b}");
        assert!(app.home_begin(), "Esc comes back from radio");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn enter_and_a_click_open_the_way_under_the_cursor() {
    let (_turn, root, mut app) = empty_profile();
    let screen = settle(&mut app, 80, 24);
    press(&mut app, "\n");
    assert!(app.folders.is_some(), "Enter on the first way opens the folders page\n{screen}");
    press(&mut app, "\u{1b}");
    settle(&mut app, 80, 24);
    // The second way is the second list row under the heading.
    let row = screen.lines().position(|line| line.contains("Connect a music server")).expect("the server way") as u16;
    click(&mut app, row);
    assert!(app.servers_page.is_some(), "one click on the server way opens the servers page");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_sheet_or_a_search_does_not_take_the_letters_of_the_four_ways() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    press(&mut app, "?");
    assert!(app.sheet.is_some(), "the keys sheet opens");
    press(&mut app, "a");
    assert!(app.folders.is_none() && app.sheet.is_some(), "a while the sheet is open does not open the folders");
    press(&mut app, "\u{1b}");
    press(&mut app, "/");
    assert!(app.command.is_some(), "search is open");
    press(&mut app, "s");
    assert!(app.servers_page.is_none(), "s while a search is typed does not open the servers");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_first_start_asks_nothing_and_shows_no_sign_in() {
    let (_turn, root, mut app) = empty_profile();
    let screen = settle(&mut app, 80, 24);
    assert!(app.command.is_none() && app.sheet.is_none() && !app.asks(), "{screen}");
    assert!(!screen.to_lowercase().contains("sign in") && !screen.to_lowercase().contains("password"), "{screen}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_screen_reader_gets_the_sentence_and_the_four_ways_without_emoji() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 100, 36);
    app.reader = Reader::new(Wanted::On);
    let said = spoken(&mut app, 100, 36);
    assert!(said.contains("No music yet"), "{said}");
    for word in ["Add a folder of music", "Connect a music server", "Add a service or another plugin", "Play a radio"] {
        assert!(said.contains(word), "{word} missing from what is spoken:\n{said}");
    }
    assert!(!said.chars().any(|c| matches!(c, '\u{1F300}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}')), "{said}");
    press(&mut app, "j");
    let said = spoken(&mut app, 100, 36);
    assert!(said.contains("Connect a music server"), "{said}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_screen_reader_hears_all_four_ways_at_80_by_24_and_below_24_rows() {
    for (width, height) in [(80, 24), (80, 23)] {
        let (_turn, root, mut app) = empty_profile();
        settle(&mut app, width, height);
        app.reader = Reader::new(Wanted::On);
        let said = spoken(&mut app, width, height);
        assert!(said.contains("No music yet"), "{width}x{height}: {said}");
        for word in ["Add a folder of music", "Connect a music server", "Add a service or another plugin", "Play a radio"] {
            assert!(said.contains(word), "{width}x{height}: {word} missing from what is spoken:\n{said}");
        }
        assert!(!said.contains('…'), "{width}x{height}: the first look was cut:\n{said}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn v_on_the_first_start_page_does_not_change_the_saved_home_view() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    assert_eq!(app.config.home_view, chiltuipa::views::View::Shelves);
    press(&mut app, "v");
    assert_eq!(app.notice, "Home: lines");
    assert_eq!(app.config.home_view, chiltuipa::views::View::Shelves, "v on the four ways must not change the saved view");
    let own = std::fs::read_to_string(chiltuipa::config::Config::path().unwrap()).unwrap_or_default();
    assert!(!own.contains("ui.home.view = lines"), "v on the four ways must not save the other view: {own}");
    press(&mut app, "v");
    assert_eq!(app.config.home_view, chiltuipa::views::View::Shelves);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn with_a_screen_reader_a_second_home_tick_on_an_empty_library_is_quiet() {
    let (_turn, root, mut app) = empty_profile();
    app.reader = Reader::new(Wanted::On);
    settle(&mut app, 80, 24);
    let _ = app.home_tick();
    assert!(!app.home_tick(), "with a screen reader an empty home page still rebuilds when nothing is new");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_scan_that_finds_no_music_puts_the_four_ways_back() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    let empty = root.join("empty-music");
    std::fs::create_dir_all(&empty).unwrap();
    // Many files that are not music keep the scan running long enough to rebuild the home page while it reads.
    for n in 0..400 {
        std::fs::write(empty.join(format!("note-{n}.txt")), b"not music").unwrap();
    }
    press(&mut app, &format!(":add {}\n", empty.display()));
    common::wait(&mut app, "the scan", |app| app.notice.starts_with("Finished reading") || app.notice.starts_with("Reading"));
    // Leave and come back while the scan may still be running, so the home page is built with the ways held off.
    press(&mut app, "s");
    press(&mut app, "\u{1b}");
    let until = Instant::now() + Duration::from_secs(60);
    while app.api.scan_status().running {
        app.tick();
        assert!(Instant::now() < until, "the scan never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    let screen = settle(&mut app, 80, 24);
    assert!(app.library_empty(), "{screen}");
    assert!(app.home_begin(), "the four ways come back after a scan that added nothing\n{screen}");
    assert!(screen.contains("Add a folder of music"), "{screen}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn as_soon_as_there_is_music_the_home_page_is_the_usual_one() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    let music = root.join("music");
    common::library(&music);
    press(&mut app, "a");
    press(&mut app, "a");
    press(&mut app, &format!("{}\n", music.display()));
    common::wait(&mut app, "the scan", |app| app.notice.starts_with("Finished reading"));
    press(&mut app, "\u{1b}");
    let screen = settle(&mut app, 80, 24);
    assert!(!app.library_empty(), "{screen}");
    assert!(!app.home_begin(), "{screen}");
    assert!(!screen.contains("Choose a way to begin"), "{screen}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn from_an_empty_profile_a_folder_plays_to_a_file() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    let music = root.join("music");
    common::library(&music);
    press(&mut app, "a");
    press(&mut app, "a");
    press(&mut app, &format!("{}\n", music.display()));
    common::wait(&mut app, "the scan", |app| app.notice.starts_with("Finished reading"));
    press(&mut app, "\u{1b}");
    settle(&mut app, 80, 24);
    press(&mut app, "\n");
    settle(&mut app, 80, 24);
    press(&mut app, "\n");
    wait_capture(&mut app, &root);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn from_an_empty_profile_a_music_server_plays_to_a_file() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    let address = subsonic(song(&root));
    press(&mut app, "s");
    assert!(app.servers_page.is_some());
    press(&mut app, "a1");
    servers_ready(&mut app, "address");
    press(&mut app, &format!("{address}\n"));
    servers_ready(&mut app, "signin");
    press(&mut app, "lab\tlab-password\n");
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let ready = app.servers_page.as_ref().is_some_and(|page| !page.step.busy && matches!(page.step.name.as_str(), "libraries" | "password" | "done" | "idle"));
        if ready || !app.library_empty() {
            break;
        }
        app.tick();
        assert!(Instant::now() < until, "never: the libraries or the password question; setup {:?} notice {}", app.api.server_setup(), app.notice);
        std::thread::sleep(Duration::from_millis(20));
    }
    if app.servers_page.as_ref().is_some_and(|page| page.step.name == "password") {
        press(&mut app, "y");
    }
    if app.servers_page.as_ref().is_some_and(|page| page.step.name == "libraries") {
        press(&mut app, "\n");
    }
    let until = Instant::now() + Duration::from_secs(60);
    while app.library_empty() {
        app.tick();
        if Instant::now() >= until {
            let servers = app.api.servers();
            panic!("never: the server in the library; setup {:?} servers {:?} notice {}", app.api.server_setup(), servers, app.notice);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if app.servers_page.is_some() {
        press(&mut app, "\u{1b}");
    }
    settle(&mut app, 80, 24);
    press(&mut app, "\n");
    settle(&mut app, 80, 24);
    press(&mut app, "\n");
    wait_capture(&mut app, &root);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(target_os = "linux")] // a program as a plugin runs only on Linux: Chilpa's sandbox, and bash
#[test]
fn from_an_empty_profile_a_plugin_plays_to_a_file() {
    let (_turn, root, mut app) = empty_profile();
    plugin(&serve(song(&root)));
    app.api.load_plugins();
    if app.api.plugins().iter().any(|p| p.id == PLUGIN && p.state == "unavailable") {
        let why = app.api.plugins().iter().find(|p| p.id == PLUGIN).map(|p| p.problem.clone()).unwrap_or_default();
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI: {why}");
        eprintln!("skipped: the plugin sandbox is not available here: {why}");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    settle(&mut app, 80, 24);
    press(&mut app, "p");
    assert!(app.plugins.is_some(), "p opens the plugins page");
    common::wait(&mut app, "the plugin listed", |app| app.plugins.as_ref().is_some_and(|page| page.count() >= 1));
    settle(&mut app, 100, 30);
    press(&mut app, "\n");
    common::wait(&mut app, "the review", |app| app.plugins.as_ref().is_some_and(|page| page.allowing()));
    settle(&mut app, 100, 30);
    std::thread::sleep(Duration::from_millis(600));
    press(&mut app, "y");
    common::wait(&mut app, "the plugin on", |app| app.api.plugins().iter().any(|p| p.id == PLUGIN && p.state == "fine"));
    press(&mut app, "\u{1b}");
    press(&mut app, "/fixture\n");
    settle(&mut app, 100, 30);
    let until = Instant::now() + Duration::from_secs(15);
    let mut screen = String::new();
    while !screen.contains("Streamed Song") {
        assert!(Instant::now() < until, "the result never came\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
        screen = settle(&mut app, 100, 30);
    }
    app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    for _ in 0..40 {
        let at = app.page().cursor;
        let here = match app.item(at) {
            Some(Item::Source { title, .. } | Item::Hit { title, .. }) => title,
            _ => String::new(),
        };
        if here == "Streamed Song" {
            break;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    press(&mut app, "\n");
    wait_capture(&mut app, &root);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn from_an_empty_profile_radio_calls_the_command_behind_a_check() {
    let (_turn, root, mut app) = empty_profile();
    settle(&mut app, 80, 24);
    press(&mut app, "r");
    if app.home_begin() {
        assert!(app.notice.contains("Radio"), "without :radio the check says so: {}", app.notice);
    } else {
        press(&mut app, "\u{1b}");
        assert!(app.home_begin(), "Esc comes back from radio");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn help_names_the_four_ways_first() {
    let help = chiltuipa::cli::help();
    let head = help.lines().take(8).collect::<Vec<_>>().join("\n");
    assert!(head.contains("Four ways to begin"), "{help}");
    assert!(head.contains("add a folder"), "{help}");
    assert!(head.contains("music server"), "{help}");
    assert!(head.contains("plugin"), "{help}");
    assert!(head.contains("radio"), "{help}");
    let ways_at = help.find("Four ways to begin").unwrap();
    let add_at = help.find("--add").unwrap();
    assert!(ways_at < add_at, "the four ways come before the options:\n{help}");
}
