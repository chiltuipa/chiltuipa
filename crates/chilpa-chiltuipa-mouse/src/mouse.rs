//! What the pointer did, and what that comes to.

use crate::{Map, Target, Wheel};

/// Two presses on one row this close are a double click. Terminals send none.
pub const DOUBLE_MS: u64 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Down(Button),
    Up(Button),
    Drag(Button),
    Moved,
    Wheel(Direction),
}

/// One report of the terminal: a cell, what happened there, and whether Shift,
/// Ctrl or Alt was held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pointer {
    pub x: u16,
    pub y: u16,
    pub kind: Kind,
    pub modified: bool,
}

/// What the window is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Put the cursor on this row, as the arrow keys do.
    Select(usize),
    /// Open or play this row, as Enter does.
    Open(usize),
    /// Choose this row and open its menu, as `o` does.
    Menu(usize),
    /// A tab, by its place among the tabs.
    Tab(usize),
    /// A place in the progress line, 0 to 1000.
    Seek(u16),
}

/// The clicks so far. What does not depend on a clock or a screen.
#[derive(Clone, Debug)]
pub struct Mouse {
    /// The window for a double click, in milliseconds.
    pub double_ms: u64,
    last: Option<(u64, usize)>,
    wheel: Wheel,
}

impl Default for Mouse {
    fn default() -> Mouse {
        Mouse { double_ms: DOUBLE_MS, last: None, wheel: Wheel::default() }
    }
}

impl Mouse {
    /// One report at `now` milliseconds from any fixed start, which must not
    /// go back. Wheel events add to what [`Mouse::scroll`] gives; everything
    /// else may answer with an [`Act`].
    pub fn handle(&mut self, map: &Map, pointer: Pointer, now: u64) -> Option<Act> {
        match pointer.kind {
            Kind::Wheel(Direction::Up) if !pointer.modified => self.wheel.add(-1),
            Kind::Wheel(Direction::Down) if !pointer.modified => self.wheel.add(1),
            Kind::Down(Button::Left) if !pointer.modified => return self.press(map, pointer, now),
            Kind::Down(Button::Right) if !pointer.modified => return self.right_press(map, pointer),
            _ => {}
        }
        None
    }

    /// The rows the wheel moved since the last call, down positive, at most `limit`.
    pub fn scroll(&mut self, limit: usize) -> i32 {
        self.wheel.take(limit)
    }

    fn right_press(&mut self, map: &Map, pointer: Pointer) -> Option<Act> {
        self.last = None;
        match map.hit(pointer.x, pointer.y) {
            Some(Target::Row(row)) => Some(Act::Menu(row)),
            _ => None,
        }
    }

