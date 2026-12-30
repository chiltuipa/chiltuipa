//! The pages of the program in one window: whichever is opened from whichever other, or from the cover
//! view, it is the one seen, it alone takes the keys and the mouse, and Escape goes back.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

const PAGES: [&str; 6] = ["Settings", "Outputs", "Plugins", "Music servers", "Library folders", "Lyrics"];

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) -> bool {
    app.mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

fn click(app: &mut App, column: u16, row: u16) -> bool {
    mouse(app, MouseEventKind::Down(MouseButton::Left), column, row)
}

fn open(app: &mut App, page: &str) {
    match page {
        "Settings" => app.open_settings(),
        "Outputs" => app.open_outputs(),
        "Plugins" => app.open_plugins(),
        "Music servers" => app.open_servers(),
        "Library folders" => app.open_folders(),
        _ => app.open_lyrics(),
    }
}

/// The page the state says is on top.
fn on_top(app: &App) -> &'static str {
    let open = [app.settings.is_some(), app.outputs.is_some(), app.plugins.is_some(), app.servers_page.is_some(), app.folders.is_some()];
    assert!(open.iter().filter(|o| **o).count() <= 1, "two pages open at once: {open:?}");
    match (&app.sheet, open) {
        (Some(sheet), _) if sheet.title == "Lyrics" => "Lyrics",
        (Some(_), _) => "a sheet",
        (None, [true, _, _, _, _]) => "Settings",
        (None, [_, true, _, _, _]) => "Outputs",
        (None, [_, _, true, _, _]) => "Plugins",
        (None, [_, _, _, true, _]) => "Music servers",
        (None, [_, _, _, _, true]) => "Library folders",
        _ => "",
    }
}

