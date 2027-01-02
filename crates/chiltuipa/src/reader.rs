//! The screen reader mode: what is drawn and said when a screen reader reads the terminal.
//!
//! A terminal tells a screen reader only the text between the first and the last cell that changed,
//! so a sentence that shares letters with the one before it arrives without them ("laying" where "Paused" becomes "Playing"),
//! and a sentence written twice is not told at all. What of that is spoken depends on the last key
//! and on where the cursor is (Orca's terminal script): after Up and Down the line of the cursor,
//! after a letter the new text down to the line of the cursor, after Enter and Tab all of it, and
//! after any other key, or none, only text that ends at the cursor. So in this mode
//! - the page is drawn as always, then drawing characters are taken out of it (#100);
//! - what happened is written as one sentence in the last lines of the window, moved by a cell where
//!   that is needed for all of it to count as new (#99, #103);
//! - the cursor of the terminal stands on the selected row where the sentence is spoken all the same,
//!   and on the sentence, which names the row, where it is not (#102);
//! - what stands on a page that Enter opened is not written a second time as a sentence (#210).
//!
//! It works on the drawn page and not on the state, so every page has it without code of its own: a
//! page only puts the cursor on its row.
//!
//! Invariants: no I/O; nothing changes between two keys but what the player or the library reports
//! by itself; with the mode off nothing here runs and the look is the usual one.

use crate::app::{App, Item, Rows};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::{Frame, Terminal};
use unicode_width::UnicodeWidthStr;

/// How the listener wants the mode: found out from the desktop, on, or off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wanted {
    #[default]
    Auto,
    On,
    Off,
}

impl Wanted {
    pub fn named(name: &str) -> Option<Wanted> {
        Some(match name.trim() {
            "auto" => Wanted::Auto,
            "on" => Wanted::On,
            "off" => Wanted::Off,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Wanted::Auto => "auto",
            Wanted::On => "on",
            Wanted::Off => "off",
        }
    }

}

/// The screen reader wish: command line option, then environment, then settings file.
pub fn resolve(option: Option<Wanted>, env: Option<&str>, file: Wanted) -> Wanted {
    option.or_else(|| env.and_then(Wanted::named)).unwrap_or(file)
}

/// Which way a key goes in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Down,
    Up,
}

/// What kind of key was last, as a screen reader tells them apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Key {
    /// Up and Down: the line the cursor went to is spoken.
    Arrow,
    /// A letter or a sign.
    Letter,
    /// Enter: all new text is spoken.
    Enter,
    /// Tab: the same, but what changed may be a part of the page only.
    Tab,
    /// Any other key, the mouse, or nothing yet.
    #[default]
    Other,
}

/// Where the cursor of the terminal stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stand {
    #[default]
    Row,
    /// The first letter of the sentence.
    Start,
    /// Behind the last cell the sentence changed.
    End,
}

/// What the player and the switches of the window show, to say what a key changed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Player {
    title: String,
    playing: bool,
    paused: bool,
    volume: String,
    shuffle: bool,
    stop_after: bool,
    repeat: String,
    mouse: bool,
}

/// The mode and what was said last.
#[derive(Debug, Default)]
pub struct Reader {
    pub on: bool,
    /// Where the place for a sentence is; the player's part of the window sets it.
    pub place: Rect,
    /// The first line under the page: the player's lines change by themselves and say nothing about a list.
    pub under: u16,
    /// The seconds shown since the last key: a clock that runs would be told as a change.
    pub seconds: f64,
    /// A key came since the last frame.
    pressed: bool,
    step: Option<Step>,
    key: Key,
    /// The row under the cursor is still to be said: after a key, and at the start.
    waiting: bool,
    row: Option<(u16, String)>,
    page: Vec<String>,
    /// What the servers page waited for in the last frame.
    asked: String,
    /// The command line was open in the last frame.
    command: bool,
    /// The cover view was drawn in the last frame.
    cover: bool,
    /// The boss spreadsheet screen was drawn in the last frame.
    boss: bool,
    /// The list holds no rows but a sentence that says why; the page sets it as it is drawn.
    pub(crate) message: bool,
    /// The plugins were still being read in the last frame.
    loading: bool,
    notice: String,
    /// The player's error said at the first look of a window that joined it (#38): not said again when the greeting goes.
    error_said: String,
    player: Option<Player>,
    /// Something was started whose title has not come yet.
    starting: bool,
    /// What stands in the place, cell by cell, and the cell behind the last change of it.
    said: Vec<String>,
    end: usize,
    start: usize,
    stand: Stand,
    /// Set by the thread that asks the desktop, when it reports a screen reader.
    reported: Option<Arc<AtomicBool>>,
}

impl Reader {
    /// The row under the cursor is another one without a key (the shelves of the home page come one after the other): it
    /// is said with the next frame.
    pub(crate) fn say_row(&mut self) {
        self.waiting = true;
    }

