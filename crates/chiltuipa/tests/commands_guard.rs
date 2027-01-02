//! Guards every named page (`:NAME` and `:go NAME`), every Chilpa command from
//! `:help`, and the command-line facts stated in `docs/guide.md`.

mod common;

use chiltuipa::app::command::PAGES;
use chiltuipa::app::pagemouse::{FullPage, ALL_PAGES};
use chiltuipa::app::App;
use chilpa_api::navigation::Screen;
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Value;

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn cmd(app: &mut App, text: &str) {
    key(app, KeyCode::Char(':'));
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
    key(app, KeyCode::Enter);
}

fn page_is_open(app: &App, name: &str) -> bool {
    match name {
        "settings" => app.active_full_page() == Some(FullPage::Settings),
        "outputs" => app.active_full_page() == Some(FullPage::Outputs),
        "plugins" => app.active_full_page() == Some(FullPage::Plugins),
        "servers" => app.active_full_page() == Some(FullPage::Servers),
        "folders" => app.active_full_page() == Some(FullPage::Folders),
        "blacklist" => app.active_full_page() == Some(FullPage::Blacklist),
        "radio" => app.active_full_page() == Some(FullPage::Radio),
        "dj" => app.active_full_page() == Some(FullPage::Dj),
        "lyrics" => app.sheet.is_some(),
        "playlists" => app.tabs.current().screen == Screen::PlaylistManager,
        "home" => app.tabs.current().screen == Screen::Home,
        "language" => app.menu.is_some(),
        "info" => app.sheet.is_some() || !app.notice.is_empty(),
        other => panic!("add check for named page {other}"),
    }
}

fn full_page_name(page: FullPage) -> &'static str {
    match page {
        FullPage::Settings => "settings",
        FullPage::Outputs => "outputs",
        FullPage::Plugins => "plugins",
        FullPage::Servers => "servers",
        FullPage::Folders => "folders",
        FullPage::Blacklist => "blacklist",
        FullPage::Radio => "radio",
        FullPage::Dj => "dj",
    }
}

#[test]
fn every_full_page_is_in_the_table_and_opens_by_plain_name_and_go() {
    let _turn = turn();
    for fp in ALL_PAGES {
        let name = full_page_name(fp);
        assert!(PAGES.iter().any(|p| p.name == name), "FullPage::{fp:?} is missing from PAGES");
    }

    for page in PAGES {
        let mut a = app(false, false);
        cmd(&mut a, page.name);
        assert!(a.command.is_none(), ":{} left the command line open: {:?}", page.name, a.command.as_ref().map(|l| &l.error));
        assert!(page_is_open(&a, page.name), ":{} did not open its page (notice={:?})", page.name, a.notice);

        let mut b = app(false, false);
        cmd(&mut b, &format!("go {}", page.name));
        assert!(b.command.is_none(), ":go {} left the command line open: {:?}", page.name, b.command.as_ref().map(|l| &l.error));
        assert!(page_is_open(&b, page.name), ":go {} did not open its page (notice={:?})", page.name, b.notice);
    }

    let mut a = app(false, false);
    key(&mut a, KeyCode::Char(':'));
    let choices = a.command.as_ref().expect("line open").choices.clone();
    for page in PAGES {
        assert!(choices.iter().any(|c| c == page.name), "completion lacks :{}", page.name);
        let go_form = format!("go {}", page.name);
        assert!(choices.iter().any(|c| c == &go_form), "completion lacks :{go_form}");
    }
}

#[test]
fn chilpa_go_targets_keep_going_through_chilpa() {
    let _turn = turn();
    for target in ["album", "artist"] {
        let mut a = app(false, false);
        cmd(&mut a, &format!("go {target}"));
        let err = a.command.as_ref().map(|l| l.error.as_str()).unwrap_or_default();
        assert_eq!(err, "The current track has no such destination.", ":go {target} went through Chilpa");
    }
    let mut a = app(false, false);
    cmd(&mut a, "go library");
    assert!(a.command.is_none(), ":go library failed: {:?}", a.command.as_ref().map(|l| &l.error));
    assert_eq!(a.tabs.current().screen, Screen::Albums, ":go library");
    let mut a = app(false, false);
    cmd(&mut a, "go settings");
    assert_eq!(a.active_full_page(), Some(FullPage::Settings));
    let mut b = app(false, false);
    cmd(&mut b, "settings");
    assert_eq!(b.active_full_page(), Some(FullPage::Settings));
}

