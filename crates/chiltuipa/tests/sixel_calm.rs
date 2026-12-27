//! What the home page and its neighbours send to a terminal with sixel pictures (#281): a picture is sent once,
//! when it comes to a place; nothing is cleared for it; the cells of a place that a picture left are written
//! over, so none of it stays; a picture that did not change is not sent again by any draw.

mod common;

use chiltuipa::app::{App, Item, Rows};
use chiltuipa::art::Kind;
use chiltuipa::whole::Whole;
use common::{app, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::CrosstermBackend, layout::Rect, Terminal, TerminalOptions, Viewport};
use ratatui_image::picker::{Picker, ProtocolType};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// Twenty records with a cover each.
fn covered(root: &Path) {
    for n in 1..=20u8 {
        let artist = format!("Generated Artist {n}");
        let folder = root.join(&artist).join(format!("Fugue Album {n}"));
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([n * 12, (x % 256) as u8, (y % 256) as u8])).save(folder.join("cover.png")).unwrap();
        common::tiny_wav(&folder.join("1 Tone.wav"), &[("TIT2", "Tone"), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &format!("Fugue Album {n}")), ("TRCK", "1")]);
    }
}

/// A terminal as far as sixel pictures go: which cells hold the rest of a picture, how many were sent and how
/// often the screen was cleared. Text written into a cell takes the picture out of it.
#[derive(Default)]
struct Glass {
    live: BTreeSet<(u16, u16)>,
    at: (u16, u16),
    sent: Vec<(u16, u16)>,
    clears: usize,
    erased: Vec<((u16, u16), char)>,
}

