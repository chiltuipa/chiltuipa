//! Immersive view opened from the radio page and other full overlay pages, and live station
//! rendering in both normal and screen reader modes (#362).

mod common;

use chiltuipa::app::radio::RadioMode;
use chiltuipa::app::App;
use chiltuipa::radio::{DirectoryQuery, Station};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    app.key(KeyEvent::new(code, modifiers));
    settle(app, 90, 24);
}

fn press_kind(app: &mut App, code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) {
    app.key(KeyEvent { code, modifiers, kind, state: KeyEventState::NONE });
    settle(app, 90, 24);
}

fn draw(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

fn set_keys(keymap: &str, own: &str) {
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.keymap", keymap);
    api.remember_preference("ui.keys.own", own);
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
}

fn sample_stations(app: &mut App) {
    app.stations.add(Station::new("Harbor FM", "https://harbor.example/live", "US", "jazz").unwrap()).unwrap();
    app.stations.add(Station::new("Night Beat", "https://night.example/live", "GB", "electronic").unwrap()).unwrap();
    app.stations.add(Station::new("Morning Talk", "https://talk.example/live", "DE", "news").unwrap()).unwrap();
}

#[test]
fn immersive_key_opens_and_closes_over_radio_list_and_results_keeping_cursor() {
    let _turn = turn();
    set_keys("vi", r#"{"ui.focusMode":"f"}"#);
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 2;
    let list_screen = settle(&mut app, 90, 24);
    assert!(list_screen.contains("Morning Talk"), "{list_screen}");

    // Custom key binding opens immersive over the radio list.
    press(&mut app, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(app.immersive, "custom ui.focusMode binding must open immersive from radio list");
    assert!(!app.page_over(), "page_over must be false while immersive covers the page");
    let covered = draw(&mut app, 90, 24);
    assert!(!covered.contains("Saved stations"), "immersive must cover the radio list: {covered}");

    // Held repeat must not immediately toggle immersive back off.
    press_kind(&mut app, KeyCode::Char('f'), KeyModifiers::NONE, KeyEventKind::Repeat);
    assert!(app.immersive, "repeat must not close immersive");

    // Same key closes immersive and restores radio list on the same row.
    press(&mut app, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(!app.immersive);
    assert!(app.page_over());
    assert_eq!(app.radio_page.as_ref().unwrap().cursor, 2, "cursor must stay on the same saved row");

    // Open again and leave with Escape.
    press(&mut app, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(app.immersive);
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!app.immersive);
    assert_eq!(app.radio_page.as_ref().unwrap().cursor, 2, "Esc must return to the same saved row");

    // Same for search results.
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: DirectoryQuery { name: "jazz".into(), country: String::new(), genre: String::new() },
        rows: app.stations.items.clone(),
        cursor: 1,
        top: 0,
        busy: false,
    };
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(app.immersive, "custom ui.focusMode binding must open immersive from search results");
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!app.immersive);
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::SearchResults { cursor, .. } => assert_eq!(*cursor, 1, "cursor must stay on the same search result"),
        other => panic!("expected SearchResults, got {other:?}"),
    }

    // Default vi binding (`z`) works too.
    set_keys("vi", "{}");
    let mut app = common::app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 1;
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(app.immersive, "default vi ui.focusMode binding (z) must open immersive on radio list");
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(!app.immersive);
    assert_eq!(app.radio_page.as_ref().unwrap().cursor, 1);
}

#[test]
fn immersive_key_covers_other_full_pages_and_respects_typing_questions_and_page_keys() {
    let _turn = turn();
    set_keys("vi", r#"{"ui.focusMode":"v"}"#);
    type Opener = (&'static str, fn(&mut App));
    let openers: [Opener; 6] = [
        ("settings", |a| a.open_settings()),
        ("outputs", |a| a.open_outputs()),
        ("plugins", |a| a.open_plugins()),
        ("folders", |a| a.open_folders()),
        ("blacklist", |a| a.open_blacklist()),
        ("servers", |a| a.open_servers()),
    ];
    for (name, open) in openers {
        let mut app = app(false, false);
        open(&mut app);
        settle(&mut app, 90, 24);
        press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
        assert!(app.immersive, "ui.focusMode must cover {name}");
        assert!(!app.page_over(), "page_over must be false over {name}");
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.immersive, "Esc must close immersive over {name}");
        assert!(app.page_over(), "Esc must return to {name}");
    }

    // Typing on radio AddUrl/SearchForm/Rename and ConfirmRemove must swallow the immersive key.
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    press(&mut app, KeyCode::Char('A'), KeyModifiers::SHIFT);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(!app.immersive, "typing in AddUrl must not open immersive");
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::AddUrl { text, .. } => assert_eq!(text, "v"),
        other => panic!("expected AddUrl, got {other:?}"),
    }
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    press(&mut app, KeyCode::Char('s'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(!app.immersive, "typing in SearchForm must not open immersive");
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::SearchForm { name, .. } => assert_eq!(name, "v"),
        other => panic!("expected SearchForm, got {other:?}"),
    }
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(!app.immersive, "question open must not open immersive");
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // Plugins owns `z` for ZIP install; default vi `z` stays plugins'.
    set_keys("vi", "{}");
    let mut app = common::app(false, false);
    app.open_plugins();
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(!app.immersive, "plugins page keeps z for its own action");
}

#[test]
fn volume_mute_and_pause_work_inside_immersive_from_radio_page() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.set_volume_to(50);
    app.set_muted(false);
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(app.immersive);

    press(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 55, "Shift+K raises volume inside immersive");
    press(&mut app, KeyCode::Char('J'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 50, "Shift+J lowers volume inside immersive");
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(app.volume.muted, "m mutes inside immersive");
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(!app.volume.muted, "m unmutes inside immersive");

    // Space toggles playback (radio or regular) inside immersive.
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert!(app.immersive, "Space must keep immersive open");
}

#[test]
fn immersive_live_station_shows_name_song_live_no_bar_no_error_and_reader_speaks_it() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    app.now.live = true;
    app.now.playing = true;
    app.now.title = "Miles Davis - So What".into();
    app.now.artist = "Harbor FM".into();
    app.now.album.clear();
    app.now.artwork.clear();
    app.now.source.clear();
    app.now.output.clear();
    app.now.total = 0.0;
    app.now.seconds = 0.0;
    app.immersive = true;

    let screen = draw(&mut app, 90, 24);
    assert!(screen.contains("Miles Davis - So What"), "{screen}");
    assert!(screen.contains("Harbor FM"), "{screen}");
    assert!(screen.contains("Live"), "{screen}");
    assert!(!screen.contains("no cover"), "must not show empty cover error: {screen}");
    // The drawn radio on the left is made of lines too: only the words beside it are looked at.
    let words: String = screen.lines().map(|line| line.chars().skip(45).collect::<String>() + "\n").collect();
    assert!(words.contains("Live") && !words.contains('━') && !words.contains('─'), "must not show empty progress bar: {screen}");
    assert!(!screen.contains("0:00"), "must not show track length: {screen}");
    assert!(!screen.contains("→"), "must not show empty route arrow: {screen}");

    // Screen reader mode announces Cover view, song, station, and Live, and leaves back to empty radio page title.
    let mut reader_app = common::app(false, false);
    reader_app.reader.on = true;
    reader_app.open_radio();
    settle(&mut reader_app, 90, 24);
    reader_app.now.live = true;
    reader_app.now.playing = true;
    reader_app.now.title = "Miles Davis - So What".into();
    reader_app.now.artist = "Harbor FM".into();
    reader_app.now.artwork.clear();
    reader_app.now.source.clear();
    reader_app.now.output.clear();
    reader_app.immersive = true;
    let spoken = draw(&mut reader_app, 90, 24);
    assert!(spoken.contains("Cover view"), "{spoken}");
    assert!(spoken.contains("Harbor FM"), "{spoken}");
    assert!(spoken.contains("Miles Davis - So What"), "{spoken}");
    assert!(spoken.contains("Live"), "{spoken}");
    assert!(!spoken.contains("0:00"), "{spoken}");

    // Leaving back to empty radio page says Radio title instead of hidden Albums tab.
    reader_app.immersive = false;
    let back = draw(&mut reader_app, 90, 24);
    assert!(back.contains("Radio"), "{back}");
}

#[test]
fn radio_hints_include_immersive_key_and_immersive_shows_keyline() {
    let _turn = turn();
    set_keys("vi", r#"{"ui.focusMode":"f"}"#);
    let mut app = app(false, false);
    app.open_radio();
    let list_hints = app.hints();
    assert!(list_hints.contains("f cover"), "{list_hints}");
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: DirectoryQuery { name: "jazz".into(), country: String::new(), genre: String::new() },
        rows: Vec::new(),
        cursor: 0,
        top: 0,
        busy: false,
    };
    let result_hints = app.hints();
    assert!(result_hints.contains("f cover"), "{result_hints}");
    app.immersive = true;
    let screen = draw(&mut app, 90, 24);
    assert!(screen.contains("f or Esc back"), "{screen}");
    assert!(screen.contains("↑↓ station"), "{screen}");
}

#[test]
fn immersive_steps_saved_stations_with_jk_and_arrows_showing_name_at_once_and_debouncing_connect() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.immersive_tune_delay = std::time::Duration::from_millis(80);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 0;
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(app.immersive);

    // Step forward with j: name shows immediately, does not connect yet.
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert!(app.pending_tune_waiting());
    assert_eq!(app.now.title, "Night Beat");
    assert_eq!(app.radio_active_url(), None, "must not connect immediately");
    let shown = draw(&mut app, 90, 24);
    assert!(shown.contains("Night Beat"), "{shown}");

    // Step forward again with Down within delay: name updates to Morning Talk, wraps on next step.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(app.now.title, "Morning Talk");
    assert_eq!(app.radio_active_url(), None, "debounce must restart on each key");
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(app.now.title, "Harbor FM", "must wrap from last to first saved station");

    // Step back with k and Up: wraps to last, then second.
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(app.now.title, "Morning Talk");
    press(&mut app, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(app.now.title, "Night Beat");
    assert_eq!(app.radio_page.as_ref().unwrap().cursor, 1);

    // Wait past the debounce delay: connects once to Night Beat.
    std::thread::sleep(std::time::Duration::from_millis(120));
    app.tick();
    assert!(!app.pending_tune_waiting());
    assert_eq!(app.radio_active_url().as_deref(), Some("https://night.example/live"));
}

#[test]
fn immersive_steps_search_results_when_opened_from_search_and_keeps_hl_from_closing() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    sample_stations(&mut app);
    let results = vec![
        Station::new("Search One", "https://s1.example/live", "US", "jazz").unwrap(),
        Station::new("Search Two", "https://s2.example/live", "GB", "dub").unwrap(),
    ];
    app.open_radio();
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: DirectoryQuery { name: "dub".into(), country: String::new(), genre: String::new() },
        rows: results,
        cursor: 0,
        top: 0,
        busy: false,
    };
    app.immersive_tune_delay = std::time::Duration::from_millis(500);
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    assert!(app.immersive);

    // j/k step through search results, not saved stations.
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(app.now.title, "Search Two");
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::SearchResults { cursor, .. } => assert_eq!(*cursor, 1),
        other => panic!("expected SearchResults, got {other:?}"),
    }
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(app.now.title, "Search One");

    // h/l and Left/Right are reserved for pictures: they must not close immersive or drop pending tune.
    for (code, label) in [
        (KeyCode::Char('h'), "h"),
        (KeyCode::Char('l'), "l"),
        (KeyCode::Left, "Left"),
        (KeyCode::Right, "Right"),
    ] {
        press(&mut app, code, KeyModifiers::NONE);
        assert!(app.immersive, "{label} must not close immersive for live radio");
        assert!(app.pending_tune_waiting(), "{label} must keep pending tune");
    }

    // Esc cancels the pending tune and returns to search results.
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!app.immersive);
    assert!(!app.pending_tune_waiting());
    assert_eq!(app.radio_active_url(), None, "Esc must cancel pending connect");
}