    /// `Auto` starts with the mode off and asks the desktop on a thread of its own, so the start never waits.
    pub fn new(wanted: Wanted) -> Reader {
        let mut reader = Reader { on: wanted == Wanted::On, waiting: true, ..Reader::default() };
        if wanted == Wanted::Auto {
            let reported = Arc::new(AtomicBool::new(false));
            let (asks, tells) = (Arc::downgrade(&reported), Arc::downgrade(&reported));
            chilpa_chiltuipa_media::when_screen_reader(move || asks.strong_count() > 0, move || if let Some(flag) = tells.upgrade() { flag.store(true, Ordering::Relaxed) });
            reader.reported = Some(reported);
        }
        reader
    }

    /// True once, when the desktop reported a screen reader since the last look.
    pub fn woke(&mut self) -> bool {
        if self.on || !self.reported.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return false;
        }
        (self.reported, self.on, self.waiting) = (None, true, true);
        true
    }

    /// A key was pressed; `typing` while it goes into a line of text.
    pub fn key(&mut self, event: &KeyEvent, typing: bool) {
        self.touched();
        self.key = match event.code {
            KeyCode::Up | KeyCode::Down if event.modifiers.is_empty() => Key::Arrow,
            KeyCode::Char(_) if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => Key::Letter,
            KeyCode::Enter => Key::Enter,
            KeyCode::Tab => Key::Tab,
            _ => Key::Other,
        };
        self.step = match event.code {
            KeyCode::Down | KeyCode::PageDown | KeyCode::End => Some(Step::Down),
            KeyCode::Up | KeyCode::PageUp | KeyCode::Home => Some(Step::Up),
            KeyCode::Char('j' | 'G') if !typing => Some(Step::Down),
            KeyCode::Char('k') if !typing => Some(Step::Up),
            _ => None,
        };
    }

    /// The mouse did something; what it did is said as after a letter key.
    pub fn touched(&mut self) {
        (self.pressed, self.waiting, self.key, self.step, self.stand) = (true, true, Key::Other, None, Stand::Row);
    }
}

impl Reader {
    /// Writes a sentence into the place so that all of it is new: moved to the right by up to three cells.
    fn write(&mut self, words: &str) {
        let (width, height) = (usize::from(self.place.width), usize::from(self.place.height));
        if width < 8 || height == 0 {
            return self.said.clear();
        }
        let mut before = std::mem::take(&mut self.said);
        before.resize(width * height, " ".to_string());
        for shift in 0..4 {
            let cells = laid(words, width, height, shift);
            let filled = |symbol: &String| symbol != " ";
            let (Some(first), Some(last)) = (cells.iter().position(filled), cells.iter().rposition(filled)) else { return };
            let differs = |at: &usize| cells[*at] != before[*at];
            let (from, to) = ((0..cells.len()).find(differs), (0..cells.len()).rev().find(differs));
            (self.said, self.start, self.end) = (cells, first, to.unwrap_or(last) + 1);
            if from.is_some_and(|at| at <= first) && to.is_some_and(|at| at >= last) {
                return;
            }
        }
    }
}

/// `text` in the cells of the place; the second cell of a wide character holds nothing.
fn laid(text: &str, width: usize, height: usize, shift: usize) -> Vec<String> {
    let mut cells = vec![" ".to_string(); width * height];
    for (line, text) in wrap(text, width - 4, height).iter().enumerate() {
        let mut at = line * width + shift;
        for (piece, wide) in crate::ui::pieces(text) {
            match wide {
                0 => if at > 0 { cells[at - 1].push_str(&piece) },
                wide => {
                    cells[at] = piece;
                    at += wide;
                }
            }
        }
    }
    cells
}

/// How many lines a sentence may take.
pub fn lines(height: u16) -> u16 {
    match height {
        0..24 => 1,
        24..30 => 2,
        _ => 3,
    }
}

/// The place for a sentence: the usual lines, or enough for the first-start heading and the four ways while they are on the home page.
pub fn place_lines(app: &App, height: u16, width: u16) -> u16 {
    let usual = lines(height);
    if !app.home_begin() {
        return usual;
    }
    let words = begin_sentence(app);
    let wrap_width = usize::from(width.saturating_sub(2)).saturating_sub(4).max(1);
    let needed = wrap(&words, wrap_width, 32).len() as u16;
    let keyline = u16::from(app.config.keyline && height >= 14);
    // Tabs, the player, the key line, the command line, and one row of the page.
    let room = height.saturating_sub(1 + 4 + keyline + 1 + 1);
    needed.max(usual).min(room.max(usual))
}

/// The first look at the four ways, as one sentence: the volume, the heading and each way.
fn begin_sentence(app: &App) -> String {
    let mut parts = vec![volume_said(app)];
    if let Some(Rows::Mixed(items)) = app.pages.get(&app.tabs.visit()).map(|page| &page.rows) {
        for item in items {
            match item {
                Item::Heading(text) => parts.push(crate::lang::translate(text)),
                Item::Begin { key, label } => parts.push(format!("{key} {}", crate::lang::translate(label))),
                _ => {}
            }
        }
    }
    join(&parts)
}