    fn press(&mut self, map: &Map, pointer: Pointer, now: u64) -> Option<Act> {
        let target = map.hit(pointer.x, pointer.y);
        let row = match target {
            Some(Target::Row(row)) => Some(row),
            _ => None,
        };
        let double = match (self.last, row) {
            (Some((then, last)), Some(row)) => last == row && now >= then && now - then <= self.double_ms,
            _ => false,
        };
        // A third press is the first of the next pair.
        self.last = row.filter(|_| !double).map(|row| (now, row));
        Some(match target? {
            Target::Row(row) if double => Act::Open(row),
            Target::Row(row) => Act::Select(row),
            Target::Tab(at) => Act::Tab(at),
            Target::Progress(at) => Act::Seek(at),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Area, List};

    fn map() -> Map {
        Map { tabs: vec![(Area::new(11, 0, 8, 1), 0)], list: Some(List { area: Area::new(0, 1, 40, 10), first: 0, count: 30 }), progress: Some(Area::new(6, 20, 50, 1)) }
    }

    fn down(x: u16, y: u16) -> Pointer {
        Pointer { x, y, kind: Kind::Down(Button::Left), modified: false }
    }

    #[test]
    fn a_click_selects_and_a_second_one_soon_after_opens() {
        let (map, mut mouse) = (map(), Mouse::default());
        assert_eq!(mouse.handle(&map, down(3, 4), 1000), Some(Act::Select(3)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1300), Some(Act::Open(3)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1400), Some(Act::Select(3)), "a third press starts a new pair");
    }

    #[test]
    fn a_slow_second_click_and_a_click_on_another_row_do_not_open() {
        let (map, mut mouse) = (map(), Mouse::default());
        assert_eq!(mouse.handle(&map, down(3, 4), 1000), Some(Act::Select(3)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1000 + DOUBLE_MS + 1), Some(Act::Select(3)));
        assert_eq!(mouse.handle(&map, down(3, 5), 1000 + DOUBLE_MS + 2), Some(Act::Select(4)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1000 + DOUBLE_MS + 3), Some(Act::Select(3)));
    }

    #[test]
    fn a_click_elsewhere_between_breaks_the_pair() {
        let (map, mut mouse) = (map(), Mouse::default());
        mouse.handle(&map, down(3, 4), 1000);
        assert_eq!(mouse.handle(&map, down(12, 0), 1050), Some(Act::Tab(0)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1100), Some(Act::Select(3)));
    }

    #[test]
    fn tabs_and_the_progress_line_answer_a_press() {
        let (map, mut mouse) = (map(), Mouse::default());
        assert_eq!(mouse.handle(&map, down(12, 0), 0), Some(Act::Tab(0)));
        assert_eq!(mouse.handle(&map, down(31, 20), 0), Some(Act::Seek(510)));
        assert_eq!(mouse.handle(&map, down(60, 20), 0), None);
    }

    #[test]
    fn only_a_plain_left_or_right_press_answers() {
        let (map, mut mouse) = (map(), Mouse::default());
        for kind in [Kind::Down(Button::Middle), Kind::Up(Button::Left), Kind::Up(Button::Right), Kind::Drag(Button::Left), Kind::Drag(Button::Right), Kind::Moved] {
            assert_eq!(mouse.handle(&map, Pointer { kind, ..down(3, 4) }, 0), None, "{kind:?}");
        }
        assert_eq!(mouse.handle(&map, Pointer { modified: true, ..down(3, 4) }, 0), None, "shift selects text in the terminal");
        assert_eq!(mouse.handle(&map, Pointer { kind: Kind::Down(Button::Right), modified: true, ..down(3, 4) }, 0), None, "shift+right goes to the terminal");
    }

    #[test]
    fn a_right_click_on_a_row_opens_its_menu_and_breaks_a_double_click() {
        let (map, mut mouse) = (map(), Mouse::default());
        let right = |x, y| Pointer { x, y, kind: Kind::Down(Button::Right), modified: false };
        assert_eq!(mouse.handle(&map, down(3, 4), 1000), Some(Act::Select(3)));
        assert_eq!(mouse.handle(&map, right(3, 4), 1050), Some(Act::Menu(3)));
        assert_eq!(mouse.handle(&map, down(3, 4), 1100), Some(Act::Select(3)), "right click broke the pair");
        assert_eq!(mouse.handle(&map, right(12, 0), 1200), None, "tab has no row menu");
        assert_eq!(mouse.handle(&map, right(79, 22), 1200), None, "empty area");
    }

    #[test]
    fn the_wheel_is_taken_in_one_sum() {
        let (map, mut mouse) = (map(), Mouse::default());
        for kind in [Kind::Wheel(Direction::Down), Kind::Wheel(Direction::Down), Kind::Wheel(Direction::Up), Kind::Wheel(Direction::Left)] {
            assert_eq!(mouse.handle(&map, Pointer { kind, ..down(3, 4) }, 0), None);
        }
        assert_eq!(mouse.scroll(50), crate::NOTCH);
        assert_eq!(mouse.scroll(50), 0);
    }

    #[test]
    fn a_clock_that_goes_back_is_not_a_double_click() {
        let (map, mut mouse) = (map(), Mouse::default());
        mouse.handle(&map, down(3, 4), 5000);
        assert_eq!(mouse.handle(&map, down(3, 4), 4900), Some(Act::Select(3)));
    }
}