#[test]
fn every_chilpa_command_from_help_is_covered_and_has_an_effect() {
    let _turn = turn();
    let mut a = app(false, false);
    let help: Value = serde_json::from_str(&a.api.command_line_json(":help")).expect("help json");
    let lines = help["lines"].as_array().expect("help lines");
    let mut names: Vec<String> = Vec::new();
    for line in lines {
        let usage = line["usage"].as_str().unwrap_or_default().trim();
        let word = usage.split_whitespace().next().unwrap_or_default().trim_start_matches(':');
        if !word.is_empty() && !names.iter().any(|w| w == word) {
            names.push(word.to_string());
        }
    }
    names.sort();

    let covered = [
        "filter", "go", "help", "like", "loop", "mute", "next", "pause",
        "play", "prev", "q", "qa", "queue", "search", "seek", "set", "sleep", "vol",
    ];
    let missing: Vec<&String> = names.iter().filter(|n| !covered.contains(&n.as_str())).collect();
    assert!(missing.is_empty(), "new Chilpa command(s) in :help need coverage: {missing:?} (all: {names:?})");

    // :help opens the Command help sheet.
    cmd(&mut a, "help");
    assert_eq!(a.sheet.as_ref().map(|s| s.title.as_str()), Some("Command help"));
    let has_settings_help = a.sheet.as_ref().unwrap().lines.iter().any(|(u, _)| u == ":settings");
    assert!(has_settings_help, ":help lists :settings");
    key(&mut a, KeyCode::Esc);

    // :filter sets and clears the filter text.
    cmd(&mut a, "filter rock");
    assert_eq!(a.filter_text, "rock");
    assert_eq!(a.tabs.current().screen, Screen::Albums);
    cmd(&mut a, "filter");
    assert!(a.filter_text.is_empty());

    // :loop controls the A-B loop (`a | b | off`).
    a.notice.clear();
    cmd(&mut a, "loop off");
    assert!(a.command.is_none(), ":loop off failed: {:?}", a.command.as_ref().map(|l| &l.error));
    assert_eq!(a.notice, "Loop off");
    cmd(&mut a, "loop b");
    assert!(a.command.is_some(), ":loop b without A is rejected by Chilpa");
    key(&mut a, KeyCode::Esc);

    // :vol sets relative and absolute volume.
    cmd(&mut a, "vol 40");
    assert_eq!(a.volume.percent, 40, ":vol 40");
    cmd(&mut a, "vol +5");
    assert_eq!(a.volume.percent, 45, ":vol +5");
    cmd(&mut a, "vol -10");
    assert_eq!(a.volume.percent, 35, ":vol -10");

    // :mute toggles mute.
    let was_muted = a.volume.muted;
    cmd(&mut a, "mute");
    assert_ne!(a.volume.muted, was_muted, ":mute toggles");

    // :queue opens and closes the queue overlay.
    cmd(&mut a, "queue");
    assert!(a.queue.is_some(), ":queue opens");
    cmd(&mut a, "queue clear");
    assert!(a.queue.is_some(), ":queue clear runs");
    key(&mut a, KeyCode::Esc);

    // :search opens the search screen.
    cmd(&mut a, "search jazz");
    assert_eq!(a.tabs.current().screen, Screen::Search);

    // :play without a word goes to Chilpa's playback.play (not :play words).
    a.notice.clear();
    cmd(&mut a, "play");
    assert!(a.command.is_none(), ":play runs cleanly without error");

    // :pause, :next, :prev, :like, :seek all run without leaving the line in error.
    for c in ["pause", "next", "prev", "like", "seek 10"] {
        cmd(&mut a, c);
        assert!(a.command.is_none(), ":{c} failed: {:?}", a.command.as_ref().map(|l| &l.error));
    }

    // :sleep sets and cancels the sleep timer.
    cmd(&mut a, "sleep 10");
    assert!(a.command.is_none(), ":sleep 10 failed: {:?}", a.command.as_ref().map(|l| &l.error));
    assert!(!a.notice.is_empty(), ":sleep 10 reports timer");
    cmd(&mut a, "sleep off");
    assert!(a.command.is_none(), ":sleep off failed: {:?}", a.command.as_ref().map(|l| &l.error));

    // :set changes a real setting (and Tab after :set lists keys).
    cmd(&mut a, "set playback.gapless false");
    assert!(a.command.is_none(), ":set playback.gapless false failed: {:?}", a.command.as_ref().map(|l| &l.error));

    // :q closes the window without quitting the player; :qa quits both.
    cmd(&mut a, "q");
    assert!(a.quit && !a.quit_player, ":q");
    let mut b = app(false, false);
    cmd(&mut b, "qa");
    assert!(b.quit && b.quit_player, ":qa");
}

#[test]
fn tab_after_set_lists_keys_and_keep_queue_is_accepted() {
    let _turn = turn();
    let mut a = app(false, false);
    key(&mut a, KeyCode::Char(':'));
    for c in "set ".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    let choices = a.command.as_ref().expect("line open").choices.clone();
    assert!(!choices.is_empty(), "Tab after :set offers keys");
    assert!(choices.iter().any(|c| c.starts_with("set appearance.")), "choices: {choices:?}");
    key(&mut a, KeyCode::Tab);
    let after = a.command.as_ref().expect("line open").text.clone();
    assert!(after.starts_with("set "), "Tab completed: {after:?}");
    key(&mut a, KeyCode::Esc);

    // Narrowing with `set playback.` lists playback keys including gapless and keepQueue.
    key(&mut a, KeyCode::Char(':'));
    for c in "set playback.".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    let pb_choices = a.command.as_ref().expect("line open").choices.clone();
    assert!(pb_choices.iter().any(|c| c.contains("playback.gapless")), "pb_choices: {pb_choices:?}");
    assert!(pb_choices.iter().any(|c| c.contains("playback.keepQueue")), "pb_choices: {pb_choices:?}");
    key(&mut a, KeyCode::Esc);

    // :set playback.keepQueue works and does not report "cannot be changed".
    cmd(&mut a, "set playback.keepQueue false");
    assert!(a.command.is_none());
    assert!(!a.notice.contains("cannot be changed"), "notice={:?}", a.notice);
    assert_eq!(a.api.preference("playback.keepQueue").as_deref(), Some("false"), "keepQueue should be false");
    cmd(&mut a, "set playback.keepQueue true");
    assert!(a.command.is_none());
    assert_eq!(a.api.preference("playback.keepQueue").as_deref(), Some("true"), "keepQueue should be true");
}