impl Glass {
    fn take(&mut self, bytes: &[u8], places: &[(String, Rect)]) {
        let text = std::str::from_utf8(bytes).expect("a frame is UTF-8");
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some(data) = rest.strip_prefix("\x1bP") {
                let end = data.find("\x1b\\").expect("a picture that does not end");
                let place = places.iter().find(|(_, at)| (at.x, at.y) == self.at).unwrap_or_else(|| panic!("a picture sent to {:?}, where the page has none: {places:?}", self.at));
                self.sent.push(self.at);
                for y in place.1.top()..place.1.bottom() {
                    for x in place.1.left()..place.1.right() {
                        self.live.insert((x, y));
                    }
                }
                self.at.0 += 1;
                rest = &data[end + 2..];
            } else if let Some(sequence) = rest.strip_prefix("\x1b[") {
                let end = sequence.find(|c: char| ('@'..='~').contains(&c)).expect("a sequence that does not end");
                match &sequence[end..=end] {
                    "H" => {
                        let (y, x) = sequence[..end].split_once(';').expect("a row and a column");
                        self.at = (x.parse::<u16>().unwrap() - 1, y.parse::<u16>().unwrap() - 1);
                    }
                    "J" => {
                        self.live.clear();
                        self.clears += 1;
                    }
                    _ => {}
                }
                rest = &sequence[end + 1..];
            } else {
                assert!(!c.is_control(), "a stray control character {c:?}");
                for _ in 0..ratatui::text::Span::raw(c.to_string()).width() {
                    if self.live.remove(&self.at) { self.erased.push((self.at, c)); }
                    self.at.0 += 1;
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }
}

struct Sixel {
    screen: Terminal<CrosstermBackend<Whole>>,
    whole: Whole,
    glass: Glass,
    drawn: Vec<(String, Rect)>,
    old_way: bool,
}

impl Sixel {
    fn new(width: u16, height: u16, old_way: bool) -> Sixel {
        let whole = Whole::default();
        let options = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, width, height)) };
        Sixel { screen: Terminal::with_options(CrosstermBackend::new(whole.clone()), options).unwrap(), whole, glass: Glass::default(), drawn: Vec::new(), old_way }
    }

    /// One frame; what the terminal shows after it is held against the page, and what was sent against what is new.
    fn frame(&mut self, app: &mut App) -> usize {
        let before = self.drawn.clone();
        if self.old_way {
            // The way before #281: any change of the pictures cleared the screen and drew all again.
            self.screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
            if app.drawn != self.drawn {
                if !self.drawn.is_empty() {
                    // A cleared screen: the terminal forgets all, and so does the buffer of what was written.
                    let options = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, 120, 29)) };
                    self.screen = Terminal::with_options(CrosstermBackend::new(self.whole.clone()), options).unwrap();
                    self.whole.write_all(b"\x1b[2J").unwrap();
                    self.screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
                }
                self.drawn.clone_from(&app.drawn);
            }
        } else {
            chiltuipa::calm::draw(&mut self.screen, app, &mut self.drawn).unwrap();
        }
        let mut bytes = Vec::new();
        self.whole.send(&mut bytes).unwrap();
        let sent = self.glass.sent.len();
        self.glass.erased.clear();
        self.glass.take(&bytes, &app.drawn);
        let now = self.glass.sent.len() - sent;
        let wanted: BTreeSet<(u16, u16)> = app.drawn.iter().flat_map(|(_, at)| (at.top()..at.bottom()).flat_map(move |y| (at.left()..at.right()).map(move |x| (x, y)))).collect();
        let lost: Vec<_> = wanted.difference(&self.glass.live).take(3).collect();
        let extra: Vec<_> = self.glass.live.difference(&wanted).take(3).collect();
        assert!(self.old_way || (lost.is_empty() && extra.is_empty()), "the screen shows the pictures of the page and nothing else: missing {lost:?} extra {extra:?} erased {:?} (sent {now}, old way {}) after key {:?}", self.glass.erased.iter().take(6).collect::<Vec<_>>(), self.old_way, self.glass.sent.len());
        let new = app.drawn.iter().filter(|place| !before.contains(place)).count();
        if !self.old_way {
            assert_eq!(now, new, "only what is new is sent: {:?} after {before:?}", app.drawn);
        }
        now
    }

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
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// The walk: the home page with covers arriving, down the shelves, a menu and the help over it, the lines, back.
/// Returns what was sent and how often the screen was cleared.
fn walk(old_way: bool) -> (usize, usize) {
    let _turn = turn_with(covered);
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ui.home.discover = off\n").unwrap();
    let mut app = app(true, true);
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Sixel);
    app.gallery.renew(Kind::Pictures(Box::new(picker)));
    let mut term = Sixel::new(120, 29, old_way);
    term.settle(&mut app);
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let records: Vec<Item> = items.iter().filter(|i| matches!(i, Item::Album(a) if !a.artwork_path.is_empty())).cloned().collect();
    assert!(records.len() >= 10, "the covers of the page: {}", records.len());
    let mut rows = Vec::new();
    let mut records = records;
    for n in 0..3 {
        rows.push(Item::Heading(format!("Shelf {n}")));
        records.rotate_left(3);
        rows.extend(records.iter().take(7).cloned());
    }
    app.page().rows = Rows::Mixed(rows);
    app.page().cursor = 1;
    term.settle(&mut app);
    for key in [KeyCode::Right, KeyCode::Down, KeyCode::Down, KeyCode::Right, KeyCode::PageDown, KeyCode::Up, KeyCode::Tab, KeyCode::PageUp] {
        press(&mut app, key);
        term.settle(&mut app);
    }
    // A key press and the clock of the progress line draw again: no picture goes out for it.
    let before = term.glass.sent.len();
    for _ in 0..3 {
        term.frame(&mut app);
    }
    assert_eq!(term.glass.sent.len(), before, "a draw of an unchanged page sends no picture");
    // A menu and the help over the pictures hide them, and they come back after.
    for open in [KeyCode::Char('o'), KeyCode::Char('?')] {
        press(&mut app, open);
        term.settle(&mut app);
        press(&mut app, KeyCode::Esc);
        term.settle(&mut app);
    }
    press(&mut app, KeyCode::Char('v'));
    term.settle(&mut app);
    press(&mut app, KeyCode::Char('v'));
    term.settle(&mut app);
    app.run("nav.go", &serde_json::json!(null));
    term.settle(&mut app);
    (term.glass.sent.len(), term.glass.clears)
}

#[test]
fn covers_arriving_and_pages_changing_send_each_picture_once_and_clear_nothing() {
    let (sent, clears) = walk(false);
    eprintln!("sixel walk: {sent} pictures sent, {clears} clears");
    assert_eq!(clears, 0, "nothing is cleared");
    assert!(sent >= 10, "the covers were sent: {sent}");
}

#[test]
fn the_way_before_cleared_the_screen_and_sent_pictures_again() {
    let (sent, clears) = walk(true);
    eprintln!("sixel walk, old way: {sent} pictures sent, {clears} clears");
    assert!(clears >= 3, "{clears}");
}
