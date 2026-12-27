//! Where the terminal's own cursor stands: the one place that decides it.
//!
//! A screen reader follows the terminal cursor, so this is also where what
//! the listener is on is decided; the draw code asks here and does not work
//! it out from the state itself. Later the spoken text for the selection, the
//! page and the notice comes from here too, so that the plain view and the
//! drawn view are two views of the same state.
//!
//! Invariants: no I/O; the answer is a function of the state alone; the
//! column is counted in terminal cells (a wide character counts two), not in
//! bytes or characters, and never points into the middle of a character.

use super::App;
use unicode_width::UnicodeWidthStr;

/// What the cursor of the terminal stands for in the last state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    /// Cells between the colon of the command line and its cursor; none
    /// while no command line is open.
    pub command_column: Option<u16>,
}

impl App {
    pub fn focus(&self) -> Focus {
        Focus { command_column: self.command.as_ref().map(|line| line.text[..line.at].width() as u16) }
    }
}
