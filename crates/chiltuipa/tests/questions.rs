//! Every yes/no question of the program follows one rule: only a fresh key pressed after the question was
//! drawn says yes. And: nothing takes the keys that end the program; no text from outside reaches the
//! terminal as anything but text.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
}

fn held(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Repeat));
}

fn install() {
    let folder = chilpa_api::Chilpa::plugins_dir().join("app.example.first");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), r#"{"id":"app.example.first","name":"First","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{"type":"register_source"}]}"#).unwrap();
    std::fs::write(folder.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
}

/// Opens one of the questions without drawing it, as keys that come in one batch do.
fn ask(app: &mut App, question: &str) {
    match question {
        "delete a playlist" => typed(app, "D"),
        "a setting" => {
            app.open_settings();
            typed(app, "/ratings\n");
            // The page was seen, the question was not.
            settle(app, 100, 30);
            typed(app, "\n");
        }
        _ => {
            app.open_plugins();
            wait(app, "the plugin", |a| a.plugins.as_ref().is_some_and(|p| p.count() == 1));
            settle(app, 100, 30);
            typed(app, if question == "remove a plugin" { "u" } else { "\n" });
        }
    }
    assert!(app.asks(), "{question}: nothing was asked; {}", app.notice);
}

/// What a yes would have changed, for all of them.
fn state(app: &mut App) -> (usize, Option<String>, bool) {
    (app.api.cached_playlists().len(), app.api.preference("library.ratings"), chilpa_api::Chilpa::plugins_dir().join("app.example.first/manifest.json").exists())
}

#[test]
fn a_yes_counts_only_as_a_fresh_key_after_the_question_was_drawn() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    typed(&mut app, ":playlist new Evening\n:playlists\n");
    settle(&mut app, 100, 30);
    let before = state(&mut app);
    assert_eq!((before.0, before.2), (1, true));
    for question in ["delete a playlist", "a setting", "remove a plugin", "turn a plugin on"] {
        ask(&mut app, question);
        // Typed ahead, more than once, and held: before a frame nothing says yes.
        typed(&mut app, "yy\ny");
        held(&mut app, KeyCode::Char('y'));
        assert!(app.asks(), "{question}: a key nobody could mean closed it");
        // Drawn, but the key is only the rest of a held one; and that one used the frame up.
        settle(&mut app, 100, 30);
        held(&mut app, KeyCode::Char('y'));
        typed(&mut app, "y");
        assert!(app.asks(), "{question}: a held key answered");
        assert_eq!(state(&mut app), before, "{question}");
        // No is always heard, and nothing changed.
        press(&mut app, KeyCode::Esc);
        assert!(!app.asks(), "{question}: Escape did not close it");
        for _ in 0..3 { app.tick(); }
        assert_eq!(state(&mut app), before, "{question}");
        while app.page_over() { press(&mut app, KeyCode::Esc); }
    }
    // The same question again in one batch is a new question.
    typed(&mut app, "D");
    settle(&mut app, 100, 30);
    typed(&mut app, "nDy");
    assert_eq!((app.asks(), state(&mut app)), (true, before.clone()));
    // And seen, a fresh yes is a yes.
    settle(&mut app, 100, 30);
    typed(&mut app, "y");
    assert_eq!((app.asks(), state(&mut app).0, app.notice.as_str()), (false, 0, "Deleted the playlist Evening"));
}

#[test]
fn a_held_enter_chooses_no_playlist() {
    let _turn = turn();
    let mut app = app(true, false);
    typed(&mut app, ":playlist new Evening\nP");
    held(&mut app, KeyCode::Enter);
    assert!(app.picker.is_some());
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.notice, "Added 3 tracks to Evening");
}