fn volume_said(app: &App) -> String {
    if app.volume.locked {
        crate::lang::t("Volume fixed")
    } else if app.volume.muted {
        crate::lang::t("Muted")
    } else {
        crate::lang::t_args("Volume {} %", &[&app.volume.percent.to_string()])
    }
}

/// Parts as one sentence: a full stop between them, unless a part already ends as a sentence.
fn join(parts: &[String]) -> String {
    let mut text = String::new();
    let parts: Vec<String> = parts.iter().map(|part| clean(part)).collect();
    for part in parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()) {
        if !text.is_empty() {
            text.push_str(if text.ends_with(['.', '!', '?', ':']) { " " } else { ". " });
        }
        text.push_str(part);
    }
    text
}

/// The page, without drawing characters, with what the last key did said under it.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if let Some(boss) = &app.boss {
        crate::boss::draw(frame, boss, app.terminal.colors, app.command.as_ref().map(|c| c.text.as_str()));
        if !app.reader.boss {
            app.reader.boss = true;
            app.reader.said.clear();
            app.reader.place = Rect { x: area.x, y: area.y + area.height.saturating_sub(1), width: area.width, height: u16::from(area.height > 0) };
            app.reader.write(&crate::lang::t("Boss mode. Classic spreadsheet view. Press Escape or q to return."));
        }
        if area.height > 0 && app.command.is_none() && !app.reader.said.is_empty() {
            let width = usize::from(area.width);
            let y = area.bottom() - 1;
            let cells = frame.buffer_mut();
            for x in area.left()..area.right() {
                cells[(x, y)].set_symbol(" ").set_style(Style::new());
            }
            for (at, symbol) in app.reader.said.iter().enumerate().filter(|(_, s)| *s != " ") {
                let x = area.x + (at % width) as u16;
                if x < area.right() {
                    cells[(x, y)].set_symbol(symbol).set_style(Style::new().add_modifier(Modifier::BOLD));
                }
            }
            let pos = app.reader.end.min(app.reader.said.len().saturating_sub(1));
            frame.set_cursor_position(Position::new(area.x + (pos % width) as u16, y));
        }
        app.reader.pressed = false;
        return;
    }
    if app.reader.boss {
        app.reader.boss = false;
        app.reader.waiting = true;
        app.reader.said.clear();
    }
    let Ok(mut page) = Terminal::new(TestBackend::new(area.width, area.height));
    let cover = crate::ui::cover_view(app);
    (app.reader.place, app.reader.under, app.reader.message) = (Rect::default(), 0, false);
    if app.reader.pressed {
        app.reader.seconds = app.now.seconds;
    }
    // A page writes its own notice in its last line; here it is said with the others and not written twice.
    let from_page = page_notice(app).map(std::mem::take).unwrap_or_default();
    let Ok(_) = page.draw(|frame| crate::ui::paint(frame, app));
    let mut cells = page.backend().buffer().clone();
    let cursor = page.backend().cursor_visible().then(|| page.backend().cursor_position());
    quiet(&mut cells);
    let place = app.reader.place;
    // A cursor further in is in a line of text, which the reader follows by itself.
    let row = cursor.filter(|at| at.x < 4 && at.y < place.y && app.command.is_none()).map(|at| (at.y, row_text(&cells, at.y)));
    let words = words(app, &cells, row.as_ref(), &from_page, cover);
    if let Some(notice) = page_notice(app) {
        *notice = from_page;
    }
    let lines: Vec<String> = (0..place.y).map(|y| row_text(&cells, y)).collect();
    let reader = &mut app.reader;
    if !words.is_empty() {
        // The cursor may stay on the row when nothing above it changed: a reader stops at its line.
        let above = row.as_ref().map(|(y, _)| usize::from(*y));
        let still = above.is_some_and(|y| reader.page.len() == lines.len() && reader.page[..y] == lines[..y]);
        reader.stand = match reader.key {
            // Orca takes text that ends at the cursor for the answer to the arrow key, says it, and does not say the line
            // of the cursor again. In front of the sentence it said both: "End of list" twice (#210). When the page above
            // changed as well, the text it is told is longer than that line, and it says the line alone, once.
            Key::Arrow if reader.page == lines => Stand::End,
            Key::Arrow => Stand::Start,
            Key::Enter | Key::Tab if row.is_some() => Stand::Row,
            Key::Letter if still && app.notice.is_empty() => Stand::Row,
            _ => Stand::End,
        };
        reader.write(&words);
    } else if reader.pressed {
        reader.said.clear();
    }
    // A window that was resized (or is too small for a place) leaves what was said laid out for another place.
    if reader.said.len() != usize::from(place.width) * usize::from(place.height) {
        reader.said.clear();
    }
    let width = usize::from(place.width);
    for (at, symbol) in reader.said.iter().enumerate().filter(|(_, symbol)| *symbol != " ") {
        let cell = &mut cells[(place.x + (at % width) as u16, place.y + (at / width) as u16)];
        cell.set_symbol(symbol).set_style(Style::new().add_modifier(Modifier::BOLD));
    }
    let mut stands = cursor;
    if app.command.is_none() && !reader.said.is_empty() && reader.stand != Stand::Row {
        let at = if reader.stand == Stand::Start { reader.start } else { reader.end.min(reader.said.len() - 1) };
        stands = Some(Position::new(place.x + (at % width) as u16, place.y + (at / width) as u16));
    }
    (reader.pressed, reader.row, reader.page) = (false, row, lines);
    *frame.buffer_mut() = cells;
    if let Some(at) = stands {
        frame.set_cursor_position(at);
    }
}

