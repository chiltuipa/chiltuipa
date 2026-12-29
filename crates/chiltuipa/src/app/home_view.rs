//! The home page as shelves: what the keys and the mouse do to them.
//!
//! The page stays one flat list of rows (`Rows::Mixed`, the cursor is an index);
//! shelves are only a way to lay out and draw it (`ui/shelves.rs`, with the
//! plain arithmetic in `chilpa-chiltuipa-home`). So Enter, the screen reader and the plain
//! lines keep working, and every move here ends as `Page::move_to`.
//!
//! Invariants: nothing is done unless the last frame drew shelves (`shelf.tile`
//! is set by the drawing and cleared at the start of every frame), so a key is
//! never taken by a view that is not on screen; the choice of view is kept in
//! chiltuipa's own config and never in Chilpa's settings; with the screen
//! reader mode on the view is lines whatever was chosen.

use super::{App, Item, Rows};
use chilpa_api::navigation::Screen;
use crate::shelf_layout::{Move, Placed, RowKind, Scroll, Tile};
use crate::views::View;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;

/// Where the mouse map's list of tiles lives: a column no real thing is in. The pointer is
/// translated into it (`App::shelf_pointer`), because the map knows lists of lines only.
pub(crate) const VIRTUAL_X: u16 = u16::MAX - 1;

/// What the last frame drew of the shelves.
#[derive(Default)]
pub struct Drawn {
    pub scroll: Scroll,
    /// The size of a tile while shelves are on screen; none when the page is drawn as lines.
    pub tile: Option<Tile>,
    pub placed: Vec<Placed>,
    pub area: Rect,
    /// The rows changed after the last frame: a press on a tile now would mean a tile the listener did not see.
    pub stale: bool,
}

impl App {
    /// The view the home page is in now: lines in the screen reader mode.
    pub fn home_view(&self) -> View {
        if self.reader.on || self.home_begin() { View::Lines } else { self.config.home_view }
    }

    /// Whether shelves are on screen and take the keys.
    fn shelves_on(&self) -> bool {
        self.shelf.tile.is_some()
            && self.command.is_none()
            && self.tabs.current().screen == Screen::Home
            && self.queue.is_none()
            && self.sheet.is_none()
            && self.menu.is_none()
            && !self.immersive
            && !self.page_over()
    }

    /// The shelves of the rows the page has now.
    fn shelf_list(&mut self) -> Vec<crate::shelf_layout::Shelf> {
        match &self.page().rows {
            Rows::Mixed(items) => crate::shelf_layout::shelves(&items.iter().map(|i| if matches!(i, Item::Heading(_)) { RowKind::Heading } else { RowKind::Tile }).collect::<Vec<_>>()),
            _ => Vec::new(),
        }
    }

    fn shelf_step(&mut self, mv: Move) {
        let shelves = self.shelf_list();
        let page = self.page();
        let to = crate::shelf_layout::step(&shelves, page.cursor, mv);
        page.move_to(to, 1);
        self.pointer.still = false;
    }

    /// How many shelves one screen holds, less the one that stays in view.
    fn shelf_screen(&self) -> usize {
        self.room.saturating_sub(1).max(1)
    }

    /// What the keymap resolved a key to (`list.down`, `list.first`, ...), moved along the shelves: so a letter
    /// the listener bound by hand, `gg` and `G` of the vi keymap, and the half pages do here what they do on any
    /// list. True when it was one of those.
    pub(super) fn shelf_action(&mut self, action: &str) -> bool {
        if !self.shelves_on() {
            return false;
        }
        let mv = match action {
            "list.up" => Move::Up,
            "list.down" => Move::Down,
            "list.pageUp" => Move::UpBy(self.shelf_screen()),
            "list.pageDown" => Move::DownBy(self.shelf_screen()),
            "list.halfUp" => Move::UpBy((self.shelf_screen() / 2).max(1)),
            "list.halfDown" => Move::DownBy((self.shelf_screen() / 2).max(1)),
            "list.first" => Move::Top,
            "list.last" => Move::Bottom,
            _ => return false,
        };
        self.notice.clear();
        self.shelf_step(mv);
        true
    }

