//! The outputs page lists what the facade lists, switches with one key, and shows
//! the words the engine gives; nothing here plays a sound (the file output is used).

mod common;

use common::{app, settle, turn};
use chiltuipa::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn open(app: &mut App) {
    // The stacks answer on a thread of their own; the page is read once they have.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !app.api.outputs_listed() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    app.run("commands.open", &serde_json::Value::Null);
    ":outputs".chars().skip(1).for_each(|c| press(app, KeyCode::Char(c)));
    press(app, KeyCode::Enter);
    assert!(app.outputs.is_some(), "the outputs page did not open");
}

#[test]
fn the_page_lists_the_stacks_and_the_route_as_the_engine_reports_them() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let screen = settle(&mut app, 100, 30);
    let (device, route) = app.api.output_route();
    assert!(screen.contains("Outputs") && screen.contains("> "), "{screen}");
    assert!(screen.contains(&route) && screen.contains(&device), "{screen}");
    for stack in app.api.stacks() {
        assert!(screen.contains(&stack.label), "{} missing:\n{screen}", stack.label);
    }
}

#[test]
fn enter_uses_the_output_under_the_cursor_and_the_page_follows() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.outputs.as_ref().unwrap().count() >= 1, "no output at all");
    let want = app.outputs.as_ref().unwrap().current().unwrap().id.clone();
    let listed: Vec<String> = app.api.stacks().iter().flat_map(|s| app.api.stack_outputs(&s.key)).map(|o| o.id).collect();
    assert!(listed.contains(&want), "{want} is not in the facade's list {listed:?}");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert_eq!(app.api.chosen_output().0, want);
    assert!(screen.contains("Switching output to") || screen.contains("Now using"), "{screen}");
    assert!(screen.contains("in use"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert!(app.outputs.is_none());
}

#[test]
fn a_key_the_page_does_not_use_leaves_it_open_and_closing_releases_the_watch() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.outputs_watched);
    for code in [KeyCode::Char('x'), KeyCode::Tab, KeyCode::F(5)] {
        press(&mut app, code);
        assert!(app.outputs.is_some(), "{code:?} closed the page");
        assert!(app.outputs_watched);
    }
    app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert!(app.outputs.is_some() && app.outputs_watched, "a chord the page does not use closed it");
    press(&mut app, KeyCode::Esc);
    assert!(app.outputs.is_none());
    assert!(!app.outputs_watched, "the facade still watches the outputs after the page closed");
}

#[test]
fn the_quit_chord_is_not_swallowed_by_the_page() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.page_passes(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
}

#[test]
fn an_error_from_the_engine_after_a_choice_replaces_the_asked_notice_and_a_stale_one_does_not() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    // An error that was showing before the choice must not hide the asked notice.
    app.now.error = "old trouble".into();
    press(&mut app, KeyCode::Enter);
    let asked = app.outputs.as_ref().unwrap().notice.clone();
    assert!(asked.starts_with("Switching output to \""), "{asked}");
    app.outputs_refresh();
    let after = app.outputs.as_ref().unwrap().notice.clone();
    assert_ne!(after, "old trouble", "a stale error overwrote the notice");
    // A new error after the choice is shown as it came.
    press(&mut app, KeyCode::Enter);
    app.now.error = "the device is in use by another program".into();
    app.outputs_refresh();
    assert_eq!(app.outputs.as_ref().unwrap().notice, "the device is in use by another program");
}

#[test]
fn enter_on_an_empty_list_says_there_is_nothing_to_use() {
    let _turn = turn();
    let mut app = app(true, false);
    app.outputs = Some(chilpa_chiltuipa_outputs::Model::new(vec![], String::new(), Default::default()));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.outputs.as_ref().unwrap().notice, "There is no output to use.");
}

#[test]
fn a_listing_failure_reaches_the_bar() {
    let _turn = turn();
    let mut app = app(true, false);
    app.outputs_trouble = "the output listing stopped".into();
    // Drawn without a tick, which would read the facade's own answer again.
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let text = common::text(screen.backend());
    assert!(text.contains("the output listing stopped"), "{text}");
}

#[test]
fn the_hint_line_names_the_quit_chord_and_not_the_command_line() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let hints = app.hints();
    assert!(hints.contains("quit ") && !hints.contains(":q"), "{hints}");
}

#[test]
fn choosing_the_already_named_output_on_a_fresh_profile_stores_the_choice() {
    let _turn = turn();
    struct RestoreEnv([(&'static str, Option<std::ffi::OsString>); 3]);
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
            for (k, v) in &self.0 {
                match v {
                    Some(val) => std::env::set_var(k, val),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
    let _restore = RestoreEnv([
        ("XDG_CONFIG_HOME", std::env::var_os("XDG_CONFIG_HOME")),
        ("XDG_DATA_HOME", std::env::var_os("XDG_DATA_HOME")),
        ("XDG_CACHE_HOME", std::env::var_os("XDG_CACHE_HOME")),
    ]);
    let fresh = common::TempDir::new(common::base_temp().join(format!("ct47a-fresh-{}", std::process::id())));
    common::set_profile(&fresh);
    let settings = fresh.join("config/chilpa/settings.conf");

    let api = chiltuipa::services::new_facade();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !api.outputs_listed() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let already = api.chosen_output().0;
    assert!(!already.is_empty(), "fresh profile must name a default output");
    let before_conf = std::fs::read_to_string(&settings).unwrap_or_default();
    assert!(!before_conf.lines().any(|l| l.starts_with("output = ")), "fresh profile must not have a stored output yet: {before_conf:?}");

    let mut app = App::new(api, common::terminal(true, false), true);
    app.open_outputs();
    let selected = app.outputs.as_ref().unwrap().current().map(|i| i.id.clone());
    assert_eq!(selected.as_deref(), Some(already.as_str()));
    press(&mut app, KeyCode::Enter);
    let _ = settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Esc);
    drop(app);

    chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
    let after_conf = std::fs::read_to_string(&settings).unwrap_or_default();
    assert!(
        after_conf.lines().any(|l| l == format!("output = {already}")),
        "choice must be stored in settings.conf: {after_conf:?}"
    );
    let api2 = chiltuipa::services::new_facade();
    assert_eq!(api2.chosen_output().0, already, "new facade over same profile must keep the stored choice");
}
