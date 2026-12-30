//! The mouse: reporting switched on and off, and what a click and the wheel
//! do to the window. What a click means from where things were drawn is
//! `chilpa-chiltuipa-mouse`; this is the terminal's side of it and the calls into the
//! window.
//!
//! Invariants: every act is a state change a key already makes (the cursor
//! on a row as the arrow keys put it, Enter's open, the tab keys' tab, a
//! seek), so the terminal cursor a screen reader follows is moved by the
//! same drawing code and nothing is done that the keyboard cannot do; no
//! click is read while the command line, a menu or a sheet is open (the wheel
//! still scrolls those, as the arrow keys do); with the mouse off (setting
//! or `--no-mouse`) reporting is never switched on, so the terminal keeps
//! its own selection; what the terminal reports is read by crossterm and
//! never reaches the screen as text.

use super::{App, Item};
use chilpa_chiltuipa_mouse::{Act, Area, Button, Direction, Kind, Map, Mouse, Pointer};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use crossterm::{execute, Command};
use std::io::stdout;
use std::time::Instant;

/// Clicks and the wheel are reported (X10 button reports, in the SGR form so that columns
/// past 223 work). No motion reports are asked for: nothing here uses them and each one would
/// wake the window.
pub struct Capture;

/// Every mouse reporting mode off, whichever was on.
pub struct Release;

impl Command for Capture {
    fn write_ansi(&self, f: &mut impl std::fmt::Write) -> std::fmt::Result {
        f.write_str("\x1b[?1000h\x1b[?1006h")
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        crossterm::event::EnableMouseCapture.execute_winapi()
    }
}

impl Command for Release {
    fn write_ansi(&self, f: &mut impl std::fmt::Write) -> std::fmt::Result {
        f.write_str("\x1b[?1006l\x1b[?1015l\x1b[?1003l\x1b[?1002l\x1b[?1000l")
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        crossterm::event::DisableMouseCapture.execute_winapi()
    }
}

/// What the window knows of the mouse.
pub struct State {
    /// Where the last frame drew things.
    pub map: Map,
    mouse: Mouse,
    started: Instant,
    /// `--no-mouse`: off for this run whatever the setting says; the setting is not changed.
    pub refused: bool,
    /// Reporting is on in the terminal now.
    reporting: bool,
    /// A click put the cursor on a row: the list is not scrolled to keep a margin, or the row a second
    /// click lands on would not be the row of the first. Ends with the next key or turn of the wheel.
    pub still: bool,
    /// Right pane rectangle of `:plugins` when drawn side-by-side (or full right pane), for mouse wheel routing.
    pub plugins_right: Option<Area>,
    /// Outer border rectangle of the open context menu.
    pub menu_area: Option<Area>,
    /// Inner entry rectangle of the open context menu (one row per entry).
    pub menu_inside: Option<Area>,
    last_wheel_pos: Option<(u16, u16)>,
}

impl Default for State {
    fn default() -> State {
        State {
            map: Map::default(),
            mouse: Mouse::default(),
            started: Instant::now(),
            refused: false,
            reporting: false,
            still: false,
            plugins_right: None,
            menu_area: None,
            menu_inside: None,
            last_wheel_pos: None,
        }
    }
}

pub fn area_of(rect: ratatui::layout::Rect) -> Area {
    Area::new(rect.x, rect.y, rect.width, rect.height)
}

fn pointer_of(event: &MouseEvent) -> Pointer {
    let button = |button: MouseButton| match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    };
    let kind = match event.kind {
        MouseEventKind::Down(b) => Kind::Down(button(b)),
        MouseEventKind::Up(b) => Kind::Up(button(b)),
        MouseEventKind::Drag(b) => Kind::Drag(button(b)),
        MouseEventKind::Moved => Kind::Moved,
        MouseEventKind::ScrollUp => Kind::Wheel(Direction::Up),
        MouseEventKind::ScrollDown => Kind::Wheel(Direction::Down),
        MouseEventKind::ScrollLeft => Kind::Wheel(Direction::Left),
        MouseEventKind::ScrollRight => Kind::Wheel(Direction::Right),
    };
    Pointer { x: event.column, y: event.row, kind, modified: !event.modifiers.is_empty() }
}

impl App {
    /// Whether the mouse is to be read now.
    pub fn mouse_on(&self) -> bool {
        self.config.mouse && !self.pointer.refused
    }

    /// Reporting on in the terminal, when the mouse is on. Called once the window is on the
    /// alternate screen.
    pub fn mouse_start(&mut self) {
        let on = self.mouse_on();
        self.report(on);
    }

    /// After the terminal was given back and taken again (a stop and a continue): reporting is
    /// switched on again if it is wanted.
    pub fn mouse_resume(&mut self) {
        self.pointer.reporting = false;
        self.mouse_start();
    }

    fn report(&mut self, on: bool) {
        if on == self.pointer.reporting {
            return;
        }
        let _ = if on { execute!(stdout(), Capture) } else { execute!(stdout(), Release) };
        self.pointer.reporting = on;
    }

    /// `:mouse on`, `:mouse off`. The setting is kept for the next start.
    pub(super) fn mouse_command(&mut self, rest: &str) -> Result<(), String> {
        match rest {
            "on" | "off" => {
                self.config.mouse = rest == "on";
                let saved = self.config.save();
                if self.pointer.refused && rest == "on" {
                    self.notice = "The mouse is off for this run (--no-mouse); the setting is on for the next".into();
                }
                let on = self.mouse_on();
                self.report(on);
                saved
            }
            _ => Err("mouse on or mouse off".into()),
        }
    }

