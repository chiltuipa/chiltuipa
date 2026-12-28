//! The plugins page lists what the plugin centre lists, shows what a plugin
//! asks before it is turned on, strips control characters from plugin text,
//! and removes a plugin only after a second yes. Nothing here plays a sound.

mod common;

use common::{app, settle, turn, wait};
use chiltuipa::app::App;
use chiltuipa::reader::{Reader, Wanted};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// Two plugins on disk, WebAssembly so that every system can ask for them (a program as a plugin is refused by some),
/// with a module that holds nothing, so that they do not start; the first one's name carries an escape sequence.
fn install() {
    let root = chilpa_api::Chilpa::plugins_dir();
    for (id, name, extra) in [
        ("app.example.first", "First\u{1b}[31m", r#",{"type":"network","domains":["example.org"]}"#),
        ("app.example.second", "Second\u{202e}", ""),
    ] {
        std::fs::create_dir_all(root.join(id)).unwrap();
        let manifest = format!(
            r#"{{"id":"{id}","name":"{name}","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}{extra}]}}"#
        );
        std::fs::write(root.join(id).join("manifest.json"), manifest.replace('\u{1b}', "\\u001b").replace('\u{202e}', "\\u202e")).unwrap();
        std::fs::write(root.join(id).join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    }
}

fn open(app: &mut App) {
    app.run("commands.open", &serde_json::Value::Null);
    ":plugins".chars().skip(1).for_each(|c| press(app, KeyCode::Char(c)));
    press(app, KeyCode::Enter);
    assert!(app.plugins.is_some(), "the plugins page did not open");
    wait(app, "both plugins listed", |a| a.plugins.as_ref().is_some_and(|p| p.count() == 2));
}

#[test]
fn the_page_lists_the_plugins_and_strips_control_characters() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Plugins") && screen.contains("2 installed"), "{screen}");
    assert!(screen.contains("First") && screen.contains("Second"), "{screen}");
    assert!(!screen.contains('\u{1b}') && !screen.contains('\u{202e}'), "a control or bidi character reached the screen");
    assert!(screen.contains("[off]"), "{screen}");
}

#[test]
fn turning_on_shows_what_the_plugin_asks_and_no_leaves_it_off() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "the review", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Allow this and turn it on?"), "{screen}");
    assert!(screen.contains("example.org"), "{screen}");
    assert!(screen.contains("Turn on \"First[31m\" (app.example.first)?"), "{screen}");
    press(&mut app, KeyCode::Char('n'));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("The plugin stays off.") && screen.contains("[off]"), "{screen}");
    assert!(!app.plugins.as_ref().unwrap().asking());
    assert!(!app.hints().contains(":q"));
}

#[test]
fn a_yes_is_only_meant_once_the_question_was_on_screen_and_a_failing_plugin_is_not_reported_as_on() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "the review", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
    // Queued before the question was drawn: nothing happens.
    press(&mut app, KeyCode::Char('y'));
    assert!(app.plugins.as_ref().unwrap().allowing());
    settle(&mut app, 100, 30);
    // Longer than a held key pauses before its first repeat.
    std::thread::sleep(std::time::Duration::from_millis(1250));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "an answer", |a| a.plugins.as_ref().is_some_and(|p| !p.notice.starts_with("Waiting")));
    let screen = settle(&mut app, 100, 30);
    assert!(!screen.contains("First is on.") && screen.contains("[off]"), "{screen}");
}

#[test]
fn removing_needs_a_second_yes_and_a_key_the_page_does_not_use_leaves_it_open() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('x'));
    assert!(app.plugins.is_some());
    press(&mut app, KeyCode::Char('u'));
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.plugins.as_ref().unwrap().count(), 2);
    press(&mut app, KeyCode::Char('u'));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Remove \"First[31m\" (app.example.first)?"), "{screen}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "one plugin removed", |a| a.plugins.as_ref().is_some_and(|p| p.count() == 1));
    press(&mut app, KeyCode::Esc);
    assert!(app.plugins.is_none());
}