fn install() {
    let root = chilpa_api::Chilpa::plugins_dir();
    for id in ["app.example.first", "app.example.second"] {
        std::fs::create_dir_all(root.join(id)).unwrap();
        let manifest = format!(r#"{{"id":"{id}","name":"{id}","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}]}}"#);
        std::fs::write(root.join(id).join("manifest.json"), manifest).unwrap();
        // WebAssembly, so that every system can ask for it: a program as a plugin is refused by some.
        std::fs::write(root.join(id).join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    }
}

/// The window with the tracks as the page under everything, the cursor on its second row.
fn window() -> App {
    let mut app = app(true, true);
    // Not the home page: its rows arrive by themselves and may move its cursor.
    for _ in 0..4 {
        if app.tabs.current().screen != chilpa_api::navigation::Screen::Tracks {
            typed(&mut app, "gt");
        }
    }
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Tracks);
    settle(&mut app, 100, 30);
    // The rows of the page may still be on their way (a slow machine): the key is pressed when there are two.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.page().rows.len() < 2 {
        assert!(std::time::Instant::now() < end, "the tracks page still has {} rows after 20 seconds, the test cannot press Down", app.page().rows.len());
        settle(&mut app, 100, 30);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    press(&mut app, KeyCode::Down);
    assert_eq!(app.page().cursor, 1);
    app
}

#[test]
fn a_page_opened_from_any_other_or_from_the_cover_is_the_only_one_seen_and_escape_goes_back() {
    let _turn = turn();
    common::no_catalog_is_fetched();
    install();
    for from in ["the cover", "Settings", "Outputs", "Plugins", "Library folders", "Lyrics"] {
        for page in PAGES.into_iter().filter(|page| *page != from) {
            let what = format!("{page} from {from}");
            let mut app = window();
            let under = (app.tabs.current().screen, app.page().cursor);
            if from == "the cover" {
                app.immersive = true;
            } else {
                open(&mut app, from);
                settle(&mut app, 100, 30);
                assert_eq!(on_top(&app), from);
            }
            open(&mut app, page);
            let screen = settle(&mut app, 100, 30);
            assert_eq!(on_top(&app), page, "{what}");
            assert!(screen.contains(page), "{what} is not on the screen:\n{screen}");
            // The keys and the wheel go to it and not to the list under it.
            for code in [KeyCode::Down, KeyCode::Down, KeyCode::Up, KeyCode::Char('3')] {
                press(&mut app, code);
            }
            for _ in 0..3 {
                mouse(&mut app, MouseEventKind::ScrollDown, 10, 8);
            }
            app.wheel();
            click(&mut app, 10, 3);
            assert_eq!((app.tabs.current().screen, app.page().cursor), under, "{what}: the list under it moved");
            assert!(!app.now.playing, "{what}: something under it was played");
            assert_eq!(on_top(&app), page, "{what}");
            press(&mut app, KeyCode::Esc);
            let back = on_top(&app);
            // The lyrics lie above the page they were opened from; a page takes the place of the one before it.
            assert_eq!(back, if page == "Lyrics" && from != "the cover" { from } else { "" }, "{what}: after Escape");
            // The lyrics go back to the cover view; the other pages leave it when they open.
            assert_eq!(app.immersive, page == "Lyrics" && from == "the cover", "{what}: after Escape");
            settle(&mut app, 100, 30);
        }
    }
}

#[test]
fn the_outputs_are_no_longer_watched_when_another_page_takes_the_place() {
    let _turn = turn();
    let mut app = window();
    for page in ["Settings", "Plugins"] {
        app.open_outputs();
        assert!(app.outputs_watched);
        open(&mut app, page);
        assert!(!app.outputs_watched && app.outputs.is_none(), "{page}");
    }
}

#[test]
fn the_help_opened_over_the_plugins_is_seen_and_closing_it_shows_them_again() {
    let _turn = turn();
    install();
    let mut app = window();
    app.open_plugins();
    press(&mut app, KeyCode::Char('?'));
    let screen = settle(&mut app, 100, 30);
    assert_eq!(on_top(&app), "a sheet");
    assert!(screen.contains("Keyboard Shortcuts"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(on_top(&app), "Plugins");
}

fn selected(screen: &str) -> (usize, String) {
    screen.lines().enumerate().find(|(_, line)| line.starts_with("> ")).map(|(y, line)| (y, line[2..].trim().to_string())).expect(screen)
}

#[test]
fn a_click_selects_the_row_it_is_on_a_second_is_enter_and_a_heading_does_nothing() {
    let _turn = turn();
    install();
    let mut app = window();
    app.open_settings();
    let screen = settle(&mut app, 100, 30);
    let (at, first) = selected(&screen);
    // The line above the first row is its heading.
    click(&mut app, 10, at as u16 - 1);
    assert_eq!(selected(&settle(&mut app, 100, 30)).1, first);
    click(&mut app, 10, at as u16 + 2);
    let after = settle(&mut app, 100, 30);
    assert_eq!(selected(&after).0, at + 2, "{after}");
    let key = app.settings.as_ref().unwrap().current().unwrap().key.clone();
    click(&mut app, 10, at as u16 + 1);
    assert_ne!(app.settings.as_ref().unwrap().current().unwrap().key, key, "a click moves it back up too");

    // Two clicks at once on a plugin ask what Enter asks; while it asks, a click answers nothing.
    app.open_plugins();
    wait(&mut app, "both plugins listed", |a| a.plugins.as_ref().is_some_and(|p| p.count() == 2));
    let (at, _) = selected(&settle(&mut app, 100, 30));
    std::thread::sleep(std::time::Duration::from_millis(500));
    click(&mut app, 10, at as u16);
    assert!(!app.plugins.as_ref().unwrap().asking(), "one click only selects");
    click(&mut app, 10, at as u16);
    wait(&mut app, "the question", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
    settle(&mut app, 100, 30);
    assert!(!click(&mut app, 10, 3));
    assert!(!click(&mut app, 14, 0), "a tab does not take the question away either");
    assert!(app.plugins.as_ref().is_some_and(|p| p.allowing()));
}

#[test]
fn a_question_of_the_settings_is_not_cancelled_or_answered_by_the_mouse() {
    let _turn = turn();
    let mut app = window();
    app.open_settings();
    typed(&mut app, "/rescan");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    let asks = |app: &App| app.settings.as_ref().is_some_and(|p| p.mode() == chilpa_chiltuipa_settings::Mode::Ask);
    assert!(asks(&app), "the button did not ask");
    click(&mut app, 10, 2);
    mouse(&mut app, MouseEventKind::ScrollDown, 10, 3);
    app.wheel();
    assert!(asks(&app));
}

#[test]
fn a_click_on_a_tab_leaves_the_page_and_opens_the_tab() {
    let _turn = turn();
    let mut app = window();
    for page in ["Settings", "Outputs", "Plugins"] {
        open(&mut app, page);
        let screen = settle(&mut app, 100, 30);
        let line = screen.lines().next().unwrap();
        // common::text emits every buffer cell, so each 2-cell sign is 1 char plus its 1-space placeholder.
        let column = line[..line.find("Artists").unwrap()].chars().count() as u16 + 1;
        assert!(click(&mut app, column, 0), "{page}");
        assert_eq!(on_top(&app), "", "{page}");
        assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Artists, "{page}");
    }
}

/// Everything under an open page that a key could change.
fn under(app: &mut App) -> String {
    app.volume = app.api.player_volume();
    let track = (1..=6).map(|id| app.stars(id).count()).collect::<Vec<_>>();
    let hearts = (1..=6).map(|id| app.api.marks().expect("marks").favorite("track", &id.to_string())).collect::<Vec<_>>();
    let tabs: Vec<_> = app.tabs.routes().iter().map(|r| (r.screen, r.id, r.key.clone())).collect();
    format!("{:?}", (tabs, app.tabs.active(), app.page().cursor, app.queue.is_some(), app.menu.is_some(), app.immersive, app.lyrics, (track, hearts), (app.now.playing, app.volume.percent, app.volume.muted, app.api.shuffle(), format!("{:?}", app.api.repeat())), app.api.queue_rows().len()))
}

/// Every key a terminal sends, alone and with each modifier, and the sequences that mean something together.
fn every_key() -> Vec<Vec<KeyEvent>> {
    let mut codes: Vec<KeyCode> = (' '..='~').map(KeyCode::Char).collect();
    codes.extend([KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right, KeyCode::Home, KeyCode::End, KeyCode::PageUp, KeyCode::PageDown]);
    codes.extend([KeyCode::Tab, KeyCode::BackTab, KeyCode::Enter, KeyCode::Backspace, KeyCode::Delete, KeyCode::Insert, KeyCode::Esc]);
    codes.extend((1..=12).map(KeyCode::F));
    let mut keys = Vec::new();
    for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT, KeyModifiers::CONTROL, KeyModifiers::ALT] {
        keys.extend(codes.iter().map(|code| vec![KeyEvent::new(*code, modifiers)]));
    }
    for pair in ["*0", "*1", "*2", "*3", "*4", "*5", "gt", "gT", "gg", "ZZ", "5j", "zz"] {
        keys.push(pair.chars().map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)).collect());
    }
    keys
}

