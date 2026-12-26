//! Words before the text of a search, and a slip in a name (#266). A listener looked for a song that was not
//! in the library, with a service switched on, and typed three lines one after the other; each found nothing:
//! `/song Mississippi Queen`, `/artist mountain`, `/song : Missippi Queen`. The service of the fixture
//! behaves as the real ones do: it finds the song only for the right spelling, it answers with records by
//! cover bands before the songs, it knows no "song" or "artist" in a title, and the words of a keyword it
//! was sent come back as nothing.
#![cfg(target_os = "linux")]


mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.words";

fn plugin() {
    let folder = chilpa_api::Chilpa::plugins_dir().join(ID);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Words fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let bands = ["Karaoke Stars", "The Cover Kings", "Studio Players", "Lullaby Renditions", "Tribute Heroes", "Rock Revival"];
    let albums: Vec<String> = bands.iter().enumerate().map(|(n, b)| format!(r#"{{"kind":"album","ref":"album:{n}","title":"Mississippi Queen","artist":"{b}"}}"#)).collect();
    let track = |r: &str, t: &str, by: &str, album: &str| format!(r#"{{"kind":"track","ref":"track:{r}","title":"{t}","artist":"{by}","album":"{album}","duration_ms":30000}}"#);
    let mountain = [track("m1", "Mississippi Queen", "Mountain", "Climbing!"), track("m2", "Mississippi Queen (Album Version)", "Mountain", "The Best Of Mountain"), track("m3", "Mississippi Queen", "Mountain", "Over The Top")];
    let covers = [track("c1", "Mississippi Queen", "Hit Factory", "Hits"), track("c2", "Mississippi Queen", "Bar Band", "Live Hits")];
    let band = |n: usize| track(&format!("q{n}"), ["Bohemian Rhapsody", "Under Pressure", "We Will Rock You", "Radio Ga Ga", "Killer Queen", "Somebody to Love"][n], "Queen", "Greatest Hits");
    // "mississippi queen": the records of cover bands first, then the songs.
    let right = format!(r#"{{"albums":[{}],"tracks":[{},{},{}]}}"#, albums.join(","), covers.join(","), mountain[0], mountain[1].clone() + "," + &mountain[2]);
    // "queen" (a slip mended by dropping the misspelt word): the band's songs, and the one that was meant seventh.
    let queen = format!(r#"{{"artists":[{{"kind":"artist","ref":"artist:q","title":"Queen"}}],"albums":[],"tracks":[{},{},{},{},{},{},{}]}}"#, band(0), band(1), band(2), band(3), band(4), band(5), mountain[0]);
    let artists = format!(r#"{{"artists":[{{"kind":"artist","ref":"artist:g","title":"The Mountain Goats"}},{{"kind":"artist","ref":"artist:m","title":"Mountain"}}],"albums":[],"tracks":[{},{}]}}"#, track("g1", "No Children", "The Mountain Goats", "Sunset Tree"), track("n1", "Nantucket Sleighride", "Mountain", "Nantucket Sleighride"));
    let song2 = format!(r#"{{"albums":[],"tracks":[{}]}}"#, track("b1", "Song 2", "Blur", "Blur"));
    let year = r#"{"albums":[{"kind":"album","ref":"album:y","title":"Album of the Year","artist":"Faith No More"}],"tracks":[]}"#;
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Words fixture"}}' ;;
 search)
  text=$(printf '%s' "$line" | sed -E 's/.*"text":"([^"]*)".*/\1/' | tr 'A-Z' 'a-z')
  case "$text" in
   "mississippi queen") result='{right}' ;;
   "queen") result='{queen}' ;;
   "mountain") result='{artists}' ;;
   "song 2") result='{song2}' ;;
   "album of the year") result='{year}' ;;
   *) result='{{"albums":[],"tracks":[]}}' ;;
  esac ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn ready(app: &mut chiltuipa::app::App) -> bool {
    app.api.load_plugins();
    app.api.approve_plugin(ID);
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return false;
    }
    true
}

