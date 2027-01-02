//! Every action of the facade's key tables, pressed as a terminal sends it.

mod common;

use chilpa_api::{Chilpa, Pressed, Scope};
use chiltuipa::app::{key_rows, App, KeyRow, NO_KEY_HERE};
use chiltuipa::keys::{plain_terminal_sends, same_byte, to_qt};
use common::turn;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The key presses behind a shortcut as the facade shows it.
fn presses(shown: &str) -> Vec<KeyEvent> {
    if shown.len() == 2 && shown.starts_with('g') {
        return shown.chars().map(|c| KeyEvent::new(KeyCode::Char(c), if c.is_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE })).collect();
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
        "◀" => KeyCode::Left, "▶" => KeyCode::Right, "▲" => KeyCode::Up, "▼" => KeyCode::Down,
        "Esc" => KeyCode::Esc, "↵" => KeyCode::Enter, "⌫" => KeyCode::Backspace, "Del" => KeyCode::Delete, "Space" => KeyCode::Char(' '),
        "Tab" if modifiers.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
        "Tab" => KeyCode::Tab,
        one => {
            let c = one.chars().next().unwrap();
            // The sheet shows every letter as a capital; only Shift says so.
            KeyCode::Char(if modifiers.contains(KeyModifiers::SHIFT) { c } else { c.to_ascii_lowercase() })
        }
    };
    vec![KeyEvent::new(code, modifiers)]
}

fn scope(row: &KeyRow) -> Scope {
    if row.id.starts_with("mini.") { Scope::Mini } else if row.id.starts_with("focus.") { Scope::Immersive } else { Scope::Window }
}

/// Each action with a key, and the actions that did not come back from it.
fn round_trip(api: &mut Chilpa, keymap: &str) -> (usize, Vec<String>) {
    api.keys_command("keymap", keymap);
    let rows: Vec<KeyRow> = key_rows(&api.keys_json()).into_iter().filter(|row| !row.shown.is_empty()).collect();
    let mut lost = Vec::new();
    for row in &rows {
        let mut last = Pressed::Pass;
        for event in presses(&row.shown) {
            let key = to_qt(&event).unwrap();
            last = api.key_pressed_in(scope(row), key.key, key.modifiers, &key.text, false);
        }
        if !matches!(last, Pressed::Run(id) if id == row.id) {
            lost.push(format!("{} ({}) gave {last:?}", row.id, row.shown));
        }
    }
    (rows.len(), lost)
}

#[test]
fn every_action_with_a_key_is_reached_in_each_keymap() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    for (keymap, at_least) in [("vi", 50), ("letters", 40), ("default", 40)] {
        let (count, lost) = round_trip(&mut api, keymap);
        assert!(count >= at_least, "{keymap}: only {count} actions have a key");
        assert_eq!(lost, Vec::<String>::new(), "{keymap}");
    }
    api.keys_command("keymap", "vi");
}

#[test]
fn what_a_terminal_without_a_keyboard_protocol_loses_is_known() {
    let _turn = turn();
    let mut api = chiltuipa::services::new_facade();
    let mut lost = |keymap: &str| {
        api.keys_command("keymap", keymap);
        let mut ids: Vec<String> = key_rows(&api.keys_json()).into_iter().filter(|row| !plain_terminal_sends(&row.shown)).map(|row| row.id).collect();
        ids.sort();
        ids
    };
    assert_eq!(lost("vi"), ["nav.settings"]);
    assert_eq!(lost("letters"), ["nav.nextTab", "nav.previousTab", "nav.settings"]);
    assert_eq!(lost("default"), ["nav.nextTab", "nav.previousTab", "nav.settings"]);
    // Ctrl+I arrives as Tab there, and is still the key it was.
    api.keys_command("keymap", "letters");
    let tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
    let key = to_qt(&tab).unwrap();
    assert_eq!(api.key_pressed(key.key, key.modifiers, &key.text, false), Pressed::Pass);
    let key = to_qt(&same_byte(&tab).unwrap()).unwrap();
    assert_eq!(api.key_pressed(key.key, key.modifiers, &key.text, false), Pressed::Run("nav.forward"));
    api.keys_command("keymap", "vi");
}

#[test]
fn vi_is_only_the_default_and_leaves_no_choice_behind() {
    let _turn = turn();
    chiltuipa::services::new_facade().remember_preference("ui.keys.keymap", "");
    let mut app = chiltuipa::app::App::new(chiltuipa::services::new_facade(), common::terminal(true, false), true);
    assert_eq!(app.api.shortcut_shown("list.down"), "J");
    assert_eq!(app.api.preference("ui.keys.keymap").as_deref(), Some(""), "the desktop's own default stands");
    drop(app);
    chiltuipa::services::new_facade().keys_command("keymap", "letters");
    app = chiltuipa::app::App::new(chiltuipa::services::new_facade(), common::terminal(true, false), true);
    assert_eq!(app.api.shortcut_shown("list.down"), "", "the listener's own choice is kept");
    app.api.keys_command("keymap", "vi");
}

#[test]
fn the_desktops_keys_for_what_is_not_here_say_nothing_here() {
    let _turn = turn();
    for keymap in ["vi", "letters", "default"] {
        chiltuipa::services::new_facade().keys_command("keymap", keymap);
        let mut app = App::new(chiltuipa::services::new_facade(), common::terminal(true, false), true);
        for id in NO_KEY_HERE {
            let shown = app.api.shortcut_shown(id);
            assert!(!shown.is_empty(), "{id}: Chilpa has no key for it any more, and the exception can go");
            assert!(!key_rows(&app.api.keys_json()).iter().any(|row| row.id == id), "{keymap}: {id} is listed");
            app.notice.clear();
            for event in presses(&shown) {
                app.key(event);
            }
            assert!(!app.notice.contains("not in the console version"), "{keymap}: {shown} said {:?}", app.notice);
        }
    }
    chiltuipa::services::new_facade().keys_command("keymap", "vi");
}

#[test]
fn a_key_given_in_the_desktop_to_what_is_not_here_takes_none_away_and_stays_written_down() {
    let _turn = turn();
    // As Chilpa 0.1.7 writes them: "n" given to its details while another keymap was the chosen one.
    let own = r#"{"nav.current.album":"f","playback.mute":"x","ui.details":"n"}"#;
    for (keymap, n, f) in [("", "search.next", "list.favorite"), ("vi", "search.next", "list.favorite"), ("letters", "playback.next", "playback.favorite")] {
        let mut api = chiltuipa::services::new_facade();
        api.remember_preference("ui.keys.keymap", keymap);
        api.remember_preference("ui.keys.own", own);
        let mut app = App::new(chiltuipa::services::new_facade(), common::terminal(true, false), true);
        assert_eq!(app.api.shortcut_shown(n), "N", "{keymap}");
        assert_eq!(app.api.shortcut_shown(f), "F", "{keymap}");
        assert_eq!(app.api.shortcut_shown("playback.mute"), "X", "{keymap}: the listener's other keys stay");
        assert_eq!(app.api.preference("ui.keys.own").as_deref(), Some(own), "{keymap}: the desktop finds its keys as they were");
        assert_eq!(app.api.preference("ui.keys.keymap").as_deref(), Some(keymap));
    }
    let mut api = chiltuipa::services::new_facade();
    api.keys_command("reset-all", "");
    api.keys_command("keymap", "vi");
}