fn is_contract_test_key(app: &mut App, keys: &[KeyEvent]) -> bool {
    let pair = keys.iter().filter_map(|k| match k.code { KeyCode::Char(c) => Some(c), _ => None }).collect::<String>();
    if matches!(pair.as_str(), "gt" | "gT") {
        return true;
    }
    let Some(shown) = chiltuipa::keys::shown(&keys[0]) else { return false };
    if matches!(keys[0].code, KeyCode::Char('c')) && keys[0].modifiers == KeyModifiers::CONTROL {
        return true;
    }
    // Any key whose binding is in the everywhere contract (Chilpa Scope::Both or EXTRA_EVERYWHERE).
    let Some(qt) = chiltuipa::keys::to_qt(&keys[0]) else { return false };
    if matches!(app.api.key_pressed_in(chilpa_api::Scope::Mini, qt.key, qt.modifiers, &qt.text, false), chilpa_api::Pressed::Run(id) if !id.starts_with("mini.")) {
        return true;
    }
    chiltuipa::app::EXTRA_EVERYWHERE.iter().any(|id| app.api.shortcut_shown(id) == shown)
}

#[test]
fn on_every_page_no_key_reaches_what_lies_under_it() {
    let _turn = turn();
    install();
    for page in ["Settings", "Outputs", "Plugins"] {
        for asking in [false, true] {
            if asking && page != "Plugins" {
                continue;
            }
            let mut app = window();
            open(&mut app, page);
            if page == "Plugins" {
                wait(&mut app, "both plugins listed", |a| a.plugins.as_ref().is_some_and(|p| p.count() == 2));
            }
            let before = under(&mut app);
            for keys in every_key() {
                // On the settings these change a setting, which is what the page is for (tests/settings.rs).
                let own = page == "Settings" && matches!(keys[0].code, KeyCode::Enter | KeyCode::Left | KeyCode::Right | KeyCode::Char(' '));
                // Keys of the everywhere contract work over a page on purpose (tests/key_contract.rs);
                // a question still holds them back (except quit, and `:`/`?` on plugins).
                let contract = !asking && is_contract_test_key(&mut app, &keys);
                // On Plugins Installed, `s` opens plugin settings and `z` opens ZIP install.
                let plugin_own = page == "Plugins" && !asking && !keys[0].modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && matches!(keys[0].code, KeyCode::Char('s' | 'z'));
                if own || contract || plugin_own {
                    continue;
                }
                if asking && !app.plugins.as_ref().unwrap().asking() {
                    press(&mut app, KeyCode::Char('u'));
                    assert!(app.plugins.as_ref().unwrap().asking(), "the page does not ask");
                }
                let what = format!("{keys:?} on {page}, asking: {asking}");
                keys.iter().for_each(|key| app.key(*key));
                assert!(!app.rating_waits(), "{what}: a rating is awaited");
                assert_eq!(under(&mut app), before, "{what} changed what lies under the page");
                if app.quit {
                    assert!(keys[0].modifiers == KeyModifiers::CONTROL && matches!(keys[0].code, KeyCode::Char('c' | 'q')), "{what} quits");
                    app.quit = false;
                }
                // The command line and the keys sheet open above the page, and closing them shows it again.
                if app.command.is_some() || app.sheet.is_some() {
                    assert!(matches!(keys[0].code, KeyCode::Char(c) if !c.is_alphanumeric()) || keys[0].code == KeyCode::F(1), "{what} opened something");
                    press(&mut app, KeyCode::Esc);
                    assert!(app.command.is_none() && app.sheet.is_none(), "{what}: Escape did not close it");
                }
                if on_top(&app).is_empty() {
                    assert!(keys[0].code == KeyCode::Esc || (page == "Settings" && keys[0].code == KeyCode::Char('q')), "{what} closed the page");
                    open(&mut app, page);
                }
                assert_eq!(on_top(&app), page, "{what}");
                // A search or a question the key opened on the page is left before the next key.
                if app.settings.as_ref().is_some_and(|p| p.mode() != chilpa_chiltuipa_settings::Mode::List) || (!asking && app.plugins.as_ref().is_some_and(|p| p.asking())) {
                    press(&mut app, KeyCode::Esc);
                }
            }
        }
    }
}

