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

/// Removes all occurrences of `needle` from `text`, allowing terminal line-wrap
/// padding (`[ ]*\n[ ]*`) between any two characters of `needle`.
/// When `min_truncated_prefix` is given, also removes a prefix of at least that
/// many characters immediately followed by an ellipsis (`…`).
fn strip_wrapped_or_truncated_path(text: &str, needle: &str, min_truncated_prefix: Option<usize>) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let want: Vec<char> = needle.chars().collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let mut t = i;
        let mut w = 0;
        let mut matched = false;
        while t < chars.len() && w < want.len() {
            if chars[t].1 == want[w] {
                t += 1;
                w += 1;
                if w == want.len() {
                    matched = true;
                    break;
                }
                continue;
            }
            if w > 0 {
                // Skip terminal wrap padding: optional spaces, newline, optional spaces.
                let mut skip = t;
                while skip < chars.len() && chars[skip].1 == ' ' {
                    skip += 1;
                }
                if skip < chars.len() && chars[skip].1 == '\n' {
                    skip += 1;
                    while skip < chars.len() && chars[skip].1 == ' ' {
                        skip += 1;
                    }
                    if skip < chars.len() && chars[skip].1 == want[w] {
                        t = skip;
                        continue;
                    }
                }
            }
            break;
        }
        if !matched {
            if let Some(min_len) = min_truncated_prefix {
                if w >= min_len && t < chars.len() && chars[t].1 == '…' {
                    t += 1;
                    matched = true;
                }
            }
        }
        if matched {
            out.push(' ');
            i = t;
        } else {
            out.push(chars[i].1);
            i += 1;
        }
    }
    out
}

fn strip_wrapped_path(text: &str, needle: &str) -> String {
    strip_wrapped_or_truncated_path(text, needle, None)
}

