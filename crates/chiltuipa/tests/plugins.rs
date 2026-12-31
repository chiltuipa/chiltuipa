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

/// A catalog that takes the call and never answers, as long as the listener lives.
fn silent_catalog() -> std::net::TcpListener {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dir = chilpa_api::Chilpa::plugins_dir().join(".repositories");
    std::fs::create_dir_all(&dir).unwrap();
    let list = serde_json::json!({"native_catalog": format!("http://{}/index.json", listener.local_addr().unwrap()), "compatible": []});
    std::fs::write(dir.join("repositories.json"), list.to_string()).unwrap();
    listener
}

/// Some turns of the window's loop, and the screen after them. `settle` would wait for the catalog.
fn shown_while_busy(app: &mut App) -> String {
    for _ in 0..20 {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    term.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
    assert!(app.plugins.as_ref().unwrap().busy(), "the catalog did not keep the plugin centre waiting");
    common::text(term.backend())
}

#[test]
fn installed_plugins_are_listed_at_once_while_the_catalog_does_not_answer() {
    let _turn = turn();
    install();
    let catalog = silent_catalog();
    let mut app = app(true, false);
    app.api.start_plugins();
    wait(&mut app, "Chilpa has loaded the plugins", |a| a.api.plugins().len() == 2);
    let asked = std::time::Instant::now();
    open(&mut app);
    assert!(asked.elapsed() < std::time::Duration::from_secs(1), "listed after {:?}", asked.elapsed());
    let screen = shown_while_busy(&mut app);
    assert!(screen.contains("2 installed, 0 on") && screen.contains("First") && screen.contains("Second"), "{screen}");
    assert!(screen.contains("[off]") && !screen.contains('\u{202e}'), "{screen}");
    press(&mut app, KeyCode::Tab);
    let screen = shown_while_busy(&mut app);
    assert!(screen.contains("Reading the catalog…") && !screen.contains("No plugins in catalog"), "{screen}");
    // The answer fails: the centre's own list takes over, and only now the catalog is called empty.
    drop(catalog);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("2 installed, 0 on") && screen.contains("No plugins in catalog"), "{screen}");
}

#[test]
fn installed_plugins_stay_listed_and_the_cause_is_said_when_the_plugin_centre_cannot_start() {
    let _turn = turn();
    install();
    let dir = chilpa_api::Chilpa::plugins_dir().join(".repositories");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("repositories.json"), "not a list").unwrap();
    let mut app = app(true, false);
    app.api.start_plugins();
    wait(&mut app, "Chilpa has loaded the plugins", |a| a.api.plugins().len() == 2);
    open(&mut app);
    // `settle` also shows that the page does not ask for the catalog for ever.
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("2 installed, 0 on") && screen.contains("First") && screen.contains("Second"), "{screen}");
    assert!(screen.contains("The plugin repository list is invalid."), "{screen}");
    assert!(!screen.contains("No plugin is installed") && !screen.contains("is gone"), "{screen}");
}