/// The notice of the page that is open over the lists, if one is.
fn page_notice(app: &mut App) -> Option<&mut String> {
    if let Some(page) = &mut app.outputs {
        return Some(&mut page.notice);
    }
    if let Some(page) = &mut app.settings {
        return Some(&mut page.notice);
    }
    if let Some(page) = &mut app.plugins {
        return Some(&mut page.notice);
    }
    if let Some(page) = &mut app.folders {
        return Some(&mut page.notice);
    }
    if let Some(page) = &mut app.blocklist {
        return Some(&mut page.notice);
    }
    if let Some(page) = &mut app.radio_page {
        return Some(&mut page.notice);
    }
    app.servers_page.as_mut().map(|page| &mut page.notice)
}

/// Whether the reader says this sentence by itself: Enter opened an empty page, which it reads whole, and the sentence is new
/// on it, where it may go on in the next line. One that comes later, without a key, is not read by itself.
fn read_with_page(reader: &Reader, cells: &Buffer, sentence: &str) -> bool {
    reader.key == Key::Enter && reader.pressed && reader.message && {
        let page: Vec<String> = (0..reader.place.y).map(|y| row_text(cells, y)).collect();
        page.join(" ").contains(sentence) && !reader.page.join(" ").contains(sentence)
    }
}

