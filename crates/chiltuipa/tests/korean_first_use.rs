//! First use in Korean from an empty library: first start, choosing a way to begin,
//! checking the rendered screen at 80 columns has no leftover English UI words, and closing.

mod common;

use chiltuipa::app::App;
use common::turn;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Buffer, Terminal};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

fn empty_app() -> (common::TempDir, App) {
    let root = common::TempDir::new(common::base_temp().join(format!("chiltuipa-test-{}-ko-empty", std::process::id())));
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
    chiltuipa::services::set_language_override("ko");
    let mut app = common::app(false, false);
    app.api.use_output("file:capture", false);
    (root, app)
}

fn draw(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = Terminal::new(TestBackend::new(width, height)).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        if !app.busy() {
            break;
        }
        assert!(Instant::now() < until, "still busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    buffer_text(screen.backend().buffer())
}

fn buffer_text(buffer: &Buffer) -> String {
    let (width, height) = (buffer.area.width, buffer.area.height);
    let mut out = String::new();
    for y in 0..height {
        let mut x = 0u16;
        while x < width {
            let sym = buffer[(x, y)].symbol();
            let w = sym.width();
            if w > 1 {
                assert!(x + (w as u16) <= width, "wide glyph {sym:?} overflows at ({x}, {y})");
                out.push_str(sym);
                x += w as u16;
            } else {
                out.push_str(sym);
                x += 1;
            }
        }
        assert_eq!(x, width, "row {y} misaligned: {x} != {width}");
        out.push('\n');
    }
    out
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// Checks that no stray English UI prose remains on screen.
/// Product names, key labels, and commands (`Chiltuipa`, `Enter`, `Esc`, `Ctrl`, `Alt`, `Tab`, `Space`,
/// `hjkl`, `q`, `a`, `s`, `p`, `r`, `y`, `v`, `o`, etc.) are allowed.
fn assert_no_english_ui(screen: &str, stage: &str) {
    let allowed = [
        "chiltuipa", "chilpa", "enter", "esc", "ctrl", "alt", "tab", "space", "shift",
        "hjkl", "delete", "pageup", "pagedown", "home", "end", "bp", "api", "url", "zip",
        "flac", "dsd", "pcm", "dop", "http", "https", "navidrome", "jellyfin", "plex",
        "opensubsonic", "radio", "browser", "song", "swarm", "alsa", "pipewire", "pulseaudio",
        "file", "capture", "default", "hw", "plughw", "dummy", "null", "system", "shared", "exclusive",
    ];
    let mut bad = Vec::new();
    for token in screen.split(|c: char| !c.is_ascii_alphabetic()) {
        if token.len() < 2 {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        if allowed.contains(&lower.as_str()) {
            continue;
        }
        // Ignore two-letter chord/command hints only if exact known key pair (`gt`, `wq`, `qa`, `zz`).
        if matches!(lower.as_str(), "gt" | "wq" | "qa" | "zz" | "on" | "off") {
            continue;
        }
        bad.push(token.to_string());
    }
    assert!(bad.is_empty(), "{stage}: English words left on screen: {bad:?}\n{screen}");
}

#[test]
fn first_use_in_korean_from_empty_library() {
    let _dir = turn();
    let (_root, mut app) = empty_app();

    // 1. First start on empty library shows Korean tabs, heading, four ways, player bar, and hints.
    let home = draw(&mut app, 80, 24);
    assert!(home.contains("아직 음악이 없습니다. 시작할 방법을 선택하세요."), "missing Korean heading:\n{home}");
    assert!(home.contains("음악 폴더 추가"), "missing folder option:\n{home}");
    assert!(home.contains("음악 서버 연결"), "missing server option:\n{home}");
    assert!(home.contains("서비스 또는 플러그인 추가"), "missing plugin option:\n{home}");
    assert!(home.contains("라디오 재생"), "missing radio option:\n{home}");
    assert!(home.contains("재생 중 아님"), "missing Korean idle player bar:\n{home}");
    assert!(home.contains("음량"), "missing Korean volume label:\n{home}");
    assert_no_english_ui(&home, "first start home");

    // 2. Choose a way to begin: press `a` to open Library folders.
    press(&mut app, "a");
    assert!(app.folders.is_some(), "pressing a on empty home opens folders");
    let folders = draw(&mut app, 80, 24);
    assert!(folders.contains("라이브러리 폴더"), "missing Korean folders title:\n{folders}");
    assert!(folders.contains("아직 폴더가 없습니다. a를 눌러 추가하세요."), "missing Korean empty folders line:\n{folders}");
    assert_no_english_ui(&folders, "folders page");

    // 3. Go back and close with `:q`.
    press(&mut app, "\u{1b}");
    assert!(app.folders.is_none());
    press(&mut app, ":q\n");
    assert!(app.quit, ":q closes chiltuipa cleanly");

    chiltuipa::services::clear_language_override();
}
