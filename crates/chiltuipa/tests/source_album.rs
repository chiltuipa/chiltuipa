//! A record that a source found opens at once, but its songs come later (#242). The page says that it
//! waits, shows the songs by itself with the cursor on the first, and says in words when the source
//! fails. Nothing here plays a sound.
#![cfg(target_os = "linux")]


mod common;

use chiltuipa::app::{App, Item};
use common::{app, text, turn};
use ratatui::backend::TestBackend;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

/// Each test uses its own plugin id, record and playlist names: a source that answers after the test
/// has ended must not fill the next one.
fn plugin_id(tag: &str) -> String {
    format!("com.test.lateness.{tag}")
}

/// A source that finds one record and answers the question for its songs after `delay` seconds, with
/// `answer` (a JSON-RPC member: `"result":...` or `"error":...`).
fn plugin(tag: &str, delay: &str, answer: &str) -> String {
    let id = plugin_id(tag);
    let folder = chilpa_api::Chilpa::plugins_dir().join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{id}","name":"Late fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
    let script = format!(r##"#!/usr/bin/bash
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 member=''
 case "$method" in
 initialize) member='"result":{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"Late fixture"}}' ;;
 search) member='"result":{{"albums":[{{"kind":"album","ref":"album:{tag}","title":"Fixture Record {tag}","artist":"Fixture Band"}}],"playlists":[{{"kind":"playlist","ref":"playlist:{tag}","title":"Fixture List {tag}"}}]}}' ;;
 album.get|playlist.get) sleep {delay}; member='{answer}' ;;
 *) member='"result":{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,%s}}\n' "$id" "$member"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
    id
}

