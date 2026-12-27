//! The home page on a library with no music: it says there is no music yet
//! and offers four ways to begin, each one key and one click.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::settle;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::sync::Mutex;

static TURN: Mutex<()> = Mutex::new(());

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn empty_profile() -> (std::sync::MutexGuard<'static, ()>, std::path::PathBuf, App) {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("chiltuipa-test-{}-empty", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("TMPDIR", "tmp")] {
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
    if app.plugins.is_some() {
        press(&mut app, "\u{1b}");
        assert!(app.plugins.is_none() && app.home_begin());
    } else {
        assert!(app.notice.contains("Plugins"), "{}", app.notice);
    }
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
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: 4, row, modifiers: KeyModifiers::NONE });
    assert!(app.servers_page.is_some(), "a click on the server way opens the servers page");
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
    app.reader = Reader::new(Wanted::On);
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("No music yet"), "{screen}");
    for word in ["Add a folder of music", "Connect a music server", "Add a service or another plugin", "Play a radio"] {
        assert!(screen.contains(word), "{word} missing:\n{screen}");
    }
    assert!(!screen.chars().any(|c| matches!(c, '\u{1F300}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}')), "{screen}");
    press(&mut app, "j");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Connect a music server"), "{screen}");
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
    common::wait(&mut app, "the first sound", |app| app.now.playing || !app.now.path.is_empty());
    let capture = root.join("tmp").join("chilpa-capture.raw");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::metadata(&capture).map(|m| m.len()).unwrap_or(0) == 0 && std::time::Instant::now() < until {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(std::fs::metadata(&capture).map(|m| m.len()).unwrap_or(0) > 0, "nothing was written to the capture file");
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
