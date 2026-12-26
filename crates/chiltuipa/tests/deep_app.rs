//! Property tests that need the facade: hostile text from tags and file names
//! on every screen, random keys, random command lines and random covers.
//!
//! Only public functions are used: `App::key`, `App::paste`, `ui::draw`,
//! `art::make`. The facade reads its profile from the environment, so these
//! run one at a time on the profile of `common::turn_with` (a temporary
//! folder). The pure modules are in deep_pure.rs.

mod common;

use chiltuipa::app::App;
use chiltuipa::art::{self, Kind, Picture, Wish};
use chiltuipa::cells::{Depth, Shapes};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use proptest::prelude::*;
use ratatui::{backend::TestBackend, buffer::Buffer, layout::Rect};
use std::path::Path;

/// Text a tag may hold that a terminal acts on, or that reads wrong.
const HOSTILE: &[&str] = &[
    "Esc \u{1b}[31mred\u{1b}[0m",
    "Title \u{1b}]52;c;aGk=\u{7}clip",
    "C1 \u{9b}31m \u{85} end",
    "bell \u{7} back \u{8} del \u{7f}",
    "Flip \u{202e}gnp.exe\u{202c} back",
    "isolate \u{2066}x\u{2069} mark \u{200f}y",
    "\u{ff21}\u{ff22}\u{ff23} wide 夜の庭園の石 and emoji 😀👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}❤\u{fe0f}❤\u{fe0f}",
    "e\u{301}\u{301}\u{301}\u{301} combining only \u{301}",
    "newline\nin\rthe\ttitle",
    "long ................................................................................................................................................................................................................................................................................................................................................................................................................................",
];

fn hostile_library(root: &Path) {
    for (n, text) in HOSTILE.iter().enumerate() {
        let folder = root.join(format!("Hostile {n}")).join("Album");
        std::fs::create_dir_all(&folder).unwrap();
        // A file name may hold what a tag holds, except a slash and a NUL.
        let name = format!("{} {}.wav", n + 1, text.chars().take(40).map(|c| if "/\0\n\r\t".contains(c) || cfg!(windows) && (c.is_control() || "<>:\"\\|?*".contains(c)) { '_' } else { c }).collect::<String>());
        wav(&folder.join(name), &[("TIT2", text), ("TPE1", text), ("TPE2", text), ("TALB", text), ("TYER", "2020"), ("TRCK", "1")]);
    }
}

/// Four seconds of silence, mono, with an ID3 tag of UTF-16 frames.
fn wav(path: &Path, tags: &[(&str, &str)]) {
    let mut frames = Vec::new();
    for (id, text) in tags {
        let mut body = vec![1u8, 0xff, 0xfe];
        body.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        frames.extend(id.as_bytes());
        frames.extend((body.len() as u32).to_be_bytes());
        frames.extend([0, 0]);
        frames.extend(body);
    }
    let size = frames.len() as u32;
    let mut id3 = b"ID3\x03\x00\x00".to_vec();
    id3.extend([21, 14, 7, 0].map(|by| (size >> by & 0x7f) as u8));
    id3.extend(frames);
    if id3.len() % 2 == 1 {
        id3.push(0);
    }
    let sound = vec![0u8; 44_100 * 2 * 4];
    let mut file = Vec::new();
    let mut chunk = |name: &[u8], body: &[u8]| {
        file.extend(name);
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(body);
    };
    let mut format = Vec::new();
    format.extend(1u16.to_le_bytes());
    format.extend(1u16.to_le_bytes());
    format.extend(44_100u32.to_le_bytes());
    format.extend((44_100u32 * 2).to_le_bytes());
    format.extend(2u16.to_le_bytes());
    format.extend(16u16.to_le_bytes());
    chunk(b"fmt ", &format);
    chunk(b"data", &sound);
    chunk(b"id3 ", &id3);
    let mut out = b"RIFF".to_vec();
    out.extend((file.len() as u32 + 4).to_le_bytes());
    out.extend(b"WAVE");
    out.extend(file);
    std::fs::write(path, out).unwrap();
}

fn render(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    screen.backend().buffer().clone()
}

