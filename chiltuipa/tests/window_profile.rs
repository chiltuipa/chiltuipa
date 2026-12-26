//! A window of a player never writes the player's session files, whatever it does: it works on a
//! configuration folder of its own in which `playback.keepQueue` is forced off. One test in this
//! program, as the profile is chosen by the environment.

mod common;

use std::path::Path;

const FILES: [&str; 4] = ["listenlist.json", "queue.json", "sounding.json", "positions.json"];

fn read(dir: &Path) -> Vec<Option<Vec<u8>>> {
    FILES.iter().map(|f| std::fs::read(dir.join(f)).ok()).collect()
}

#[test]
fn a_window_opened_browsed_searched_and_closed_leaves_the_players_files_byte_identical() {
    let _turn = common::turn();
    let data = Path::new(&std::env::var_os("XDG_DATA_HOME").unwrap()).join("chilpa");
    let config = Path::new(&std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("chilpa");
    std::fs::create_dir_all(&data).unwrap();
    // The player's session, as a player that keeps its queue leaves it (bytes no window may touch).
    for (n, file) in FILES.iter().enumerate() {
        std::fs::write(data.join(file), format!("{{\"player\":{n},\"keep\":\"exactly\"}}\n")).unwrap();
    }
    // The player's profile keeps the queue.
    let settings = config.join("settings.conf");
    let kept = std::fs::read_to_string(&settings).unwrap_or_default();
    std::fs::write(&settings, format!("{kept}playback.keepQueue = true\nlanguage = en\n")).unwrap();
    let before = read(&data);
    let player_settings = std::fs::read_to_string(&settings).unwrap();

    chiltuipa::overlay::enter_window().unwrap();
    let window = Path::new(&std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("chilpa/settings.conf");
    assert!(window.to_string_lossy().replace('\\', "/").contains("profile/window/config"), "the window's settings are not in its own profile: {window:?}");
    let text = std::fs::read_to_string(&window).unwrap();
    assert_eq!(text.lines().filter(|l| l.starts_with("playback.keepQueue")).collect::<Vec<_>>(), ["playback.keepQueue = false"], "{text}");
    assert!(text.contains("language = en"), "the player's settings come along");
    // A second window starting at once, and again later, leaves it the same.
    chiltuipa::overlay::enter_window().unwrap();
    assert_eq!(std::fs::read_to_string(&window).unwrap(), text);

    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    let albums = api.albums(100, 0);
    assert!(!albums.is_empty(), "the library is read");
    for album in &albums {
        let _ = api.album_tracks(album.id);
    }
    let _ = api.search("a", 20);
    // A window that changes settings writes its own profile.
    api.set_normalize(true);
    api.set_gapless(false);
    for _ in 0..5 {
        api.poll();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(read(&data), before, "while it is open");
    drop(api);
    assert_eq!(read(&data), before, "after it is closed");
    // The player's own folders were not written either.
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), player_settings);
}