fn songs(tag: &str) -> String {
    format!(r#""result":{{"album":{{"kind":"album","ref":"album:{tag}","title":"Fixture Record {tag}","artist":"Fixture Band"}},"playlist":{{"kind":"playlist","ref":"playlist:{tag}","title":"Fixture List {tag}"}},"tracks":[{{"kind":"track","ref":"track:one","title":"Late Song","artist":"Fixture Band","album":"Fixture Record {tag}","duration_ms":30000}},{{"kind":"track","ref":"track:two","title":"Later Song","artist":"Fixture Band","album":"Fixture Record {tag}","duration_ms":30000}}]}}"#)
}
fn none(tag: &str) -> String {
    format!(r#""result":{{"album":{{"kind":"album","ref":"album:{tag}","title":"Fixture Record {tag}","artist":"Fixture Band"}},"tracks":[]}}"#)
}
const FAILS: &str = r#""error":{"code":-32000,"message":"the shelf is locked"}"#;

fn record(tag: &str) -> String {
    format!("Fixture Record {tag}")
}
fn list(tag: &str) -> String {
    format!("Fixture List {tag}")
}

/// One tick and one drawn frame, without waiting for what is on its way (what `settle` does).
fn settle(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    text(screen.backend())
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// The search found the record; false when the plugin sandbox is not available here.
fn found(app: &mut App, id: &str, title: &str) -> bool {
    app.api.load_plugins();
    app.api.approve_plugin(id);
    if app.api.plugins().iter().any(|p| p.id == id && p.state == "unavailable") {
        let why = app.api.plugins().iter().find(|p| p.id == id).map(|p| p.problem.clone()).unwrap_or_default();
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI: {why}");
        eprintln!("skipped: the plugin sandbox is not available here: {why}");
        return false;
    }
    for c in "/fixture\n".chars() {
        press(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    until(app, 15, "the record in the search", |s| s.contains(title));
    press(app, KeyCode::Home);
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Source { title: here, .. }) if here == title) {
            return true;
        }
        press(app, KeyCode::Down);
    }
    panic!("the record is not among the rows");
}

fn until(app: &mut App, seconds: u64, what: &str, done: impl Fn(&str) -> bool) -> String {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        let screen = settle(app, 100, 30);
        if done(&screen) {
            return screen;
        }
        assert!(Instant::now() < end, "{what} never came\n{screen}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn a_record_whose_songs_come_late_says_so_and_then_shows_them() {
    late_songs_with(KeyCode::Enter);
}

#[test]
fn the_right_arrow_opens_such_a_record_the_same_way() {
    late_songs_with(KeyCode::Right);
}

fn late_songs_with(key: KeyCode) {
    let _turn = turn();
    let tag = if key == KeyCode::Right { "right" } else { "enter" };
    let id = plugin(tag, "5", &songs(tag));
    let mut app = app(true, false);
    if !found(&mut app, &id, &record(tag)) {
        return;
    }
    press(&mut app, key);
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Album);
    // One frame right after the key, not a wait until nothing is on its way: the page says it waits for as long as the
    // source is slow, and a wait that ends first would never show it.
    let mut frame = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    frame.draw(|f| chiltuipa::ui::draw(f, &mut app)).unwrap();
    let screen = common::text(frame.backend());
    assert!(screen.contains("Reading it from Late fixture"), "the page does not say that it waits\n{screen}");
    assert!(!screen.contains("Nothing here"), "{screen}");
    // The songs come by themselves, with the cursor on the first.
    let screen = until(&mut app, 20, "the songs", |s| s.contains("Late Song"));
    assert!(screen.contains("Later Song") && !screen.contains("Reading it from"), "{screen}");
    let at = app.page().cursor;
    assert!(matches!(app.item(at), Some(Item::Track { row, .. }) if row.title == "Late Song"), "the cursor is not on the first song");
    // The page does not stamp the record as the origin of queues started later.
    assert!(app.api.browse_origin().is_none(), "the record became the origin of later queues");
}

#[test]
fn a_source_that_fails_is_named_in_words_and_the_page_is_not_empty() {
    let _turn = turn();
    let id = plugin("fail", "1", FAILS);
    let mut app = app(true, false);
    if !found(&mut app, &id, &record("fail")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    let screen = until(&mut app, 20, "the failure", |s| s.contains("Late fixture: "));
    assert!(screen.contains("Late fixture: "), "{screen}");
    assert!(!screen.contains("Nothing here") && !screen.contains("Reading it from"), "{screen}");
}

#[test]
fn a_source_with_no_songs_says_so() {
    let _turn = turn();
    let id = plugin("none", "1", &none("none"));
    let mut app = app(true, false);
    if !found(&mut app, &id, &record("none")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    let screen = until(&mut app, 20, "the answer", |s| s.contains("No songs in it"));
    assert!(screen.contains("Late fixture: No songs in it: it is empty"), "{screen}");
}

#[test]
fn a_page_the_listener_left_is_not_disturbed_when_the_songs_come() {
    let _turn = turn();
    let id = plugin("left", "2", &songs("left"));
    let mut app = app(true, false);
    if !found(&mut app, &id, &record("left")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    let before = settle(&mut app, 100, 30);
    assert!(before.contains(&record("left")), "{before}");
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        settle(&mut app, 100, 30);
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = settle(&mut app, 100, 30);
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Search);
    assert!(!after.contains("Late Song"), "the songs came onto the page the listener went to\n{after}");
    assert!(after.contains(&record("left")), "{after}");
}

#[test]
fn a_playlist_of_a_source_waits_and_then_shows_its_songs_and_says_so_to_a_screen_reader() {
    let _turn = turn();
    let id = plugin("playlist", "2", &songs("playlist"));
    let mut app = app(true, false);
    app.reader.on = true;
    if !found(&mut app, &id, &list("playlist")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Reading it from Late fixture"), "{screen}");
    let screen = until(&mut app, 20, "the songs", |s| s.contains("Late Song"));
    assert!(screen.contains("Later Song"), "{screen}");
    assert_eq!(app.notice, "2 songs", "the arrival is not said");
    let at = app.page().cursor;
    assert!(matches!(app.item(at), Some(Item::Track { row, .. }) if row.title == "Late Song"), "the cursor is not on the first song");
}

#[test]
fn a_playlist_with_a_repeated_song_shows_every_occurrence() {
    let _turn = turn();
    let tag = "repeat";
    let answer = format!(r#""result":{{"playlist":{{"kind":"playlist","ref":"playlist:{tag}","title":"Fixture List {tag}"}},"tracks":[{{"kind":"track","ref":"track:one","title":"Repeated Song","artist":"Fixture Band","album":"Fixture Record {tag}","duration_ms":30000}},{{"kind":"track","ref":"track:two","title":"Middle Song","artist":"Fixture Band","album":"Fixture Record {tag}","duration_ms":30000}},{{"kind":"track","ref":"track:one","title":"Repeated Song","artist":"Fixture Band","album":"Fixture Record {tag}","duration_ms":30000}}]}}"#);
    let id = plugin(tag, "1", &answer);
    let mut app = app(true, false);
    if !found(&mut app, &id, &list(tag)) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    until(&mut app, 20, "the songs", |s| s.contains("Repeated Song"));
    let count = app.page().rows.len();
    let titles: Vec<String> = (0..count).filter_map(|at| match app.item(at) {
        Some(Item::Track { row, .. }) => Some(row.title),
        _ => None,
    }).collect();
    assert_eq!(titles, vec!["Repeated Song", "Middle Song", "Repeated Song"]);
}

#[test]
fn a_source_that_does_not_answer_in_time_ends_in_words_not_in_waiting() {
    let _turn = turn();
    // The source answers after 8 seconds; the page gives up after 2 (Chilpa itself waits 30, and does not
    // ask at all a source that is off or not readable, which no answer would ever end).
    let id = plugin("slow", "8", &songs("slow"));
    let mut app = app(true, false);
    if !found(&mut app, &id, &record("slow")) {
        return;
    }
    app.source_patience = Duration::from_secs(2);
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Reading it from Late fixture"), "{screen}");
    let screen = until(&mut app, 6, "the end of the wait", |s| !s.contains("Reading it from"));
    assert!(screen.contains("Late fixture: It does not answer now; try again when it is back"), "{screen}");
    // The source still answers after 8 seconds. Hold this turn until that answer has landed, so it
    // cannot fill the next record.
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        settle(&mut app, 100, 30);
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn png(path: &std::path::Path, shade: u8) {
    image::RgbImage::from_pixel(64, 64, image::Rgb([shade, 40, 90])).save(path).unwrap();
}

/// What was written to the terminal, kept where the test can read it.
#[derive(Clone, Default)]
struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

type Screen = (ratatui::Terminal<ratatui::backend::CrosstermBackend<Sink>>, Sink);

/// A window on a kitty picture terminal of 129 by 29 cells of 13 by 30 pixels, the bytes it is sent kept.
#[allow(deprecated)] // the only way to give a picker a font size without asking a terminal
fn kitty_app() -> (App, Screen) {
    use chiltuipa::art::Kind;
    use ratatui_image::picker::{Picker, ProtocolType};
    let mut picker = Picker::from_fontsize(ratatui_image::FontSize::new(13, 30));
    picker.set_protocol_type(ProtocolType::Kitty);
    let terminal = chiltuipa::term::Terminal { name: "test".into(), tmux: false, colors: Some(chiltuipa::cells::Depth::True), text: None, dark: true, art: Kind::Pictures(Box::new(picker)) };
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let app = App::new(api, terminal, true);
    let sink = Sink::default();
    let backend = ratatui::backend::CrosstermBackend::new(sink.clone());
    let screen = ratatui::Terminal::with_options(backend, ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 129, 29)) }).unwrap();
    (app, (screen, sink))
}

/// What the window does between keys: a tick, and a drawn frame only when the tick said something changed.
fn between_keys(app: &mut App, screen: &mut Screen, drawn: &mut bool) {
    if app.tick() || !*drawn {
        screen.0.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        *drawn = true;
    }
}

fn sent(screen: &Screen) -> String {
    String::from_utf8_lossy(&screen.1 .0.lock().unwrap()).into_owned()
}

/// A picture of a source that arrives after the page was opened is drawn without a key (#249): the tick
/// says something changed, the frame is drawn, and the bytes of the new cover go out to a kitty terminal.
/// Chilpa serves pictures over https only, so the picture is the cover a listener chooses for the record,
/// which moves the same revision of pictures as an arriving one does.
#[test]
fn a_picture_that_arrives_late_is_sent_to_the_terminal_without_a_key() {
    let _turn = turn();
    let id = plugin("picture", "1", &songs("picture"));
    let (mut app, mut screen) = kitty_app();
    app.pictures_every = Duration::ZERO;
    if !found(&mut app, &id, &record("picture")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    let mut drawn = false;
    let end = Instant::now() + Duration::from_secs(20);
    while !sent(&screen).contains("Late Song") && Instant::now() < end {
        between_keys(&mut app, &mut screen, &mut drawn);
        std::thread::sleep(Duration::from_millis(30));
    }
    let id = app.tabs.current().id;
    assert!(id < 0, "the page is not a record of a source");
    assert!(!sent(&screen).contains("_G"), "a picture was sent before there was one");
    // What the choice itself stirs up is taken in, so that only the picture is left to tell the window.
    let dir = std::env::temp_dir().join(format!("chiltuipa-late-cover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.png");
    png(&first, 200);
    assert!(app.api.choose_album_art(id, Some(&first)));
    app.api.library_changed();
    let mark = sent(&screen).len();
    // No key from here on.
    let end = Instant::now() + Duration::from_secs(10);
    while !sent(&screen)[mark..].contains("_G") && Instant::now() < end {
        between_keys(&mut app, &mut screen, &mut drawn);
        std::thread::sleep(Duration::from_millis(30));
    }
    let after = sent(&screen);
    let new = &after[mark..];
    assert!(new.contains("_G"), "the new cover was never sent to the terminal");
    for (at, _) in new.match_indices("_G") {
        assert!(at > 0 && new.as_bytes()[at - 1] == 0x1b, "a picture command without its ESC at {at}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pictures that keep arriving are drawn at most as often as the window allows, and the one held back is
/// drawn when the time is up; the time is the test's to set.
#[test]
fn pictures_that_keep_arriving_are_drawn_at_most_four_times_a_second() {
    let _turn = turn();
    let id = plugin("keep", "1", &songs("keep"));
    let mut app = app(true, false);
    if !found(&mut app, &id, &record("keep")) {
        return;
    }
    press(&mut app, KeyCode::Enter);
    until(&mut app, 20, "the songs", |s| s.contains("Late Song"));
    let id = app.tabs.current().id;
    let dir = std::env::temp_dir().join(format!("chiltuipa-late-cover2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = (dir.join("first.png"), dir.join("second.png"));
    png(&first, 200);
    png(&second, 20);
    app.pictures_every = Duration::ZERO;
    app.pictures_tick();
    let (before, _, _) = app.beside();
    let seen = app.api.source_revisions().1;
    assert!(app.api.choose_album_art(id, Some(&first)));
    assert_ne!(app.api.source_revisions().1, seen, "the revision did not move");
    assert!(app.pictures_tick(), "a picture arrived and the window was not told to draw");
    let (after, _, _) = app.beside();
    assert!(!after.is_empty() && after != before, "the cover of the page is not the new one: {before:?} -> {after:?}");
    // The next one, while the window may not draw again: held back, then drawn once the time is up.
    app.pictures_every = Duration::from_secs(3600);
    assert!(app.api.choose_album_art(id, Some(&second)));
    assert!(!app.pictures_tick(), "drawn again before the time was up");
    app.pictures_every = Duration::ZERO;
    assert!(app.pictures_tick(), "the held back picture was never drawn");
    assert!(!app.pictures_tick(), "drawn twice for one picture");
    assert!(!app.busy(), "the fast tick is on");
    let _ = std::fs::remove_dir_all(&dir);
}
