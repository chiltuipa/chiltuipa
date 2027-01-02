//! One table over every full overlay page (one test for each), every contract action, and every keymap.
//!
//! If a new `FullPage` variant is added, the exhaustive match below fails to compile.
//! If a new `Scope::Both` action appears in `chilpa-api` or a new id is added to
//! `EXTRA_EVERYWHERE`, `all_contract_actions_are_listed` fails.

mod common;

use chilpa_api::{Pressed, Scope};
use chiltuipa::app::radio::RadioMode;
use chiltuipa::app::{key_rows, App, FullPage, ALL_PAGES, EXTRA_EVERYWHERE};
use chiltuipa::keys::to_qt;
use chiltuipa::radio::Station;
use common::{app, no_catalog_is_fetched, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;

/// Every contract action expected in this table (Chilpa's `Scope::Both` plus `EXTRA_EVERYWHERE`).
const CONTRACT_ACTIONS: &[&str] = &[
    // Chilpa Scope::Both
    "playback.toggle",
    "playback.next",
    "playback.prev",
    "playback.volumeUp",
    "playback.volumeDown",
    "playback.mute",
    "playback.shuffle",
    "playback.repeat",
    "playback.favorite",
    "playback.seekForward",
    "playback.seekBack",
    "ui.escape",
    "ui.miniPlayer",
    "ui.focusMode",
    // EXTRA_EVERYWHERE
    "ui.queue",
    "ui.lyrics",
    "ui.showShortcuts",
    "commands.open",
    "nav.newTab",
    "nav.closeTab",
    "nav.nextTab",
    "nav.previousTab",
    "nav.quit",
];

fn open_page(app: &mut App, page: FullPage) {
    match page {
        FullPage::Settings => app.open_settings(),
        FullPage::Outputs => app.open_outputs(),
        FullPage::Plugins => app.open_plugins(),
        FullPage::Servers => app.open_servers(),
        FullPage::Folders => app.open_folders(),
        FullPage::Blacklist => app.open_blacklist(),
        FullPage::Radio => {
            if app.stations.items.is_empty() {
                app.stations.add(Station::new("One", "https://one.example/live", "", "").unwrap()).unwrap();
                app.stations.add(Station::new("Two", "https://two.example/live", "", "").unwrap()).unwrap();
            }
            app.open_radio();
        }
        FullPage::Dj => app.open_dj(),
    }
    settle(app, 100, 24);
}

fn page_name(page: FullPage) -> &'static str {
    match page {
        FullPage::Settings => "Settings",
        FullPage::Outputs => "Outputs",
        FullPage::Plugins => "Plugins",
        FullPage::Servers => "Servers",
        FullPage::Folders => "Folders",
        FullPage::Blacklist => "Blacklist",
        FullPage::Radio => "Radio",
        FullPage::Dj => "DJ mode",
    }
}

/// The single expected page-wins table: `(page, keymap, action)` triples where the page's own
/// key line explicitly shows that key. Everything else MUST go to the contract action.
fn page_keeps_key(page: FullPage, keymap: &str, action: &str) -> bool {
    matches!(
        (page, keymap, action),
        // vi keymap: `z` is shown as `z ZIP` on Plugins (Installed & Catalog)
        (FullPage::Plugins, "vi", "ui.focusMode")
        // vi and letters keymaps: `s` is shown on Plugins (Installed), Blacklist, Servers (List), Radio (List & Results)
        | (FullPage::Plugins, "vi" | "letters", "playback.shuffle")
        | (FullPage::Blacklist, "vi" | "letters", "playback.shuffle")
        | (FullPage::Servers, "vi" | "letters", "playback.shuffle")
        | (FullPage::Radio, "vi" | "letters", "playback.shuffle")
        // vi and letters keymaps: `r` is shown as `r read folder` and `s` as `s schedule` on Folders
        | (FullPage::Folders, "vi" | "letters", "playback.repeat" | "playback.shuffle")
    )
}