#[test]
fn the_quit_chord_is_not_swallowed_and_the_hint_names_the_keys() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.page_passes(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    let hints = app.hints();
    assert!(hints.contains("turn on or off") && hints.contains("quit "), "{hints}");
}

#[test]
fn the_page_leaves_immersive_mode_and_an_unmapped_key_goes_its_usual_way() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    app.immersive = true;
    open(&mut app);
    assert!(!app.immersive);
    assert!(settle(&mut app, 100, 30).contains("2 installed"));
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "the review", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
    // ':' is not a key of the page: it opens the command line, which then gets 'y' and 'u' and Esc.
    press(&mut app, KeyCode::Char(':'));
    assert!(app.command.is_some());
    for code in [KeyCode::Char('y'), KeyCode::Char('u')] {
        press(&mut app, code);
    }
    assert!(app.plugins.as_ref().unwrap().allowing());
    assert_eq!(app.command.as_ref().unwrap().text, "yu");
    press(&mut app, KeyCode::Esc);
    assert!(app.command.is_none() && app.plugins.as_ref().unwrap().allowing());
}

#[test]
fn ctrl_c_on_the_page_says_how_to_quit_in_the_player_bar() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    let screen = settle(&mut app, 120, 30);
    assert!(screen.contains("Press Ctrl+C again to quit"), "{screen}");
    assert!(app.plugins.is_some() && !app.quit);
}

#[test]
fn the_hint_of_the_remove_question_does_not_offer_scrolling() {
    let _turn = turn();
    install();
    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('u'));
    let hints = app.hints();
    assert!(hints.starts_with("y yes · n or Esc no") && !hints.contains("scroll"), "{hints}");
}

