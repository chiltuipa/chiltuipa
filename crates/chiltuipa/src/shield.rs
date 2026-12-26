//! The one place a picture command reaches the terminal (#263).
//!
//! A picture is a placeholder character in a cell, and in the first of its cells the command that sends it
//! (`ESC _G ... ESC \`). The step that takes control characters out of a page (`ui::clean`) must never see such a
//! command: it would strip the escapes and leave the picture's data as text on the screen. So every frame goes
//! through `take` (the commands leave their cells, whoever put them there), then the cleaning, then `give` (the
//! commands go back, in the cells that still show their picture). Nothing else writes an escape into a cell.
//!
//! Invariants: after `take` no cell holds an escape from a picture; `give` writes only a command that starts and
//! ends whole; a command that does not is dropped and logged, never sent.

use ratatui::buffer::Buffer;

/// Kitty's placeholder: the character a picture is drawn with.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// Commands taken out of their cells: where, and what.
#[derive(Default)]
pub struct Held(Vec<(u16, u16, String)>);

impl Held {
    /// A command for the cell at `x`, `y`, to be given back with the rest.
    pub fn add(&mut self, x: u16, y: u16, command: String) {
        self.0.push((x, y, command));
    }
}

/// Whether `command` is graphics commands from end to end: kitty's, or kitty's wrapped for tmux.
pub fn whole(command: &str) -> bool {
    let kitty = command.starts_with("\x1b_G") && command.ends_with("\x1b\\");
    let tmux = command.starts_with("\x1bPtmux;\x1b\x1b_G") && command.ends_with("\x1b\\\x1b\\");
    (kitty || tmux) && command.chars().all(|c| c == '\x1b' || !c.is_control())
}

/// Takes the commands out of the cells of `buffer`: what stands before a cell's placeholder is a command.
pub fn take(buffer: &mut Buffer) -> Held {
    let mut held = Held::default();
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buffer[(x, y)];
            let Some(at) = cell.symbol().find(PLACEHOLDER) else { continue };
            if at == 0 || !cell.symbol()[..at].contains('\x1b') { continue; }
            let command = cell.symbol()[..at].to_string();
            let rest = cell.symbol()[at..].to_string();
            cell.set_symbol(&rest);
            if whole(&command) {
                held.add(x, y, command);
            } else {
                eprintln!("chiltuipa: a picture command that is not whole was dropped at {x},{y} ({} bytes)", command.len());
            }
        }
    }
    held
}

/// Gives the commands back after the cleaning, to the cells that still show their picture.
pub fn give(held: Held, buffer: &mut Buffer) {
    for (x, y, command) in held.0 {
        if !whole(&command) || !buffer.area.contains((x, y).into()) { continue; }
        let cell = &mut buffer[(x, y)];
        if !cell.symbol().starts_with(PLACEHOLDER) { continue; }
        let symbol = format!("{command}{}", cell.symbol());
        cell.set_symbol(&symbol);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    const SEND: &str = "\x1b_Gq=2,i=7,a=T,U=1,f=32,t=d,s=26,v=30,c=2,r=1,m=1;AAAA\x1b\\\x1b_Gq=2,m=0;AAAA\x1b\\";

    /// A page whose first cell carries a picture's command (however it got there) and whose second cell holds a
    /// control sequence from outside text.
    fn page() -> Buffer {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 6, 1));
        buffer[(0, 0)].set_symbol(&format!("{SEND}{PLACEHOLDER}"));
        buffer[(1, 0)].set_symbol(&PLACEHOLDER.to_string());
        buffer[(3, 0)].set_symbol("\x1b[31m");
        buffer
    }

    #[test]
    fn the_cleaning_never_sees_a_command_and_the_command_comes_back_whole() {
        let mut buffer = page();
        let held = take(&mut buffer);
        assert!(!buffer[(0, 0)].symbol().contains('\x1b'), "an escape stayed in the page for the cleaning");
        crate::ui::clean_for_tests(&mut buffer);
        assert_eq!(buffer[(3, 0)].symbol(), "[31m", "the cleaning still works on text");
        give(held, &mut buffer);
        assert_eq!(buffer[(0, 0)].symbol(), format!("{SEND}{PLACEHOLDER}"));
    }

    #[test]
    fn without_the_shield_the_cleaning_makes_the_data_text() {
        // The first version of the signs: the control of the old order, to show what the test above is for.
        let mut buffer = page();
        crate::ui::clean_for_tests(&mut buffer);
        assert!(!buffer[(0, 0)].symbol().contains('\x1b') && buffer[(0, 0)].symbol().contains("AAAA"), "{:?}", buffer[(0, 0)].symbol());
    }

    #[test]
    fn a_command_that_is_cut_is_dropped_and_never_sent() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 1));
        buffer[(0, 0)].set_symbol(&format!("\x1b_Gq=2;AAAA{PLACEHOLDER}"));
        buffer[(1, 0)].set_symbol(&format!("_Gq=2;AAAA\x1b\\{PLACEHOLDER}"));
        let held = take(&mut buffer);
        give(held, &mut buffer);
        assert!(buffer.content().iter().all(|c| !c.symbol().contains('\x1b')), "a cut command was given back");
    }

    #[test]
    fn a_command_is_not_given_to_a_cell_that_no_longer_shows_its_picture() {
        let mut buffer = page();
        let held = take(&mut buffer);
        buffer[(0, 0)].set_symbol("x");
        give(held, &mut buffer);
        assert_eq!(buffer[(0, 0)].symbol(), "x");
    }
}