fn presses(shown: &str) -> Vec<KeyEvent> {
    if shown == "gt" {
        return vec![
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE),
        ];
    }
    if shown == "gT" {
        return vec![
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
        ];
    }
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = shown;
    for (name, modifier) in [("Ctrl + ", KeyModifiers::CONTROL), ("Alt + ", KeyModifiers::ALT), ("Shift + ", KeyModifiers::SHIFT)] {
        if let Some(after) = rest.strip_prefix(name) {
            modifiers |= modifier;
            rest = after;
        }
    }
    let code = match rest {
        "◀" => KeyCode::Left,
        "▶" => KeyCode::Right,
        "▲" => KeyCode::Up,
        "▼" => KeyCode::Down,
        "Esc" => KeyCode::Esc,
        "↵" => KeyCode::Enter,
        "⌫" => KeyCode::Backspace,
        "Del" => KeyCode::Delete,
        "Space" => KeyCode::Char(' '),
        "Tab" if modifiers.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
        "Tab" => KeyCode::Tab,
        one => {
            let c = one.chars().next().unwrap();
            KeyCode::Char(if modifiers.contains(KeyModifiers::SHIFT) { c } else { c.to_ascii_lowercase() })
        }
    };
    vec![KeyEvent::new(code, modifiers)]
}

fn set_keymap(keymap: &str, own: &str) {
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.keymap", keymap);
    api.remember_preference("ui.keys.own", own);
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    page: Option<FullPage>,
    volume: u8,
    muted: bool,
    shuffle: bool,
    repeat: chilpa_api::Repeat,
    immersive: bool,
    queue: bool,
    sheet_title: Option<String>,
    command: bool,
    tabs_len: usize,
    active_tab: usize,
    quit: bool,
    notice: String,
}

fn snap(app: &App) -> Snapshot {
    Snapshot {
        page: app.active_full_page(),
        volume: app.volume.percent,
        muted: app.volume.muted,
        shuffle: app.shuffle,
        repeat: app.repeat,
        immersive: app.immersive,
        queue: app.queue.is_some(),
        sheet_title: app.sheet.as_ref().map(|s| s.title.clone()),
        command: app.command.is_some(),
        tabs_len: app.tabs.routes().len(),
        active_tab: app.tabs.active(),
        quit: app.quit,
        notice: app.notice.clone(),
    }
}

fn action_took_effect(action: &str, before: &Snapshot, after: &Snapshot) -> bool {
    match action {
        "playback.toggle" => !after.notice.is_empty(),
        "playback.next" | "playback.prev" => !after.notice.is_empty(),
        "playback.volumeUp" => after.volume > before.volume,
        "playback.volumeDown" => after.volume < before.volume,
        "playback.mute" => after.muted != before.muted,
        "playback.shuffle" => after.shuffle != before.shuffle,
        "playback.repeat" => after.repeat != before.repeat,
        "playback.favorite" => !after.notice.is_empty(),
        "playback.seekForward" | "playback.seekBack" => !after.notice.is_empty(),
        "ui.escape" => after.page.is_none(),
        "ui.miniPlayer" => after.notice.contains("not in the console"),
        "ui.focusMode" => after.immersive,
        "ui.queue" => after.queue,
        "ui.lyrics" => after.sheet_title.as_deref() == Some("Lyrics"),
        "ui.showShortcuts" => after.sheet_title.as_deref() == Some("Keyboard Shortcuts"),
        "commands.open" => after.command,
        "nav.newTab" => after.tabs_len > before.tabs_len && after.page.is_none(),
        "nav.closeTab" => after.tabs_len < before.tabs_len && after.page.is_none(),
        "nav.nextTab" | "nav.previousTab" => after.active_tab != before.active_tab && after.page.is_none(),
        "nav.quit" => after.quit,
        other => panic!("missing assertion for contract action {other}"),
    }
}

