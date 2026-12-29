//! Volume and mute keys work on every full overlay page where no text is being
//! typed and no question is open, using the user's own key bindings (#362).

mod common;

use chiltuipa::app::radio::RadioMode;
use chiltuipa::app::App;
use chiltuipa::radio::{DirectoryQuery, Station};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    app.key(KeyEvent::new(code, modifiers));
    settle(app, 90, 24);
}

fn press_kind(app: &mut App, code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) {
    app.key(KeyEvent { code, modifiers, kind, state: KeyEventState::NONE });
    settle(app, 90, 24);
}

fn set_keys(keymap: &str, own: &str) {
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.keymap", keymap);
    api.remember_preference("ui.keys.own", own);
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
}

fn reset_volume(app: &mut App, percent: u8) {
    app.set_volume_to(percent);
    app.set_muted(false);
}

fn sample_stations(app: &mut App) {
    app.stations.add(Station::new("One", "https://one.example/live", "", "").unwrap()).unwrap();
    app.stations.add(Station::new("Two", "https://two.example/live", "", "").unwrap()).unwrap();
}

#[test]
fn volume_and_mute_follow_user_bindings_on_radio_list_and_results() {
    let _turn = turn();
    set_keys("vi", r#"{"playback.volumeUp":"+","playback.volumeDown":"-","playback.mute":"v"}"#);
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    reset_volume(&mut app, 50);

    // Radio list mode uses custom bindings.
    press(&mut app, KeyCode::Char('+'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 55, "volumeUp on radio list");
    press(&mut app, KeyCode::Char('-'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50, "volumeDown on radio list");
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(app.volume.muted, "mute on radio list");
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(!app.volume.muted, "unmute on radio list");

    // Radio search results mode uses custom bindings too.
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: DirectoryQuery { name: "jazz".into(), country: String::new(), genre: String::new() },
        rows: app.stations.items.clone(),
        cursor: 0,
        top: 0,
        busy: false,
    };
    press(&mut app, KeyCode::Char('+'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 55, "volumeUp on radio results");
    press(&mut app, KeyCode::Char('-'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50, "volumeDown on radio results");
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(app.volume.muted, "mute on radio results");
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    assert!(!app.volume.muted, "unmute on radio results");
}

#[test]
fn vi_k_and_j_change_volume_on_radio_list_and_results() {
    let _turn = turn();
    set_keys("vi", "{}");
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 1;
    reset_volume(&mut app, 50);

    // On the radio list, vi volume bindings win: K and J change volume and leave station order alone.
    press(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 55, "K on radio list must raise volume");
    assert_eq!(app.stations.items[0].name, "One", "K on radio list must not reorder saved stations");
    press_kind(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT, KeyEventKind::Repeat);
    assert_eq!(app.volume.percent, 60, "repeated K on radio list must raise volume");
    assert_eq!(app.stations.items[0].name, "One", "repeated K on radio list must not reorder saved stations");
    press(&mut app, KeyCode::Char('J'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 55, "J on radio list must lower volume");
    assert_eq!(app.stations.items[0].name, "One", "J on radio list must not reorder saved stations");
    press(&mut app, KeyCode::Char('J'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 50, "J on radio list must lower volume");
    assert_eq!(app.stations.items[0].name, "One", "J on radio list must not reorder saved stations");

    // On search results, K and J also change volume.
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: DirectoryQuery { name: "jazz".into(), country: String::new(), genre: String::new() },
        rows: app.stations.items.clone(),
        cursor: 0,
        top: 0,
        busy: false,
    };
    press(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 55, "K must raise volume on radio results");
    press(&mut app, KeyCode::Char('J'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 50, "J must lower volume on radio results");
    // Unrelated vi sequence prefix `g` must not swallow the next volume key.
    press(&mut app, KeyCode::Char('g'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('K'), KeyModifiers::SHIFT);
    assert_eq!(app.volume.percent, 55, "K after g must still raise volume");
}

#[test]
fn volume_and_mute_work_on_every_other_full_page() {
    let _turn = turn();
    set_keys("default", "{}");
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
        reset_volume(&mut app, 50);

        press(&mut app, KeyCode::Up, KeyModifiers::CONTROL);
        assert_eq!(app.volume.percent, 55, "volumeUp on {name}");
        press_kind(&mut app, KeyCode::Up, KeyModifiers::CONTROL, KeyEventKind::Repeat);
        assert_eq!(app.volume.percent, 60, "repeated volumeUp on {name}");
        press(&mut app, KeyCode::Down, KeyModifiers::CONTROL);
        assert_eq!(app.volume.percent, 55, "volumeDown on {name}");
        press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
        assert!(app.volume.muted, "mute on {name}");
        press_kind(&mut app, KeyCode::Char('m'), KeyModifiers::NONE, KeyEventKind::Repeat);
        assert!(app.volume.muted, "repeated mute must not strobe on {name}");
        press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
        assert!(!app.volume.muted, "unmute on {name}");
    }
}

#[test]
fn typing_questions_and_page_keys_are_never_taken_by_volume_or_mute() {
    let _turn = turn();
    set_keys("vi", r#"{"playback.volumeUp":"v","playback.volumeDown":"w","playback.mute":"m"}"#);
    let mut app = app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    reset_volume(&mut app, 50);

    // Radio AddUrl typing keeps letters as text.
    press(&mut app, KeyCode::Char('A'), KeyModifiers::SHIFT);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50);
    assert!(!app.volume.muted);
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::AddUrl { text, .. } => assert_eq!(text, "vm"),
        other => panic!("expected AddUrl, got {other:?}"),
    }
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // Radio SearchForm typing keeps letters as text.
    press(&mut app, KeyCode::Char('s'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50);
    assert!(!app.volume.muted);
    match &app.radio_page.as_ref().unwrap().mode {
        RadioMode::SearchForm { name, .. } => assert_eq!(name, "vm"),
        other => panic!("expected SearchForm, got {other:?}"),
    }
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // Radio ConfirmRemove question ignores volume/mute keys.
    press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50);
    assert!(!app.volume.muted);
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // Settings search typing keeps letters as text.
    app.open_settings();
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('/'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50);
    assert!(!app.volume.muted);
    assert_eq!(app.settings.as_ref().unwrap().query(), "vm");

    // Blacklist search typing keeps letters as text.
    app.open_blacklist();
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('/'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('v'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert_eq!(app.volume.percent, 50);
    assert!(!app.volume.muted);
    assert_eq!(app.blocklist.as_ref().unwrap().query, "vm");

    // Folders question ignores volume/mute keys, and a key owned by folders (`d`) stays folders'.
    set_keys("vi", r#"{"playback.mute":"d"}"#);
    let mut app = common::app(false, false);
    app.open_folders();
    settle(&mut app, 90, 24);
    reset_volume(&mut app, 50);
    press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert!(app.folders.as_ref().unwrap().asking(), "d must stay folders' own key");
    assert!(!app.volume.muted, "d on folders must not mute");
    settle(&mut app, 90, 24);
    press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
    assert!(!app.volume.muted, "d while folders asks must not mute");

    // Alt+Up/Alt+Down reorder on radio list even when bound to volume.
    set_keys("vi", r#"{"playback.volumeUp":"Alt+ArrowUp","playback.volumeDown":"Alt+ArrowDown"}"#);
    let mut app = common::app(false, false);
    sample_stations(&mut app);
    app.open_radio();
    app.radio_page.as_mut().unwrap().cursor = 1;
    reset_volume(&mut app, 50);
    press(&mut app, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(app.stations.items[0].name, "Two", "Alt+Up must still reorder saved stations");
    assert_eq!(app.volume.percent, 50, "Alt+Up on radio list must not change volume");
    press(&mut app, KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(app.stations.items[0].name, "One", "Alt+Down must still reorder saved stations");
    assert_eq!(app.volume.percent, 50, "Alt+Down on radio list must not change volume");
}
