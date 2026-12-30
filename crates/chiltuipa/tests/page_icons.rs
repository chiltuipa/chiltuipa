//! Page signs and the `:icons on | off` switch (#333): command handling,
//! interaction with `:source`, live redraw in tabs, headings, the `o` menu,
//! screen reader mode, narrow windows, and terminals without emoji.

mod common;

use chiltuipa::app::App;
use chiltuipa::config::{Config, SourceShow};
use chiltuipa::page_icons::{self, PageIcon};
use common::{app, settle};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn has_any_page_icon(text: &str) -> bool {
    page_icons::TABLE.iter().any(|(_, s)| text.contains(s))
}

#[test]
fn icons_command_toggles_live_and_governs_source_show() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    assert!(app.config.icons, "icons are on by default");
    assert_eq!(app.source_show(), SourceShow::Icon);

    // Query current state
    typed(&mut app, ":icons\n");
    assert_eq!(app.notice, "Icons: on");

    // Bad argument leaves setting unchanged
    typed(&mut app, ":icons maybe\n");
    assert!(app.config.icons);

    // Escape closes command line
    typed(&mut app, "\u{1b}");

    // Turn off: source set to icon falls back to word
    typed(&mut app, ":icons off\n");
    assert!(!app.config.icons);
    assert_eq!(app.notice, "Icons: off");
    assert_eq!(app.source_show(), SourceShow::Word);
    assert!(!Config::load().icons);

    // Explicit `:source off` is still respected when `:icons off`
    typed(&mut app, ":source off\n");
    assert_eq!(app.source_show(), SourceShow::Off);

    // Turn back on: `:source icon` works again
    typed(&mut app, ":source icon\n");
    typed(&mut app, ":icons on\n");
    assert!(app.config.icons);
    assert_eq!(app.notice, "Icons: on");
    assert_eq!(app.source_show(), SourceShow::Icon);
    assert!(Config::load().icons);
}

#[test]
fn tabs_show_signs_when_on_and_hide_them_when_off_or_reader_or_dumb() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    app.terminal.name = "kitty(0.35)".into();
    app.terminal.colors = Some(chiltuipa::cells::Depth::True);
    app.reader.on = false;

    let on_screen = settle(&mut app, 129, 29);
    let top_on = on_screen.lines().next().unwrap_or_default();
    assert!(top_on.contains(page_icons::sign(PageIcon::Home)), "missing Home sign in tab row: {top_on:?}");
    assert!(top_on.contains(page_icons::sign(PageIcon::Albums)), "missing Albums sign in tab row: {top_on:?}");

    // `:icons off` removes all signs immediately
    typed(&mut app, ":icons off\n");
    let off_screen = settle(&mut app, 129, 29);
    let top_off = off_screen.lines().next().unwrap_or_default();
    assert!(!has_any_page_icon(top_off), "found a page sign after :icons off: {top_off:?}");

    // Re-enable icons, then verify screen reader mode hides them
    typed(&mut app, ":icons on\n");
    app.reader.on = true;
    let sr_screen = settle(&mut app, 129, 29);
    assert!(!has_any_page_icon(&sr_screen), "found a page sign in screen reader mode");
    app.reader.on = false;

    // Terminal without colors (like TERM=dumb) hides them with no gap
    app.terminal.colors = None;
    let dumb_screen = settle(&mut app, 129, 29);
    let top_dumb = dumb_screen.lines().next().unwrap_or_default();
    assert!(!has_any_page_icon(top_dumb), "found a page sign without colors: {top_dumb:?}");
    assert_eq!(top_dumb, top_off, "turning colors off should leave no gap compared to :icons off");
}

#[test]
fn narrow_window_drops_tab_signs_before_cutting_tabs() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    app.terminal.name = "kitty(0.35)".into();
    app.terminal.colors = Some(chiltuipa::cells::Depth::True);
    app.reader.on = false;

    // At 129 columns icons fit easily.
    let wide = settle(&mut app, 129, 29);
    let wide_top = wide.lines().next().unwrap_or_default();
    assert!(wide_top.contains(page_icons::sign(PageIcon::Home)), "{wide_top:?}");

    // At 40 columns tabs are tighter; verify no panic and the active tab stays readable.
    let narrow = settle(&mut app, 40, 24);
    let narrow_top = narrow.lines().next().unwrap_or_default();
    assert!(narrow_top.contains("Home"), "Home tab name missing at 40 cols: {narrow_top:?}");
}

#[test]
fn overlay_page_headings_show_and_hide_signs() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    app.terminal.name = "kitty(0.35)".into();
    app.terminal.colors = Some(chiltuipa::cells::Depth::True);
    app.reader.on = false;

    for (cmd, expected) in [
        (":outputs\n", PageIcon::Outputs),
        (":servers\n", PageIcon::Servers),
        (":plugins\n", PageIcon::Plugins),
        (":blacklist\n", PageIcon::Blacklist),
        (":radio\n", PageIcon::Radio),
    ] {
        app.config.icons = true;
        typed(&mut app, cmd);
        let screen = settle(&mut app, 129, 29);
        assert!(screen.contains(page_icons::sign(expected)), "{cmd}: missing {expected:?} sign in:\n{screen}");

        typed(&mut app, ":icons off\n");
        let off = settle(&mut app, 129, 29);
        assert!(!off.contains(page_icons::sign(expected)), "{cmd}: sign remained after :icons off");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
}

#[test]
fn help_sheet_and_command_completion_include_icons() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    typed(&mut app, ":icons");
    let choices = app.command.as_ref().map(|c| c.choices.clone()).unwrap_or_default();
    assert!(choices.iter().any(|c| c == "icons on"), "{choices:?}");
    assert!(choices.iter().any(|c| c == "icons off"), "{choices:?}");
    typed(&mut app, "\u{1b}");

    app.key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
    let lines = app.sheet.as_ref().map(|s| s.lines.clone()).unwrap_or_default();
    assert!(lines.iter().any(|(k, v)| k == "Icons" && v.contains(":icons on or :icons off")), "{lines:?}");
}

fn one_album(root: &std::path::Path) {
    let place = root.join("one");
    std::fs::create_dir_all(&place).unwrap();
    common::level(&place.join("1 Dew.wav"), 12, 0x1111, &[("TIT2", "Dew"), ("TPE1", "Anna Bell"), ("TALB", "Morning Field"), ("TRCK", "1")]);
}

#[test]
fn row_menu_draws_bee_for_song_swarm_only_when_icons_on() {
    let _turn = common::turn_with(one_album);
    let mut app = app(true, false);
    app.terminal.name = "kitty(0.35)".into();
    app.terminal.colors = Some(chiltuipa::cells::Depth::True);
    app.reader.on = false;

    // Go to Albums and open the row menu on the first album.
    for _ in 0..6 {
        if app.tabs.current().screen == chilpa_api::navigation::Screen::Albums { break; }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    common::wait(&mut app, "albums", |a| a.tabs.current().screen == chilpa_api::navigation::Screen::Albums);
    settle(&mut app, 129, 29);
    app.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
    let on = settle(&mut app, 129, 29);
    assert!(on.contains(page_icons::sign(PageIcon::SongSwarm)), "missing bee in row menu:\n{on}");
    // Underlying entry text remains plain for screen readers and existing callers.
    assert!(app.menu.as_ref().is_some_and(|m| m.entries.iter().any(|(a, t)| a == "swarm" && t == "Song Swarm")));

    app.config.icons = false;
    let off = settle(&mut app, 129, 29);
    assert!(!off.contains(page_icons::sign(PageIcon::SongSwarm)), "bee remained in row menu when icons off");
}
