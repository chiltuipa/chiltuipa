//! The home page on a library with no music: it says how to add some, and
//! does not say "Nothing here" as if that were a choice.

mod common;

use chilpa_api::navigation::Screen;
use common::{app, settle};

#[test]
fn an_empty_library_on_the_home_page_says_how_to_add_music() {
    let root = std::env::temp_dir().join(format!("chiltuipa-test-{}-empty", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let config = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(config, "").unwrap();
    let mut app = app(false, false);
    assert_eq!(app.tabs.current().screen, Screen::Home);
    let screen = settle(&mut app, 80, 24);
    let line = screen.lines().nth(1).map(str::trim).unwrap_or_default();
    assert_eq!(line, "No music yet. Type :add ~/Music (or the folder you keep it in) to add it.", "{screen}");
    assert!(!screen.contains("Nothing here"), "{screen}");
    let _ = std::fs::remove_dir_all(&root);
}