#[test]
fn the_page_says_when_plugins_are_updated_automatically() {
    let _turn = turn();
    install();
    let file = chilpa_api::Chilpa::plugins_dir().join(".repositories/updates.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for on in [false, true] {
        std::fs::write(&file, format!(r#"{{"automatic":{on}}}"#)).unwrap();
        let mut app = app(true, false);
        open(&mut app);
        if on {
            wait(&mut app, "the setting read", |a| a.plugins.as_ref().unwrap().automatic);
        }
        let screen = settle(&mut app, 80, 24);
        assert_eq!(screen.contains("installed, 0 on · Automatic updates are on, here too"), on, "{screen}");
    }
    std::fs::remove_file(&file).unwrap();
}

fn install_rich() {
    let root = chilpa_api::Chilpa::plugins_dir();
    let domains: Vec<String> = (1..=20)
        .map(|i| format!(r#""domain-{i}.example.org""#))
        .collect();
    for (id, name, author, desc, extra) in [
        (
            "app.example.first",
            "First",
            "Alice",
            "Detailed first plugin description for testing",
            format!(r#",{{"type":"network","domains":[{}]}}"#, domains.join(",")),
        ),
        (
            "app.example.second",
            "Second",
            "Bob",
            "Second plugin description",
            String::new(),
        ),
    ] {
        std::fs::create_dir_all(root.join(id)).unwrap();
        let manifest = format!(
            r#"{{"id":"{id}","name":"{name}","version":"1.2.0","author":"{author}","description":"{desc}","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}{extra}]}}"#
        );
        std::fs::write(root.join(id).join("manifest.json"), manifest).unwrap();
        std::fs::write(root.join(id).join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    }
}

#[test]
fn two_panes_at_160x45_100x30_and_narrow_70x24_40x15() {
    let _turn = turn();
    install_rich();
    let mut app = app(true, false);
    open(&mut app);

    for (w, h) in [(160, 45), (100, 30)] {
        let screen = settle(&mut app, w, h);
        assert!(screen.contains("First") && screen.contains("Second"), "{w}x{h}:\n{screen}");
        assert!(screen.contains("Author: Alice") && screen.contains("Version: 1.2.0"), "{w}x{h}:\n{screen}");
        assert!(screen.contains("Detailed first plugin description"), "{w}x{h}:\n{screen}");
    }

    // Moving down follows selection on the right without pressing Enter, and PageDown scrolls long right-side text.
    press(&mut app, KeyCode::PageDown);
    let scrolled = settle(&mut app, 100, 20);
    assert!(scrolled.contains("domain-17"), "{scrolled}");
    press(&mut app, KeyCode::Down);
    let second = settle(&mut app, 100, 30);
    assert!(second.contains("Author: Bob"), "{second}");

    // Narrow (< 80 cols): Enter opens right, Esc goes back, e toggles directly.
    press(&mut app, KeyCode::Up);
    for (w, h) in [(70, 24), (40, 15)] {
        let left_only = settle(&mut app, w, h);
        assert!(left_only.contains("First") && !left_only.contains("Author: Alice"), "{w}x{h}:\n{left_only}");
        press(&mut app, KeyCode::Enter);
        let right_only = settle(&mut app, w, h);
        assert!(right_only.contains("Author: Alice"), "{w}x{h}:\n{right_only}");
        press(&mut app, KeyCode::Esc);
        let back = settle(&mut app, w, h);
        assert!(back.contains("Second") && !back.contains("Author: Alice"), "{w}x{h}:\n{back}");
    }

    // `e` still toggles directly in narrow mode.
    settle(&mut app, 70, 24);
    press(&mut app, KeyCode::Char('e'));
    wait(&mut app, "review opened via e", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
    press(&mut app, KeyCode::Char('n'));
}

#[test]
fn mouse_click_on_left_selects_and_wheel_scrolls_side_under_pointer() {
    let _turn = turn();
    install_rich();
    let mut app = app(true, false);
    open(&mut app);
    let screen = settle(&mut app, 100, 20);
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.first");
    let first_y = screen.lines().position(|l| l.starts_with("> First")).unwrap() as u16;

    // Click on row 1 (Second) on the left selects it without opening approval.
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: first_y + 1,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.second");
    assert!(!app.plugins.as_ref().unwrap().asking());

    // Click on the right pane does not change selection.
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 50,
        row: first_y,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.second");

    // Click back on row 0 on the left.
    std::thread::sleep(std::time::Duration::from_millis(450));
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: first_y,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.first");
    settle(&mut app, 100, 20);

    // Wheel down over the right pane scrolls details without moving left selection.
    app.mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 50,
        row: first_y + 2,
        modifiers: KeyModifiers::NONE,
    });
    app.wheel();
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.first");
    let after_right_wheel = settle(&mut app, 100, 20);
    assert!(!after_right_wheel.contains("Author: Alice"), "right pane did not scroll:\n{after_right_wheel}");

    // Wheel down over the left pane moves selection to Second.
    app.mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 5,
        row: first_y,
        modifiers: KeyModifiers::NONE,
    });
    app.wheel();
    assert_eq!(app.plugins.as_ref().unwrap().current().unwrap().id, "app.example.second");
}

#[test]
fn screen_reader_mode_draws_single_column_with_cursor_on_selected_row() {
    let _turn = turn();
    install_rich();
    let mut app = app(true, false);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    open(&mut app);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Down);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let screen = term
        .backend()
        .buffer()
        .content()
        .chunks(100)
        .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    let cursor = term.backend().cursor_position();
    assert!(cursor.x < 4, "cursor must sit at row start: {cursor:?}");
    let row_y = screen.lines().position(|l| l.trim_start().starts_with("Second")).unwrap();
    assert_eq!(usize::from(cursor.y), row_y, "{screen}");
    let detail_y = screen.lines().position(|l| l.contains("Author: Bob")).unwrap();
    assert!(detail_y > row_y, "{screen}");
}

#[test]
fn wheel_over_left_list_does_not_move_settings_focus() {
    let _turn = turn();
    install_rich();
    let mut app = app(true, false);
    open(&mut app);
    let doc = r#"{
        "installed":[{"id":"app.example.first","name":"First","version":"1.0","enabled":true,"settings":true}],
        "settings_id":"app.example.first",
        "form":{"revision":1,"form":{"fields":[
            {"key":"a","label":"Toggle A","control":{"type":"toggle"}},
            {"key":"b","label":"Toggle B","control":{"type":"toggle"}}
        ],"actions":[]},"values":{"a":false,"b":false}}
    }"#;
    let snap = chilpa_chiltuipa_plugins::read(doc).unwrap();
    app.plugins.as_mut().unwrap().update(snap.clone());
    press(&mut app, KeyCode::Char('s'));
    app.plugins.as_mut().unwrap().update(snap);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let screen = common::text(term.backend());
    let left_y = screen.lines().position(|l| l.starts_with("> First")).unwrap() as u16;
    assert!(screen.contains("> Toggle A"), "{screen}");

    // Wheel over the left list must NOT move settings focus to Toggle B.
    app.mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 5,
        row: left_y + 1,
        modifiers: KeyModifiers::NONE,
    });
    app.wheel();
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let after_left = common::text(term.backend());
    assert!(after_left.contains("> Toggle A"), "wheel over left list moved settings focus:\n{after_left}");

    // Wheel over the right pane DOES move settings focus to Toggle B.
    app.mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 50,
        row: left_y + 1,
        modifiers: KeyModifiers::NONE,
    });
    app.wheel();
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let after_right = common::text(term.backend());
    assert!(after_right.contains("> Toggle B"), "wheel over right pane did not move settings focus:\n{after_right}");
}

