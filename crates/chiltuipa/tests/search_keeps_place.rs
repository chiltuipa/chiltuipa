//! A library that changes under an open search (a music server that syncs every few seconds) leaves the page
//! as it is: cursor, first row, opened groups and what the sources found stay, and the sources are not asked again.
#![cfg(target_os = "linux")]


mod common;

use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

const ID: &str = "com.test.place";

fn songs(root: &Path) {
    let folder = root.join("Marsh Band").join("Marsh Record");
    std::fs::create_dir_all(&folder).unwrap();
    for n in 1..=30 {
        common::tiny_wav(&folder.join(format!("{n:02}.wav")), &[("TIT2", &format!("Marsh Song {n:02}")), ("TPE1", "Marsh Band"), ("TALB", "Marsh Record"), ("TRCK", &n.to_string())]);
    }
}

fn plugin() {
    let folder = chilpa_api::Chilpa::plugins_dir().join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Place fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = r##"#!/usr/bin/bash
n=0
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{"protocol":1,"capabilities":{"search":true,"pages":true,"audio":true},"name":"Place fixture"}' ;;
 search) n=$((n+1)); result='{"tracks":[{"kind":"track","ref":"track:one","title":"Streamed Marsh '$n'","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}]}' ;;
 *) result='{}' ;;
 esac
 printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"##.to_string();
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn a_search_keeps_its_place_when_the_library_changes_and_the_sources_are_not_asked_again() {
    let _turn = turn_with(songs);
    plugin();
    let mut app = app(false, false);
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    // Without the sandbox the library's part is still proven; the sources' part runs where the sandbox is (CI).
    let with_source = !app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable");
    assert!(with_source || std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
    for c in "/marsh\n".chars() {
        key(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    let end = Instant::now() + Duration::from_secs(60);
    let mut screen = String::new();
    // The source's row is one of the songs behind "All songs": its answer is what is waited for.
    while !(screen.contains("Marsh Song") && (!with_source || !app.api.source_found_rows("all").is_empty())) {
        assert!(Instant::now() < end, "no result\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
        screen = settle(&mut app, 100, 24);
    }
    // Open "All songs" in place, then walk down to row 12.
    for _ in 0..40 {
        settle(&mut app, 100, 24);
        let at = app.page().cursor;
        if format!("{:?}", app.item(at)).starts_with("Some(More") { break; }
        key(&mut app, KeyCode::Down);
    }
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 24);
    while app.page().cursor < 12 {
        key(&mut app, KeyCode::Down);
    }
    settle(&mut app, 100, 24);
    let (cursor, top) = (app.page().cursor, app.page().top);
    let row = format!("{:?}", app.item(cursor));
    let rows = app.page().rows.len();
    let asked = answered(&mut app);
    assert!(!with_source || asked == 1, "the source was asked once at the start, not {asked}");

    app.api.mark_library_changed();
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        app.tick();
        assert_eq!(app.page().rows.len(), rows, "the page was empty or other than before a moment");
        assert_eq!((app.page().cursor, app.page().top), (cursor, top), "the cursor jumped");
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = settle(&mut app, 100, 24);
    let now = app.page().cursor;
    assert_eq!(format!("{:?}", app.item(now)), row, "another row under the cursor\n{after}");
    assert!(!after.contains("All songs ("), "the opened group closed\n{after}");
    assert!(app.page().rows.len() == rows, "the rows are not the same");
    let again = answered(&mut app);
    assert_eq!(again, asked, "the sources were asked again");
}

/// The same for the lists of the library: rows that arrive above the cursor move the list, not the cursor's row.
#[test]
fn a_list_read_again_keeps_the_row_under_the_cursor_when_songs_arrive_above_it() {
    let _turn = turn_with(songs);
    let mut app = app(false, false);
    for _ in 0..6 {
        if app.tabs.current().screen == chilpa_api::navigation::Screen::Tracks { break; }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    settle(&mut app, 100, 24);
    for _ in 0..12 {
        key(&mut app, KeyCode::Down);
    }
    settle(&mut app, 100, 24);
    let at = app.page().cursor;
    assert_eq!(at, 12);
    let row = format!("{:?}", app.item(at));
    // A song that sorts first comes into the library.
    let folder = std::env::temp_dir().join(format!("chiltuipa-above-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    common::tiny_wav(&folder.join("a.wav"), &[("TIT2", "A first song"), ("TPE1", "A Band"), ("TALB", "A Record"), ("TRCK", "1")]);
    assert!(app.api.start_scan(&folder));
    while app.api.scan_status().running {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    settle(&mut app, 100, 24);
    let now = app.page().cursor;
    assert_eq!(format!("{:?}", app.item(now)), row, "another row under the cursor");
    assert_eq!(now, 13, "the cursor moved down with its row");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Before the listener has moved, rows that arrive above the chosen one leave the page at its top with the best
/// hit chosen; nothing is scrolled off above.
#[test]
fn an_untouched_search_stays_at_its_top_when_a_better_hit_arrives() {
    let _turn = turn_with(songs);
    let mut app = app(false, false);
    for c in "/marsh\n".chars() {
        key(&mut app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    settle(&mut app, 100, 24);
    let folder = std::env::temp_dir().join(format!("chiltuipa-best-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    common::tiny_wav(&folder.join("m.wav"), &[("TIT2", "Marsh"), ("TPE1", "Marsh"), ("TALB", "Marsh"), ("TRCK", "1")]);
    assert!(app.api.start_scan(&folder));
    while app.api.scan_status().running {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    let screen = settle(&mut app, 100, 24);
    assert_eq!(app.page().top, 0, "the best hit scrolled off above\n{screen}");
    let first = screen.lines().nth(1).unwrap_or_default().to_string();
    assert!(first.contains("Top result") || first.contains("Artists") || first.contains("Songs"), "the page does not start at its top\n{screen}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// How many times the source answered a search: it counts in the title of its row.
fn answered(app: &mut chiltuipa::app::App) -> usize {
    app.api.source_found_rows("all").iter().filter_map(|row| match row {
        chilpa_api::FoundRow::Remote(r) => r.title.strip_prefix("Streamed Marsh ").and_then(|n| n.parse::<usize>().ok()),
        _ => None,
    }).max().unwrap_or(0)
}