    /// One report of the terminal. True when the window needs drawing again.
    pub fn mouse(&mut self, event: MouseEvent) -> bool {
        let _keep = crate::services::Keeping::new();
        if self.boss.is_some() || !self.mouse_on() {
            return false;
        }
        self.last_input = Some(std::time::Instant::now());
        let stopped = if matches!(event.kind, MouseEventKind::Down(_) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown | MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight) {
            let had_line = !self.intro_line.is_empty();
            self.intro_line.clear();
            self.stop_intro() || had_line
        } else {
            false
        };
        // When a context menu is open, a click on an entry does it and a click outside closes it.
        if self.menu.is_some()
            && self.command.is_none()
            && self.sheet.is_none()
            && !self.playlist_asks()
            && event.modifiers.is_empty()
            && matches!(event.kind, MouseEventKind::Down(MouseButton::Left | MouseButton::Right))
        {
            let left = matches!(event.kind, MouseEventKind::Down(MouseButton::Left));
            return self.menu_click(event.column, event.row, left);
        }
        // Sideways along a shelf, when shelves are shown; a press on a tile is a press on its row.
        if self.shelf_sideways(&event) {
            return true;
        }
        let pointer = self.shelf_pointer(pointer_of(&event));
        if matches!(pointer.kind, Kind::Wheel(Direction::Up | Direction::Down)) && !pointer.modified {
            self.pointer.last_wheel_pos = Some((pointer.x, pointer.y));
        }
        self.pointer.mouse.double_ms = self.config.double_click;
        let now = self.pointer.started.elapsed().as_millis() as u64;
        let act = self.pointer.mouse.handle(&self.pointer.map, pointer, now);
        // A line being typed, a menu or a sheet is answered by its own keys.
        let Some(act) = act.filter(|_| self.command.is_none() && self.menu.is_none() && self.sheet.is_none() && !self.playlist_asks()) else { return stopped };
        let over = self.page_over();
        if over && self.page_asks() {
            return stopped;
        }
        if std::mem::take(&mut self.rating.waiting) {
            self.notice.clear();
        }
        match act {
            Act::Select(_) | Act::Open(_) | Act::Menu(_) if self.page_beneath() => return stopped,
            Act::Menu(_) if over => return stopped,
            Act::Menu(row) => {
                if self.select(row) {
                    self.list("menu");
                    if let Some(menu) = &mut self.menu {
                        menu.at = Some((event.column, event.row));
                    }
                    return true;
                }
                return stopped;
            }
            Act::Select(row) if over => self.page_click(row, false),
            Act::Open(row) if over => self.page_click(row, true),
            Act::Select(row) => {
                if self.select(row) && self.home_begin() && matches!(self.item(row), Some(Item::Begin { .. })) {
                    self.list("play");
                }
            }
            Act::Open(row) => {
                if self.select(row) {
                    self.list("play");
                }
            }
            // A slip of the mouse must not make the rest of a password keys of another page.
            Act::Tab(_) if self.servers_page.as_ref().is_some_and(|page| *page.mode() == chilpa_chiltuipa_serverlist::Mode::Setup) => {
                self.notice = "Escape ends adding the server first".into();
            }
            Act::Tab(at) => {
                if at < self.tabs.routes().len() {
                    self.close_pages();
                    self.tabs.activate(at);
                    self.load();
                }
            }
            Act::Seek(thousandths) => {
                if self.now.live || self.radio_active() {
                    self.notice = chilpa_i18n::t("Cannot seek in live radio.");
                } else {
                    let (playing, total) = (!self.now.path.is_empty(), self.place().1);
                    if playing && total > 0.0 {
                        self.seek(total * f64::from(thousandths) / 1000.0);
                    }
                }
            }
        }
        true
    }

    /// The wheel of everything that was read since the last call, as list steps. True when the
    /// window needs drawing again.
    pub fn wheel(&mut self) -> bool {
        let rows = self.pointer.mouse.scroll(self.room.max(1));
        let wheel_pos = self.pointer.last_wheel_pos.take();
        if rows == 0 || self.command.is_some() || self.playlist_asks() {
            return false;
        }
        self.intro_line.clear();
        self.stop_intro();
        self.pointer.still = false;
        // The immersive view over a page: the list under both is not seen, so it does not move.
        if self.page_beneath() {
            return false;
        }
        if self.page_over() {
            self.page_wheel_at(rows, wheel_pos);
            return true;
        }
        if self.shelf_wheel(rows) {
            return true;
        }
        for _ in 0..rows.unsigned_abs() {
            self.list(if rows > 0 { "down" } else { "up" });
        }
        true
    }

    /// A plain click while the context menu is open: on an entry selects (and left-click runs) it,
    /// on the frame does nothing, and outside closes the menu.
    fn menu_click(&mut self, x: u16, y: u16, left: bool) -> bool {
        if let Some(inside) = self.pointer.menu_inside.filter(|area| area.contains(x, y)) {
            let row = usize::from(y - inside.y);
            let exists = self.menu.as_ref().is_some_and(|menu| row < menu.entries.len());
            if exists {
                if let Some(menu) = &mut self.menu {
                    menu.cursor = row;
                }
                if left {
                    self.list("play");
                }
            }
            return true;
        }
        if self.pointer.menu_area.is_some_and(|area| area.contains(x, y)) {
            return true;
        }
        self.menu = None;
        true
    }

    /// The cursor on a row, as the arrow keys put it; false for a heading, which is not a row.
    fn select(&mut self, row: usize) -> bool {
        let is_row = row < self.page().rows.len() && !matches!(self.item(row), None | Some(Item::Heading(_)));
        if is_row {
            self.page().move_to(row, 1);
            self.pointer.still = true;
        }
        is_row
    }
}