#[test]
fn no_plugin_is_installed_is_said_only_when_it_is_known() {
    for reader in [false, true] {
        let _turn = turn();
        let catalog = silent_catalog();
        let mut app = app(true, false);
        if reader {
            app.reader = Reader::new(Wanted::On);
            app.gallery.renew(chiltuipa::art::Kind::Off);
        }
        app.open_plugins();
        wait(&mut app, "the plugin centre asks for its catalog", |a| a.plugins.as_ref().is_some_and(|p| p.busy()));
        let screen = shown_while_busy(&mut app);
        assert!(screen.contains("Loading…"), "reader {reader}: {screen}");
        assert!(!screen.contains("No plugin is installed") && !screen.contains("0 installed"), "reader {reader}: {screen}");
        drop(catalog);
        let screen = settle(&mut app, 100, 30);
        assert!(screen.contains("No plugin is installed") && !screen.contains("Loading…"), "reader {reader}: {screen}");
    }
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
    assert!(
        hints.contains("on/off")
            && hints.contains("Esc close")
            && hints.contains("quit ")
            && hints.chars().count() <= 80,
        "{hints} ({} cols)",
        hints.chars().count()
    );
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

fn render_with_real_fit(
    model: &mut chilpa_chiltuipa_plugins::Model,
    width: u16,
    height: u16,
) -> (Vec<String>, ratatui::layout::Rect) {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    let looks = chilpa_chiltuipa_tui_plugins::Looks {
        accent: ratatui::style::Style::new(),
        dim: ratatui::style::Style::new(),
        chosen: ratatui::style::Style::new(),
    };
    let mut right = ratatui::layout::Rect::default();
    term.draw(|frame| {
        right = chilpa_chiltuipa_tui_plugins::draw_panes(frame, frame.area(), model, &looks, chiltuipa::ui::fit).1;
    })
    .unwrap();
    let buf = term.backend().buffer();
    let mut rows = Vec::with_capacity(usize::from(right.height));
    for y in right.top()..right.bottom() {
        let mut row = String::new();
        let mut x = right.left();
        while x < right.right() {
            let sym = buf[(x, y)].symbol();
            row.push_str(sym);
            let step = chilpa_chiltuipa_plugins::text_width(sym).max(1) as u16;
            x += step;
        }
        rows.push(row.trim_end().to_string());
    }
    (rows, right)
}

#[test]
fn eighty_by_twenty_four_permission_and_third_party_questions_with_arabic_ligatures_never_cut_before_yes() {
    let arabic_name = "لا ".repeat(14).trim().to_string();
    let long_id = "com.example.arabic.ligature.plugin.identifier";
    let arabic_author = "لا ".repeat(12).trim().to_string();

    // Permission question drawn through the real chiltuipa::ui::fit at 80x24.
    let doc = format!(
        r#"{{"installed":[{{"id":"{long_id}","name":"{arabic_name}","version":"1.0","enabled":false,"permissions":["access network"]}}]}}"#
    );
    let mut m = chilpa_chiltuipa_plugins::Model::new(chilpa_chiltuipa_plugins::read(&doc).unwrap());
    m.set_arm(std::time::Duration::ZERO);
    m.input(chilpa_chiltuipa_plugins::Input::Toggle);
    let mut snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
    snap.approval = Some(chilpa_chiltuipa_plugins::read::Approval {
        id: long_id.into(),
        name: arabic_name.clone(),
        version: "1.0".into(),
        permissions: vec!["access network".into()],
        revision: "rev-ar".into(),
        complete: true,
        update: false,
        local_update: false,
        path: String::new(),
        repository: String::new(),
    });
    m.update(snap);
    let mut seen = Vec::new();
    let mut prev = Vec::new();
    for _ in 0..20 {
        let (rows, _) = render_with_real_fit(&mut m, 80, 24);
        seen.extend(rows.clone());
        if rows == prev {
            break;
        }
        prev = rows;
        m.input(chilpa_chiltuipa_plugins::Input::Down);
    }
    let answered = m.input(chilpa_chiltuipa_plugins::Input::Yes);
    assert!(matches!(answered, chilpa_chiltuipa_plugins::Request::Enable { .. }), "{seen:?}");
    let joined = seen.join("\n");
    assert!(joined.contains(long_id), "plugin id missing before y accepted:\n{joined}");
    assert!(joined.contains("access network"), "permission missing before y accepted:\n{joined}");

    // Third-party question drawn through the real chiltuipa::ui::fit at 80x24.
    let tp_doc = format!(
        r#"{{"installed":[],"native_catalog":[{{"id":"ext.ar","name":"{arabic_name}","version":"1.0","repository_id":"tp","third_party":true,"third_party_by":"{arabic_author}"}}]}}"#
    );
    let mut m2 = chilpa_chiltuipa_plugins::Model::new(chilpa_chiltuipa_plugins::read(&tp_doc).unwrap());
    m2.set_arm(std::time::Duration::ZERO);
    m2.input(chilpa_chiltuipa_plugins::Input::Tab);
    m2.input(chilpa_chiltuipa_plugins::Input::Install);
    let mut seen2 = Vec::new();
    let mut prev2 = Vec::new();
    for _ in 0..20 {
        let (rows, _) = render_with_real_fit(&mut m2, 80, 24);
        seen2.extend(rows.clone());
        if rows == prev2 {
            break;
        }
        prev2 = rows;
        m2.input(chilpa_chiltuipa_plugins::Input::Down);
    }
    let answered2 = m2.input(chilpa_chiltuipa_plugins::Input::Yes);
    assert!(matches!(answered2, chilpa_chiltuipa_plugins::Request::InstallNative { .. }), "{seen2:?}");
    let norm2 = seen2.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(norm2.contains("not chiltuipa."), "warning tail missing before y accepted:\n{norm2}");
    assert!(norm2.contains(&arabic_author), "author missing before y accepted:\n{norm2}");
}

mod question_fit_proptest {
    use super::*;
    use proptest::prelude::*;

    fn script_name() -> impl Strategy<Value = String> {
        let token = prop_oneof![
            // Arabic (including pairs where str::width() undercounts)
            3 => proptest::sample::select(vec!["لا", "لأ", "لإ", "لآ", "سلام", "موسيقى", "تشغيل", "لاا"]),
            // Hebrew (with and without niqqud)
            2 => proptest::sample::select(vec!["שלום", "מוזיקה", "בְּרֵאשִׁית", "אבגד"]),
            // Devanagari
            2 => proptest::sample::select(vec!["नमस्ते", "संगीत", "क्षि", "कृष्ण"]),
            // Thai
            2 => proptest::sample::select(vec!["สวัสดี", "ดนตรี", "ปู่น้ำ", "กิ๊ก"]),
            // Korean (syllables and Jamo)
            2 => proptest::sample::select(vec!["음악", "한국어", "가나다라마", "가나"]),
            // Emoji with joiners and variation selectors
            2 => proptest::sample::select(vec!["👨\u{200d}👩\u{200d}👧", "👩\u{200d}🔬", "🏳\u{fe0f}\u{200d}🌈", "❤\u{fe0f}", "🇩🇪"]),
            // Combining marks
            2 => proptest::sample::select(vec!["e\u{0301}", "a\u{0302}\u{0323}", "o\u{0308}u\u{0300}", "Z\u{0301}\u{0327}"]),
            // Spaces
            3 => Just(" "),
        ];
        let long_word = "[a-z0-9.]{30,90}".prop_map(|s| format!("com.example.{s}"));
        (proptest::collection::vec(token, 1..30), prop::option::of(long_word)).prop_map(|(parts, long)| {
            let mut out = parts.concat();
            if let Some(w) = long {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&w);
            }
            if out.trim().is_empty() {
                "لا".into()
            } else {
                out
            }
        })
    }

    fn visible_graphemes(text: &str) -> String {
        chilpa_chiltuipa_plugins::pieces(text)
            .into_iter()
            .map(|(s, _)| s)
            .collect()
    }

    fn check_question_drawn(
        mut model: chilpa_chiltuipa_plugins::Model,
        width: u16,
        height: u16,
        expected_words: &[String],
    ) -> Result<(), TestCaseError> {
        let mut all_lines = Vec::new();
        let mut seen_head: Option<Vec<String>> = None;
        let mut body_seen: Vec<String> = Vec::new();
        let mut prev_body_rows: Option<Vec<String>> = None;
        let mut q_width = 8usize;

        for _ in 0..80 {
            let (rows, right) = render_with_real_fit(&mut model, width, height);
            q_width = usize::from(right.width).saturating_sub(4).max(8);
            let foot_at = rows.iter().rposition(|r| !r.is_empty()).unwrap_or(0);
            let content = &rows[..foot_at];
            let head_len = content
                .iter()
                .position(|r| r.starts_with("   "))
                .unwrap_or(content.len());
            if seen_head.is_none() {
                seen_head = Some(content[..head_len].to_vec());
            }
            let body_rows = content[head_len..].to_vec();
            if prev_body_rows.as_ref() == Some(&body_rows) {
                all_lines.extend(rows);
                break;
            }
            if body_seen.is_empty() {
                body_seen.extend(body_rows.iter().cloned());
            } else {
                let overlap = (0..=body_rows.len())
                    .rev()
                    .find(|&k| body_seen.ends_with(&body_rows[..k]))
                    .unwrap_or(0);
                body_seen.extend(body_rows[overlap..].iter().cloned());
            }
            prev_body_rows = Some(body_rows);
            all_lines.extend(rows);
            model.input(chilpa_chiltuipa_plugins::Input::Down);
        }

        if model.input(chilpa_chiltuipa_plugins::Input::Yes) == chilpa_chiltuipa_plugins::Request::Nothing {
            return Ok(());
        }

        let head = seen_head.unwrap_or_default();
        let mut stream = String::new();
        for (idx, h) in head.iter().enumerate() {
            let trimmed = h.trim();
            if idx == 2 {
                stream.push_str(trimmed.strip_suffix('…').unwrap_or(trimmed));
            } else {
                stream.push_str(trimmed);
            }
        }
        for b in &body_seen {
            stream.push_str(b.trim());
        }

        for word in expected_words {
            let clean_word = visible_graphemes(word);
            if clean_word.is_empty() {
                continue;
            }
            if chilpa_chiltuipa_plugins::text_width(&clean_word) <= q_width {
                let on_one_line = all_lines.iter().any(|l| l.contains(&clean_word));
                let across_ellipsis = stream.contains(&clean_word);
                prop_assert!(
                    on_one_line || across_ellipsis,
                    "word {clean_word:?} missing on screen at {width}x{height} (q_width={q_width}):\nall_lines={all_lines:?}"
                );
            } else {
                prop_assert!(
                    stream.contains(&clean_word),
                    "long word {clean_word:?} missing or split by space at {width}x{height}:\nstream={stream:?}\nhead={head:?}\nbody={body_seen:?}"
                );
            }
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

        #[test]
        fn question_draws_every_word_or_refuses_yes_across_scripts_and_widths(
            name in script_name(),
            author in script_name(),
            id_tail in "[a-z0-9.]{5,80}",
            width in 24u16..=160,
            third_party in any::<bool>(),
        ) {
            let id = format!("com.example.{id_tail}");
            if third_party {
                let doc = serde_json::json!({
                    "installed": [],
                    "native_catalog": [{
                        "id": id,
                        "name": "placeholder",
                        "version": "1.0",
                        "repository_id": "tp",
                        "third_party": true,
                        "third_party_by": "author"
                    }]
                })
                .to_string();
                let mut snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
                snap.native_catalog[0].name = name.clone();
                snap.native_catalog[0].third_party_by = author.clone();
                let mut m = chilpa_chiltuipa_plugins::Model::new(snap);
                m.set_arm(std::time::Duration::ZERO);
                m.input(chilpa_chiltuipa_plugins::Input::Tab);
                m.input(chilpa_chiltuipa_plugins::Input::Install);
                let expected: Vec<String> = format!("Install third-party plugin \"{name}\" ({author})? It is published by an independent author, not chiltuipa.")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                check_question_drawn(m, width, 24, &expected)?;
            } else {
                let doc = serde_json::json!({
                    "installed": [{
                        "id": id,
                        "name": "placeholder",
                        "version": "1.0",
                        "enabled": false,
                        "permissions": ["access network"]
                    }]
                })
                .to_string();
                let mut snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
                snap.items[0].name = name.clone();
                let mut m = chilpa_chiltuipa_plugins::Model::new(snap.clone());
                m.set_arm(std::time::Duration::ZERO);
                m.input(chilpa_chiltuipa_plugins::Input::Toggle);
                snap.approval = Some(chilpa_chiltuipa_plugins::read::Approval {
                    id: id.clone(),
                    name: name.clone(),
                    version: "1.0".into(),
                    permissions: vec!["access network".into()],
                    revision: "rev-prop".into(),
                    complete: true,
                    update: false,
                    local_update: false,
                    path: String::new(),
                    repository: String::new(),
                });
                m.update(snap);
                let mut expected: Vec<String> = format!("Turn on \"{name}\" ({id})? It asks to be allowed to:")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                expected.push("access".into());
                expected.push("network".into());
                check_question_drawn(m, width, 24, &expected)?;
            }
        }
    }
}
