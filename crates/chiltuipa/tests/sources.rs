//! A source that speaks the native protocol plays through the rows the
//! window of Chilpa reads, and the plugin is asked to resolve the song.
// The fixture is a shell script. The sandbox on macOS lets a plugin start its own program and no other,
// so a script cannot be a plugin there.
#![cfg(target_os = "linux")]

mod common;

use chiltuipa::app::Item;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.search";

fn plugin(url: &str) {
    let folder = chilpa_api::Chilpa::plugins_dir().join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Search fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Search fixture"}}' ;;
 search) result='{{"tracks":[{{"kind":"track","ref":"track:one","title":"Streamed Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}}],"albums":[{{"kind":"album","ref":"album:one","title":"Fixture Record","artist":"Fixture Band"}}],"playlists":[{{"kind":"playlist","ref":"playlist:one","title":"Fixture List"}}]}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"flac"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_native_source_result_is_played_through_its_plugin() {
    let root = turn().clone();
    plugin(&serve(a_wav(&root)));
    let mut app = app(true, false);
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    // Process plugins run in a sandbox that needs bubblewrap and a user that is not root.
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        let why = app.api.plugins().iter().find(|p| p.id == ID).map(|p| p.problem.clone()).unwrap_or_default();
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI: {why}");
        eprintln!("skipped: the plugin sandbox is not available here: {why}");
        return;
    }
    for c in "/fixture\n".chars() {
        let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
    settle(&mut app, 100, 30);
    let until = Instant::now() + Duration::from_secs(15);
    let mut screen = String::new();
    while !screen.contains("Streamed Song") {
        assert!(Instant::now() < until, "the result never came\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
        screen = settle(&mut app, 100, 30);
    }
    assert!(screen.contains("Fixture Band"), "{screen}");
    assert!(screen.contains("Fixture List") && screen.contains("Playlist"), "{screen}");

    // A playlist of the source opens its page.
    select(&mut app, "Fixture List");
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    settle(&mut app, 100, 30);
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Album, "a playlist did not open");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    settle(&mut app, 100, 30);
    let until = Instant::now() + Duration::from_secs(15);
    while !settle(&mut app, 100, 30).contains("Streamed Song") {
        assert!(Instant::now() < until, "the results did not come back");
        std::thread::sleep(Duration::from_millis(30));
    }

    // A song plays.
    select(&mut app, "Streamed Song");
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let until = Instant::now() + Duration::from_secs(15);
    while !app.now.playing {
        assert!(Instant::now() < until, "it never played: {:?}", app.now);
        app.tick();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(app.api.now_playing().title, "Streamed Song");
    let error = app.api.now_playing().error.clone();
    assert!(!error.contains("chilpa_resolver") && !error.contains("does not export"), "{error}");
}

/// Serves one file over HTTP, with the ranges a player asks for.
fn serve(file: std::path::PathBuf) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/song.wav", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let body = std::fs::read(file).unwrap();
        for stream in listener.incoming().flatten() {
            let body = body.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut range) = (String::new(), None);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() { break; }
                    if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
                        let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
                        range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
                    }
                    head.push_str(&line);
                }
                let mut stream = stream;
                let total = body.len();
                let (status, from, to) = match range {
                    Some((a, b)) => ("206 Partial Content", a.min(total), b.map_or(total, |b| (b + 1).min(total))),
                    None => ("200 OK", 0, total),
                };
                let slice = &body[from..to.max(from)];
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{total}\r\nConnection: close\r\n\r\n", slice.len(), to.saturating_sub(1));
                if !head.starts_with("HEAD") { let _ = stream.write_all(slice); }
            });
        }
    });
    url
}

fn a_wav(root: &std::path::Path) -> std::path::PathBuf {
    let mut found = Vec::new();
    let mut stack = vec![root.join("music")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() { stack.push(path) } else if path.extension().is_some_and(|e| e == "wav") { found.push(path) }
        }
    }
    found.sort();
    found.into_iter().next().expect("the library has a WAV file")
}

/// Moves the marker to the row with that title.
fn select(app: &mut chiltuipa::app::App, title: &str) {
    app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    for _ in 0..40 {
        let at = app.page().cursor;
        let here = match app.item(at) {
            Some(Item::Source { title, .. } | Item::Hit { title, .. }) => title,
            _ => String::new(),
        };
        if here == title {
            return;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    panic!("no row {title}");
}