    /// The keys of the shelves; true when one was taken. Enter and everything else are the list's.
    pub(super) fn shelf_key(&mut self, event: &KeyEvent) -> bool {
        if !self.shelves_on() || !(event.modifiers - KeyModifiers::SHIFT).is_empty() {
            return false;
        }
        let mv = match event.code {
            KeyCode::Left | KeyCode::Char('h') => Move::Left,
            KeyCode::Right | KeyCode::Char('l') => Move::Right,
            KeyCode::Up | KeyCode::Char('k') => Move::Up,
            KeyCode::Down | KeyCode::Char('j') => Move::Down,
            KeyCode::Tab if event.modifiers.is_empty() => Move::NextShelf,
            KeyCode::BackTab => Move::PrevShelf,
            KeyCode::Home => Move::Start,
            KeyCode::End => Move::End,
            KeyCode::PageUp => Move::UpBy(self.shelf_screen()),
            KeyCode::PageDown => Move::DownBy(self.shelf_screen()),
            _ => return false,
        };
        self.notice.clear();
        self.shelf_step(mv);
        true
    }

    /// The wheel, turned vertically by `rows` notches (down positive): a shelf a notch.
    pub(super) fn shelf_wheel(&mut self, rows: i32) -> bool {
        if !self.shelves_on() {
            return false;
        }
        for _ in 0..rows.unsigned_abs() {
            self.shelf_step(if rows > 0 { Move::Down } else { Move::Up });
        }
        true
    }

    /// A sideways wheel, or the wheel with Shift: along the shelf. True when it was one.
    pub(super) fn shelf_sideways(&mut self, event: &crossterm::event::MouseEvent) -> bool {
        use crossterm::event::MouseEventKind as K;
        if !self.shelves_on() {
            return false;
        }
        let shift = event.modifiers.contains(KeyModifiers::SHIFT);
        let mv = match event.kind {
            K::ScrollLeft => Move::Left,
            K::ScrollRight => Move::Right,
            K::ScrollUp if shift => Move::Left,
            K::ScrollDown if shift => Move::Right,
            _ => return false,
        };
        self.shelf_step(mv);
        true
    }

    /// A press on a tile as a press on that row of the virtual list the drawing put in the map; a press
    /// elsewhere on the shelves (a heading, a gap) as one on nothing.
    pub(super) fn shelf_pointer(&self, pointer: chilpa_chiltuipa_mouse::Pointer) -> chilpa_chiltuipa_mouse::Pointer {
        let area = self.shelf.area;
        if self.shelf.stale {
            return chilpa_chiltuipa_mouse::Pointer { x: u16::MAX, y: u16::MAX, ..pointer };
        }
        if self.shelf.tile.is_none() || !area.contains((pointer.x, pointer.y).into()) {
            return pointer;
        }
        let row = self.shelf.tile.and_then(|tile| crate::shelf_layout::tile_at(&self.shelf.placed, pointer.x - area.x, pointer.y - area.y, &tile));
        match row.and_then(|row| u16::try_from(row).ok()) {
            Some(row) => chilpa_chiltuipa_mouse::Pointer { x: VIRTUAL_X, y: row, ..pointer },
            None => chilpa_chiltuipa_mouse::Pointer { x: u16::MAX, y: u16::MAX, ..pointer },
        }
    }

    /// `v` on the home page: the next view, said, and kept for the next start. In the screen reader
    /// mode the view is lines and stays so; the key says that.
    pub(super) fn home_view_key(&mut self, event: &KeyEvent) -> bool {
        let on_home = self.tabs.current().screen == Screen::Home && self.queue.is_none() && self.sheet.is_none() && self.menu.is_none() && !self.immersive && !self.page_over();
        if !on_home || event.code != KeyCode::Char('v') || !event.modifiers.is_empty() {
            return false;
        }
        // The first-start page is lines, as the screen reader mode is: the key says so and does not change the saved view.
        let locked = self.reader.on || self.home_begin();
        if !locked {
            self.config.home_view = self.config.home_view.next();
        }
        // Literals, so that the extractor sees every text.
        self.notice = match self.home_view() {
            View::Shelves => self.api.t("Home: shelves"),
            View::Lines => self.api.t("Home: lines"),
        };
        if !locked {
            if let Err(why) = self.config.save() {
                self.notice = why;
            }
        }
        true
    }
}
