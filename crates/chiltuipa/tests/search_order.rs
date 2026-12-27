//! The song people mean comes first (#266): the best result on top, then a few of each kind, and "All albums
//! (8)" opens the rest in place. A plugin answers with records by cover bands before the songs, the way the
//! service in the report did.
#![cfg(target_os = "linux")]


mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.order";

fn plugin() {
    let folder = chilpa_api::Chilpa::plugins_dir().join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Order fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let bands = ["Karaoke Stars", "The Cover Kings", "Studio Players", "Lullaby Renditions", "Tribute Heroes", "Rock Revival", "Hit Factory", "Bar Band"];
    let albums: Vec<String> = bands.iter().enumerate().map(|(n, b)| format!(r#"{{"kind":"album","ref":"album:{n}","title":"Mississippi Queen","artist":"{b}"}}"#)).collect();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Order fixture"}}' ;;
 search) result='{{"albums":[{albums}],"tracks":[{{"kind":"track","ref":"track:k","title":"Mississippi Queen (Karaoke Version)","artist":"Karaoke Stars","album":"Karaoke Hits","duration_ms":30000}},{{"kind":"track","ref":"track:m","title":"Mississippi Queen","artist":"Mountain","album":"Climbing!","duration_ms":30000}}]}}'
  case "$line" in *karaoke*) result='{{"albums":[{two}],"tracks":[{{"kind":"track","ref":"track:k","title":"Mississippi Queen (Karaoke Version)","artist":"Karaoke Stars","album":"Karaoke Hits","duration_ms":30000}}]}}' ;; esac ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##, albums = albums.join(","), two = albums[..2].join(","));
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn search(app: &mut chiltuipa::app::App, text: &str) -> Option<String> {
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return None;
    }
    for c in format!("/{text}\n").chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let screen = settle(app, 100, 40);
        if screen.contains("Karaoke Version") { return Some(screen); }
        assert!(Instant::now() < end, "no result\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn rows(screen: &str) -> Vec<&str> {
    screen.lines().filter(|l| l.contains("Mississippi Queen") || l.trim_start().starts_with("Songs") || l.trim_start().starts_with("Albums") || l.contains("Top result") || l.contains("All albums")).collect()
}

#[test]
fn the_song_by_that_artist_is_first_and_the_cover_bands_records_come_after_the_songs() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    let Some(screen) = search(&mut app, "mountain mississippi queen") else { return };
    let lines = rows(&screen);
    assert!(lines[0].contains("Top result"), "{screen}");
    assert!(lines[1].contains("Mississippi Queen") && lines[1].contains("Mountain"), "the best result is Mountain's song\n{screen}");
    let songs = lines.iter().position(|l| l.trim_start().starts_with("Songs")).expect(&screen);
    let albums = lines.iter().position(|l| l.trim_start().starts_with("Albums")).expect(&screen);
    assert!(songs < albums, "songs before records\n{screen}");
    assert!(lines[songs + 1].contains("Karaoke"), "only the karaoke song is left in the songs\n{screen}");
}

#[test]
fn five_records_show_and_the_rest_open_in_place_with_the_cursor_where_it_was() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    let Some(screen) = search(&mut app, "mississippi queen") else { return };
    assert_eq!(screen.lines().filter(|l| l.contains("Mississippi Queen") && !l.contains("Karaoke Version")).count(), 6, "the best song and five records\n{screen}");
    assert!(screen.contains("All albums (8)"), "{screen}");
    for _ in 0..20 {
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        if settle(&mut app, 100, 40).contains("▶ All albums") || app.page().cursor + 1 == app.page().rows.len() { break; }
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let after = settle(&mut app, 100, 40);
    assert!(!after.contains("All albums"), "{after}");
    assert_eq!(after.lines().filter(|l| l.contains("Mississippi Queen") && !l.contains("Karaoke Version")).count(), 9, "all eight records and the song\n{after}");
}

fn keys(app: &mut chiltuipa::app::App, text: &str) {
    for c in text.chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

#[test]
fn two_search_tabs_open_at_once_each_keep_their_own_rows_also_when_one_is_opened_further() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    let Some(first) = search(&mut app, "mississippi queen") else { return };
    assert!(first.contains("All albums (8)"), "{first}");
    keys(&mut app, "gt");
    let second = search(&mut app, "karaoke").expect("the plugin was there a moment ago");
    assert!(!second.contains("All albums"), "the second search is another page\n{second}");
    keys(&mut app, "gT");
    // Back in the first tab: "All albums (8)" opens the first search's records, not a mix with the second search.
    let mut screen = settle(&mut app, 100, 40);
    for _ in 0..30 {
        if screen.contains("▶ All albums") || app.page().cursor + 1 == app.page().rows.len() { break; }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        screen = settle(&mut app, 100, 40);
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let after = settle(&mut app, 100, 40);
    assert_eq!(after.lines().filter(|l| l.contains("Mississippi Queen") && !l.contains("Karaoke Version")).count(), 9, "all eight records and the song of the first search\n{after}");
}
