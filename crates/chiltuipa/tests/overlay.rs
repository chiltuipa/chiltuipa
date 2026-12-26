//! The program beside Chilpa: it works on the data folder of Chilpa itself,
//! so the write log of the library lies beside the library file, and only
//! its settings are its own.

mod common;

use chilpa_api::Chilpa;
use std::time::Duration;

#[test]
fn the_library_is_the_real_file_and_only_the_settings_are_its_own() {
    let root = std::env::temp_dir().join(format!("chiltuipa-overlay-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    common::library(&root.join("music"));
    {
        let mut chilpa = Chilpa::new();
        assert!(chilpa.start_scan(&root.join("music")));
        while chilpa.scan_status().running {
            chilpa.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    std::fs::write(root.join("config/chilpa/settings.conf"), "language = en\nui.tabs = [desktop]\n").unwrap();
    chiltuipa::overlay::enter().unwrap();
    assert_eq!(std::env::var_os("XDG_DATA_HOME").unwrap(), root.join("data"), "the data folder is Chilpa's");
    assert_eq!(std::env::var_os("XDG_CONFIG_HOME").unwrap(), root.join("data/chiltuipa/profile/config"));
    assert!(!root.join("data/chiltuipa/profile/data").exists(), "no copy of the data folder");

    let mut app = common::app(true, false);
    let screen = common::settle(&mut app, 80, 24);
    assert!(screen.contains("Morning Field"), "the library was not read\n{screen}");
    let own = root.join("data/chiltuipa/profile/config/chilpa/settings.conf");
    assert!(std::fs::read_to_string(own).unwrap().contains("language = en"));
    assert!(std::fs::read_to_string(root.join("config/chilpa/settings.conf")).unwrap().contains("ui.tabs = [desktop]"));
}