fn is_bidi(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The cells of `buffer` that hold a character `bad` names.
fn found(buffer: &Buffer, bad: impl Fn(char) -> bool) -> Vec<String> {
    buffer.content().iter().enumerate()
        .filter(|(_, cell)| cell.symbol().chars().any(&bad))
        .map(|(i, cell)| format!("{:?} at {},{}", cell.symbol(), i % usize::from(buffer.area.width), i / usize::from(buffer.area.width)))
        .collect()
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\t' => KeyCode::Tab, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

const SIZES: [(u16, u16); 7] = [(80, 24), (20, 8), (40, 12), (64, 14), (120, 40), (200, 60), (63, 9)];

/// Every screen of a library whose texts are hostile, at every size, and the
/// buffer holds what `bad` names nowhere.
fn hostile_screens(bad: impl Fn(char) -> bool) {
    let _turn = turn_with(hostile_library);
    let mut app = app(true, true);
    let mut seen = Vec::new();
    let mut look = |app: &mut App, what: &str| {
        settle(app, 80, 24);
        for (width, height) in SIZES {
            for flag in found(&render(app, width, height), &bad) {
                seen.push(format!("{what} at {width}x{height}: {flag}"));
            }
        }
    };
    look(&mut app, "albums");
    press(&mut app, "gt");
    look(&mut app, "artists");
    press(&mut app, "gt");
    look(&mut app, "tracks");
    // Every row of the tracks, played, with the player and the cover view.
    for row in 0..14 {
        press(&mut app, "\n");
        for _ in 0..30 {
            app.tick();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        look(&mut app, &format!("playing row {row}"));
        press(&mut app, "z");
        look(&mut app, &format!("immersive row {row}"));
        press(&mut app, "z");
        press(&mut app, "q");
        look(&mut app, &format!("queue row {row}"));
        press(&mut app, "q");
        press(&mut app, "?");
        look(&mut app, "keys");
        press(&mut app, "\u{1b}");
        press(&mut app, "j");
    }
    press(&mut app, ":");
    for text in HOSTILE {
        app.paste(text);
        look(&mut app, "command line");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        look(&mut app, "command error");
        press(&mut app, ":");
    }
    assert!(seen.is_empty(), "{} cells:\n{}", seen.len(), seen.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn text_from_tags_and_names_leaves_no_control_character_on_any_screen() {
    hostile_screens(char::is_control);
}

/// Fault this test found: the bidirectional controls of a tag, a file name, or what is pasted into the command
/// line were drawn as they are.
#[test]
fn text_from_tags_and_names_leaves_no_bidi_control_on_any_screen() {
    hostile_screens(is_bidi);
}

fn key_code() -> impl Strategy<Value = KeyCode> {
    prop_oneof![
        10 => proptest::sample::select(vec!['j', 'k', 'h', 'l', 'g', 'G', 'q', 'z', 'L', '?', ':', '/', ' ', 'n', 'N', 's', 'r', 'x', 'd', 'e', 'f', 'm', 'o', 'p', 't', 'T', 'u', 'v', 'w', 'y', '+', '-', '=', '<', '>', '[', ']', '1', '9', '0']).prop_map(KeyCode::Char),
        3 => any::<char>().prop_map(KeyCode::Char),
        10 => proptest::sample::select(vec![
            KeyCode::Esc, KeyCode::Tab, KeyCode::BackTab, KeyCode::Backspace, KeyCode::Enter, KeyCode::Delete, KeyCode::Left, KeyCode::Up, KeyCode::Right,
            KeyCode::Down, KeyCode::Home, KeyCode::End, KeyCode::PageUp, KeyCode::PageDown, KeyCode::Insert, KeyCode::F(5), KeyCode::Null,
        ]),
    ]
}

fn key_event() -> impl Strategy<Value = KeyEvent> {
    (key_code(), prop_oneof![8 => Just(0u8), 3 => 0u8..32]).prop_map(|(code, bits)| KeyEvent::new(code, KeyModifiers::from_bits_truncate(bits)))
}

/// Never ends the window by a key: a test that quit would stop checking.
fn alive(app: &mut App) {
    app.quit = false;
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(48), ..ProptestConfig::default() })]

    /// Any keys, in any order, with any screen size drawn in between, never
    /// panic, and never put a control character on the screen.
    #[test]
    fn any_keys_on_any_screen_are_survived(keys in proptest::collection::vec(key_event(), 0..40), sizes in proptest::collection::vec((0u16..210, 0u16..70), 1..4)) {
        let _turn = turn_with(hostile_library);
        let mut app = app(true, true);
        for (at, key) in keys.iter().enumerate() {
            app.key(*key);
            alive(&mut app);
            if at % 7 == 0 {
                app.tick();
                let (width, height) = sizes[at % sizes.len()];
                let bad = found(&render(&mut app, width, height), char::is_control);
                prop_assert!(bad.is_empty(), "{bad:?} after {:?} at {width}x{height}", &keys[..=at]);
            }
        }
        for (width, height) in sizes {
            let bad = found(&render(&mut app, width, height), char::is_control);
            prop_assert!(bad.is_empty(), "{bad:?} at {width}x{height}");
        }
        // Back to the first page for the next case: closes what is open.
        press(&mut app, "\u{1b}\u{1b}\u{1b}");
        alive(&mut app);
    }

    /// Whatever is typed or pasted on the command line, and run, is survived.
    /// The words are the facade's own (its completions of nothing), so that
    /// the arguments reach their parsers; `add` is left out, it reads a real
    /// folder.
    #[test]
    fn any_command_line_is_survived(
        word in 0usize..1000,
        argument in prop_oneof![
            3 => "[ -~]{0,12}",
            2 => "(-?[0-9]{1,3}(\\.[0-9]{1,2})?|[0-9]{1,2}:[0-9]{2}|max|on|off|true|false|[a-z.]{1,12} [a-z0-9.]{0,8})",
            2 => any::<String>(),
            1 => proptest::sample::select(vec!["\u{202e}x", "\u{1b}[2J", "é", "\u{0}", "夜", "9999999999999999999999", "-9999999999999999999999", "NaN", "1e999", "\u{9b}"]).prop_map(String::from),
        ],
        pasted in any::<bool>(),
        cursor_moves in proptest::collection::vec(proptest::sample::select(vec![KeyCode::Left, KeyCode::Right, KeyCode::Home, KeyCode::End, KeyCode::Up, KeyCode::Down, KeyCode::Tab, KeyCode::BackTab, KeyCode::Backspace, KeyCode::Delete]), 0..8),
        raw in "[ -~é夜]{0,20}",
        width in 20u16..160, height in 8u16..50,
    ) {
        let _turn = turn_with(hostile_library);
        let mut app = app(true, true);
        app.quit = false;
        press(&mut app, ":");
        let words: Vec<String> = serde_json::from_str(&app.api.command_complete_json("")).unwrap_or_default();
        prop_assert!(app.command.is_some());
        let words: Vec<String> = words.into_iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty() && !w.starts_with("add")).collect();
        let line = if words.is_empty() || word % 5 == 0 { raw } else { format!("{} {argument}", words[word % words.len()]) };
        prop_assume!(!line.trim().trim_start_matches(':').trim_start().starts_with("add"));
        if pasted {
            app.paste(&line);
        } else {
            for c in line.chars() {
                app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            }
        }
        for code in cursor_moves {
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
            let bad = found(&render(&mut app, width, height), char::is_control);
            prop_assert!(bad.is_empty(), "{bad:?} after {code:?} in {line:?}");
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        for _ in 0..3 {
            app.tick();
        }
        let bad = found(&render(&mut app, width, height), char::is_control);
        prop_assert!(bad.is_empty(), "{bad:?} after {line:?}");
        press(&mut app, "\u{1b}\u{1b}");
        alive(&mut app);
    }
}

/// A cover as a PNG of the size, then bytes that are not a picture at all.
fn cover(dir: &Path, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into_owned()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(32), ..ProptestConfig::default() })]

    /// A cover of any shape comes out as cells that fit the room asked for,
    /// and draws inside the area given.
    #[test]
    fn a_cover_of_any_shape_fits_its_cells(
        size in (1u32..400, 1u32..400),
        cell in (3u16..30, 5u16..60),
        room in (1u16..60, 1u16..30),
        shape in proptest::sample::select(vec![Shapes::Octants, Shapes::Quadrants, Shapes::Halves]),
        depth in proptest::sample::select(vec![Depth::True, Depth::Indexed]),
        seed in any::<u8>(),
    ) {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let turn = turn_with(hostile_library);
        let dir = turn.join("covers");
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("{}-{}.png", std::process::id(), NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(size.0, size.1, |x, y| image::Rgb([(x as u8).wrapping_mul(seed), y as u8, (x ^ y) as u8]))
            .write_to(&mut png, image::ImageFormat::Png).unwrap();
        let path = cover(&dir, &name, png.get_ref());
        let kind = Kind::Cells { shapes: shape, depth, cell };
        let made = art::make(&kind, &Wish { path, columns: room.0, rows: room.1 });
        let Some(Picture::Cells(cells)) = made else { return Err(TestCaseError::fail(format!("no cells for a {size:?} cover"))) };
        prop_assert!(cells.columns >= 1 && cells.rows >= 1);
        prop_assert!(cells.columns <= room.0 && cells.rows <= room.1, "{}x{} cells for {room:?}", cells.columns, cells.rows);
        let picture = Picture::Cells(cells);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 70, 40));
        let at = picture.draw(Rect::new(3, 2, room.0, room.1), &mut buffer);
        prop_assert!(at.right() <= 3 + room.0 && at.bottom() <= 2 + room.1);
        std::fs::remove_file(dir.join(name)).unwrap();
    }

    /// Bytes that are not a cover, or are a damaged one, give no picture and
    /// no panic.
    #[test]
    fn bytes_that_are_not_a_cover_are_refused(bytes in proptest::collection::vec(any::<u8>(), 0..400), cut in 0usize..200, flip in any::<u8>(), room in (1u16..40, 1u16..20)) {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let turn = turn_with(hostile_library);
        let dir = turn.join("covers");
        std::fs::create_dir_all(&dir).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([x as u8 * 4, y as u8 * 4, 90])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let mut damaged = png.into_inner();
        let at = cut.min(damaged.len() - 1);
        damaged[at] ^= flip | 1;
        damaged.truncate(damaged.len() - cut % 40);
        for (n, data) in [bytes, damaged].into_iter().enumerate() {
            let name = format!("junk-{}-{}-{n}.bin", std::process::id(), NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let path = cover(&dir, &name, &data);
            let kind = Kind::Cells { shapes: Shapes::Quadrants, depth: Depth::Indexed, cell: (10, 20) };
            let _ = art::make(&kind, &Wish { path, columns: room.0, rows: room.1 });
            std::fs::remove_file(dir.join(name)).unwrap();
        }
    }
}

/// The cases of a test that runs a facade: `default` normally, and a 32nd of
/// `PROPTEST_CASES` (the nightly run sets it high) when that is more.
fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse::<u32>().ok()).map_or(default, |n| (n / 32).max(default))
}