#[test]
fn immersive_station_keys_work_in_letters_keymap_and_speak_in_screen_reader_mode() {
    let _turn = turn();
    set_keys("letters", "{}");
    let mut app = app(false, false);
    app.reader.on = true;
    sample_stations(&mut app);
    app.immersive_tune_delay = std::time::Duration::from_millis(500);
    app.open_radio();
    app.immersive = true;
    settle(&mut app, 90, 24);

    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(app.now.title, "Night Beat");
    let spoken = draw(&mut app, 90, 24);
    assert!(spoken.contains("Night Beat"), "screen reader must hear new station at once:\n{spoken}");

    press(&mut app, KeyCode::Char('h'), KeyModifiers::NONE);
    assert!(app.immersive, "h must not close immersive in letters keymap");
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(app.now.title, "Harbor FM");

    // User-rebound ui.focusMode on j still closes immersive instead of stepping.
    set_keys("letters", r#"{"ui.focusMode":"j"}"#);
    let mut app = common::app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.immersive = true;
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert!(!app.immersive, "rebound ui.focusMode key must still exit immersive");
}

#[test]
fn enter_in_the_immersive_view_over_the_radio_page_starts_nothing_and_keeps_the_page() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    sample_stations(&mut app);
    let (routes, cursor) = (app.tabs.routes().len(), app.page().cursor);
    app.open_radio();
    let queued = app.api.queue_rows().len();
    press(&mut app, KeyCode::Char('z'), KeyModifiers::NONE);
    for code in [KeyCode::Enter, KeyCode::Char('a'), KeyCode::Char('f'), KeyCode::PageDown, KeyCode::End, KeyCode::Tab] {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
        assert!(app.immersive && app.radio_page.is_some(), "{code:?} left the immersive view or closed the radio page");
        assert!(app.now.path.is_empty() && app.api.queue_rows().len() == queued, "{code:?} started or queued something of the list");
        assert_eq!((app.tabs.routes().len(), app.page().cursor), (routes, cursor), "{code:?} reached the list");
    }
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!app.immersive && app.radio_page.is_some(), "Escape goes back to the radio page");
}
