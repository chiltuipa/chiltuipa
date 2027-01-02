//! The sign in front of a search row that says where it comes from (#244): letters where no picture can
//! be drawn, the service's own icon where one can, the word only when asked for or read by a screen reader.
#![cfg(target_os = "linux")]


mod common;

use chiltuipa::config::{Config, SourceShow};
use chiltuipa::source_icon::Icons;
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Buffer, layout::Rect};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const ID: &str = "com.test.search";
const PNG: &str = "com.test.png";
const SVG: &str = "com.test.svg";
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
 case "$method" in
 initialize) result='{{"protocol":1,"capabilities":{{"search":true,"pages":true,"audio":true}},"name":"{name}"}}' ;;
 search) result='{{"tracks":[{{"kind":"track","ref":"track:one","title":"Streamed Song","artist":"Morning Band","album":"Fixture Record","duration_ms":30000}},{{"kind":"track","ref":"track:long","title":"A Very Long Streamed Song Title That Goes On And On Past Any Sensible Width","artist":"Morning Band With A Long Name Too","album":"Fixture Record","duration_ms":30000}}],"albums":[{{"kind":"album","ref":"album:one","title":"Fixture Record","artist":"Morning Band"}}],"playlists":[{{"kind":"playlist","ref":"playlist:one","title":"Morning List"}}]}}' ;;
 track.resolve) result='{{"url":"{url}","format":{{"codec":"flac"}}}}' ;;
 *) result='{{}}' ;;
 esac
 printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$result"
done
"##);
    std::fs::write(folder.join("plugin"), script).unwrap();
    std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}



fn text_of(buffer: &Buffer) -> String {
    (0..buffer.area.height).map(|y| cells(buffer, y).concat() + "\n").collect()
}

/// Whether the cover (drawn in block characters in these tests) stands beside the list.
fn cover_present(buffer: &Buffer) -> bool {
    let blocks = |c: char| matches!(c as u32, 0x2580..=0x259F | 0x1FB00..=0x1FBFF | 0x1CC00..=0x1CEBF);
    (2..buffer.area.height).map(|y| cells(buffer, y)[usize::from(buffer.area.width) * 2 / 3..].concat().chars().filter(|c| blocks(*c)).count()).sum::<usize>() > 20
}

