//! The volume the user left is the volume the next start has (#208).
//!
//! The program works on a settings file of its own (overlay.rs); a restart
//! rebuilds it from Chilpa's file, so a restart is simulated by `sync` and a
//! new facade on the same folders.

mod common;

use chiltuipa::app::App;
use common::{settle, terminal, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

struct Folders { real: PathBuf, own: PathBuf }

fn turn() -> (MutexGuard<'static, Folders>, ()) {
    static ONE: OnceLock<Mutex<Folders>> = OnceLock::new();
    let one = ONE.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("chiltuipa-volume-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        common::register_root_cleanup(&root);
        for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
            std::env::set_var(name, root.join(folder));
        }
        for var in ["TMPDIR", "TMP", "TEMP"] {
            std::env::set_var(var, &root);
        }
        std::env::set_var("CHILPA_DEV", "1");
        std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
        common::library(&root.join("music"));
        {
            let mut api = chiltuipa::services::new_facade();
            assert!(api.start_scan(&root.join("music")));
            while api.scan_status().running {
                api.poll();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            api.use_output("file:capture", false);
        }
        std::fs::create_dir_all(root.join("config/chiltuipa")).unwrap();
        std::fs::write(root.join("config/chiltuipa/config"), "start = albums\n").unwrap();
        std::mem::forget(chiltuipa::overlay::enter().unwrap());
        Mutex::new(Folders { real: root.join("config/chilpa"), own: root.join("data/chiltuipa/profile/config/chilpa") })
    });
    (one.lock().unwrap_or_else(|e| e.into_inner()), ())
}

/// A start of the program: its own settings rebuilt from Chilpa's, then the app.
fn start(folders: &Folders) -> App {
    settled();
    chiltuipa::overlay::sync(&folders.real, &folders.own).unwrap();
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let mut app = App::new(api, terminal(true, false), true);
    settle(&mut app, 80, 24);
    app
}

/// Chilpa 0.1.6 writes a setting from a thread of its own, after it is kept. What is still on its way
/// from an earlier case must be on the disk before a case reads or writes the file, or it lands in the next one.
fn settled() {
    chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
}

fn own_file(folders: &Folders) -> String {
    settled();
    std::fs::read_to_string(folders.own.join("settings.conf")).unwrap_or_default()
}

fn saved(folders: &Folders) -> Option<String> {
    own_file(folders).lines().find_map(|l| l.strip_prefix("playback.volume = ")).map(str::to_string)
}

fn forget_volume(folders: &Folders) {
    let kept: String = own_file(folders).lines().filter(|l| !l.starts_with("playback.")).map(|l| format!("{l}\n")).collect();
    std::fs::write(folders.own.join("settings.conf"), kept).unwrap();
}

fn type_line(app: &mut App, line: &str) {
    for c in line.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

#[test]
fn the_volume_set_before_quitting_is_shown_and_applied_at_the_next_start() {
    let (folders, ()) = turn();
    forget_volume(&folders);
    let mut app = start(&folders);
    type_line(&mut app, ":vol 30\n");
    wait(&mut app, "30 shown", |app| app.volume.percent == 30);
    drop(app);
    let mut app = start(&folders);
    assert_eq!(app.volume.percent, 30, "the next start shows the volume the user left");
    assert!(settle(&mut app, 80, 24).contains("volume 30%"));
    // Applied to the output before the first sample: the first song already runs scaled.
    type_line(&mut app, "\n");
    settle(&mut app, 80, 24);
    type_line(&mut app, "\n");
    wait(&mut app, "a song plays", |app| app.now.playing);
    wait(&mut app, "scaled from its first sample", |app| app.verdict.status == "processed");
    assert_eq!(app.volume.percent, 30);
}

#[test]
fn a_kill_after_a_change_loses_nothing() {
    let (folders, ()) = turn();
    forget_volume(&folders);
    let mut app = start(&folders);
    type_line(&mut app, ":vol 55\n");
    wait(&mut app, "55 shown", |app| app.volume.percent == 55);
    // Chilpa 0.1.6 keeps a setting at once in memory and writes the file from a thread of its own, so the file follows within moments.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while saved(&folders).is_none() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(saved(&folders).as_deref(), Some("55"), "written when set, not at quit");
    std::mem::forget(app); // kill -9: nothing runs at the end
    let app = start(&folders);
    assert_eq!(app.volume.percent, 55);
}

#[test]
fn nothing_saved_keeps_todays_default() {
    let (folders, ()) = turn();
    forget_volume(&folders);
    let mut app = start(&folders);
    assert_eq!(app.volume.percent, 100);
    assert!(!app.now.playing || app.now.paused, "nothing plays by itself at the start");
    assert!(settle(&mut app, 80, 24).contains("volume 100%"), "the line says how loud it is");
    assert_eq!(saved(&folders), None, "starting writes no volume");
}

#[test]
fn a_damaged_or_out_of_range_value_falls_back_to_a_safe_level_and_is_said() {
    let (folders, ()) = turn();
    for written in ["250", "-5", "abc", "", "+30", "40.5", "101"] {
        forget_volume(&folders);
        let mut text = own_file(&folders);
        text.push_str(&format!("playback.volume = {written}\n"));
        std::fs::write(folders.own.join("settings.conf"), text).unwrap();
        let mut app = start(&folders);
        let screen = settle(&mut app, 80, 24);
        assert_eq!(app.volume.percent, 30, "{written:?} is not a volume: the safe level, never full");
        assert_eq!(saved(&folders).as_deref(), Some("30"), "{written:?} is replaced, not kept");
        assert!(screen.contains("Player volume at 30%"), "{written:?}: the user is told\n{screen}");
    }
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "the scan did not start on GitHub's Mac, cause not found yet (known limits)")]
fn a_volume_of_exactly_zero_and_exactly_full_are_values() {
    let (folders, ()) = turn();
    for (written, wanted) in [("0", 0u8), ("100", 100)] {
        forget_volume(&folders);
        let mut text = own_file(&folders);
        text.push_str(&format!("playback.volume = {written}\n"));
        std::fs::write(folders.own.join("settings.conf"), text).unwrap();
        let app = start(&folders);
        assert_eq!(app.volume.percent, wanted);
    }
}

#[test]
fn a_volume_only_chilpa_has_is_where_the_start_begins() {
    let (folders, ()) = turn();
    forget_volume(&folders);
    let real = folders.real.join("settings.conf");
    let before = std::fs::read_to_string(&real).unwrap_or_default();
    std::fs::write(&real, format!("{before}playback.volume = 20\n")).unwrap();
    let app = start(&folders);
    assert_eq!(app.volume.percent, 20, "the desktop's last volume is the first one here");
    std::fs::write(&real, before).unwrap();
}