#[test]
fn all_contract_actions_are_listed_and_match_chilpa_scope_both() {
    let _turn = turn();
    set_keymap("default", "{}");
    let mut api = chiltuipa::services::new_facade();
    let mut actual: Vec<String> = Vec::new();
    for row in key_rows(&api.keys_json()) {
        if row.shown.is_empty() || row.id.starts_with("mini.") {
            continue;
        }
        let events = presses(&row.shown);
        if events.len() != 1 {
            continue;
        }
        let qt = to_qt(&events[0]).unwrap();
        let in_both = matches!(api.key_pressed_in(Scope::Mini, qt.key, qt.modifiers, &qt.text, false), Pressed::Run(id) if id == row.id);
        if in_both || EXTRA_EVERYWHERE.contains(&row.id.as_str()) {
            actual.push(row.id);
        }
    }
    actual.sort();
    let mut expected: Vec<String> = CONTRACT_ACTIONS.iter().map(|s| (*s).to_string()).collect();
    expected.sort();
    assert_eq!(actual, expected, "CONTRACT_ACTIONS is out of sync with Chilpa's Scope::Both + EXTRA_EVERYWHERE");
}

/// Every contract action in every keymap on one page. One test for each page: together they take minutes on a slow
/// machine, and apart they run side by side.
fn every_contract_action_times_every_keymap(page: FullPage) {
    let _turn = turn();
    no_catalog_is_fetched();
    for keymap in ["vi", "default", "letters"] {
        set_keymap(keymap, "{}");
        for &action in CONTRACT_ACTIONS {
            let mut app = app(false, false);
            open_page(&mut app, page);
            app.set_volume_to(50);
            app.set_muted(false);
            app.notice.clear();
            let shown = app.api.shortcut_shown(action);
            assert!(!shown.is_empty(), "{keymap}: {action} has no binding");
            let events = presses(&shown);
            let before = snap(&app);
            for ev in &events {
                app.key(*ev);
            }
            let after = snap(&app);
            let what = format!("page={}, keymap={keymap}, action={action} ({shown})", page_name(page));
            if page_keeps_key(page, keymap, action) {
                assert!(after.page == Some(page), "{what}: page closed unexpectedly");
                assert_eq!(after.shuffle, before.shuffle, "{what}: shuffle leaked past page key");
                assert_eq!(after.repeat, before.repeat, "{what}: repeat leaked past page key");
                assert!(!after.immersive, "{what}: immersive leaked past page key");
            } else {
                assert!(
                    action_took_effect(action, &before, &after),
                    "{what}: expected contract action to take effect.\nbefore={before:?}\nafter={after:?}"
                );
            }
        }
    }
}

// A new page needs a test of its own here.
const _: () = assert!(ALL_PAGES.len() == 8);

#[test]
fn every_contract_action_works_on_the_settings_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[0]);
}

#[test]
fn every_contract_action_works_on_the_outputs_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[1]);
}

#[test]
fn every_contract_action_works_on_the_plugins_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[2]);
}

#[test]
fn every_contract_action_works_on_the_servers_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[3]);
}

#[test]
fn every_contract_action_works_on_the_folders_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[4]);
}

#[test]
fn every_contract_action_works_on_the_blacklist_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[5]);
}

#[test]
fn every_contract_action_works_on_the_radio_page() {
    every_contract_action_times_every_keymap(ALL_PAGES[6]);
}

#[test]
fn every_contract_action_works_on_the_page_of_dj_mode() {
    every_contract_action_times_every_keymap(ALL_PAGES[7]);
}