/// What is new since the last frame, in words: the notice, the player, the row, the end of a list.
fn words(app: &mut App, cells: &Buffer, row: Option<&(u16, String)>, from_page: &str, cover: bool) -> String {
    let mut words: Vec<String> = Vec::new();
    // A question of the plugins page comes first and in pieces of one line, so that nothing else takes its room: its yes counts
    // only when all of it was told. Two cells are left for the full stop and the "…" of what follows it.
    let room = usize::from(app.reader.place.width).saturating_sub(6);
    let open = app.page_over() && app.command.is_none();
    let told = app.plugins.as_mut().filter(|_| open).and_then(|page| page.say(room));
    if let Some((piece, _)) = told.as_ref().filter(|(_, fresh)| *fresh || app.reader.command) {
        words.push(piece.clone());
    }
    if app.now.error != app.reader.error_said {
        app.reader.error_said.clear();
    }
    let notice = [from_page, app.notice.as_str(), app.now.error.as_str(), app.outputs_trouble.as_str()].into_iter().find(|s| !s.is_empty()).unwrap_or_default().to_string();
    // The same text again counts as new only when the key wrote it, not when it still stands.
    let mut told_error = None;
    if !notice.is_empty() && notice != app.reader.error_said && (notice != app.reader.notice || (app.reader.pressed && notice == app.notice)) {
        // The player's sentence about its output gets longer and shorter by itself: only what is new of it is said (#210).
        let fresh = if !app.reader.pressed && notice == app.now.error { unsaid(&app.reader.notice, &notice) } else { notice.as_str() };
        // An empty folder has its sentence as its notice too, on the page in the language of the window.
        if !fresh.is_empty() && !(notice == from_page && read_with_page(&app.reader, cells, &crate::lang::translate_parts(&notice))) {
            if notice == app.now.error {
                told_error = Some(fresh.to_string());
            }
            words.push(crate::lang::translate_parts(fresh));
        }
    }
    app.reader.notice = notice;
    player(app, &mut words, told_error.as_deref());
    // The first look at an empty home page says the sentence and the four ways, not only the row under the cursor.
    let began = app.home_begin() && app.reader.page.is_empty();
    if began {
        if let Some(Rows::Mixed(items)) = app.pages.get(&app.tabs.visit()).map(|page| &page.rows) {
            for item in items {
                match item {
                    Item::Heading(text) => words.push(crate::lang::translate(text)),
                    Item::Begin { key, label } => words.push(format!("{key} {}", crate::lang::translate(label))),
                    _ => {}
                }
            }
        }
        // The first way is already in that sentence.
        app.reader.waiting = false;
    }
    // A step of the servers page, or a question about a folder, is not a row: what it waits for is said when it changes.
    let asked = app.servers_page.as_ref().filter(|_| app.page_over()).map(|page| page.prompt()).unwrap_or_default();
    let asked = app.folders.as_ref().filter(|_| app.page_over()).map(|page| crate::lang::translate(&page.question())).filter(|q| !q.is_empty()).unwrap_or(asked);
    let asked = app.radio_page.as_ref().filter(|_| app.page_over()).map(|page| {
        let prompt = page.prompt();
        if !prompt.is_empty() {
            return crate::lang::translate(&prompt);
        }
        match &page.mode {
            crate::app::radio::RadioMode::List if app.stations.items.is_empty() => {
                crate::lang::t("No saved stations yet. Press A to add an address, a to save the playing station, or s to search.")
            }
            crate::app::radio::RadioMode::SearchResults { rows, busy: false, .. } if rows.is_empty() => {
                crate::lang::t("No stations found. Press s to search again or Esc to go back.")
            }
            _ => String::new(),
        }
    }).filter(|q| !q.is_empty()).unwrap_or(asked);
    // The line typed for a setting: which setting it is for. The text itself is followed by the cursor.
    let asked = app.settings.as_ref().filter(|_| app.page_over()).and_then(|page| page.typing().map(|(title, _)| format!("{title}:"))).unwrap_or(asked);
    // The plugins page: its text prompts, fields and empty tabs are not rows either.
    let asked = app.plugins.as_ref().filter(|page| app.page_over() && !(app.plugins_loading() && page.in_list_view())).map(|page| page.prompt()).filter(|q| !q.is_empty()).unwrap_or(asked);
    let asked = told.as_ref().map_or(asked, |(piece, _)| piece.clone());
    // After Enter the reader says a new page whole, and with it the note of an empty list of plugins ("Installed: ...").
    let place = app.reader.place.y;
    let on_page = app.reader.key == Key::Enter && app.plugins.is_some() && asked.split_once(": ").is_some_and(|(_, note)| {
        (0..place).any(|y| row_text(cells, y) == note) && !app.reader.page.iter().any(|line| line == note)
    });
    // The same for the sentence of an empty page of servers or stations.
    let on_page = on_page || read_with_page(&app.reader, cells, &asked);
    if told.is_none() && !asked.is_empty() && asked != app.reader.asked && !on_page {
        words.push(asked.clone());
    }
    if !asked.is_empty() {
        app.reader.waiting = false;
    }
    app.reader.asked = asked;
    let (entered, left) = (cover && !app.reader.cover, !cover && app.reader.cover);
    app.reader.cover = cover;
    if entered {
        words.push(crate::lang::t("Cover view"));
        if app.now.live {
            if !app.now.title.is_empty() {
                words.push(app.now.title.clone());
            }
            if !app.now.artist.is_empty() {
                words.push(app.now.artist.clone());
            }
            if app.now.artist != crate::lang::t("Live radio") && app.now.artist != chilpa_i18n::t("Live radio") {
                words.push(crate::lang::t("Live"));
            }
        }
    }
    if left {
        app.reader.waiting = true;
    }
    let opened = app.command.is_some();
    let closed = app.reader.command && !opened;
    if opened && !app.reader.command {
        words.push(crate::lang::t("Command line"));
    }
    app.reader.command = opened;
    // The plugins are still being read: the line that says so is no list with an end, and the first row is said when it comes.
    let loading = app.page_over() && app.plugins_loading_line().is_some();
    let reader = &mut app.reader;
    let loaded = std::mem::replace(&mut reader.loading, loading) && !loading;
    let same = reader.page.len() == usize::from(reader.place.y) && (0..reader.under).zip(&reader.page).all(|(y, line)| *line == row_text(cells, y)) && row.map(|r| r.0) == reader.row.as_ref().map(|r| r.0);
    if let (true, Some(step), true, true) = (same && !opened && !closed, reader.step, reader.pressed, words.is_empty()) {
        if !loading {
            words.push(if step == Step::Down { crate::lang::t("End of list") } else { crate::lang::t("Start of list") });
        }
        // The cursor goes to the sentence here, so the row is in it.
        if let (true, Some((_, text))) = (loading || reader.key == Key::Other, row) {
            words.push(text.clone());
        }
    }
    if let (true, Some((y, text))) = (reader.waiting, row) {
        let before = reader.row.as_ref();
        let moved = before.is_none_or(|(line, _)| line != y);
        let changed = moved || closed || before.is_none_or(|(_, said)| said != text) || !same;
        // A page that Enter opened and that holds a sentence and no rows is spoken whole, so the sentence is not repeated.
        // Nor is one that was the notice of the page already.
        let read = reader.message && (words.contains(text) || reader.key == Key::Enter && !reader.page.contains(text));
        // The reader speaks the line an arrow key moved the cursor to; a list that came by itself moved it without a key.
        if changed && !text.is_empty() && !read && !(reader.key == Key::Arrow && moved && !closed && !loaded && words.is_empty()) {
            words.push(text.clone());
            // What the setting is and does, which the page leaves out for this; the arrow keys say the row alone.
            if let (Key::Letter | Key::Other, Some(page)) = (reader.key, &app.settings) {
                words.extend(page.current().map(|setting| setting.detail().join(" ")));
            }
            if let (Key::Letter | Key::Other, Some(server)) = (reader.key, app.servers_page.as_ref().and_then(|page| page.current())) {
                words.push(server.text.clone());
            }
            if let (Key::Letter | Key::Other, Some(detail)) = (reader.key, app.plugins.as_ref().and_then(|page| page.reader_detail())) {
                words.push(detail);
            }
        }
        reader.waiting = loading;
    }
    // A page without a row (loading, failed, empty) says where one is on leaving the cover.
    if let (true, None) = (left, row) {
        if let Some(page) = &app.radio_page {
            words.push(crate::lang::translate(&page.title()));
        } else {
            let route = app.tabs.routes()[app.tabs.active()].clone();
            words.push(app.tab_name(&route));
        }
    }
    join(&words)
}