fn type_line(app: &mut chiltuipa::app::App, text: &str) {
    for c in format!("/{text}\n").chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

/// Types the line and waits until the screen holds `until` (and, when given, `and`).
fn search(app: &mut chiltuipa::app::App, text: &str, until: &str) -> String {
    type_line(app, text);
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        let screen = settle(app, 110, 40);
        if screen.contains(until) { return screen; }
        assert!(Instant::now() < end, "no \"{until}\" for {text:?}\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn first_row_with(screen: &str, word: &str) -> Option<usize> {
    screen.lines().position(|l| l.contains(word))
}

fn mountains_song(screen: &str) -> bool {
    screen.lines().any(|l| l.contains("Mississippi Queen") && l.contains("Mountain"))
}

#[test]
fn the_three_lines_the_listener_typed_each_lead_to_the_song() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    if !ready(&mut app) { return }
    // 1. A keyword without a colon: the service gets "Mississippi Queen", not "song Mississippi Queen".
    let screen = search(&mut app, "song Mississippi Queen", "Top result");
    assert!(mountains_song(&screen), "{screen}");
    let (top, songs) = (first_row_with(&screen, "Top result").unwrap(), first_row_with(&screen, "Songs"));
    assert!(screen.lines().nth(top + 1).is_some_and(|l| l.contains("Mountain")), "the song of Mountain is the best result\n{screen}");
    assert!(songs.is_some_and(|s| first_row_with(&screen, "Albums").is_none_or(|a| s < a)), "songs before records\n{screen}");
    // 2. The artist alone: the artist first, and the artist's songs; the namesake band after.
    let screen = search(&mut app, "artist mountain", "Nantucket Sleighride");
    let (mountain, goats) = (screen.lines().position(|l| l.trim_start().trim_start_matches("▶ ").trim() == "Mountain" || l.contains("Mountain  ")), first_row_with(&screen, "The Mountain Goats"));
    assert!(mountain.is_some() && goats.is_some() && mountain < goats, "Mountain before The Mountain Goats\n{screen}");
    // 3. A slip, with a colon and blanks on both sides: it says what it showed.
    let screen = search(&mut app, "song : Missippi Queen", "Showing Mississippi Queen");
    assert!(screen.contains("Nothing for Missippi Queen. Showing Mississippi Queen"), "{screen}");
    assert!(mountains_song(&screen), "the song is on the page, found by nearness among what the second try returned\n{screen}");
}

#[test]
fn a_title_that_begins_like_a_keyword_is_still_found() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    if !ready(&mut app) { return }
    let screen = search(&mut app, "Song 2", "Blur");
    assert!(screen.contains("Song 2"), "{screen}");
    let screen = search(&mut app, "Album of the Year", "Faith No More");
    assert!(screen.contains("Album of the Year"), "{screen}");
}

fn keys(app: &mut chiltuipa::app::App, text: &str) {
    for c in text.chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

#[test]
fn two_search_tabs_with_keywords_keep_their_own_rows() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    if !ready(&mut app) { return }
    let first = search(&mut app, "song Mississippi Queen", "Top result");
    assert!(mountains_song(&first), "{first}");
    keys(&mut app, "gt");
    let second = search(&mut app, "artist mountain", "Nantucket Sleighride");
    assert!(!second.contains("Top result") || !mountains_song(&second) || second.contains("Nantucket"), "{second}");
    keys(&mut app, "gT");
    let back = settle(&mut app, 110, 40);
    assert!(mountains_song(&back) && !back.contains("Nantucket Sleighride"), "the first tab kept its own rows\n{back}");
}

#[test]
fn the_line_under_the_field_names_the_words_and_tab_completes_them() {
    let _turn = turn();
    let mut app = app(false, false);
    keys(&mut app, "/");
    let screen = settle(&mut app, 110, 40);
    assert!(screen.contains("artist:") && screen.contains("song:") && screen.contains("album:"), "the line names the words\n{screen}");
    keys(&mut app, "art");
    app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    let screen = settle(&mut app, 110, 40);
    assert!(screen.contains(":search artist:"), "Tab completed the word\n{screen}");
}

#[test]
fn the_question_mark_lists_the_words_before_a_search() {
    let _turn = turn();
    let mut app = app(false, false);
    keys(&mut app, "?");
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
    let screen = settle(&mut app, 120, 50);
    assert!(screen.contains("Words before a search") || screen.contains("Narrow it: artist:"), "{screen}");
}

#[test]
fn the_name_of_a_source_at_the_beginning_searches_that_source_for_the_words_after_it() {
    let _turn = turn();
    plugin();
    let mut app = app(false, false);
    if !ready(&mut app) { return }
    let screen = search(&mut app, "Words: Mississippi Queen", "Top result");
    assert!(mountains_song(&screen), "{screen}");
}