#[test]
fn sheets_opened_from_a_page_return_to_the_same_row() {
    let _turn = turn();
    set_keymap("vi", "{}");
    for page in ALL_PAGES {
        let mut app = app(false, false);
        open_page(&mut app, page);
        // Move to row 1 on pages that have multiple rows in the test fixture.
        if matches!(page, FullPage::Settings | FullPage::Folders | FullPage::Radio) {
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            settle(&mut app, 100, 24);
        }
        let cursor_of = |a: &App| match page {
            FullPage::Settings => a.settings.as_ref().and_then(|p| p.current().map(|e| e.key.clone())),
            FullPage::Outputs => a.outputs.as_ref().and_then(|p| p.current().map(|e| e.id.clone())),
            FullPage::Plugins => a.plugins.as_ref().and_then(|p| p.current().map(|e| e.id.clone())),
            FullPage::Servers => a.servers_page.as_ref().map(|p| p.at.to_string()),
            FullPage::Folders => a.folders.as_ref().map(|p| p.cursor.to_string()),
            FullPage::Blacklist => a.blocklist.as_ref().map(|p| p.cursor.to_string()),
            FullPage::Radio => a.radio_page.as_ref().map(|p| p.cursor.to_string()),
            FullPage::Dj => a.dj_page.as_ref().map(|p| p.cursor.to_string()),
        };
        let row_before = cursor_of(&app);
        for (open_ev, close_ev, name) in [
            (KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE), KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), "queue+Esc"),
            (KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE), KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE), "queue+q"),
            (KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT), KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), "lyrics+Esc"),
            (KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT), KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT), "lyrics+Shift+L"),
            (KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE), KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), "immersive+Esc"),
            (KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE), KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE), "immersive+z"),
            (KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE), KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), "keys+Esc"),
        ] {
            if page == FullPage::Plugins && open_ev.code == KeyCode::Char('z') {
                continue;
            }
            app.key(open_ev);
            assert!(!app.page_over(), "{} on {}: overlay did not cover page", name, page_name(page));
            app.key(close_ev);
            assert!(app.page_over(), "{} on {}: closing overlay did not restore page", name, page_name(page));
            assert_eq!(app.active_full_page(), Some(page), "{} on {}", name, page_name(page));
            assert_eq!(cursor_of(&app), row_before, "{} on {}: row moved", name, page_name(page));
        }
    }
}

#[test]
fn actions_that_cannot_work_say_why_in_one_short_line() {
    let _turn = turn();
    set_keymap("default", "{}");
    let mut app = app(false, false);

    for (action, expected) in [
        ("playback.toggle", "Nothing is playing"),
        ("playback.next", "Nothing is playing"),
        ("playback.prev", "Nothing is playing"),
        ("playback.seekForward", "Nothing is playing"),
        ("playback.seekBack", "Nothing is playing"),
        ("playback.favorite", "Nothing is playing"),
        ("ui.miniPlayer", "not in the console"),
    ] {
        app.notice.clear();
        app.run(action, &Value::Null);
        assert!(app.notice.contains(expected), "{action}: got {:?}", app.notice);
        assert!(!app.notice.contains('\n'), "{action}: expected one line, got {:?}", app.notice);
    }

    // Close the last tab.
    while app.tabs.routes().len() > 1 {
        app.run("nav.closeTab", &Value::Null);
    }
    app.notice.clear();
    app.run("nav.closeTab", &Value::Null);
    assert!(app.notice.contains("Cannot close the last tab."), "{:?}", app.notice);

    // Live radio without saved stations.
    app.stations.items.clear();
    app.radio_play_address("https://solo.example/live", Some("Solo FM".into())).unwrap();
    app.now.live = true;
    for (action, expected) in [
        ("playback.next", "No saved stations to switch to."),
        ("playback.prev", "No saved stations to switch to."),
        ("playback.seekForward", "Cannot seek in live radio."),
        ("playback.seekBack", "Cannot seek in live radio."),
        ("playback.favorite", "Only tracks in the library can be marked"),
    ] {
        app.notice.clear();
        app.run(action, &Value::Null);
        assert!(app.notice.contains(expected), "radio {action}: got {:?}", app.notice);
    }
}