/// Says what changed in the player. The first look names the volume.
fn player(app: &mut App, words: &mut Vec<String>, told_error: Option<&str>) {
    let volume = volume_said(app);
    let repeat = match app.repeat {
        chilpa_api::Repeat::Off => crate::lang::t("Repeat off"),
        chilpa_api::Repeat::All => crate::lang::t("Repeat all"),
        chilpa_api::Repeat::One => crate::lang::t("Repeat one"),
    };
    let now = Player { title: app.now.title.clone(), playing: app.now.playing, paused: app.now.paused, volume, shuffle: app.shuffle, stop_after: app.stop_after_on(), repeat, mouse: app.config.mouse };
    // The title comes a moment after the start; both are said together.
    if now.playing && now.title.is_empty() && !app.now.live {
        app.reader.starting = true;
        return;
    }
    let failed = std::mem::take(&mut app.reader.starting) && !now.playing;
    if let Some(before) = &app.reader.player {
        if failed || (now.playing, now.paused) != (before.playing, before.paused) || (now.playing && now.title != before.title) {
            // The notice said it already, or the part of it that is new.
            let raw_error = &app.now.error;
            let error = crate::lang::translate(raw_error);
            let told = told_error.is_some_and(|fresh| !fresh.is_empty() && raw_error.ends_with(fresh))
                || words.iter().any(|said| !said.is_empty() && error.ends_with(said.as_str()));
            let state = state(app);
            words.push(if now.title.is_empty() { state } else { format!("{state}: {}", now.title) });
            // The same error as the time before is news again when it stopped another try.
            if !now.playing && !error.is_empty() && !told {
                words.push(error);
            }
        }
        if now.volume != before.volume {
            words.push(now.volume.clone());
        }
        if now.shuffle != before.shuffle {
            words.push(if now.shuffle { crate::lang::t("Shuffle on") } else { crate::lang::t("Shuffle off") });
        }
        if now.stop_after != before.stop_after {
            let said = if now.stop_after { crate::lang::t("Stop after track on") } else { crate::lang::t("Stop after track off") };
            // The notice of the command, or of the end of the track, has said it already.
            let ended = !now.stop_after && app.reader.notice == app.api.t("Stopped after track");
            if app.reader.notice != said && !ended {
                words.push(said);
            }
        }
        if now.mouse != before.mouse {
            words.push(if now.mouse { crate::lang::t("The mouse is on") } else { crate::lang::t("The mouse is off") });
        }
        if now.repeat != before.repeat {
            words.push(now.repeat.clone());
        }
    } else {
        // The first look names the volume, and that a song that was resumed is paused.
        words.push(now.volume.clone());
        if now.paused && !now.title.is_empty() {
            words.push(format!("{}: {}", crate::lang::t("Paused"), now.title));
        }
        // A window that joins a player which stands or is paused with a sentence to say (the output went away) says it
        // at its first look: the greeting holds the place of the notice, and the changed-state branch above never comes.
        if let Some(error) = first_look_error(words, now.playing && !now.paused, &app.now.error) {
            words.push(crate::lang::translate(&error));
            app.reader.error_said = error;
        }
    }
    app.reader.player = Some(now);
}

/// The player's error at the first look of a window: said when the music is not playing and the sentence was not said already.
fn first_look_error(said: &[String], sounding: bool, error: &str) -> Option<String> {
    (!sounding && !error.is_empty() && !said.iter().any(|w| w == error)).then(|| error.to_string())
}

/// What of a sentence was not said yet, when it is the one before with something put to its end or taken from it.
fn unsaid<'a>(before: &str, now: &'a str) -> &'a str {
    let longer = |long: &str, short: &str| !short.is_empty() && long.strip_prefix(short).is_some_and(|rest| rest.starts_with(' '));
    if longer(now, before) {
        now[before.len()..].trim_start()
    } else if longer(before, now) {
        ""
    } else {
        now
    }
}

