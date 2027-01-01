//! The menu of a result of a service: only what Chilpa offers for that row, and only entries that work. And such a
//! song copied into a playlist.
#![cfg(target_os = "linux")]


mod common;

use chiltuipa::app::Item;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.search";

fn plugin(url: &str) {
    named(ID, "Search fixture", url);
}

fn named(id: &str, name: &str, url: &str) {
    let folder = chilpa_api::Chilpa::plugins_dir().join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{id}","name":"{name}","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 q=$(printf '%s' "$line" | sed -nE 's/.*"text":"([^"]*)".*/\1/p')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"{name}"}}' ;;
 search) result='{{"tracks":[{{"kind":"track","ref":"track:one","title":"Streamed Song '"$q"'","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}},{{"kind":"track","ref":"track:long","title":"A Very Long Streamed Song Title That Goes On And On Past Any Sensible Width '"$q"'","artist":"Fixture Band With A Long Name Too","album":"Fixture Record","duration_ms":30000}}],"albums":[{{"kind":"album","ref":"album:one","title":"Fixture Record '"$q"'","artist":"Fixture Band"}}],"playlists":[{{"kind":"playlist","ref":"playlist:one","title":"Fixture List '"$q"'"}}]}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"flac"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}


fn search(app: &mut chiltuipa::app::App, text: &str, width: u16) -> String {
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return String::new();
    }
    for c in format!("/{text}\n").chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let screen = settle(app, width, 30);
        if screen.contains("Streamed Song") { return screen; }
        assert!(Instant::now() < end, "no result\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn a_result_of_a_service_offers_what_chilpa_offers_for_it() {
    let _turn = turn();
    plugin("http://127.0.0.1:9/none");
    let mut app = app(false, false);
    let screen = search(&mut app, "morning", 129);
    if screen.is_empty() { return; }
    let acts = |app: &mut chiltuipa::app::App, is: &dyn Fn(&Item) -> bool| -> Vec<String> {
        let count = app.page().rows.len();
        let at = (0..count).find(|&at| app.item(at).is_some_and(|i| is(&i))).expect("no such row");
        app.page().cursor = at;
        let shown = settle(app, 129, 29);
        assert!(shown.contains("o menu"), "the key line names the menu\n{shown}");
        app.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        let names = app.menu.as_ref().expect("a menu").entries.iter().map(|e| e.1.clone()).collect();
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        names
    };
    let song = acts(&mut app, &|i| matches!(i, Item::Source { title, .. } if title.starts_with("Streamed Song")));
    assert_eq!(song, ["Play now", "Add to queue", "Play next", "Play later"]);
    let record = acts(&mut app, &|i| matches!(i, Item::Source { title, .. } if title.starts_with("Fixture Record")));
    assert!(record.contains(&"Play now".to_string()) && record.contains(&"Open album".to_string()), "{record:?}");
    assert!(!record.iter().any(|e| e.contains("playlist") || e.contains("Block")), "{record:?}");
}

/// Until the library keeps it, a plugin's song has an id below 0: by its path alone it would stand in the playlist
/// without title and artist.
#[test]
fn a_copied_song_of_a_service_is_pasted_with_its_title_and_artist() {
    let _turn = turn();
    plugin("http://127.0.0.1:9/none");
    let mut app = app(false, false);
    if search(&mut app, "evening", 129).is_empty() { return; }
    let press = |app: &mut chiltuipa::app::App, keys: &str| for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    };
    let count = app.page().rows.len();
    let found = (0..count).find_map(|at| match app.item(at) {
        Some(Item::Source { row, title, .. }) if title.starts_with("Streamed Song") => Some(row),
        _ => None,
    }).expect("the song that was found");
    let ids = app.api.found_track_ids(&found);
    let song = app.api.track_rows(&ids).remove(0).expect("the row of the song");
    assert!(song.id < 0, "the library does not keep it yet: {}", song.id);

    // Into the queue, where it does not play, and copied there.
    let queue = app.api.listen_selected();
    app.api.listen_add(queue, std::slice::from_ref(&song.path));
    press(&mut app, "q");
    settle(&mut app, 129, 30);
    press(&mut app, "C");
    assert_eq!(app.notice, "Copied 1 song; V pastes it into a playlist or the queue");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    let pid = app.api.create_playlist("With a service").expect("create playlist");
    press(&mut app, ":playlists With a service\n");
    settle(&mut app, 129, 30);
    press(&mut app, "l");
    settle(&mut app, 129, 30);
    let holds = |app: &mut chiltuipa::app::App| app.api.playlist_rows(pid).into_iter().map(|row| (row.id > 0, row.path, row.title, row.artist, row.duration_ms)).collect::<Vec<_>>();
    let whole = vec![(true, song.path.clone(), song.title.clone(), "Fixture Band".to_string(), 30_000)];
    press(&mut app, "V");
    assert_eq!(app.notice, "Pasted 1 song");
    assert_eq!(holds(&mut app), whole);
    press(&mut app, "u");
    assert_eq!(app.notice, "Undo");
    assert!(holds(&mut app).is_empty());
    press(&mut app, "U");
    assert_eq!(app.notice, "Redo");
    assert_eq!(holds(&mut app), whole);
}
