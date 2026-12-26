//! Discover on a library that is empty at the start: no shelf and no list kept for the day, and when music
//! comes (a folder is read) the shelf appears with records at the next visit of the home page, not tomorrow.

mod common;

use chiltuipa::app::{Item, Rows};
use common::{app, settle};
use std::time::{Duration, Instant};

fn records(app: &mut chiltuipa::app::App) -> usize {
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let at = items.iter().position(|i| matches!(i, Item::Heading(h) if h == "Discover"));
    at.map_or(0, |at| items[at + 1..].iter().take_while(|i| matches!(i, Item::Found { .. })).count())
}

#[test]
fn a_list_made_from_an_empty_library_is_made_again_when_music_has_come() {
    let root = std::env::temp_dir().join(format!("chiltuipa-test-{}-discover-empty", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let config = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(config, "").unwrap();
    let cache = root.join("cache/chiltuipa/discover");

    let mut app = app(true, true);
    settle(&mut app, 100, 40);
    assert_eq!(records(&mut app), 0, "an empty library has no shelf");
    assert!(!cache.exists(), "nothing is kept for the day from an empty library");

    // Music comes: the same way the program reads a folder it was given.
    let music = root.join("music");
    common::library(&music);
    common::many(&music, 6);
    assert!(app.api.start_scan(&music), "{}", app.api.now_playing().error);
    let until = Instant::now() + Duration::from_secs(60);
    while app.api.scan_status().running {
        app.tick();
        assert!(Instant::now() < until, "the folder was not read in time");
        std::thread::sleep(Duration::from_millis(10));
    }
    // The next visit of the home page: away and back.
    app.run("nav.go", &serde_json::json!(null));
    settle(&mut app, 100, 40);
    app.run("nav.back", &serde_json::Value::Null);
    let screen = settle(&mut app, 100, 40);
    assert!(records(&mut app) > 0, "the shelf has its records after the visit\n{screen}");
    assert!(screen.contains("Discover"), "{screen}");
    // Nothing was played, so there is no taste: the list is shown but not kept; the first play makes the real one.
    assert!(!cache.exists(), "a list made with no taste is not kept for the day");
    let _ = std::fs::remove_dir_all(&root);
}