/// What the player does, as a word instead of a sign.
pub fn state(app: &App) -> String {
    if !app.now.playing { crate::lang::t("Stopped") } else if app.now.paused { crate::lang::t("Paused") } else if app.now.loading { crate::lang::t("Loading…") } else { crate::lang::t("Playing") }
}

/// What is spoken is text from outside (tags, names, errors): control characters and the invisible ones that
/// reorder or hide text must not reach the terminal (a control becomes a space).
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !crate::ui::is_format(*c) && !crate::ui::is_placeholder(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Signs in a line of keys, as words.
pub fn keys(text: &str) -> String {
    text.replace("↑↓", &crate::lang::t("Up or Down")).replace('↑', &crate::lang::t("Up")).replace('↓', &crate::lang::t("Down")).replace(" · ", ", ")
}

/// Whether a character is part of a drawing and not of a text.
fn drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{25ff}' | '\u{2800}'..='\u{28ff}' | '\u{e000}'..='\u{f8ff}' | '\u{1cc00}'..='\u{1cebf}' | '\u{1fb00}'..='\u{1fbff}')
}

/// Takes the drawing characters out; a dot or an arrow between two texts becomes a comma or a colon.
fn quiet(cells: &mut Buffer) {
    let area = cells.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let Some(c) = cells[(x, y)].symbol().chars().next() else { continue };
            let spaced = x > area.left() && x + 1 < area.right() && cells[(x - 1, y)].symbol() == " " && cells[(x + 1, y)].symbol() == " ";
            match c {
                _ if drawing(c) => { cells[(x, y)].set_symbol(" "); }
                '·' | '→' if spaced => {
                    let after = x >= area.left() + 2 && cells[(x - 2, y)].symbol() != " ";
                    if after { cells[(x - 1, y)].set_symbol(if c == '·' { "," } else { ":" }); }
                    cells[(x, y)].set_symbol(" ");
                }
                // The mark of the selected row: it would be told as a change of its own, with all rows between.
                '>' if x == 0 => { cells[(x, y)].set_symbol(" "); }
                _ => {}
            }
        }
    }
}

/// A line of the page as a sentence: columns, which stand apart, are divided by commas.
fn row_text(cells: &Buffer, y: u16) -> String {
    let (mut text, mut skip, mut gap) = (String::new(), 0, 0);
    for x in cells.area.left()..cells.area.right() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let symbol = cells[(x, y)].symbol();
        skip = symbol.width().saturating_sub(1);
        if symbol.trim().is_empty() {
            gap += 1;
            continue;
        }
        if gap > 0 && !text.is_empty() {
            text.push_str(if gap > 1 && !text.ends_with([',', ':', '.']) { ", " } else { " " });
        }
        gap = 0;
        text.push_str(symbol);
    }
    text
}

