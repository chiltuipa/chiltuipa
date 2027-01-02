//! The one question before a playlist is deleted.
//!
//! Invariants: only the key `y` (or `Y`) says yes; Enter, Space and any other key
//! leave the question open (a held-down key must not delete), and `n` (or `N`) or Escape
//! (the caller's) says no.

/// The longest origin the question names, in characters: it stands on one line with the playlist's name and the answer.
const MAX_ASKED: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub id: i64,
    pub name: String,
    /// The music server or plugin it is deleted at, by the name the listener gave it; empty for the library's own.
    pub origin: String,
    /// A smart playlist of Chilpa, whose id is not a playlist's.
    pub smart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Not an answer: the question stays.
    Open,
}

impl Confirm {
    pub fn new(id: i64, name: &str) -> Confirm {
        Confirm { id, name: crate::origin::plain(name, 120), origin: String::new(), smart: false }
    }

    /// The question about a playlist of a server or plugin, which is deleted there.
    pub fn at(id: i64, name: &str, origin: &str) -> Confirm {
        Confirm { origin: crate::origin::plain(origin, MAX_ASKED), ..Confirm::new(id, name) }
    }

    pub fn smart(id: i64, name: &str) -> Confirm {
        Confirm { smart: true, ..Confirm::new(id, name) }
    }

    pub fn answer(&self, key: char) -> Answer {
        match key {
            'y' | 'Y' => Answer::Yes,
            'n' | 'N' => Answer::No,
            _ => Answer::Open,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_holds_no_control_character() {
        let ask = Confirm::new(3, "Mix\u{1b}[2J\n\u{7}x");
        assert!(!ask.name.chars().any(char::is_control), "{:?}", ask.name);
        assert_eq!(ask.name, "Mix[2Jx");
    }

    #[test]
    fn the_question_names_the_place_it_deletes_at_and_keeps_it_short() {
        assert_eq!(Confirm::new(3, "Mix").origin, "");
        assert_eq!(Confirm::at(3, "Mix", "Ho\u{1b}me").origin, "Home");
        assert_eq!(Confirm::at(3, "Mix", &"x".repeat(60)).origin.chars().count(), MAX_ASKED);
    }

    #[test]
    fn only_y_deletes() {
        let ask = Confirm::new(3, "Late");
        assert_eq!(ask.answer('y'), Answer::Yes);
        assert_eq!(ask.answer('n'), Answer::No);
        assert_eq!(ask.answer('Y'), Answer::Yes);
        assert_eq!(ask.answer('N'), Answer::No);
        assert_eq!(ask.answer('\n'), Answer::Open);
        assert_eq!(ask.answer(' '), Answer::Open);
    }
}
