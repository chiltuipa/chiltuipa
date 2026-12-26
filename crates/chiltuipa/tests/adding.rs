//! Two folders of `--add` in one start: both end up in the library.

mod common;

use chilpa_api::Chilpa;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[test]
fn every_folder_is_added_one_after_the_other() {
    let root = std::env::temp_dir().join(format!("chiltuipa-adding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // The test library has two artists; each folder gets one of them.
    common::library(&root.join("first"));
    std::fs::create_dir_all(root.join("second")).unwrap();
    std::fs::rename(root.join("first/夜の庭園"), root.join("second/夜の庭園")).unwrap();
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let mut api = Chilpa::new();
    let mut adding: VecDeque<_> = [root.join("first"), root.join("second")].into();
    let until = Instant::now() + Duration::from_secs(60);
    while !adding.is_empty() || api.scan_status().running {
        chiltuipa::adding::next(&mut api, &mut adding);
        api.poll();
        assert!(Instant::now() < until, "the folders were not read in time");
        std::thread::sleep(Duration::from_millis(10));
    }
    let titles: Vec<String> = api.albums(10, 0).into_iter().map(|album| album.title).collect();
    assert!(titles.iter().any(|t| t == "Morning Field") && titles.iter().any(|t| t == "Stones"), "{titles:?}");
    let _ = std::fs::remove_dir_all(&root);
}