#[test]
fn screen_reader_speaks_failed_and_review_updates_and_installed_problem() {
    let _turn = turn();
    install_rich();
    let mut app = app(true, false);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    open(&mut app);
    let doc = r#"{
        "installed":[
            {"id":"app.example.first","name":"First","version":"1.2.0","enabled":true},
            {"id":"app.example.second","name":"Second","version":"2.0.0","enabled":false,"third_party":true,"third_party_by":"Bob","problem":"Needs restart"}
        ]
    }"#;
    let p = app.plugins.as_mut().unwrap();
    p.update(chilpa_chiltuipa_plugins::read(doc).unwrap());
    p.update_notifications(chilpa_chiltuipa_plugins::read_updates(
        r#"{"items":[
            {"id":"app.example.first","repository":"native","name":"First","version":"1.3.0","adapter":"native","phase":"failed","message":"Disk full"},
            {"id":"app.example.second","repository":"native","name":"Second","version":"2.1.0","adapter":"native","phase":"review","message":"Adds network"}
        ]}"#
    ).unwrap());
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();

    // Arrow down to Second on Installed: cursor row contains version, third-party, and problem.
    press(&mut app, KeyCode::Down);
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let row_y = usize::from(term.backend().cursor_position().y);
    let screen = term.backend().buffer().content().chunks(100).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect::<Vec<_>>();
    let inst_row = &screen[row_y];
    assert!(inst_row.contains("2.0.0") && inst_row.contains("Third-party by Bob") && inst_row.contains("Needs restart"), "installed row lost info: {inst_row}");

    // Tab to Updates: row under cursor says failed phase and version, and Down says review phase and version.
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let upd1_y = usize::from(term.backend().cursor_position().y);
    let s1 = term.backend().buffer().content().chunks(100).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect::<Vec<_>>();
    assert!(s1[upd1_y].contains("1.3.0") && s1[upd1_y].contains("Update failed; the previous version is kept"), "{}", s1[upd1_y]);

    press(&mut app, KeyCode::Down);
    term.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let upd2_y = usize::from(term.backend().cursor_position().y);
    let s2 = term.backend().buffer().content().chunks(100).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect::<Vec<_>>();
    assert!(s2[upd2_y].contains("2.1.0") && s2[upd2_y].contains("Permission review required"), "{}", s2[upd2_y]);
}