#[test]
fn the_keys_that_quit_work_while_a_playlist_is_chosen_or_its_delete_is_asked() {
    let _turn = turn();
    for open in ["P", "D"] {
        for chord in ['c', 'q'] {
            let mut app = app(true, false);
            typed(&mut app, ":playlist new Evening\n");
            if open == "D" { typed(&mut app, ":playlists\n"); }
            typed(&mut app, open);
            assert!(app.playlist_asks(), "{open}: {}", app.notice);
            let key = KeyEvent::new(KeyCode::Char(chord), KeyModifiers::CONTROL);
            app.key(key);
            if chord == 'c' {
                assert!(!app.quit && app.notice.starts_with("Press Ctrl+C again to quit"), "{open}: {}", app.notice);
                app.key(key);
            }
            assert!(app.quit, "{open}: Ctrl+{chord} did not quit");
        }
    }
}

#[test]
fn no_character_of_a_text_from_outside_steers_the_terminal() {
    let _turn = turn();
    let evil = "Dew\u{1b}[2J\u{7}\u{9b}31m\u{202e}weD\u{1b}]0;x\u{7}\u{200b}\r\n";
    for reads in [false, true] {
        let mut app = app(true, false);
        app.reader.on = reads;
        let id = app.api.create_playlist("Evening\u{202e}gninevE").expect("a playlist");
        app.notice = evil.to_string();
        app.now.playing = true;
        app.now.title = evil.to_string();
        app.now.artist = evil.to_string();
        app.now.error = evil.to_string();
        typed(&mut app, ":playlists\n");
        for step in 0..4 {
            app.notice = evil.to_string();
            let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
            screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
            for cell in screen.backend().buffer().content() {
                assert!(!cell.symbol().chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{200e}' | '\u{200f}')), "reads {reads}, step {step}: {:?}", cell.symbol());
            }
            match step { 0 => typed(&mut app, "D"), 1 => typed(&mut app, "n"), 2 => app.run("ui.focusMode", &serde_json::Value::Null), _ => {} }
        }
        assert_eq!(app.tabs.current().screen, Screen::PlaylistManager);
        app.api.delete_playlist(id);
    }
}

#[test]
fn the_choice_and_the_question_lie_over_every_page_and_take_the_keys() {
    let _turn = turn();
    for under in ["settings", "outputs", "plugins", "queue", "help", "the cover"] {
        let mut app = app(true, false);
        typed(&mut app, ":playlist new Evening\n:playlists\n");
        settle(&mut app, 100, 30);
        for (command, on_screen) in [("playlist delete", "Delete the playlist Evening? y deletes, n keeps it"), ("playlist add", "Add 1 track to a playlist")] {
            if command == "playlist add" {
                typed(&mut app, ":go library\n");
                wait(&mut app, "the records", |a| !a.busy());
                typed(&mut app, "\n");
                wait(&mut app, "the songs of the first", |a| a.tabs.current().screen == Screen::Album && !a.busy());
            }
            match under {
                "settings" => app.open_settings(),
                "outputs" => app.open_outputs(),
                "plugins" => app.open_plugins(),
                "the cover" => app.immersive = true,
                other => typed(&mut app, &format!(":{other}\n")),
            }
            settle(&mut app, 100, 30);
            typed(&mut app, &format!(":{command}\n"));
            if !app.playlist_asks() {
                // The queue covers the page, so there is nothing under the cursor to delete or add: said, not guessed.
                assert_eq!(under, "queue", "{command}: {}", app.notice);
                assert_ne!(app.command.as_ref().map_or("", |line| line.error.as_str()), "", "{command}");
                press(&mut app, KeyCode::Esc);
                press(&mut app, KeyCode::Esc);
                continue;
            }
            let screen = settle(&mut app, 100, 30);
            assert!(screen.contains(on_screen), "{command} over {under}:\n{screen}");
            press(&mut app, KeyCode::Esc);
            assert!(!app.playlist_asks(), "{command} over {under}");
            for _ in 0..2 { press(&mut app, KeyCode::Esc); }
            app.immersive = false;
        }
        let left: Vec<i64> = app.api.cached_playlists().iter().map(|p| p.id).collect();
        assert_eq!(left.len(), 1, "{under}");
        app.api.delete_playlist(left[0]);
    }
}