#[test]
fn in_the_immersive_view_over_a_page_no_key_reaches_what_lies_under_both() {
    let _turn = turn();
    install();
    let lies_under = |app: &mut App| {
        let track = (1..=6).map(|id| app.stars(id).count()).collect::<Vec<_>>();
        let hearts = (1..=6).map(|id| app.api.marks().expect("marks").favorite("track", &id.to_string())).collect::<Vec<_>>();
        let tabs: Vec<_> = app.tabs.routes().iter().map(|r| (r.screen, r.id, r.key.clone())).collect();
        format!("{:?}", (tabs, app.tabs.active(), app.page().cursor, app.queue.is_some(), app.menu.is_some(), app.lyrics, track, hearts, app.now.path.clone(), app.api.queue_rows().len()))
    };
    for page in ["Settings", "Outputs", "Plugins"] {
        let mut app = window();
        open(&mut app, page);
        let before = lies_under(&mut app);
        for keys in every_key() {
            if is_contract_test_key(&mut app, &keys) {
                continue;
            }
            if !app.immersive {
                app.run("ui.focusMode", &serde_json::Value::Null);
            }
            let what = format!("{keys:?} in the immersive view over {page}");
            keys.iter().for_each(|key| app.key(*key));
            assert!(!app.rating_waits(), "{what}: a rating is awaited");
            assert_eq!(lies_under(&mut app), before, "{what} changed what lies under both");
            if app.quit {
                assert!(keys[0].modifiers == KeyModifiers::CONTROL && matches!(keys[0].code, KeyCode::Char('c' | 'q')), "{what} quits");
                app.quit = false;
            }
            if app.command.is_some() || app.sheet.is_some() {
                press(&mut app, KeyCode::Esc);
                assert!(app.command.is_none() && app.sheet.is_none(), "{what}: Escape did not close it");
            }
            assert_eq!(on_top(&app), page, "{what}: the page is still there");
        }
    }
}

#[test]
fn a_change_of_what_lies_under_a_page_closes_the_page() {
    let _turn = turn();
    install();
    for page in ["Settings", "Outputs", "Plugins"] {
        for action in ["nav.back", "nav.forward", "nav.newTab", "nav.closeTab", "nav.nextTab", "nav.previousTab", "nav.go"] {
            let mut app = window();
            open(&mut app, page);
            app.run(action, &serde_json::Value::Null);
            assert_eq!(on_top(&app), "", "{action} on {page}");
            assert!(!app.outputs_watched, "{action} on {page}");
        }
        let mut app = window();
        open(&mut app, page);
        app.run("ui.queue", &serde_json::Value::Null);
        assert!(app.queue.is_some() && !app.page_over(), "ui.queue covers {page}");
        app.run("ui.escape", &serde_json::Value::Null);
        assert!(app.queue.is_none() && on_top(&app) == page, "Esc returns to {page} from queue");
        let mut app = window();
        open(&mut app, page);
        app.run("ui.focusMode", &serde_json::Value::Null);
        assert!(app.immersive && !app.page_over(), "ui.focusMode covers {page}");
        app.run("ui.escape", &serde_json::Value::Null);
        assert!(!app.immersive && on_top(&app) == page, "Esc returns to {page}");
        let mut app = window();
        open(&mut app, page);
        typed(&mut app, ":go library");
        press(&mut app, KeyCode::Enter);
        assert_eq!((on_top(&app), app.tabs.current().screen), ("", chilpa_api::navigation::Screen::Albums), ":go library on {page}");
    }
}

