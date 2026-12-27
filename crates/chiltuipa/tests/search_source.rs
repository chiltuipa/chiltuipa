//! Where a search result comes from stands in a column of its own at the right, never cut off (#244).
#![cfg(target_os = "linux")]


mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.search";
const WIDE: [(&str, &str); 2] = [("com.test.wide", "日本語ソース"), ("com.test.emoji", "🎵 Radio")];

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
fn every_row_of_a_search_names_its_source_at_the_right_also_in_a_narrow_window() {
    let _turn = turn();
    plugin("http://127.0.0.1:9/none");
    for width in [80, 120] {
        let mut app = app(false, false);
        app.config.source = chiltuipa::config::SourceShow::Word;
        let screen = search(&mut app, "morning", width);
        if screen.is_empty() { return; }
        for title in ["Streamed Song", "Fixture Record", "Fixture List"] {
            let line = screen.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("{title} is missing\n{screen}"));
            assert!(line.trim_end().ends_with("Search fixture"), "the source is not at the right of {title} at {width}: {line:?}");
            assert_eq!(line.matches("Search fixture").count(), 1, "said twice: {line:?}");
        }
        let line = screen.lines().find(|l| l.contains("Morning Field")).unwrap_or_else(|| panic!("no library row\n{screen}"));
        assert!(line.trim_end().ends_with("library"), "{line:?}");
    }
}

/// With the cover on (the usual terminal), the source word is whole at 80 and 120 columns and a long
/// title keeps at least 10 cells and its artist at least 8 (#251).
#[test]
fn with_the_cover_on_the_word_is_whole_and_title_and_artist_keep_a_part() {
    let _turn = turn();
    plugin("http://127.0.0.1:9/none");
    for width in [80, 120] {
        let mut app = app(false, true);
        app.config.source = chiltuipa::config::SourceShow::Word;
        let screen = search(&mut app, "morning", width);
        if screen.is_empty() { return; }
        for title in ["Streamed Song", "Fixture Record", "Fixture List", "A Very Long"] {
            let line = screen.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("{title} is missing\n{screen}"));
            assert_eq!(line.matches("Search fixture").count(), 1, "the word is cut or doubled at {width}: {line:?}\n{screen}");
        }
        let line = screen.lines().find(|l| l.contains("A Very Long")).unwrap();
        assert!(line.contains("A Very Lon") && line.contains("Fixture B"), "title or artist gone at {width}: {line:?}\n{screen}");
    }
}

/// The cells of a row of the drawn window, one string for each cell (the second half of a wide letter is blank).
fn row_cells(screen: &ratatui::buffer::Buffer, y: u16) -> Vec<String> {
    (0..screen.area.width).map(|x| screen[(x, y)].symbol().to_string()).collect()
}

/// Wide (CJK) and emoji names of sources: the word of every row starts in the same cell and the row is not
/// wider than the window (the padding counts cells, not letters).
#[test]
fn wide_and_emoji_source_names_stand_in_one_column() {
    let _turn = turn();
    plugin("http://127.0.0.1:9/none");
    for (id, name) in WIDE {
        named(id, name, "http://127.0.0.1:9/none");
    }
    for width in [80u16, 120] {
        let mut app = app(false, true);
        app.config.source = chiltuipa::config::SourceShow::Word;
        app.api.load_plugins();
        for id in [ID, WIDE[0].0, WIDE[1].0] {
            app.api.approve_plugin(id);
        }
        if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
            assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
            eprintln!("skipped: the plugin sandbox is not available here");
            return;
        }
        for c in "/fixture\n".chars() {
            app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
        }
        let end = Instant::now() + Duration::from_secs(60);
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 30)).unwrap();
        // Answers of the sources come in any order: wait until all are in and the screen has stood still for a moment.
        let (mut last, mut still) = (String::new(), 0);
        loop {
            app.tick();
            screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
            let text = common::text(screen.backend());
            let whole = ["Search fixture", "日", "Radio"].iter().all(|w| text.replace(' ', "").contains(&w.replace(' ', ""))) && text.matches("Fixture Record").count() >= 3;
            still = if whole && text == last { still + 1 } else { 0 };
            last = text.clone();
            if still >= 5 { break; }
            assert!(Instant::now() < end, "no result at {width}\n{text}");
            std::thread::sleep(Duration::from_millis(30));
        }
        let buffer = screen.backend().buffer().clone();
        let mut starts = Vec::new();
        for y in 0..buffer.area.height {
            let cells = row_cells(&buffer, y);
            let line: String = cells.concat();
            if !["Streamed Song", "Fixture Record", "Fixture List"].iter().any(|w| line.contains(w)) { continue; }
            // The word is the tail of the row: the first cell from which what is left, without blanks, is a name.
            let at = ["Search fixture", "日本語ソース", "🎵 Radio"].iter().find_map(|name| {
                let want: String = name.split_whitespace().collect();
                (0..cells.len()).find(|x| cells[*x].trim() != "" && cells[*x..].concat().split_whitespace().collect::<String>() == want)
            });
            starts.push(at.unwrap_or_else(|| panic!("no source word at the end of {line:?} at {width}")));
        }
        assert!(starts.len() >= 3, "too few source rows at {width}: {starts:?}");
        assert!(starts.windows(2).all(|pair| pair[0] == pair[1]), "the word starts in different cells at {width}: {starts:?}");
    }
}