fn type_text(app: &mut chiltuipa::app::App, text: &str) {
    for c in text.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

/// The search page for "morning" with the fixture sources at `width`; None where the plugin sandbox is missing.
fn searched(app: &mut chiltuipa::app::App, width: u16) -> Option<Buffer> {
    app.api.load_plugins();
    for id in [ID, PNG, SVG, WIDE[0].0, WIDE[1].0] { app.api.approve_plugin(id); }
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        eprintln!("skipped: the plugin sandbox is not available here");
        return None;
    }
    type_text(app, "/morning\n");
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let screen = redraw(app, width);
        let text = text_of(&screen);
        if text.contains("Streamed Song") && text.contains("Fixture Record") {
            // The search page shows five rows of a group and "All songs (13)" opens the rest (#272): these tests
            // look at every row of the services, so the groups are opened first.
            while let Some(at) = match &app.page().rows { chiltuipa::app::Rows::Mixed(items) => items.iter().position(|i| matches!(i, chiltuipa::app::Item::More { .. })), _ => None } {
                app.page().cursor = at;
                type_text(app, "\n");
                redraw(app, width);
            }
            // The cursor goes back to the first row, as the tests were written for.
            app.page().cursor = 1;
            let screen = redraw(app, width);
            if text_of(&screen).matches("Streamed Song").count() >= 3 { return Some(screen); }
        }
        assert!(Instant::now() < end, "no result at {width}\n{text}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn redraw(app: &mut chiltuipa::app::App, width: u16) -> Buffer {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, 50)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    screen.backend().buffer().clone()
}

/// The screen once the cover is on it, or the last one after 20 seconds: on a busy machine the picture is read later than the rows.
fn with_cover(app: &mut chiltuipa::app::App, width: u16) -> Buffer {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let screen = redraw(app, width);
        if cover_present(&screen) || Instant::now() > end { return screen; }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn cells(buffer: &Buffer, y: u16) -> Vec<String> {
    (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
}

/// Rows with a title: (the sign in the two cells before it, whether the title starts at the sixth cell, the line).
fn rows(buffer: &Buffer) -> Vec<(String, bool, String)> {
    let mut out = Vec::new();
    for y in 0..buffer.area.height {
        let c = cells(buffer, y);
        let line = c.concat();
        if line.contains(" · WAV") { continue; }
        // The title under the cover is no row of the list.
        if c[..c.len() / 2].concat().trim().is_empty() { continue; }
        for title in ["A Very Long", "Streamed Song", "Fixture Record", "Morning List", "Morning Field"] {
            if line.contains(title) {
                out.push((format!("{}{}", c[2], c[3]).trim().to_string(), c[4].trim().is_empty() && c[5..].concat().trim_start().starts_with(title) && c[5].trim() != "", line.clone()));
                break;
            }
        }
    }
    out
}

fn fixtures() {
    plugin("http://127.0.0.1:9/none");
    named(PNG, "Png Service", "http://127.0.0.1:9/none");
    named(SVG, "Svg Service", "http://127.0.0.1:9/none");
    for (id, name) in WIDE { named(id, name, "http://127.0.0.1:9/none"); }
}

#[test]
fn letters_stand_straight_in_front_of_every_row_at_60_80_and_129_columns() {
    let _turn = turn();
    fixtures();
    for width in [60u16, 80, 129] {
        let mut app = app(false, false);
        app.config.source = SourceShow::Icon;
        let Some(screen) = searched(&mut app, width) else { return };
        let found = rows(&screen);
        assert!(found.len() >= 5, "too few rows at {width}: {found:?}");
        let mut signs = std::collections::BTreeMap::new();
        for (sign, straight, line) in &found {
            assert!(!sign.is_empty() && *straight, "no sign or crooked title at {width}: {line:?}");
            assert!(!line.contains("[Search fixture]"), "{line:?}");
        }
        for (sign, _, line) in &found {
            for name in ["Search fixture", "Png Service", "Svg Service"] {
                if line.contains(name) { signs.insert(name.to_string(), sign.clone()); }
            }
        }
        let library = found.iter().find(|r| r.2.contains("Morning Field")).unwrap().0.clone();
        assert_eq!(library, "L", "the library's own sign at {width}");
        let mut seen: Vec<&String> = found.iter().map(|r| &r.0).collect();
        seen.sort();
        seen.dedup();
        // Each source of the fixture has one sign, and no two sources share it.
        let by_row: std::collections::BTreeSet<_> = found.iter().filter(|r| r.2.contains("Streamed Song") || r.2.contains("Morning List")).map(|r| r.0.clone()).collect();
        assert!(!by_row.contains(&library) && !by_row.is_empty(), "{found:?}");
        // The word is no column any more: no row ends with a source's name.
        for (_, _, line) in &found {
            assert!(!line.trim_end().ends_with("library") && !line.trim_end().ends_with("Search fixture"), "a word column at {width}: {line:?}");
        }
    }
}

#[test]
fn the_three_ways_at_80_and_129_columns_switched_while_the_page_is_open_and_kept() {
    let _turn = turn();
    fixtures();
    for width in [80u16, 129] {
        let mut app = app(false, true);
        if searched(&mut app, width).is_none() { return; }
        // The default: icon, and the cover is there at every width.
        let screen = with_cover(&mut app, width);
        let text = text_of(&screen);
        assert!(rows(&screen).iter().all(|r| r.1), "{text}");
        assert!(cover_present(&screen), "the cover is gone at {width}\n{text}");
        type_text(&mut app, ":source word\n");
        let screen = if width >= 100 { with_cover(&mut app, width) } else { redraw(&mut app, width) };
        let text = text_of(&screen);
        let line: String = text.lines().find(|l| l.contains("Morning List")).unwrap().chars().filter(|c| *c != ' ').collect();
        assert!(["Searchfixture", "PngService", "SvgService", "ソース", "Radio"].iter().any(|n| line.contains(n)), "word mode at {width}: {line:?}");
        assert_eq!(Config::load().source, SourceShow::Word, "not kept");
        assert_eq!(cover_present(&screen), width >= 100, "the rule of the word column for narrow windows at {width}\n{text}");
        type_text(&mut app, ":source off\n");
        let screen = with_cover(&mut app, width);
        let text = text_of(&screen);
        let line: String = text.lines().find(|l| l.contains("Morning List")).unwrap().chars().filter(|c| *c != ' ').collect();
        assert!(!["Searchfixture", "PngService", "SvgService", "ソース", "Radio"].iter().any(|n| line.contains(n)), "off mode at {width}: {line:?}");
        assert!(cover_present(&screen), "no cover in off mode at {width}\n{text}");
        assert_eq!(Config::load().source, SourceShow::Off);
        type_text(&mut app, ":source icon\n");
        let screen = redraw(&mut app, width);
        assert!(rows(&screen).iter().all(|r| r.1));
        assert_eq!(Config::load().source, SourceShow::Icon);
        type_text(&mut app, ":source nonsense\n");
        assert_eq!(Config::load().source, SourceShow::Icon, "a bad word changes nothing");
    }
}

#[test]
fn a_screen_reader_gets_the_word_once_per_row_in_all_three_ways() {
    let _turn = turn();
    fixtures();
    for show in SourceShow::ALL {
        let mut app = app(false, false);
        app.config.source = show;
        app.reader = chiltuipa::reader::Reader::new(chiltuipa::reader::Wanted::On);
        let Some(screen) = searched(&mut app, 100) else { return };
        let text = text_of(&screen);
        for title in ["Streamed Song", "Fixture Record", "Morning List"] {
            let line = text.lines().find(|l| l.contains(title)).unwrap();
            let flat: String = line.split_whitespace().collect();
            let words = ["Searchfixture", "PngService", "SvgService", "日本語ソース", "🎵Radio"];
            assert!(words.iter().any(|w| flat.ends_with(w)) && words.iter().map(|w| flat.matches(w).count()).sum::<usize>() == 1, "{show:?}: {line:?}");
        }
    }
}

#[test]
fn the_sign_has_a_line_in_the_keys_sheet_and_the_command_is_completed() {
    let _turn = turn();
    fixtures();
    let mut app = app(false, false);
    let Some(_) = searched(&mut app, 100) else { return };
    type_text(&mut app, "?");
    let sheet = app.sheet.as_ref().expect("the keys sheet");
    assert!(sheet.lines.iter().any(|(key, _)| key == "Sign before a title"), "{:?}", sheet.lines.len());
    type_text(&mut app, "\x1b");
    type_text(&mut app, ":source i");
    app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    let command = app.command.as_ref().expect("the command line");
    assert_eq!(command.text, "source icon", "no completion: {:?} {:?}", command.text, command.choices);
}

fn kitty() -> chiltuipa::art::Kind {
    #[allow(deprecated)]
    let mut picker = ratatui_image::picker::Picker::from_fontsize(ratatui_image::FontSize::new(13, 30));
    picker.set_protocol_type(ratatui_image::picker::ProtocolType::Kitty);
    chiltuipa::art::Kind::Pictures(Box::new(picker))
}

fn png(path: &std::path::Path, colour: [u8; 4]) {
    image::RgbaImage::from_pixel(64, 64, image::Rgba(colour)).save(path).unwrap();
}

fn address(path: &std::path::Path, query: &str) -> String {
    format!("{}{}", url::Url::from_file_path(path).unwrap(), query)
}

fn uploads(buffer: &Buffer) -> usize {
    buffer.content().iter().map(|c| c.symbol().matches("a=T").count()).sum::<usize>()
}

#[test]
fn each_icon_is_sent_once_whatever_the_rows_scrolled() {
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-icons-{}", std::process::id())));
    let (a, b) = (dir.join("a.png"), dir.join("b.svg"));
    png(&a, [200, 20, 20, 255]);
    std::fs::write(&b, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="#0a0"/></svg>"##).unwrap();
    let urls = [address(&a, ""), address(&b, "?monochrome=1"), chiltuipa::source_icon::LIBRARY.to_string()];
    let kind = kitty();
    let mut icons = Icons::default();
    let mut sent = 0;
    for step in 0..100u16 {
        icons.begin(Rect::new(0, 0, 30, 40), 0);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 30, 40));
        for row in 0..40u16 {
            assert!(icons.draw(&kind, &urls[((row + step) % 3) as usize], [200, 200, 200], [0, 0, 0], Rect::new(2, row, 2, 1), &mut buffer), "row {row} has no picture");
        }
        finish(&mut icons, &mut buffer);
        sent += uploads(&buffer);
    }
    assert_eq!(icons.uploads, 3, "pictures made");
    assert_eq!(sent, 3, "pictures sent to the terminal while 100 steps of 40 rows were drawn");
}

#[test]
fn a_broken_huge_or_missing_icon_gives_no_picture_and_the_program_goes_on() {
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-icons-bad-{}", std::process::id())));
    let kind = kitty();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 2));
    let mut drew = |path: &std::path::Path| Icons::default().draw(&kind, &address(path, ""), [1, 2, 3], [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer);
    // The controls: the same kinds of file, whole, do draw. So each refusal below is the file's, not a missing reader.
    let (good_png, good_svg) = (dir.join("good.png"), dir.join("good.svg"));
    png(&good_png, [200, 20, 20, 255]);
    std::fs::write(&good_svg, r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect width="5" height="5" fill="#000"/></svg>"##).unwrap();
    assert!(drew(&good_png) && drew(&good_svg), "the control icons do not draw");
    // Too long a file: a real png padded past the size limit with noise in a text chunk's place (still a valid png).
    let noisy = dir.join("noisy.png");
    let mut noise = image::RgbaImage::new(400, 400);
    let mut seed = 7u32;
    for p in noise.pixels_mut() { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); p.0 = seed.to_be_bytes(); }
    noise.save(&noisy).unwrap();
    assert!(std::fs::metadata(&noisy).unwrap().len() > chiltuipa::source_icon::MOST_BYTES, "the fixture is not long enough");
    let small = dir.join("small-noise.png");
    image::RgbaImage::from_fn(16, 16, |x, y| image::Rgba([(x * 15) as u8, (y * 15) as u8, 99, 255])).save(&small).unwrap();
    assert!(drew(&small) && !drew(&noisy), "the size limit");
    // A picture of the right kind whose bytes are not.
    let (broken, broken_svg) = (dir.join("broken.png"), dir.join("broken.svg"));
    std::fs::write(&broken, b"not a png at all").unwrap();
    std::fs::write(&broken_svg, "<svg><").unwrap();
    assert!(!drew(&broken) && !drew(&broken_svg), "broken bytes gave a picture");
    // The same png under another name is no icon; an svg that claims a huge size is none, a small one is.
    let (wrong, bomb) = (dir.join("x.gif"), dir.join("big.svg"));
    std::fs::copy(&good_png, &wrong).unwrap();
    std::fs::write(&bomb, r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"><rect width="5" height="5"/></svg>"#).unwrap();
    assert!(!drew(&wrong), "a gif name gave a picture");
    assert!(!drew(&bomb), "a 100000 pixel svg gave a picture");
    assert!(!drew(&dir.join("missing.png")));
    // A png whose header claims more than the limit, cut off after the header.
    let claims = dir.join("claims.png");
    std::fs::write(&claims, [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0x20, 0, 0, 0, 0x20, 0, 8, 6, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    assert!(!drew(&claims));
    let mut icons = Icons::default();
    assert!(!icons.draw(&kind, "https://example.com/i.png", [1, 2, 3], [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer), "a network address");
    assert!(!icons.draw(&kind, "", [1, 2, 3], [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer));
    assert_eq!(icons.uploads, 0);
    // A terminal that draws no pictures gets none.
    assert!(!Icons::default().draw(&chiltuipa::art::Kind::Off, chiltuipa::source_icon::LIBRARY, [1, 2, 3], [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer));
}

/// A panic inside the picture code is caught: letters, and the program goes on.
#[test]
fn a_panic_while_making_an_icon_gives_no_picture_and_no_noise() {
    assert!(chiltuipa::source_icon::guarded::<u8>(|| panic!("a parser gone wrong")).is_none());
    assert!(chiltuipa::source_icon::guarded(|| Some(3u8)) == Some(3));
    assert!(!chiltuipa::source_icon::making(), "still inside the making after the panic");
}


/// What the terminal is sent for the icon at `address`, without the picture's number.
fn payload(address: &str) -> String {
    let mut icons = Icons::default();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 2));
    icons.begin(Rect::new(0, 0, 10, 2), 0);
    assert!(icons.draw(&kitty(), address, [1, 2, 3], [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer), "{address} gave no picture");
    finish(&mut icons, &mut buffer);
    let text = buffer[(0, 0)].symbol().split(PLACEHOLDER).next().unwrap_or_default().to_string();
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("i=") {
        out += &rest[..at + 2];
        rest = rest[at + 2..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out + rest
}

#[test]
fn an_svg_cannot_read_a_file_or_draw_text() {
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-icons-svg-{}", std::process::id())));
    let secret = dir.join("other.png");
    png(&secret, [255, 0, 0, 255]);
    let leak = dir.join("leak.svg");
    std::fs::write(&leak, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><rect width="10" height="10" fill="none"/><image xlink:href="{}" width="10" height="10"/><text x="1" y="8" font-size="8">Q</text></svg>"#, secret.display())).unwrap();
    let empty = dir.join("empty.svg");
    std::fs::write(&empty, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="none"/></svg>"#).unwrap();
    // The control: a picture that does draw something is a different one.
    let drawn = dir.join("drawn.svg");
    std::fs::write(&drawn, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#f00"/></svg>"##).unwrap();
    assert_ne!(payload(&address(&drawn, "")), payload(&address(&empty, "")), "the control cannot tell a picture from an empty one");
    // The leaking svg is the empty one: the file and the text are not drawn.
    assert!(payload(&address(&leak, "")) == payload(&address(&empty, "")), "the svg drew what is inside it");
}


// ---- the real page in a terminal that draws kitty pictures, read on the bytes it is sent ----

const PLACEHOLDER: char = '\u{10EEEE}';

#[derive(Clone, Default)]
struct Wire(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Wire {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.lock().unwrap().extend_from_slice(b); Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

impl Wire {
    fn take(&self) -> String { String::from_utf8_lossy(&std::mem::take(&mut *self.0.lock().unwrap())).into_owned() }
}

type Screen = ratatui::Terminal<ratatui::backend::CrosstermBackend<Wire>>;

fn screen(wire: &Wire, width: u16, height: u16) -> Screen {
    ratatui::Terminal::with_options(ratatui::backend::CrosstermBackend::new(wire.clone()), ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(Rect::new(0, 0, width, height)) }).unwrap()
}

fn kitty_app() -> chiltuipa::app::App {
    let mut terminal = common::terminal(true, false);
    terminal.art = kitty();
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    chiltuipa::app::App::new(api, terminal, true)
}

fn frame(app: &mut chiltuipa::app::App, term: &mut Screen, wire: &Wire) -> String {
    app.tick();
    term.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
    let bytes = wire.take();
    well_formed(&bytes);
    bytes
}

/// Every graphics sequence has its escape at both ends, and no picture data stands outside one (the first version
/// lost the escapes and put 4096 letters of picture on the page). Checked on every frame of every page test.
fn well_formed(stream: &str) {
    let mut outside = String::new();
    let mut rest = stream;
    while let Some(at) = rest.find("_G") {
        assert!(rest[..at].ends_with('\x1b'), "a graphics sequence without its escape: {:?}", &rest[at.saturating_sub(20)..(at + 40).min(rest.len())]);
        outside += &rest[..at - 1];
        let end = rest[at..].find("\x1b\\").unwrap_or_else(|| panic!("a graphics sequence that does not end"));
        rest = &rest[at + end + 2..];
    }
    outside += rest;
    let mut run = 0;
    for c in outside.chars() {
        run = if c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=' { run + 1 } else { 0 };
        assert!(run < 200, "picture data outside a graphics sequence");
    }
}

/// Icons sent (two cells by one); a cover is a picture too and comes when it is ready.
fn sent(stream: &str) -> usize { stream.matches("a=T").count() - stream.split("a=T").skip(1).filter(|s| !s.split(';').next().unwrap_or_default().contains("c=2,r=1")).count() }

/// Draws until the library's results (and so their house icon) are on the page; returns what was written.
fn until_icons(app: &mut chiltuipa::app::App, term: &mut Screen, wire: &Wire) -> String {
    let end = Instant::now() + Duration::from_secs(20);
    let mut all = String::new();
    loop {
        all += &frame(app, term, wire);
        if all.contains(PLACEHOLDER) { return all; }
        assert!(Instant::now() < end, "no icon on the page");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Where the picture is sent: before the first placeholder, once for each icon on the page.
fn first_send(stream: &str) -> bool {
    stream.find("a=T").zip(stream.find(PLACEHOLDER)).is_some_and(|(send, cell)| send < cell)
}

#[test]
fn the_page_sends_each_icon_once_and_again_after_the_terminal_forgot() {
    let _turn = turn();
    fixtures();
    for width in [80u16, 129] {
        let wire = Wire::default();
        let mut term = screen(&wire, width, 30);
        let mut app = kitty_app();
        type_text(&mut app, "/morning\n");
        let first = until_icons(&mut app, &mut term, &wire);
        assert!(sent(&first) >= 1 && first_send(&first), "the house is not sent before its first cell at {width}");
        // Quiet frames and a scroll send nothing again.
        let quiet: String = (0..5).map(|_| frame(&mut app, &mut term, &wire)).collect();
        assert_eq!(sent(&quiet), 0, "an icon sent again for nothing at {width}");
        // A new theme: the terminal is told to forget; the picture must come again.
        type_text(&mut app, ":theme light\n");
        let themed: String = (0..3).map(|_| frame(&mut app, &mut term, &wire)).collect();
        assert!(sent(&themed) >= 1 && first_send(&themed), "no picture after :theme at {width}");
        type_text(&mut app, ":theme dark\n");
        let _: String = (0..3).map(|_| frame(&mut app, &mut term, &wire)).collect();
        type_text(&mut app, ":theme high-contrast\n");
        let same_colour: String = (0..3).map(|_| frame(&mut app, &mut term, &wire)).collect();
        assert!(sent(&same_colour) >= 1, "no picture after :theme to the same ink at {width}");
        // The big cover is sent anew (another cover, another cell size): the icons come with it.
        let kind = app.gallery.kind().clone();
        app.gallery.renew(kind);
        let renewed: String = (0..3).map(|_| frame(&mut app, &mut term, &wire)).collect();
        assert!(sent(&renewed) >= 1, "no picture after the cover was sent anew at {width}");
        // A resize: a screen of another size is a terminal that has to be told again.
        let mut other = screen(&wire, width - 10, 28);
        let resized: String = (0..3).map(|_| frame(&mut app, &mut other, &wire)).collect();
        assert!(sent(&resized) >= 1 && first_send(&resized), "no picture after a resize at {width}");
    }
}

#[test]
fn an_icon_under_a_menu_is_sent_when_the_menu_is_gone() {
    let _turn = turn();
    fixtures();
    let wire = Wire::default();
    let mut term = screen(&wire, 50, 10);
    let mut app = kitty_app();
    // The keys sheet is open while the results arrive and covers the whole small page.
    type_text(&mut app, "/morning");
    type_text(&mut app, "\n");
    type_text(&mut app, "?");
    let mut covered = String::new();
    for _ in 0..40 {
        covered += &frame(&mut app, &mut term, &wire);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(app.sheet.is_some(), "the sheet is not open");
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let mut shown = String::new();
    for _ in 0..3 { shown += &frame(&mut app, &mut term, &wire); }
    assert!(!covered.contains(PLACEHOLDER), "the sheet leaves an icon showing; nothing is tested");
    assert!(shown.contains(PLACEHOLDER), "no icon on the page after the sheet closed");
    assert!(sent(&shown) >= 1 && first_send(&shown), "the icon was not sent when it came into view");
}

#[test]
fn an_icon_whose_cell_is_covered_waits_and_is_sent_with_the_frame_that_shows_it() {
    let kind = kitty();
    let mut icons = Icons::default();
    let area = Rect::new(0, 0, 10, 3);
    let covered = |icons: &mut Icons, cover: bool| {
        icons.begin(area, 0);
        let mut buffer = Buffer::empty(area);
        assert!(icons.draw(&kind, chiltuipa::source_icon::LIBRARY, [200, 200, 200], [0, 0, 0], Rect::new(2, 1, 2, 1), &mut buffer));
        if cover { for x in 0..10 { buffer[(x, 1)].set_symbol("x"); } }
        finish(icons, &mut buffer);
        uploads(&buffer)
    };
    assert_eq!(covered(&mut icons, true), 0, "sent into a cell that a menu covered");
    assert_eq!(covered(&mut icons, false), 1, "not sent when it came into view");
    assert_eq!(covered(&mut icons, false), 0, "sent twice");
    icons.forget();
    assert_eq!(covered(&mut icons, false), 1, "not sent after the terminal forgot");
}

fn plugin_icons() {
    let dir = chilpa_api::Chilpa::plugins_dir().join(".icons");
    std::fs::create_dir_all(&dir).unwrap();
    png(&dir.join(format!("{PNG}.png")), [200, 30, 30, 255]);
    std::fs::write(dir.join(format!("{SVG}.svg")), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="#2a2"/></svg>"##).unwrap();
    // A service whose icon is broken keeps its letter.
    std::fs::write(dir.join(format!("{}.png", WIDE[0].0)), b"not a png").unwrap();
}

/// The real search page in a kitty terminal, with a png, an svg, a broken icon and the library's house: where the pictures stand.
#[test]
fn the_real_page_puts_each_picture_in_front_of_its_title_at_80_and_129_columns() {
    let _turn = turn();
    fixtures();
    plugin_icons();
    for width in [80u16, 129] {
        let mut app = kitty_app();
        let Some(mut screen) = searched(&mut app, width) else { return };
        for _ in 0..60 {
            let n: std::collections::BTreeSet<_> = (0..screen.area.height).filter(|y| screen[(2, *y)].symbol().contains(PLACEHOLDER)).map(|y| format!("{:?}", screen[(2, y)].fg)).collect();
            if n.len() >= 3 && (0..screen.area.height).any(|y| screen[(2, y)].symbol() == "日") { break; }
            std::thread::sleep(Duration::from_millis(50));
            screen = redraw(&mut app, width);
        }
        let found = rows(&screen);
        assert!(found.len() >= 5, "{found:?}");
        let mut ids = std::collections::BTreeSet::new();
        let (mut with_picture, mut with_letters) = (0, 0);
        for y in 0..screen.area.height {
            let line: String = cells(&screen, y).concat();
            if !["Streamed Song", "Fixture Record", "Morning List", "Morning Field"].iter().any(|t| line.contains(t)) || line.contains(" · WAV") || cells(&screen, y)[..usize::from(width) / 2].concat().trim().is_empty() { continue; }
            let (a, b) = (&screen[(2, y)], &screen[(3, y)]);
            let title = cells(&screen, y)[5..].concat();
            assert!(title.trim_start().starts_with(['S', 'F', 'M', 'A']), "the title does not start at the sixth cell at {width}: {line:?}");
            if a.symbol().contains(PLACEHOLDER) {
                assert!(b.symbol().contains(PLACEHOLDER), "half a picture at {width}: {line:?}");
                ids.insert(format!("{:?}", a.fg));
                with_picture += 1;
            } else {
                assert!(!a.symbol().trim().is_empty(), "a row without a sign at {width}: {line:?}");
                with_letters += 1;
            }
        }
        assert!(ids.len() >= 3, "pictures of {} icons at {width}, wanted the house, the png and the svg: {ids:?}", ids.len());
        assert!(with_picture >= 3 && with_letters >= 1, "{with_picture} rows with a picture and {with_letters} with letters at {width}");
        assert!((0..screen.area.height).any(|y| screen[(2, y)].symbol() == "日"), "the service with the broken icon lost its letter at {width}");
    }
}

/// The bytes of the real page: each picture sent once, a step of `j` sends no picture, and costs what the word page costs.
#[test]
fn the_real_page_sends_four_pictures_once_and_a_step_costs_little() {
    let _turn = turn();
    fixtures();
    plugin_icons();
    let wire = Wire::default();
    let mut term = screen(&wire, 129, 50);
    let mut app = kitty_app();
    app.api.load_plugins();
    for id in [ID, PNG, SVG, WIDE[0].0, WIDE[1].0] { app.api.approve_plugin(id); }
    if app.api.plugins().iter().any(|p| p.id == ID && p.state == "unavailable") {
        assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI");
        return;
    }
    type_text(&mut app, "/morning\n");
    let end = Instant::now() + Duration::from_secs(20);
    let mut all = String::new();
    while sent(&all) < 4 {
        all += &frame(&mut app, &mut term, &wire);
        assert!(Instant::now() < end, "the four pictures were not sent: {}", sent(&all));
        std::thread::sleep(Duration::from_millis(30));
    }
    // Let what fills in by itself (the line of the player, the cover of the bar) come first, so that the steps below
    // measure the steps and not the late arrivals under a loaded machine.
    for _ in 0..10 { all += &frame(&mut app, &mut term, &wire); std::thread::sleep(Duration::from_millis(30)); }
    assert_eq!(sent(&all), 4, "the house, the radio, the png and the svg are sent once each, the broken icon not at all: {}", sent(&all));
    let step = |app: &mut chiltuipa::app::App, term: &mut Screen| -> (usize, usize) {
        let mut total = (0, 0);
        for _ in 0..6 {
            type_text(app, "j");
            let bytes = frame(app, term, &wire);
            total = (total.0 + bytes.len(), total.1 + sent(&bytes));
        }
        total
    };
    // The six steps cross a song of the library, whose cover is drawn beside the list the first time it is chosen, when
    // it has been read: walked once before, so that both measured walks go over rows with nothing on its way (#313).
    let _ = step(&mut app, &mut term);
    for _ in 0..40 {
        let bytes = frame(&mut app, &mut term, &wire);
        assert_eq!(sent(&bytes), 0, "a picture of a sign was sent again");
        std::thread::sleep(Duration::from_millis(25));
    }
    type_text(&mut app, "gg");
    let _ = frame(&mut app, &mut term, &wire);
    let (icon_bytes, icon_sent) = step(&mut app, &mut term);
    type_text(&mut app, ":source word\n");
    let _ = frame(&mut app, &mut term, &wire);
    type_text(&mut app, "gg");
    let _ = frame(&mut app, &mut term, &wire);
    let (word_bytes, _) = step(&mut app, &mut term);
    eprintln!("six steps of j: icons {icon_bytes} bytes, words {word_bytes} bytes");
    assert_eq!(icon_sent, 0, "a step sent a picture again");
    assert!(icon_bytes <= word_bytes * 2 + 600, "six steps cost {icon_bytes} bytes with icons and {word_bytes} with words");
}

#[test]
#[should_panic(expected = "without its escape")]
fn the_guard_sees_the_stream_the_owner_recorded_from_the_first_version() {
    // What a real kitty got from ba3998f: the escapes before _G and before the closing backslash were gone.
    well_formed(&format!("\x1b[3;1H  \x1b[38;2;6;217;50;49m_Gq=2,i=1,a=T,U=1,f=32,m=1;{}\\_Gq=2,m=0;AAAA\\", "A".repeat(4096)));
}

/// Everything a sign may be made of: the picture's placeholder and its marks, an emoji, a wide letter.
fn sign_marks(text: &str) -> Vec<char> {
    text.chars().filter(|c| matches!(*c as u32, 0x10EEEE | 0x300..=0x36F | 0x483..=0x487 | 0x1F300..=0x1FAFF | 0xFF01..=0xFF5E)).collect()
}

/// The page of a source's record with one of its songs in the player.
fn record_page(app: &mut chiltuipa::app::App, width: u16) -> Option<Buffer> {
    searched(app, width)?;
    let end = Instant::now() + Duration::from_secs(20);
    // Down to the first row of the service with the svg icon that is an album, and into it.
    for _ in 0..60 {
        let cursor = app.page().cursor;
        if matches!(app.item(cursor), Some(chiltuipa::app::Item::Source { ref id, ref detail, .. }) if id == SVG && detail.starts_with("Album")) { break; }
        type_text(app, "j");
    }
    type_text(app, "\n");
    loop {
        let screen = redraw(app, width);
        let text = text_of(&screen);
        if text.contains("[Fixture Record]") || text.contains("Fixture Record selected") { break; }
        assert!(Instant::now() < end, "the record did not open\n{text}");
        std::thread::sleep(Duration::from_millis(30));
    }
    // What plays, put in place after the tick that reads it from the player.
    app.now.path = "song.wav".into();
    app.now.title = "Streamed Song".into();
    app.now.artist = "Morning Band".into();
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    Some(screen.backend().buffer().clone())
}

/// Screen reader mode: no cell of the page holds a sign of any kind, whatever `:source` says and whatever the
/// terminal can draw, and the source's word is there once. The same pages without the reader do hold signs.
#[test]
fn a_screen_reader_never_meets_a_sign_and_gets_the_word_once() {
    let _turn = turn();
    named(PNG, "Png Service", "http://127.0.0.1:9/none");
    named(SVG, "Svg Service", "http://127.0.0.1:9/none");
    named(ID, "Internet Radio", "http://127.0.0.1:9/none");
    plugin_icons();
    for reader in [true, false] {
        for show in SourceShow::ALL {
            let mut app = kitty_app();
            app.terminal.colors = Some(chiltuipa::cells::Depth::True);
            app.config.source = show;
            if reader { app.reader = chiltuipa::reader::Reader::new(chiltuipa::reader::Wanted::On); }
            let Some(screen) = searched(&mut app, 129) else { return };
            // The covers beside the list are pictures too; the list is what is read.
            // Without the reader, the tab bar (row 0) carries page signs governed by `:icons`, not `:source` (#333).
            let list = |screen: &Buffer| (u16::from(!reader)..screen.area.height).map(|y| cells(screen, y)[..60].concat() + "\n").collect::<String>();
            assert_eq!(!sign_marks(&list(&screen)).is_empty(), !reader && show == SourceShow::Icon, "reader {reader}, {show:?}:\n{}", list(&screen));
            if reader {
                for y in 0..screen.area.height {
                    let line = cells(&screen, y).concat();
                    if !line.contains("Streamed Song") { continue; }
                    let words: usize = ["Png Service", "Svg Service", "Internet Radio"].iter().map(|w| line.matches(w).count()).sum();
                    assert_eq!(words, 1, "{show:?}: {line:?}");
                }
            }
            let mut app = kitty_app();
            app.config.source = show;
            if reader { app.reader = chiltuipa::reader::Reader::new(chiltuipa::reader::Wanted::On); }
            let Some(screen) = record_page(&mut app, 129) else { return };
            let find = |what: &str| (0..screen.area.height).map(|y| cells(&screen, y).concat()).filter(|l| l.contains(what) && l.contains("Morning Band")).collect::<Vec<_>>();
            let under = (0..screen.area.height).map(|y| cells(&screen, y)[65..].concat()).rfind(|l| l.contains("Morning Band") && !l.contains("Streamed")).expect("the artist under the cover");
            let playing = find("Streamed Song").pop().expect("the line of what plays");
            for line in [&under, &playing] {
                assert_eq!(!sign_marks(line).is_empty(), !reader && show == SourceShow::Icon, "reader {reader}, {show:?}: {line:?}");
            }
            assert_eq!(under.matches("Svg Service").count(), usize::from(reader), "reader {reader}, {show:?}: {under:?}");
        }
    }
}

/// The picture of a one-colour icon is in the service's colour, and Tidal's is black on a light background.
#[test]
fn a_one_colour_icon_is_drawn_in_the_colour_it_is_given() {
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-icons-one-{}", std::process::id())));
    let (shape, grey, own) = (dir.join("shape.svg"), dir.join("grey.png"), dir.join("own.png"));
    std::fs::write(&shape, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#000"/></svg>"##).unwrap();
    png(&grey, [90, 90, 90, 255]);
    png(&own, [200, 30, 30, 255]);
    let drawn = |address: &str, colour| {
        let mut icons = Icons::default();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 1));
        icons.begin(buffer.area, 0);
        assert!(icons.draw(&kitty(), address, colour, [0, 0, 0], Rect::new(0, 0, 2, 1), &mut buffer));
        finish(&mut icons, &mut buffer);
        let symbol = buffer[(0, 0)].symbol().to_string();
        symbol.split_once(';').unwrap().1.split('\x1b').next().unwrap().to_string()
    };
    let (green, blue) = ([30, 215, 96], [46, 134, 255]);
    for address in [address(&shape, "?monochrome=1"), address(&shape, ""), address(&grey, "?monochrome=0")] {
        assert_ne!(drawn(&address, green), drawn(&address, blue), "{address} did not take the colour");
    }
    assert_eq!(drawn(&address(&own, ""), green), drawn(&address(&own, ""), blue), "an icon with a colour of its own was painted over");
}

// ---- a song in the player bar: its small cover is a picture on the same page (#263, found in a real kitty) ----

/// One frame as `frame`, with a song loaded in the player (its small cover at the bottom left).
fn frame_with_song(app: &mut chiltuipa::app::App, term: &mut Screen, wire: &Wire, cover: &str) -> String {
    app.tick();
    app.now.path = "/music/song.flac".into();
    app.now.title = "Loaded Song".into();
    app.now.artist = "Loaded Artist".into();
    app.now.artwork = cover.into();
    term.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
    let bytes = wire.take();
    well_formed(&bytes);
    bytes
}

#[test]
fn a_search_page_with_a_song_and_its_cover_in_the_player_keeps_every_picture_command_whole() {
    let _turn = turn();
    fixtures();
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-cover-{}", std::process::id())));
    let cover = dir.join("cover.png");
    image::RgbaImage::from_fn(300, 300, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8, 255])).save(&cover).unwrap();
    for (width, height) in [(129u16, 29u16), (80, 24)] {
        let wire = Wire::default();
        let mut term = screen(&wire, width, height);
        let mut app = kitty_app();
        type_text(&mut app, "/morning\n");
        let end = Instant::now() + Duration::from_secs(20);
        let mut all = String::new();
        loop {
            all += &frame_with_song(&mut app, &mut term, &wire, cover.to_str().unwrap());
            if all.contains(PLACEHOLDER) && all.matches("a=T").count() >= 2 { break; }
            assert!(Instant::now() < end, "no icon and cover on the page at {width}x{height}");
            std::thread::sleep(Duration::from_millis(30));
        }
        for _ in 0..30 {
            all += &frame_with_song(&mut app, &mut term, &wire, cover.to_str().unwrap());
            std::thread::sleep(Duration::from_millis(20));
        }
        well_formed(&all);
    }
}

/// The guard (#263): every page that can hold pictures, with a song and its cover in the player and the icons of
/// several services, drawn frame after frame through menus, sheets, themes, resizes and the `:source` switch. On
/// every frame each graphics command has its escape before it and its end after it, and no picture data is text.
#[test]
fn no_page_with_pictures_ever_cuts_a_graphics_command() {
    let _turn = turn();
    fixtures();
    plugin_icons();
    let dir = common::TempDir::new(std::env::temp_dir().join(format!("chiltuipa-cover-all-{}", std::process::id())));
    let cover = dir.join("cover.png");
    image::RgbaImage::from_fn(300, 300, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8, 255])).save(&cover).unwrap();
    let cover = cover.to_str().unwrap().to_string();
    for (width, height) in [(129u16, 29u16), (80, 24)] {
        let wire = Wire::default();
        let mut term = screen(&wire, width, height);
        let mut app = kitty_app();
        app.api.load_plugins();
        for id in [ID, PNG, SVG, WIDE[0].0, WIDE[1].0] { app.api.approve_plugin(id); }
        let mut all = String::new();
        let mut steps = |app: &mut chiltuipa::app::App, term: &mut Screen, keys: &str, frames: usize| {
            type_text(app, keys);
            for _ in 0..frames {
                all += &frame_with_song(app, term, &wire, &cover);
                std::thread::sleep(Duration::from_millis(25));
            }
        };
        steps(&mut app, &mut term, "", 3);
        steps(&mut app, &mut term, "/morning\n", 60);
        steps(&mut app, &mut term, "o", 4);
        steps(&mut app, &mut term, "\x1b", 3);
        steps(&mut app, &mut term, "?", 3);
        steps(&mut app, &mut term, "\x1b", 3);
        for theme in ["light", "dark", "high-contrast", "terminal"] { steps(&mut app, &mut term, &format!(":theme {theme}\n"), 3); }
        for word in ["word", "off", "icon"] { steps(&mut app, &mut term, &format!(":source {word}\n"), 3); }
        for _ in 0..8 { steps(&mut app, &mut term, "", 1); app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)); }
        let mut other = screen(&wire, width - 9, height - 3);
        for _ in 0..4 { all += &frame_with_song(&mut app, &mut other, &wire, &cover); }
        let mut back = screen(&wire, width, height);
        for _ in 0..4 { all += &frame_with_song(&mut app, &mut back, &wire, &cover); }
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        for _ in 0..4 { all += &frame_with_song(&mut app, &mut back, &wire, &cover); }
        well_formed(&all);
        assert!(all.contains(PLACEHOLDER) && all.contains("a=T"), "nothing was drawn at {width}x{height}");
    }
}

/// What the page does after the cleaning: the pictures' commands go back to their cells.
fn finish(icons: &mut Icons, buffer: &mut Buffer) {
    let mut held = chiltuipa::shield::Held::default();
    icons.finish(buffer, &mut held);
    chiltuipa::shield::give(held, buffer);
}
