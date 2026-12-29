//! What a mouse does in a terminal window.
//!
//! The terminal part reports where each thing was drawn ([`Map`]) and what
//! the pointer did ([`Pointer`]); this crate says what that means ([`Act`]):
//! a row chosen, a row opened by a double click, a row menu by a right click,
//! the list scrolled, a tab chosen, a place in the progress line. It never
//! touches the terminal, a clock or a file: the time comes in as milliseconds.
//!
//! Invariants: the answer is a function of the map, the pointer and the
//! clicks before; nothing is answered for a pointer outside every area, for
//! a button other than the left or right one (except the wheel), or for a
//! click with a modifier held (the terminal's own text selection uses those);
//! a row index in an answer is always below the count the map was given.

#![forbid(unsafe_code)]

mod map;
mod mouse;
mod wheel;

pub use map::{Area, List, Map, Target};
pub use mouse::{Act, Button, Direction, Kind, Mouse, Pointer, DOUBLE_MS};
pub use wheel::{Wheel, NOTCH};