/// Checks that no stray English UI prose remains on screen.
/// Product names, key labels, and commands (`Chiltuipa`, `Enter`, `Esc`, `Ctrl`, `Alt`, `Tab`, `Space`,
/// `hjkl`, `q`, `a`, `s`, `p`, `r`, `y`, `v`, `o`, etc.) are allowed; sound output names, hardware
/// device names, and the test's own known temp/data paths are stripped before checking.
fn assert_no_english_ui(screen: &str, stage: &str, root: &std::path::Path) {
    let allowed = [
        "chiltuipa", "chilpa", "enter", "esc", "ctrl", "alt", "tab", "space", "shift",
        "hjkl", "delete", "pageup", "pagedown", "home", "end", "bp", "api", "url", "zip",
        "flac", "dsd", "pcm", "dop", "hifi", "usb", "hdmi", "khz", "http", "https",
        "navidrome", "jellyfin", "plex", "opensubsonic", "radio", "browser", "song", "swarm",
        "alsa", "pipewire", "pulseaudio", "jack", "coreaudio", "wasapi", "asio", "windows", "dac",
        "chromecast", "dlna", "upnp", "bluos",
        "default", "hw", "plughw", "dummy", "null", "oss",
    ];
    // The sound devices of this computer have the names their makers gave them.
    let devices: Vec<String> = ["/proc/asound/cards", "/proc/asound/pcm"]
        .iter()
        .filter_map(|list| std::fs::read_to_string(list).ok())
        .flat_map(|list| list.split(|c: char| !c.is_ascii_alphabetic()).map(str::to_ascii_lowercase).collect::<Vec<_>>())
        .collect();
    let mut stripped = screen
        .replace("file:capture", " ")
        .replace("USB Audio Device", " ")
        .replace("HD-Audio Generic", " ")
        .replace("Apple Virtual Sound Device", " ")
        .replace("chilpa-web-sign-in", " ")
        .replace("pipewire-pulse", " ")
        .replace("pipewire-jack", " ")
        .replace("PipeWire", " ")
        .replace("Pipe…", " ");
    // The plugins page names the sandbox program and its package where it is not installed.
    for sys_path in ["/proc/asound", "/dev/snd", "/usr/bin/bwrap", "bubblewrap"] {
        stripped = strip_wrapped_path(&stripped, sys_path);
    }
    let mut bases = vec![root.to_path_buf(), common::base_temp()];
    for seed in [root.to_path_buf(), common::base_temp()] {
        if let Ok(canon) = std::fs::canonicalize(&seed) {
            let text = canon.to_string_lossy().to_string();
            if let Some(plain) = text.strip_prefix(r"\\?\") {
                let p = std::path::PathBuf::from(plain);
                if !bases.contains(&p) {
                    bases.push(p);
                }
            }
            if !bases.contains(&canon) {
                bases.push(canon);
            }
        }
    }
    for base in &bases {
        let min_prefix = base
            .parent()
            .map(|p| p.to_string_lossy().chars().count().saturating_add(1))
            .unwrap_or_else(|| base.to_string_lossy().chars().count().saturating_add(1));
        let capture = base.join("tmp").join("chilpa-capture.raw");
        let worker = base.join("data").join("chilpa").join("plugins").join(".runtime").join("adapter").join("worker.pl");
        let data = base.join("data");
        for known in [capture, worker, data] {
            let s = known.to_string_lossy();
            stripped = strip_wrapped_or_truncated_path(&stripped, &s, Some(min_prefix));
        }
    }
    let mut bad = Vec::new();
    for token in stripped.split(|c: char| !c.is_ascii_alphabetic()) {
        if token.len() < 2 {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        if allowed.contains(&lower.as_str()) || devices.contains(&lower) {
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
    let (root, mut app) = empty_app();

    // 1. First start on empty library shows Korean tabs, heading, four ways, player bar, and hints.
    let home = draw(&mut app, 80, 24);
    assert!(home.contains("아직 음악이 없습니다. 시작할 방법을 선택하세요."), "missing Korean heading:\n{home}");
    assert!(home.contains("음악 폴더 추가"), "missing folder option:\n{home}");
    assert!(home.contains("음악 서버 연결"), "missing server option:\n{home}");
    assert!(home.contains("서비스 또는 플러그인 추가"), "missing plugin option:\n{home}");
    assert!(home.contains("라디오 재생"), "missing radio option:\n{home}");
    assert!(home.contains("재생 중 아님"), "missing Korean idle player bar:\n{home}");
    assert!(home.contains("음량"), "missing Korean volume label:\n{home}");
    assert_no_english_ui(&home, "first start home", &root);

    // 2. Choose each way to begin on the Korean home page: folders (`a`), servers (`s`), plugins (`p`), radio (`r`).
    press(&mut app, "a");
    assert!(app.folders.is_some(), "pressing a on empty home opens folders");
    let folders = draw(&mut app, 80, 24);
    assert!(folders.contains("라이브러리 폴더"), "missing Korean folders title:\n{folders}");
    assert!(folders.contains("아직 폴더가 없습니다. a를 눌러 추가하세요."), "missing Korean empty folders line:\n{folders}");
    assert_no_english_ui(&folders, "folders page", &root);
    press(&mut app, "\u{1b}");
    assert!(app.folders.is_none());

    press(&mut app, "s");
    assert!(app.servers_page.is_some(), "pressing s on empty home opens servers");
    let servers = draw(&mut app, 80, 24);
    assert_no_english_ui(&servers, "servers page", &root);
    press(&mut app, "\u{1b}");
    assert!(app.servers_page.is_none());

    press(&mut app, "p");
    assert!(app.plugins.is_some(), "pressing p on empty home opens plugins");
    let plugins = draw(&mut app, 80, 24);
    assert_no_english_ui(&plugins, "plugins page", &root);
    press(&mut app, "\u{1b}");
    assert!(app.plugins.is_none());

    press(&mut app, "r");
    assert!(app.radio_page.is_some(), "pressing r on empty home opens radio");
    let radio = draw(&mut app, 80, 24);
    assert_no_english_ui(&radio, "radio page", &root);
    press(&mut app, "\u{1b}");
    assert!(app.radio_page.is_none());

    // 3. Settings (`:go settings`) and outputs (`:go outputs`) pages are also in Korean.
    press(&mut app, ":go settings\n");
    assert!(app.settings.is_some(), ":go settings opens settings");
    let settings = draw(&mut app, 100, 30);
    assert_no_english_ui(&settings, "settings page", &root);
    press(&mut app, "\u{1b}");
    assert!(app.settings.is_none());

    press(&mut app, ":go outputs\n");
    assert!(app.outputs.is_some(), ":go outputs opens outputs");
    let outputs = draw(&mut app, 100, 30);
    assert!(outputs.contains("파일로 쓰기"), "file output label should be Korean:\n{outputs}");
    assert!(!outputs.contains("Write to a file"), "English file output label leaked:\n{outputs}");
    assert_no_english_ui(&outputs, "outputs page", &root);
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
    let (root, mut app) = empty_app();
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
    assert_no_english_ui(&spoken, "screen reader first start", &root);

    // Trigger a notice (`:info` with nothing selected/playing) and verify it is spoken in Korean.
    press(&mut app, ":info\n");
    let notice_screen = draw(&mut app, 100, 30);
    let spoken_notice = reader_said(&app, &notice_screen);
    assert!(
        spoken_notice.contains("표시할 정보가 없습니다"),
        "screen reader should speak Korean notice, got {spoken_notice:?}\n{notice_screen}"
    );
    assert_no_english_ui(&spoken_notice, "screen reader notice", &root);

    chiltuipa::services::clear_language_override();
}

/// The sentence of an empty page is said once in Korean too: the page shows it in Korean, and the reader has to find it there.
#[test]
fn korean_sentence_of_an_empty_page_is_not_repeated_after_enter() {
    let _dir = turn();
    let (root, mut app) = empty_app();
    app.reader = Reader::new(Wanted::On);
    draw(&mut app, 100, 30);

    let want = "아직 서버가 없습니다. a를 눌러 추가하세요.";
    press(&mut app, ":servers\n");
    let screen = draw(&mut app, 100, 30);
    assert_eq!(screen.matches(want).count(), 1, "{screen}");
    assert_eq!(reader_said(&app, &screen), "", "{screen}");
    press(&mut app, "\u{1b}");

    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    press(&mut app, &format!(":add {}\n", empty.display()));
    let until = Instant::now() + Duration::from_secs(60);
    while !app.notice.starts_with("Finished reading") {
        assert!(Instant::now() < until, "the folder was not read: {:?}", app.notice);
        draw(&mut app, 100, 30);
        std::thread::sleep(Duration::from_millis(10));
    }
    press(&mut app, ":folders\n");
    let want = "여기에 음악이 없습니다. 왼쪽 화살표로 상위로 이동합니다.";
    for key in ["\n", "l"] {
        draw(&mut app, 100, 30);
        let at = app.folders.as_ref().unwrap().lines.iter().position(|line| line.text(&app.api).starts_with("empty")).expect("the empty folder is listed");
        app.folders.as_mut().unwrap().cursor = at;
        draw(&mut app, 100, 30);
        press(&mut app, key);
        let screen = draw(&mut app, 100, 30);
        if key == "\n" {
            assert_eq!(screen.matches(want).count(), 1, "{screen}");
            assert_eq!(reader_said(&app, &screen), "", "{screen}");
        } else {
            assert_eq!(reader_said(&app, &screen), want, "{screen}");
        }
        app.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    }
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

#[cfg(unix)]
#[test]
fn korean_remote_cast_connecting_waits_for_state_change() {
    use chilpa_chiltuipa_remote::observe::{Observed, ObservedText};
    use chilpa_chiltuipa_remote::state::{CastGroup, CastSpeaker, CastState, Mode, Repeat, Sound, State};
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

    struct CastEngine {
        connecting: Arc<AtomicBool>,
    }
    impl Engine for CastEngine {
        fn observe(&mut self) -> Observed {
            let is_connecting = self.connecting.load(Ordering::SeqCst);
            let state = if is_connecting {
                chilpa_i18n::t("Connecting…")
            } else {
                "Playing".to_string()
            };
            Observed {
                queue: Vec::new(),
                current: None,
                mode: if is_connecting { Mode::Stopped } else { Mode::Playing },
                position_ms: 0,
                rate_milli: 1000,
                volume: 100,
                shuffle: false,
                stop_after: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText { title: String::new(), artist: String::new(), album: String::new(), duration_ms: 0 }),
                texts: std::collections::HashMap::new(),
                sound: Sound {
                    cast: Box::new(CastState {
                        active: true,
                        name: "Living Room".into(),
                        protocol: "chromecast".into(),
                        state,
                        chosen_id: "cast:chromecast:lr".into(),
                        groups: vec![CastGroup {
                            label: "Chromecast".into(),
                            caveat: String::new(),
                            speakers: vec![CastSpeaker {
                                protocol: "chromecast".into(),
                                id: "lr".into(),
                                name: "Living Room".into(),
                                detail: String::new(),
                            }],
                        }],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                server_setup: Default::default(),
                servers: Default::default(),
            }
        }
        fn player(&mut self, _cmd: PlayerCmd) -> Result<(), EngineError> { Ok(()) }
        fn queue(&mut self, _cmd: QueueCmd) -> Result<(), EngineError> { Ok(()) }
        fn found(&mut self, _act: &str, _rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> { Ok(()) }
        fn save(&mut self) -> Result<(), EngineError> { Ok(()) }
        fn library_rev(&mut self) -> u64 { 1 }
        fn intern(&mut self, _path: &str) -> Option<u64> { None }
        fn text(&mut self, _track: u64) -> Option<ObservedText> { None }
        fn tick(&mut self) {}
    }
    struct TestLock;
    impl chilpa_chiltuipa_remote::unix::HoldsProfileLock for TestLock {}

    let _dir = turn();
    chiltuipa::services::set_language_override("ko");
    common::no_catalog_is_fetched();
    let _ = State::new(1);

    {
        use std::os::unix::fs::PermissionsExt;
        let runtime = common::TempDir::new(common::base_temp().join(format!("chiltuipa-ko-cast-{}", std::process::id())));
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = SocketPaths::new(Some(&runtime), "ko-cast").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
        let connecting = Arc::new(AtomicBool::new(true));
        let eng_flag = connecting.clone();
        let mut cfg = Config::new("test", 1);
        cfg.quiet = Duration::from_secs(60);
        let host = Host::start(listener, move || CastEngine { connecting: eng_flag.clone() }, cfg).unwrap();

        let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
        let mut api = chiltuipa::services::new_facade();
        common::no_network(&mut api);
        let mut app = App::with_playback(api, common::terminal(false, false), false, chiltuipa::app::Playback::remote(player));

        app.open_outputs();
        let wait_until = Instant::now() + Duration::from_secs(5);
        loop {
            app.tick();
            app.outputs_refresh();
            if app.output_name_command("Living Room").is_ok() {
                break;
            }
            assert!(Instant::now() < wait_until, "timed out waiting for remote cast state");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Drive several refreshes while the player still reports English "Connecting…".
        for _ in 0..5 {
            app.tick();
            app.outputs_refresh();
            std::thread::sleep(Duration::from_millis(10));
        }
        let page_notice = app.outputs.as_ref().map(|p| p.notice.clone()).unwrap_or_default();
        assert!(app.output_pending(), "pending choice must stay open while remote cast says Connecting…");
        assert!(
            !page_notice.contains("Now using") && !page_notice.contains("사용합니다"),
            "must not report Now using while still connecting, got {page_notice:?}"
        );
        assert!(
            !app.notice.contains("Now using") && !app.notice.contains("사용합니다"),
            "app.notice must not report Now using while still connecting, got {:?}",
            app.notice
        );

        // Once the player moves out of Connecting…, the pending choice resolves.
        connecting.store(false, Ordering::SeqCst);
        let resolve_until = Instant::now() + Duration::from_secs(5);
        while app.output_pending() {
            app.tick();
            app.outputs_refresh();
            assert!(Instant::now() < resolve_until, "timed out waiting for cast choice to resolve");
            std::thread::sleep(Duration::from_millis(10));
        }
        let final_notice = app.outputs.as_ref().map(|p| p.notice.clone()).unwrap_or_default();
        assert!(
            final_notice.contains("Living Room") && final_notice.contains("사용합니다"),
            "expected Korean Now using notice once state changed, got {final_notice:?}"
        );

        host.handle().shutdown(false);
        let _ = host.wait();
    }

    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_playlist_screens_headings_and_two_disc_album() {
    use chilpa_chiltuipa_playlists::{Confirm, Picker, Target, Why};

    let room = common::room("ko-playlists", "screens");
    let music = room.dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let p1 = music.join("d1-t1.wav");
    let p2 = music.join("d1-t2.wav");
    let p3 = music.join("d2-t1.wav");
    common::playable_wav(&p1, &[("TIT2", "First"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Double Set"), ("TPOS", "1/2"), ("TRCK", "1")]);
    common::playable_wav(&p2, &[("TIT2", "Second"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Double Set"), ("TPOS", "1/2"), ("TRCK", "2")]);
    common::playable_wav(&p3, &[("TIT2", "Third"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Double Set"), ("TPOS", "2/2"), ("TRCK", "1")]);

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
    let pid = api.create_playlist("Road trip").expect("create playlist");
    assert_eq!(api.add_to_playlist(pid, &[p1.to_string_lossy().into(), p2.to_string_lossy().into()]), 2);
    api.use_output("file:capture", false);

    let mut app = App::new(api, common::terminal(false, false), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    let _ = draw(&mut app, 100, 30);

    // 1. Delete confirmation in Korean (name untouched, question and y/n prompt in Korean).
    app.confirm = Some(Confirm { id: pid, name: "Road trip".into(), origin: String::new(), smart: false });
    let confirm_screen = draw(&mut app, 100, 30);
    assert!(confirm_screen.contains("Road trip"), "playlist name must stay untouched:\n{confirm_screen}");
    assert!(confirm_screen.contains("y 삭제, n 유지"), "Korean delete prompt expected:\n{confirm_screen}");
    assert!(!confirm_screen.contains("y deletes, n keeps it"), "English delete prompt leaked:\n{confirm_screen}");
    app.confirm = None;

    // 2. Add-to-playlist picker window in Korean.
    let picker = Picker::new(
        vec![
            Target { id: pid, origin: String::new(), name: "Road trip".into(), present: 1, accepts: true, why: None },
            Target { id: 99, origin: "Server".into(), name: "Archive".into(), present: 0, accepts: false, why: Some(Why::ReadOnly) },
        ],
        "",
    );
    app.picker = Some((picker, vec![1, 2]));
    let picker_screen = draw(&mut app, 100, 30);
    assert!(picker_screen.contains("재생목록에 2곡 추가"), "Korean picker title expected:\n{picker_screen}");
    assert!(picker_screen.contains("이름:"), "Korean Name label expected:\n{picker_screen}");
    assert!(picker_screen.contains("Road trip"), "playlist name must stay untouched:\n{picker_screen}");
    assert!(picker_screen.contains("1곡 이미 포함됨"), "Korean present count expected:\n{picker_screen}");
    assert!(picker_screen.contains("Archive"), "server playlist name must stay untouched:\n{picker_screen}");
    assert!(picker_screen.contains("읽기 전용"), "Korean read-only label expected:\n{picker_screen}");
    assert!(!picker_screen.contains("Add 2 tracks"), "English picker title leaked:\n{picker_screen}");
    assert!(!picker_screen.contains("read only"), "English read-only leaked:\n{picker_screen}");
    app.picker = None;

    // 3. Playlist list row and opened playlist heading in Korean.
    press(&mut app, ":playlists\n");
    let list_screen = draw(&mut app, 100, 30);
    assert!(list_screen.contains("Road trip"), "playlist row name expected:\n{list_screen}");
    assert!(list_screen.contains("2트랙"), "Korean playlist row count expected:\n{list_screen}");
    assert!(!list_screen.contains("2 tracks"), "English playlist row count leaked:\n{list_screen}");

    press(&mut app, "\n");
    let playlist_screen = draw(&mut app, 100, 30);
    assert!(playlist_screen.contains("Road trip · 2트랙"), "Korean playlist heading expected:\n{playlist_screen}");
    assert!(!playlist_screen.contains("2 tracks"), "English playlist heading leaked:\n{playlist_screen}");

    // 4. Two-disc album heading in Korean (no half-translated "디스크 1 · 2 songs").
    press(&mut app, "gt");
    let albums_screen = draw(&mut app, 100, 30);
    assert!(albums_screen.contains("Double Set"), "album name expected:\n{albums_screen}");
    press(&mut app, "\n");
    let album_screen = draw(&mut app, 100, 30);
    assert!(album_screen.contains("디스크 1 · 2곡"), "Korean disc 1 heading expected:\n{album_screen}");
    assert!(album_screen.contains("디스크 2 · 1곡"), "Korean disc 2 heading expected:\n{album_screen}");
    assert!(!album_screen.contains("Disc 1"), "English Disc 1 leaked:\n{album_screen}");
    assert!(!album_screen.contains("songs"), "English songs leaked:\n{album_screen}");

    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_output_missing_reasons_and_file_label_are_translated() {
    use chilpa_chiltuipa_outputs::{output_label, resolve_all, CastStatus, Group, Line, Model};

    let _dir = turn();
    chiltuipa::services::set_language_override("ko");
    chiltuipa::lang::register();

    // Every BackendInfo::missing reason from Chilpa across Linux, macOS, and Windows.
    let cases = [
        ("ALSA", "no sound card is listed in /proc/asound", &[][..]),
        (
            "ALSA",
            "the sound cards are listed in /proc/asound, but their devices in /dev/snd cannot be opened from here; inside a Flatpak, allow them with: flatpak override --user --device=all app.chilpa.Chilpa",
            &[][..],
        ),
        ("PipeWire", "no sound server answered; install pipewire and pipewire-pulse", &[][..]),
        ("PipeWire", "the server answering is PulseAudio, not PipeWire", &["PulseAudio"][..]),
        (
            "PipeWire",
            "PipeWire's own socket, which Chilpa plays through, cannot be reached from here; inside a Flatpak, allow it with: flatpak override --user --filesystem=xdg-run/pipewire-0 app.chilpa.Chilpa",
            &[][..],
        ),
        ("PulseAudio", "no server is answering the PulseAudio protocol", &[][..]),
        (
            "JACK",
            "no JACK graph is running; start one, or install pipewire-jack to have PipeWire answer for it",
            &[][..],
        ),
        (
            "JACK",
            "no JACK graph answered, and PipeWire's own socket, through which PipeWire answers for JACK, cannot be reached from here; start a JACK graph, or inside a Flatpak allow the socket with: flatpak override --user --filesystem=xdg-run/pipewire-0 app.chilpa.Chilpa",
            &[][..],
        ),
        ("JACK", "the JACK graph did not answer in time", &[][..]),
        ("CoreAudio", "CoreAudio reports no device that can play", &[][..]),
        ("WASAPI", "Windows reports no playback device", &[][..]),
        ("WASAPI", "Windows audio would not answer (0x80070005)", &["0x80070005"][..]),
        (
            "ASIO",
            "No ASIO driver is installed. A DAC's maker publishes its own; with it, one-bit audio can reach the DAC natively.",
            &[][..],
        ),
    ];

    let technical = [
        "flatpak override --user --device=all app.chilpa.Chilpa",
        "flatpak override --user --filesystem=xdg-run/pipewire-0 app.chilpa.Chilpa",
        "/proc/asound",
        "/dev/snd",
        "pipewire-pulse",
        "pipewire-jack",
        "PipeWire",
        "pipewire",
        "PulseAudio",
        "CoreAudio",
        "WASAPI",
        "Windows",
        "ASIO",
        "DAC",
        "Flatpak",
        "JACK",
        "ALSA",
        "Chilpa",
        "0x80070005",
    ];

    let mut groups = Vec::new();
    for (stack, english, preserved) in cases {
        let translated = chilpa_chiltuipa_lang::translate(english);
        assert_ne!(translated, english, "{stack}: missing reason stayed English: {english:?}");
        assert!(
            translated.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)),
            "{stack}: translated reason has no Hangul: {translated:?}"
        );
        for keep in preserved {
            assert!(translated.contains(keep), "{stack}: lost parameter {keep:?} in {translated:?}");
        }
        let mut stripped = translated.clone();
        for tok in technical {
            stripped = stripped.replace(tok, " ");
        }
        let leftover: Vec<&str> = stripped
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|t| t.len() >= 2)
            .collect();
        assert!(
            leftover.is_empty(),
            "{stack}: English words left in translated reason: {leftover:?}\noriginal: {english}\ntranslated: {translated}"
        );
        groups.push(Group {
            label: stack.into(),
            present: false,
            missing: translated,
            fidelity: String::new(),
            caveat: String::new(),
            outputs: Vec::new(),
        });
    }

    let mut model = Model::new(groups, String::new(), Default::default());
    let (lines, _) = model.lines(50);
    assert!(
        lines.contains(&Line::Heading("ALSA (여기 없음: /proc/asound에 나열된 사운드 카드가 없습니다)".into())),
        "expected Korean ALSA heading, got {lines:?}"
    );
    assert!(
        lines.iter().all(|line| !format!("{line:?}").contains("no sound card")),
        "English ALSA reason leaked into lines: {lines:?}"
    );

    // Built-in virtual output labels translate; real hardware labels stay untouched.
    assert_eq!(output_label("file:capture", "Write to a file"), "파일로 쓰기");
    assert_eq!(output_label("system:default", "Wherever the system is sending sound"), "시스템이 소리를 보내는 곳");
    assert_eq!(output_label("alsa:hw:1,0", "Home"), "Home");

    let (_, _, route) = resolve_all(
        Vec::new(),
        &CastStatus::default(),
        "file:capture".into(),
        ("Write to a file".into(), "File · direct".into()),
    );
    let summary = Model::new(Vec::new(), "file:capture".into(), route).summary();
    assert_eq!(summary, "사용 중: 파일로 쓰기 · 파일 · 직접");

    // ASIO driver notes and details translate cleanly too.
    for (english, kept) in [
        (
            "The DAC maker's own driver, holding the device for Chilpa alone. With DSD set to native, one-bit audio reaches the DAC as it is.",
            &["DAC", "Chilpa", "DSD"][..],
        ),
        ("ASIO driver, 32-bit", &["ASIO"][..]),
        ("ASIO driver", &["ASIO"][..]),
    ] {
        let translated = chilpa_chiltuipa_lang::translate(english);
        assert_ne!(translated, english, "ASIO text stayed English: {english:?}");
        assert!(translated.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)), "ASIO text has no Hangul: {translated:?}");
        for tok in kept {
            assert!(translated.contains(tok), "ASIO text lost {tok:?}: {translated:?}");
        }
        let mut s = translated.clone();
        for tok in ["DAC", "Chilpa", "DSD", "ASIO"] {
            s = s.replace(tok, " ");
        }
        let leftover: Vec<&str> = s.split(|c: char| !c.is_ascii_alphabetic()).filter(|t| t.len() >= 2).collect();
        assert!(leftover.is_empty(), "ASIO text left English words {leftover:?}: {translated:?}");
    }

    // Discover's "Like {}" means "similar to {}", not a favourite mark ("좋아요").
    let like = chilpa_chiltuipa_lang::tf("Like {}", "Like {}", 1, &["Home"]);
    assert_eq!(like, "비슷함: Home");
    assert!(!like.contains("좋아요"));

    chiltuipa::services::clear_language_override();
}

#[test]
fn truncated_windows_capture_path_is_stripped() {
    let line = "> 파일로 쓰기 · C:\\Users\\RUNNER~1\\AppData\\Local\\Temp\\chiltuipa-test-4340-ko-empty\\tmp\\chi…  사용 중";
    let needle = r"C:\Users\RUNNER~1\AppData\Local\Temp\chiltuipa-test-4340-ko-empty\tmp\chilpa-capture.raw";
    let min_prefix = r"C:\Users\RUNNER~1\AppData\Local\Temp\".chars().count();
    let stripped = strip_wrapped_or_truncated_path(line, needle, Some(min_prefix));
    assert!(!stripped.contains("RUNNER"), "short temp path leaked: {stripped:?}");
    assert!(!stripped.contains("AppData"), "AppData leaked: {stripped:?}");
    assert!(!stripped.contains("chi…"), "truncated filename leaked: {stripped:?}");
    assert!(stripped.contains("파일로 쓰기"), "Korean label must stay: {stripped:?}");
    assert!(stripped.contains("사용 중"), "Korean status must stay: {stripped:?}");
}

#[cfg(unix)]
#[test]
fn korean_remote_player_bar_translates_file_output_only() {
    use chilpa_chiltuipa_remote::observe::{Observed, ObservedText};
    use chilpa_chiltuipa_remote::state::{Mode, Repeat, Sound, State};
    use chilpa_chiltuipa_remote::unix::{Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, Host, PlayerCmd, QueueCmd};
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

    struct FileOrDeviceEngine {
        use_real_device: Arc<AtomicBool>,
    }
    impl Engine for FileOrDeviceEngine {
        fn observe(&mut self) -> Observed {
            let (output_id, output, route) = if self.use_real_device.load(Ordering::SeqCst) {
                ("alsa:hw:1,0".into(), "Write to a file".into(), "ALSA".into())
            } else {
                ("file:capture".into(), "Write to a file".into(), "File · direct".into())
            };
            Observed {
                queue: Vec::new(),
                current: None,
                mode: Mode::Stopped,
                position_ms: 0,
                rate_milli: 1000,
                volume: 100,
                shuffle: false,
                stop_after: false,
                repeat: Repeat::Off,
                now_playing: Some(ObservedText { title: String::new(), artist: String::new(), album: String::new(), duration_ms: 0 }),
                texts: std::collections::HashMap::new(),
                sound: Sound {
                    output_id,
                    output,
                    route,
                    ..Default::default()
                },
                server_setup: Default::default(),
                servers: Default::default(),
            }
        }
        fn player(&mut self, _cmd: PlayerCmd) -> Result<(), EngineError> { Ok(()) }
        fn queue(&mut self, _cmd: QueueCmd) -> Result<(), EngineError> { Ok(()) }
        fn found(&mut self, _act: &str, _rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> { Ok(()) }
        fn save(&mut self) -> Result<(), EngineError> { Ok(()) }
        fn library_rev(&mut self) -> u64 { 1 }
        fn intern(&mut self, _path: &str) -> Option<u64> { None }
        fn text(&mut self, _track: u64) -> Option<ObservedText> { None }
        fn tick(&mut self) {}
    }
    struct TestLock;
    impl chilpa_chiltuipa_remote::unix::HoldsProfileLock for TestLock {}

    let _dir = turn();
    chiltuipa::services::set_language_override("ko");
    common::no_catalog_is_fetched();
    let _ = State::new(1);

    {
        use std::os::unix::fs::PermissionsExt;
        let runtime = common::TempDir::new(common::base_temp().join(format!("chiltuipa-ko-remote-bar-{}", std::process::id())));
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = SocketPaths::new(Some(&runtime), "ko-bar").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), TestLock).unwrap();
        let real = Arc::new(AtomicBool::new(false));
        let eng_flag = real.clone();
        let mut cfg = Config::new("test", 1);
        cfg.quiet = Duration::from_secs(60);
        let host = Host::start(listener, move || FileOrDeviceEngine { use_real_device: eng_flag.clone() }, cfg).unwrap();

        let player = chiltuipa::player::RemotePlayer::connect(&paths, "test", Duration::from_secs(5)).unwrap();
        let mut api = chiltuipa::services::new_facade();
        common::no_network(&mut api);
        let mut app = App::with_playback(api, common::terminal(false, false), false, chiltuipa::app::Playback::remote(player));

        let wait_until = Instant::now() + Duration::from_secs(5);
        loop {
            app.tick();
            if app.device.1 == "File · direct" {
                break;
            }
            assert!(Instant::now() < wait_until, "timed out waiting for remote file:capture state");
            std::thread::sleep(Duration::from_millis(10));
        }
        let bar = draw(&mut app, 100, 30);
        assert!(bar.contains("파일로 쓰기"), "remote player bar should translate file:capture:\n{bar}");
        assert!(!bar.contains("Write to a file"), "remote player bar leaked English label:\n{bar}");

        real.store(true, Ordering::SeqCst);
        let real_until = Instant::now() + Duration::from_secs(5);
        loop {
            app.tick();
            if app.device.1 == "ALSA" {
                break;
            }
            assert!(Instant::now() < real_until, "timed out waiting for remote hardware output");
            std::thread::sleep(Duration::from_millis(10));
        }
        let bar_real = draw(&mut app, 100, 30);
        assert!(bar_real.contains("Write to a file"), "real hardware output named 'Write to a file' must stay untouched:\n{bar_real}");

        host.handle().shutdown(false);
        let _ = host.wait();
    }

    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_marking_hints_reader_and_mixed_paste_notices() {
    let room = common::room("ko-marking", "hints");
    let music = room.dir.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let p1 = music.join("t1.wav");
    let p2 = music.join("t2.wav");
    let p3 = music.join("t3.wav");
    common::playable_wav(&p1, &[("TIT2", "First"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Triplet"), ("TRCK", "1")]);
    common::playable_wav(&p2, &[("TIT2", "Second"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Triplet"), ("TRCK", "2")]);
    common::playable_wav(&p3, &[("TIT2", "Third"), ("TPE1", "Anna Bell"), ("TPE2", "Anna Bell"), ("TALB", "Triplet"), ("TRCK", "3")]);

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
    let src_pid = api.create_playlist("Source").expect("create source playlist");
    let dst_pid = api.create_playlist("Target").expect("create target playlist");
    assert_eq!(api.add_to_playlist(src_pid, &[p1.to_string_lossy().into(), p2.to_string_lossy().into(), p3.to_string_lossy().into()]), 3);
    assert_eq!(api.add_to_playlist(dst_pid, &[p1.to_string_lossy().into()]), 1);
    let ext_src = api.create_playlist("ExtFrom").expect("create ext source playlist");
    let ext_dst = api.create_playlist("ExtInto").expect("create ext target playlist");
    let ext_a = "/nowhere/ext-a.flac".to_string();
    let ext_b = "/nowhere/ext-b.flac".to_string();
    assert_eq!(api.add_to_playlist(ext_src, &[ext_a.clone(), ext_b]), 2);
    assert_eq!(api.add_to_playlist(ext_dst, &[ext_a]), 1);
    api.use_output("file:capture", false);

    let mut app = App::new(api, common::terminal(false, false), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    let _ = draw(&mut app, 100, 30);

    // Open Source playlist and check hints without marks.
    press(&mut app, ":playlists\n");
    let _ = draw(&mut app, 100, 30);
    if !app.tabs.current().key.contains("Source") {
        // Select Source row by name.
        for _ in 0..10 {
            let at = app.page().cursor;
            if matches!(app.item(at), Some(chiltuipa::app::Item::Playlist { name, .. }) if name == "Source") {
                break;
            }
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
    }
    press(&mut app, "\n");
    let _ = draw(&mut app, 100, 30);
    let pl_hints = app.hints();
    assert!(pl_hints.contains("Alt+↑↓ 이동 · d 제거 · e 이름 변경 · u 실행 취소"), "playlist hints should be Korean: {pl_hints}");
    assert!(!pl_hints.contains("Alt+↑↓ move"), "playlist hints leaked English: {pl_hints}");
    assert!(!pl_hints.contains("d remove"), "playlist hints leaked English: {pl_hints}");

    // First song is under the cursor when the playlist opens (heading is skipped).
    press(&mut app, "x");
    assert_eq!(app.notice, "1곡 표시됨");
    let pl_marked_hints = app.hints();
    assert!(pl_marked_hints.contains("표시됨: Alt+↑↓ 이동 · H 여기로 이동 · d 제거 · C 복사 · Esc 표시 해제"), "marked playlist hints should be Korean: {pl_marked_hints}");
    assert!(!pl_marked_hints.contains("Marked:"), "marked playlist hints leaked English: {pl_marked_hints}");
    assert!(!pl_marked_hints.contains("H move here"), "marked playlist hints leaked English: {pl_marked_hints}");

    app.reader.on = true;
    let reader_screen = draw(&mut app, 100, 30);
    let first_line = reader_screen.lines().find(|l| l.contains("First")).expect("First track line");
    let second_line = reader_screen.lines().find(|l| l.contains("Second")).expect("Second track line");
    assert!(first_line.contains("표시됨"), "screen reader must speak Korean marked word on marked row:\n{reader_screen}");
    assert!(!first_line.contains("Marked"), "screen reader leaked English Marked:\n{first_line}");
    assert!(!second_line.contains("표시됨"), "unmarked row must not say 표시됨:\n{second_line}");
    app.reader.on = false;

    // Mark second song, copy both, and paste into ExtInto (path-only songs: Chilpa skips duplicates by path).
    press(&mut app, ":playlists\n");
    let _ = draw(&mut app, 100, 30);
    for _ in 0..10 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(chiltuipa::app::Item::Playlist { name, .. }) if name == "ExtFrom") {
            break;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    press(&mut app, "\n");
    let _ = draw(&mut app, 100, 30);
    press(&mut app, "xxC");
    assert_eq!(app.notice, "2곡을 복사했습니다. V를 누르면 재생목록이나 대기열에 붙여넣습니다");

    press(&mut app, ":playlists\n");
    let _ = draw(&mut app, 100, 30);
    for _ in 0..10 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(chiltuipa::app::Item::Playlist { name, .. }) if name == "ExtInto") {
            break;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    press(&mut app, "\n");
    let _ = draw(&mut app, 100, 30);
    press(&mut app, "V");
    assert!(app.notice.contains("1곡을 붙여넣었습니다"), "paste notice missing Korean pasted count: {}", app.notice);
    assert!(app.notice.contains("1은(는) 이미 있습니다"), "paste notice missing Korean already-there count: {}", app.notice);
    assert!(!app.notice.contains("Pasted"), "paste notice leaked English: {}", app.notice);
    assert!(!app.notice.contains("was already there"), "paste notice leaked English: {}", app.notice);

    // Also test adding marked library songs to Target via picker (`playlists.rs`), where one is already there.
    press(&mut app, ":playlists\n");
    let _ = draw(&mut app, 100, 30);
    for _ in 0..10 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(chiltuipa::app::Item::Playlist { name, .. }) if name == "Source") {
            break;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    press(&mut app, "\n");
    let _ = draw(&mut app, 100, 30);
    press(&mut app, "xxP");
    press(&mut app, "Target\n");
    assert!(app.notice.contains("Target에 1곡을 추가했습니다"), "picker add notice missing Korean added count: {}", app.notice);
    assert!(app.notice.contains("1은(는) 이미 있습니다"), "picker add notice missing Korean already-there count: {}", app.notice);
    assert!(!app.notice.contains("Added "), "picker add notice leaked English: {}", app.notice);
    assert!(!app.notice.contains("was already there"), "picker add notice leaked English: {}", app.notice);

    // Queue hints without and with a mark.
    press(&mut app, "q");
    let _ = draw(&mut app, 100, 30);
    let q_hints = app.hints();
    assert!(q_hints.contains("Alt+↑↓ 이동 · d 제거 · t 다음 재생 · u 실행 취소"), "queue hints should be Korean: {q_hints}");
    assert!(!q_hints.contains("Alt+↑↓ move"), "queue hints leaked English: {q_hints}");
    assert!(!q_hints.contains("t next"), "queue hints leaked English: {q_hints}");

    // Play the playlist so the queue has rows, then mark the first song.
    press(&mut app, "q");
    let _ = draw(&mut app, 100, 30);
    press(&mut app, "\n");
    let wait_until = Instant::now() + Duration::from_secs(10);
    while app.api.queue_paths().is_empty() {
        assert!(Instant::now() < wait_until, "queue stayed empty");
        app.api.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    press(&mut app, "q");
    let _ = draw(&mut app, 100, 30);
    press(&mut app, "x");
    let q_marked_hints = app.hints();
    assert!(q_marked_hints.contains("표시됨: C 복사 · x 표시 · v 여기까지 표시 · Esc 표시 해제"), "marked queue hints should be Korean: {q_marked_hints}");
    assert!(!q_marked_hints.contains("Marked:"), "marked queue hints leaked English: {q_marked_hints}");
    assert!(!q_marked_hints.contains("C copy"), "marked queue hints leaked English: {q_marked_hints}");

    chiltuipa::services::clear_language_override();
}