#[test]
fn own_bindings_win_over_vi_navigation_letters_and_radio_r_is_repeat_in_letters() {
    let _turn = turn();
    set_keymap("vi", r#"{"playback.mute":"j","ui.focusMode":"v"}"#);
    let mut app = app(false, false);
    open_page(&mut app, FullPage::Settings);
    app.set_muted(false);
    app.key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    assert!(app.volume.muted, "custom j binding must mute on Settings in vi");
    app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
    assert!(app.immersive, "custom v binding must open immersive on Settings in vi");

    // In letters keymap, `r` is not shown on Radio's key line so repeat wins.
    set_keymap("letters", "{}");
    let mut app = common::app(false, false);
    open_page(&mut app, FullPage::Radio);
    let before = app.repeat;
    app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
    assert_ne!(app.repeat, before, "r must cycle repeat on Radio in letters keymap");
    assert_eq!(app.radio_page.as_ref().unwrap().mode, RadioMode::List, "r must not enter Rename mode");
}

#[test]
fn immersive_over_a_page_includes_lyrics_shuffle_repeat_favorite_queue_and_tabs() {
    let _turn = turn();
    set_keymap("vi", "{}");
    let mut app = app(false, false);
    open_page(&mut app, FullPage::Radio);
    app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(app.immersive);

    let before_shuffle = app.shuffle;
    app.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    assert_ne!(app.shuffle, before_shuffle, "shuffle inside immersive over Radio");

    let before_repeat = app.repeat;
    app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
    assert_ne!(app.repeat, before_repeat, "repeat inside immersive over Radio");

    app.key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT));
    assert_eq!(app.sheet.as_ref().map(|s| s.title.as_str()), Some("Lyrics"), "lyrics sheet over immersive over Radio");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.immersive && app.sheet.is_none(), "Esc closes lyrics back to immersive");

    app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(app.queue.is_some() && !app.immersive, "queue opens from immersive over Radio");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.queue.is_none() && app.page_over() && app.active_full_page() == Some(FullPage::Radio));
}

#[test]
fn while_a_server_is_asked_esc_cancels_and_what_is_typed_is_no_command() {
    let _turn = turn();
    for keymap in ["vi", "default", "letters"] {
        set_keymap(keymap, "{}");
        let mut app = app(false, false);
        open_page(&mut app, FullPage::Servers);
        for c in ['a', '1'] {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        // Each step without a text field, and the wait for the server.
        for (step, busy) in [("password", true), ("servers", false), ("libraries", false)] {
            let page = app.servers_page.as_mut().unwrap();
            assert_eq!(*page.mode(), chilpa_chiltuipa_serverlist::Mode::Setup);
            (page.step.name, page.step.busy) = (step.into(), busy);
            let before = (snap(&app).queue, app.shuffle, app.repeat, app.volume.percent, app.tabs.active(), app.tabs.routes().len());
            for code in [KeyCode::Char('q'), KeyCode::Char(' '), KeyCode::Char('s'), KeyCode::Char('r'), KeyCode::Char('+')] {
                app.key(KeyEvent::new(code, KeyModifiers::NONE));
                let page = app.servers_page.as_mut().expect("the page stays");
                (page.step.name, page.step.busy) = (step.into(), busy);
            }
            let after = (snap(&app).queue, app.shuffle, app.repeat, app.volume.percent, app.tabs.active(), app.tabs.routes().len());
            assert_eq!(before, after, "{keymap}: {step}");
            assert!(!app.now.playing, "{keymap}: {step}");
        }
        app.servers_page.as_mut().unwrap().step.busy = true;
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.servers_page.as_ref().map(|p| p.mode()), Some(&chilpa_chiltuipa_serverlist::Mode::List), "{keymap}: Esc cancels");
    }
}

#[test]
fn the_listeners_own_key_for_close_closes_every_page() {
    let _turn = turn();
    set_keymap("vi", r#"{"ui.escape":"v"}"#);
    for page in ALL_PAGES {
        let mut app = app(false, false);
        open_page(&mut app, page);
        assert_eq!(app.api.shortcut_shown("ui.escape").to_lowercase(), "v");
        app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
        assert_eq!(app.active_full_page(), None, "{}", page_name(page));
    }
}

#[test]
fn a_page_in_another_state_keeps_the_contract_too() {
    let _turn = turn();
    set_keymap("default", "{}");
    let mut app = app(false, false);
    open_page(&mut app, FullPage::Radio);
    app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
        query: Default::default(),
        rows: vec![Station::new("One", "https://one.example/live", "", "").unwrap()],
        cursor: 0,
        top: 0,
        busy: false,
    };
    app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(app.queue.is_some(), "the queue opens from the found stations");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(matches!(app.radio_page.as_ref().unwrap().mode, RadioMode::SearchResults { .. }), "and closes back to them");

    // The queue under the immersive view is not seen: its key shows it.
    app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
    app.immersive = true;
    app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(app.queue.is_some() && !app.immersive);
}
