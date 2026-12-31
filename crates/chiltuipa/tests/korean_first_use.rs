//! First use in Korean from an empty library: first start, choosing a way to begin,
//! checking the rendered screen at 80 columns has no leftover English UI words, and closing.

mod common;

use chiltuipa::app::App;
use chiltuipa::reader::{Reader, Wanted};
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
    common::no_catalog_is_fetched();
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
/// `hjkl`, `q`, `a`, `s`, `p`, `r`, `y`, `v`, `o`, etc.) are allowed; sound output names, hardware
/// device names, and temp test paths may stay.
fn assert_no_english_ui(screen: &str, stage: &str) {
    let allowed = [
        "chiltuipa", "chilpa", "enter", "esc", "ctrl", "alt", "tab", "space", "shift",
        "hjkl", "delete", "pageup", "pagedown", "home", "end", "bp", "api", "url", "zip",
        "flac", "dsd", "pcm", "dop", "hifi", "usb", "hdmi", "khz", "http", "https",
        "navidrome", "jellyfin", "plex", "opensubsonic", "radio", "browser", "song", "swarm",
        "alsa", "pipewire", "pulseaudio", "jack", "chromecast", "dlna", "upnp", "bluos",
        "default", "hw", "plughw", "dummy", "null", "oss",
    ];
    let capture_dir = format!("{}/tmp/chilpa-capture.raw", common::base_temp().display());
    let mut stripped = screen
        .replace("file:capture", " ")
        .replace("Write to a file", " ")
        .replace("USB Audio Device", " ")
        .replace("HD-Audio Generic", " ")
        .replace("chilpa-web-sign-in", " ")
        .replace("pipewire-pulse", " ")
        .replace("pipewire-jack", " ")
        .replace("PipeWire", " ")
        .replace("Pipe…", " ")
        .replace(&capture_dir, " ");
    // Strip `/tmp/chiltuipa-test-<pid>-ko-empty/tmp/chilpa-capture.raw` path if TMPDIR nested it.
    while let (Some(start), Some(end)) = (stripped.find("/tmp/"), stripped.find("chilpa-capture.raw")) {
        if start < end {
            stripped.replace_range(start..end + "chilpa-capture.raw".len(), " ");
        } else {
            break;
        }
    }
    let mut bad = Vec::new();
    for token in stripped.split(|c: char| !c.is_ascii_alphabetic()) {
        if token.len() < 2 {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        if allowed.contains(&lower.as_str()) {
            continue;
        }
        // Ignore two-letter chord/command hints only if exact known key pair (`gt`, `wq`, `qa`, `zz`).
        if matches!(lower.as_str(), "gt" | "wq" | "qa" | "zz") {
            continue;
        }
        bad.push(token.to_string());
    }
    assert!(bad.is_empty(), "{stage}: English words left on screen: {bad:?}\n{screen}");
}

fn reader_said(app: &App, screen: &str) -> String {
    let place = app.reader.place;
    let lines: Vec<&str> = (place.y..place.y.saturating_add(place.height))
        .filter_map(|y| screen.lines().nth(usize::from(y)).map(str::trim))
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(" ")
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

    // 2. Choose each way to begin on the Korean home page: folders (`a`), servers (`s`), plugins (`p`), radio (`r`).
    press(&mut app, "a");
    assert!(app.folders.is_some(), "pressing a on empty home opens folders");
    let folders = draw(&mut app, 80, 24);
    assert!(folders.contains("라이브러리 폴더"), "missing Korean folders title:\n{folders}");
    assert!(folders.contains("아직 폴더가 없습니다. a를 눌러 추가하세요."), "missing Korean empty folders line:\n{folders}");
    assert_no_english_ui(&folders, "folders page");
    press(&mut app, "\u{1b}");
    assert!(app.folders.is_none());

    press(&mut app, "s");
    assert!(app.servers_page.is_some(), "pressing s on empty home opens servers");
    let servers = draw(&mut app, 80, 24);
    assert_no_english_ui(&servers, "servers page");
    press(&mut app, "\u{1b}");
    assert!(app.servers_page.is_none());

    press(&mut app, "p");
    assert!(app.plugins.is_some(), "pressing p on empty home opens plugins");
    let plugins = draw(&mut app, 80, 24);
    assert_no_english_ui(&plugins, "plugins page");
    press(&mut app, "\u{1b}");
    assert!(app.plugins.is_none());

    press(&mut app, "r");
    assert!(app.radio_page.is_some(), "pressing r on empty home opens radio");
    let radio = draw(&mut app, 80, 24);
    assert_no_english_ui(&radio, "radio page");
    press(&mut app, "\u{1b}");
    assert!(app.radio_page.is_none());

    // 3. Settings (`:go settings`) and outputs (`:go outputs`) pages are also in Korean.
    press(&mut app, ":go settings\n");
    assert!(app.settings.is_some(), ":go settings opens settings");
    let settings = draw(&mut app, 100, 30);
    assert_no_english_ui(&settings, "settings page");
    press(&mut app, "\u{1b}");
    assert!(app.settings.is_none());

    press(&mut app, ":go outputs\n");
    assert!(app.outputs.is_some(), ":go outputs opens outputs");
    let outputs = draw(&mut app, 100, 30);
    assert_no_english_ui(&outputs, "outputs page");
    press(&mut app, "\u{1b}");
    assert!(app.outputs.is_none());

    // 4. Close cleanly with `:q`.
    press(&mut app, ":q\n");
    assert!(app.quit, ":q closes chiltuipa cleanly");

    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_screen_reader_speaks_first_start_and_notice() {
    let _dir = turn();
    let (_root, mut app) = empty_app();
    app.reader = Reader::new(Wanted::On);

    let first_screen = draw(&mut app, 100, 30);
    let spoken = reader_said(&app, &first_screen);
    assert!(
        spoken.contains("아직 음악이 없습니다. 시작할 방법을 선택하세요."),
        "screen reader should speak Korean first-start sentence, got {spoken:?}\n{first_screen}"
    );
    assert!(
        spoken.contains("음악 폴더 추가"),
        "screen reader should include Korean start options, got {spoken:?}"
    );
    assert_no_english_ui(&spoken, "screen reader first start");

    // Trigger a notice (`:info` with nothing selected/playing) and verify it is spoken in Korean.
    press(&mut app, ":info\n");
    let notice_screen = draw(&mut app, 100, 30);
    let spoken_notice = reader_said(&app, &notice_screen);
    assert!(
        spoken_notice.contains("표시할 정보가 없습니다"),
        "screen reader should speak Korean notice, got {spoken_notice:?}\n{notice_screen}"
    );
    assert_no_english_ui(&spoken_notice, "screen reader notice");

    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_keeps_album_and_song_names_untouched_in_tabs_and_info_sheet() {
    let room = common::room("ko-tags", "names");
    let music = room.dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    common::playable_wav(
        &music.join("1 Radio.wav"),
        &[
            ("TIT2", "Radio"),
            ("TPE1", "Anna Bell"),
            ("TPE2", "Anna Bell"),
            ("TALB", "Home"),
            ("TYER", "2024"),
            ("TRCK", "1"),
        ],
    );

    chiltuipa::services::set_language_override("ko");
    common::no_catalog_is_fetched();
    let mut api = chiltuipa::services::new_facade();
    common::no_network(&mut api);
    assert!(api.start_scan(&music), "{}", api.now_playing().error);
    let deadline = Instant::now() + Duration::from_secs(30);
    while api.scan_status().running {
        assert!(Instant::now() < deadline, "scan timed out");
        api.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    api.use_output("file:capture", false);

    let mut app = App::new(api, common::terminal(false, false), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    let _ = draw(&mut app, 100, 30);

    // Switch to Albums tab (`gt`), open album "Home": its tab keeps "Home" while the fixed tab keeps "홈".
    press(&mut app, "gt");
    let albums = draw(&mut app, 100, 30);
    assert!(albums.contains("Home"), "album title Home should stay Home:\n{albums}");
    press(&mut app, "\n");
    let album_screen = draw(&mut app, 100, 30);
    let tab_bar = album_screen.lines().next().unwrap_or_default();
    assert!(tab_bar.contains("홈"), "fixed Home tab stays Korean in {tab_bar:?}");
    assert!(tab_bar.contains("Home"), "album tab 'Home' must not be translated to 홈 in {tab_bar:?}");
    assert!(album_screen.contains("Radio"), "song title 'Radio' should stay Radio:\n{album_screen}");

    // Open the track information sheet on "Radio": keys are Korean, song/album values stay untouched.
    press(&mut app, ":info\n");
    let info_screen = draw(&mut app, 100, 30);
    assert!(info_screen.contains("제목"), "info sheet 'Title' key should be Korean:\n{info_screen}");
    assert!(info_screen.contains("앨범"), "info sheet 'Album' key should be Korean:\n{info_screen}");
    assert!(info_screen.contains("Radio"), "info sheet song value 'Radio' must stay untouched:\n{info_screen}");
    assert!(info_screen.contains("Home"), "info sheet album value 'Home' must stay untouched:\n{info_screen}");
    assert!(!info_screen.contains("라디오"), "song title 'Radio' must not become 라디오:\n{info_screen}");

    chiltuipa::services::clear_language_override();
}