#[test]
fn a_half_typed_rating_is_over_when_a_page_opens() {
    let _turn = turn();
    let mut app = window();
    press(&mut app, KeyCode::Char('*'));
    assert!(app.rating_waits());
    app.open_settings();
    assert!(!app.rating_waits() && app.notice.is_empty(), "{}", app.notice);
}

#[test]
fn the_keys_sheet_and_the_completion_name_what_the_pages_have() {
    let _turn = turn();
    let mut app = window();
    app.run("ui.showShortcuts", &serde_json::Value::Null);
    let keys: Vec<String> = app.sheet.as_ref().unwrap().lines.iter().map(|(key, _)| key.clone()).collect();
    for key in ["Alt+Up", "Alt+Down", "d, Delete", "t", "u", "P", "c", "D", "O", "A", "W", "Enter, e", "u, Delete", "y", "n, Esc"] {
        assert!(keys.iter().any(|k| k == key), "{key} is not on the sheet: {keys:?}");
    }
    let said = |key: &str| app.sheet.as_ref().unwrap().lines.iter().find(|(k, _)| k == key).map(|(_, text)| text.clone());
    assert_eq!(said("P").as_deref(), Some("Add to playlist"));
    assert_eq!(said("c").as_deref(), Some("Make a playlist"));
    assert_eq!(said("D").as_deref(), Some("Delete the playlist, after a question"));
    // The rows of one group, as the sheet shows them: a key can stand in several groups.
    let group = |name: &str| -> Vec<(String, String)> {
        app.sheet.as_ref().unwrap().lines.iter().skip_while(|(key, text)| !(key.is_empty() && text == name)).skip(1).take_while(|(key, _)| !key.is_empty()).cloned().collect()
    };
    let playlists = group("Playlists");
    for (key, text) in [("Alt+Up", "Move up"), ("Alt+Down", "Move down"), ("d, Delete", "Remove from playlist"), ("e", "Rename the playlist"), ("u", "Undo the last change of the playlist")] {
        assert!(playlists.iter().any(|(k, t)| k == key && t.starts_with(text)), "{key} is not under Playlists: {playlists:?}");
    }
    let folders = group("Library folders");
    for (key, text) in [("r", "Read this folder again"), ("R", "Read every folder again"), ("s", "Change how often the folder is read again")] {
        assert!(folders.iter().any(|(k, t)| k == key && t == text), "{key} is not under Library folders: {folders:?}");
    }
    press(&mut app, KeyCode::Esc);
    for word in ["outputs", "plugins", "lyrics reject", "lyrics source"] {
        typed(&mut app, ":");
        typed(&mut app, &word[..word.len() - 2]);
        assert!(app.command.as_ref().unwrap().choices.iter().any(|c| c == word), "{word}");
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn the_choice_of_a_playlist_is_seen_over_every_view_and_the_mouse_leaves_it_alone() {
    let _turn = turn();
    for from in ["Settings", "Outputs", "Plugins", "the cover"] {
        let mut app = window();
        if from == "the cover" {
            app.immersive = true;
            press(&mut app, KeyCode::Char('P'));
        } else {
            open(&mut app, from);
            typed(&mut app, ":playlist add");
            press(&mut app, KeyCode::Enter);
        }
        assert!(app.picker.is_some(), "no choice opened from {from}: {}", app.notice);
        assert_eq!(on_top(&app), "", "{from}: the page still lies there");
        let screen = settle(&mut app, 100, 30);
        assert!(screen.contains("Add 1 track to a playlist"), "{from}:\n{screen}");
        let cursor = app.page().cursor;
        assert!(!click(&mut app, 10, 5) && !click(&mut app, 14, 0), "{from}: a click did something");
        mouse(&mut app, MouseEventKind::ScrollDown, 10, 8);
        assert!(!app.wheel());
        assert_eq!((app.page().cursor, app.picker.is_some()), (cursor, true), "{from}");
        press(&mut app, KeyCode::Esc);
        assert!(app.picker.is_none(), "{from}");
    }
}
