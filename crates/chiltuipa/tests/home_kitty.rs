//! The bytes the home page sends to a terminal with kitty's pictures, read back as the terminal reads them: every
//! picture command is whole (it starts with its ESC and ends), no picture data is on the screen as text, a cover
//! that is on the page twice is sent once and stands in both places, and when the page moves or is left no cell
//! of a picture stays behind. The first pictures of the source icons went out without this and covered a screen
//! with picture data.

mod common;

use chiltuipa::app::{App, Item, Rows};
use chiltuipa::art::Kind;
use chiltuipa::whole::Whole;
use common::{app, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::CrosstermBackend, layout::Rect, Terminal, TerminalOptions, Viewport};
use ratatui_image::picker::{Picker, ProtocolType};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// The character kitty shows a piece of a picture in.
const PIECE: char = '\u{10EEEE}';

/// Six records with a cover each.
fn covered(root: &Path) {
    for n in 1..=6u8 {
        let artist = format!("Generated Artist {n}");
        let folder = root.join(&artist).join(format!("Fugue Album {n}"));
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([n * 40, (x % 256) as u8, (y % 256) as u8])).save(folder.join("cover.png")).unwrap();
        common::tiny_wav(&folder.join("1 Tone.wav"), &[("TIT2", "Tone"), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &format!("Fugue Album {n}")), ("TRCK", "1")]);
    }
}

/// As much of a terminal as the test needs: the cells, and the picture commands it was sent.
#[derive(Default)]
struct Glass {
    cells: BTreeMap<(u16, u16), char>,
    at: (u16, u16),
    commands: Vec<String>,
}