/// `text` over at most `most` lines of `width` cells, cut at spaces; what has no room ends in "…".
pub(crate) fn wrap(text: &str, width: usize, most: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            if lines.len() == most {
                break;
            }
            lines.push(word.to_string());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    let whole: usize = text.split_whitespace().map(str::len).sum();
    let shown: usize = lines.iter().flat_map(|l| l.split_whitespace()).map(str::len).sum();
    if let (true, Some(last)) = (shown < whole, lines.last_mut()) {
        last.push('…');
    }
    // A word longer than the line is cut, and says so.
    for line in &mut lines {
        if line.width() > width {
            *line = crate::ui::fit(line, width);
        }
    }
    debug_assert!(lines.iter().all(|l| l.width() <= width.max(1)));
    lines
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_that_joins_a_paused_player_says_its_error_once() {
        let gone = "The output Bench is gone. Paused at 0:24.";
        assert_eq!(super::first_look_error(&["Volume 100 %".into(), "Paused: Dew".into()], false, gone).as_deref(), Some(gone));
        // Already said by the notice: not twice. Music that plays, or no error: nothing.
        assert_eq!(super::first_look_error(&[gone.into()], false, gone), None);
        assert_eq!(super::first_look_error(&[], true, gone), None);
        assert_eq!(super::first_look_error(&[], false, ""), None);
    }

    use super::*;

    #[test]
    fn a_sentence_that_gets_longer_or_shorter_is_not_said_again() {
        let (gone, both) = ("The output Bench is gone.", "The output Bench is gone. No device.");
        assert_eq!(unsaid(gone, both), "No device.");
        assert_eq!(unsaid(both, gone), "");
        // Another sentence, the first one, and a word that only begins alike are said whole.
        assert_eq!(unsaid(gone, "No device."), "No device.");
        assert_eq!(unsaid("", gone), gone);
        assert_eq!(unsaid("The out", gone), gone);
    }

    #[test]
    fn spoken_text_from_outside_has_no_picture_cell() {
        assert_eq!(clean("a\u{10EEEE}b\u{1b}c"), "ab c");
    }

    fn text(cells: &[String]) -> String {
        // Without spaces: the second cell of a wide character is one.
        cells.concat().replace(' ', "")
    }

    /// What a terminal reports as inserted between two states of the place: from the first to the last cell that differs.
    fn told(before: &[String], after: &[String]) -> (usize, String) {
        let differs = |at: &usize| before.get(*at).map_or(after[*at] != " ", |cell| *cell != after[*at]);
        let first = (0..after.len()).find(differs).unwrap_or(0);
        let last = (0..after.len()).rev().find(differs).map_or(0, |at| at + 1);
        (last, text(&after[first..last]))
    }

    #[test]
    fn every_sentence_counts_as_new_from_its_first_to_its_last_letter() {
        for (width, height) in [(98, 2), (40, 1), (24, 2)] {
            let mut reader = Reader::new(Wanted::On);
            reader.place = Rect::new(1, 27, width, height);
            for words in ["Morning Field, 2020", "Moss, 2020", "Moss, 2020", "Moss, 2020", "End of list", "End of list", "夜の庭園, 2023", "夜の庭園, 2023", "End of list", "3 stars: Dew", "Unrated: Dew"] {
                let before = reader.said.clone();
                reader.write(words);
                let (end, said) = told(&before, &reader.said);
                let whole = text(&reader.said);
                assert_eq!(said, whole, "{width}x{height}: {words}");
                assert_eq!(end, reader.end, "the cursor stands behind the last change: {words}");
                assert_eq!(whole, words.replace(' ', ""));
            }
        }
    }

    #[test]
    fn a_long_sentence_takes_the_lines_there_are_and_says_that_it_was_cut() {
        assert_eq!(wrap("one two three", 7, 2), ["one two", "three"]);
        assert_eq!(wrap("one two three four", 7, 2), ["one two", "three…"]);
        assert_eq!(wrap("", 7, 2), [""]);
        assert!(wrap("abcdefghij", 5, 1)[0].ends_with('…'));
        let mut reader = Reader::new(Wanted::On);
        reader.place = Rect::new(0, 0, 4, 1);
        reader.write("nothing fits");
        assert!(reader.said.is_empty(), "a window too narrow says nothing and does not fail");
    }

    #[test]
    fn a_screen_reader_found_later_turns_the_mode_on_once() {
        let mut reader = Reader::new(Wanted::Off);
        assert!(!reader.woke(), "off stays off");
        let mut reader = Reader { reported: Some(Arc::new(AtomicBool::new(false))), ..Reader::default() };
        assert!(!reader.woke() && !reader.on, "nothing reported yet");
        reader.reported = Some(Arc::new(AtomicBool::new(true)));
        assert!(reader.woke() && reader.on && reader.waiting, "the first look after the report turns it on");
        assert!(!reader.woke(), "and says so once");
    }

    #[test]
    fn kitty_s_picture_character_in_a_text_from_outside_is_dropped_everywhere() {
        let title = "Song \u{10EEEE}\u{305}\u{305} name";
        assert_eq!(clean(title), "Song \u{305}\u{305} name");
        assert!(!crate::ui::fit(title, 30).contains('\u{10EEEE}'), "a title can make the terminal draw a picture of ours in its text");
        assert!(!crate::ui::pieces(title).iter().any(|(piece, _)| piece.contains('\u{10EEEE}')));
    }

    #[test]
    fn what_comes_from_outside_loses_its_control_and_direction_characters() {
        assert_eq!(clean("a\u{1b}[31mb\u{7}c\u{202e}d\u{9b}e\nf"), "a [31mb cd e f");
    }

    #[test]
    fn the_keys_are_words() {
        assert_eq!(keys("↑↓ move · Enter open"), "Up or Down move, Enter open");
        assert_eq!(keys("Alt+↑↓ move"), "Alt+Up or Down move");
    }

    #[test]
    fn option_then_environment_then_file_decides_the_screen_reader_setting() {
        let cases = [
            (Some(Wanted::On), Some("off"), Wanted::Off, Wanted::On),
            (Some(Wanted::Off), Some("on"), Wanted::On, Wanted::Off),
            (Some(Wanted::Auto), Some("on"), Wanted::On, Wanted::Auto),
            (None, Some("on"), Wanted::Off, Wanted::On),
            (None, Some("off"), Wanted::On, Wanted::Off),
            (None, Some(" auto "), Wanted::On, Wanted::Auto),
            (None, Some("yes"), Wanted::On, Wanted::On),
            (None, Some(""), Wanted::Off, Wanted::Off),
            (None, None, Wanted::On, Wanted::On),
            (None, None, Wanted::Off, Wanted::Off),
            (None, None, Wanted::Auto, Wanted::Auto),
        ];
        for (option, env, file, want) in cases {
            assert_eq!(resolve(option, env, file), want, "option={option:?} env={env:?} file={file:?}");
        }
    }
}