impl Glass {
    fn take(&mut self, bytes: &[u8]) {
        let text = std::str::from_utf8(bytes).expect("a frame is UTF-8");
        assert_eq!(text.matches("_G").count(), text.matches("\x1b_G").count(), "a picture command without its ESC");
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some(command) = rest.strip_prefix("\x1b_") {
                let end = command.find("\x1b\\").expect("a picture command that does not end");
                assert!(!command[..end].contains('\x1b'), "a picture command inside another");
                self.commands.push(command[..end].to_string());
                rest = &command[end + 2..];
            } else if let Some(sequence) = rest.strip_prefix("\x1b[") {
                let end = sequence.find(|c: char| ('@'..='~').contains(&c)).expect("a sequence that does not end");
                match &sequence[end..=end] {
                    "H" => {
                        let (y, x) = sequence[..end].split_once(';').expect("a row and a column");
                        self.at = (y.parse::<u16>().unwrap() - 1, x.parse::<u16>().unwrap() - 1);
                    }
                    "J" => self.cells.clear(),
                    _ => {}
                }
                rest = &sequence[end + 1..];
            } else {
                assert!(!c.is_control(), "a stray control character {c:?} before {:?}", rest.chars().take(40).collect::<String>());
                // The marks after a piece say which one it is; they take no cell.
                if ratatui::text::Span::raw(c.to_string()).width() > 0 || c == PIECE {
                    self.cells.insert(self.at, c);
                    self.at.1 += 1;
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: BTreeMap<u16, String> = BTreeMap::new();
        for ((y, _), c) in &self.cells {
            lines.entry(*y).or_default().push(*c);
        }
        lines.into_values().collect()
    }

    fn pieces(&self) -> Vec<(u16, u16)> {
        self.cells.iter().filter(|(_, c)| **c == PIECE).map(|(at, _)| *at).collect()
    }

    /// The numbers of the pictures that were sent, one for every time.
    fn sent(&self) -> Vec<String> {
        let key = |command: &str, name: &str| command.split(';').next().unwrap_or("").trim_start_matches('G').split(',').find_map(|k| k.strip_prefix(name).map(str::to_string));
        self.commands.iter().filter(|c| key(c, "a=").is_some_and(|a| a.eq_ignore_ascii_case("t"))).filter_map(|c| key(c, "i=")).collect()
    }
}

struct Kitty {
    screen: Terminal<CrosstermBackend<Whole>>,
    whole: Whole,
    glass: Glass,
}

impl Kitty {
    fn new(width: u16, height: u16) -> Kitty {
        let whole = Whole::default();
        let options = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, width, height)) };
        Kitty { screen: Terminal::with_options(CrosstermBackend::new(whole.clone()), options).unwrap(), whole, glass: Glass::default() }
    }

    /// Draws until nothing is on its way, and holds what the terminal shows after every frame against the page.
    fn settle(&mut self, app: &mut App) {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            app.tick();
            self.frame(app);
            if !app.busy() { return; }
            assert!(Instant::now() < until, "still busy");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One frame, held against the page.
    fn frame(&mut self, app: &mut App) {
        self.screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let mut bytes = Vec::new();
        self.whole.send(&mut bytes).unwrap();
        self.glass.take(&bytes);
        let pieces = self.glass.pieces();
        for (y, x) in &pieces {
            assert!(app.drawn.iter().any(|(_, at)| at.contains((*x, *y).into())), "a piece of a picture was left at {x},{y}");
        }
        let drawn: usize = app.drawn.iter().map(|(_, at)| usize::from(at.width) * usize::from(at.height)).sum();
        assert_eq!(pieces.len(), drawn, "every cell of every picture of the page is on the screen");
        for line in self.glass.lines() {
            let data = line.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c))).map(str::len).max().unwrap_or(0);
            assert!(data < 40, "picture data as text: {line}");
        }
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn the_pictures_of_the_home_page_are_whole_sent_once_and_leave_nothing_behind() {
    let _turn = turn_with(covered);
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ui.home.discover = off\n").unwrap();
    let mut app = app(true, true);
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Kitty);
    app.gallery.renew(Kind::Pictures(Box::new(picker)));
    let mut kitty = Kitty::new(120, 29);
    kitty.settle(&mut app);

    // Four shelves of the same six records, each in another order: what is seen of them has every cover several times.
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let mut records: Vec<Item> = Vec::new();
    for item in items {
        if let Item::Album(album) = item {
            if !album.artwork_path.is_empty() && !records.iter().any(|r| matches!(r, Item::Album(a) if a.id == album.id)) {
                records.push(item.clone());
            }
        }
    }
    records.truncate(6);
    assert_eq!(records.len(), 6, "the records with a cover");
    let mut rows = Vec::new();
    for n in 0..4 {
        rows.push(Item::Heading(format!("Shelf {n}")));
        records.rotate_left(1);
        rows.extend(records.iter().cloned());
    }
    app.page().rows = Rows::Mixed(rows);
    app.page().cursor = 1;
    kitty.settle(&mut app);
    let whole = app.drawn.iter().filter(|(_, at)| at.height > 2).count();
    assert!(whole >= 12, "two whole shelves of six covers: {:?}", app.drawn);
    assert!(app.drawn.len() > whole, "the third shelf looks in, with the upper part of its covers: {:?}", app.drawn);
    let mut sent = kitty.glass.sent();
    let times = sent.len();
    sent.sort();
    sent.dedup();
    assert_eq!(times, sent.len(), "a cover is sent once, however often it is shown");

    // Along and down: the page moves, and after every step the screen holds the page's pictures and no more.
    for key in [KeyCode::Right, KeyCode::Right, KeyCode::Down, KeyCode::Down, KeyCode::End, KeyCode::Down, KeyCode::Up, KeyCode::Tab, KeyCode::PageUp] {
        press(&mut app, key);
        kitty.settle(&mut app);
    }
    assert_eq!(kitty.glass.sent().len(), times, "nothing is sent again when the page moves");

    // To the lines, and to a page of another kind.
    press(&mut app, KeyCode::Char('v'));
    kitty.settle(&mut app);
    assert!(app.drawn.len() <= 1, "at most the one cover beside the lines: {:?}", app.drawn);
    press(&mut app, KeyCode::Char('v'));
    kitty.settle(&mut app);
    assert!(app.drawn.len() > 2, "{:?}", app.drawn);
    app.run("nav.go", &serde_json::json!(null));
    kitty.settle(&mut app);
    assert!(app.drawn.len() <= 1, "{:?}", app.drawn);
}

#[test]
fn the_matrix_intro_leaves_the_covers_of_the_home_page_where_they_are() {
    let _turn = turn_with(covered);
    for name in ["CHILTUIPA_REDUCED_MOTION", "SSH_CONNECTION", "NO_COLOR"] {
        std::env::remove_var(name);
    }
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ui.home.discover = off\n").unwrap();
    let mut app = app(true, true);
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Kitty);
    app.gallery.renew(Kind::Pictures(Box::new(picker)));
    let mut kitty = Kitty::new(120, 29);
    kitty.settle(&mut app);
    let before = kitty.glass.pieces();
    let sent = kitty.glass.sent().len();
    assert!(before.len() > 50, "covers on the page: {}", before.len());
    press(&mut app, KeyCode::Char(':'));
    for c in "intro matrix".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    assert!(app.intro.is_some(), "the animation runs");
    for ms in [0, 150, 400, 700, 1_000, 1_300, 1_800] {
        app.intro_at(Duration::from_millis(ms));
        kitty.frame(&mut app);
        assert_eq!(kitty.glass.pieces(), before, "the covers at {ms} ms");
        assert_eq!(kitty.glass.lines().iter().any(|line| line.contains("Welcome to Chiltuipa")), ms == 1_300, "the banner at {ms} ms");
    }
    app.intro_at(Duration::from_millis(2_000));
    assert!(app.intro.is_none());
    kitty.settle(&mut app);
    assert_eq!(kitty.glass.pieces(), before);
    assert_eq!(kitty.glass.sent().len(), sent, "no cover is sent again");
}
