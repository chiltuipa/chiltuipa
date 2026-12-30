//! Choosing the playlist that tracks go to.
//!
//! The listener types to narrow the list; when the typed text is a good name
//! that no playlist has, the last row offers to make it. The caller gives the
//! playlists it read (with whether each takes these tracks, as the facade
//! says) and gets back a [`Choice`] to carry out.
//!
//! Invariants: the cursor is on a row that exists whenever there is one;
//! typing puts the cursor on the first row; a playlist that does not take the
//! tracks is shown and cannot be chosen (it says why in [`PickError`]); text
//! with a control character is never added to the field.

use crate::name::{clean, NameError};
use crate::origin::Why;
use std::fmt;

/// A playlist as the picker needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: i64,
    pub name: String,
    /// How many of the chosen tracks it already holds.
    pub present: usize,
    /// Whether it takes these tracks, as the facade says.
    pub accepts: bool,
    /// The server or plugin it belongs to, by the name its owner gave it; empty for the library's own.
    pub origin: String,
    /// Why it does not take them, when it does not.
    pub why: Option<Why>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Target(Target),
    /// Make a playlist of this name.
    Create(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Existing(i64),
    New(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickError {
    /// Nothing to choose.
    NoRow,
    /// This playlist does not take these tracks.
    NotAccepted(String, Why),
    Name(NameError),
}

impl fmt::Display for PickError {
    /// The English msgids; the caller translates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PickError::NoRow => f.write_str("No playlist matches; type a name to make one"),
            PickError::NotAccepted(_, Why::ReadOnly) => f.write_str("That playlist is read only"),
            PickError::NotAccepted(_, Why::NotNow) => f.write_str("That playlist's server cannot take changes now"),
            PickError::NotAccepted(_, Why::NotHere) => f.write_str("That playlist is not changed from here yet"),
            PickError::NotAccepted(_, Why::OtherSource) => f.write_str("That playlist takes only tracks of its own source"),
            PickError::Name(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for PickError {}

#[derive(Clone, Debug)]
pub struct Picker {
    targets: Vec<Target>,
    text: String,
    cursor: usize,
}

impl Picker {
    pub fn new(targets: Vec<Target>, text: &str) -> Picker {
        let mut picker = Picker { targets, text: String::new(), cursor: 0 };
        for c in text.chars() {
            picker.push(c);
        }
        picker
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn push(&mut self, c: char) {
        if !c.is_control() && !crate::name::is_invisible(c) && self.text.chars().count() < crate::name::MAX_NAME {
            self.text.push(c);
            self.cursor = 0;
        }
    }

    pub fn pop(&mut self) {
        self.text.pop();
        self.cursor = 0;
    }

    /// The rows now: the playlists whose names hold every word typed, best
    /// kept in the order given, then the offer to make the typed name.
    pub fn rows(&self) -> Vec<Row> {
        let words: Vec<String> = self.text.to_lowercase().split_whitespace().map(str::to_string).collect();
        let mut rows: Vec<Row> = self
            .targets
            .iter()
            .filter(|target| {
                let name = target.name.to_lowercase();
                words.iter().all(|word| name.contains(word))
            })
            .cloned()
            .map(Row::Target)
            .collect();
        if let Ok(name) = clean(&self.text) {
            let same = self.targets.iter().any(|target| target.name.to_lowercase() == name.to_lowercase());
            if !same {
                rows.push(Row::Create(name));
            }
        }
        rows
    }

    pub fn down(&mut self) {
        let last = self.rows().len().saturating_sub(1);
        self.cursor = (self.cursor + 1).min(last);
    }

    pub fn up(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn page_down(&mut self, by: usize) {
        let last = self.rows().len().saturating_sub(1);
        self.cursor = (self.cursor + by.max(1)).min(last);
    }

    pub fn page_up(&mut self, by: usize) {
        self.cursor = self.cursor.saturating_sub(by.max(1));
    }

    pub fn first(&mut self) {
        self.cursor = 0;
    }

    pub fn last(&mut self) {
        self.cursor = self.rows().len().saturating_sub(1);
    }

    pub fn choice(&self) -> Result<Choice, PickError> {
        match self.rows().into_iter().nth(self.cursor) {
            None => Err(PickError::NoRow),
            Some(Row::Create(name)) => clean(&name).map(Choice::New).map_err(PickError::Name),
            Some(Row::Target(target)) if target.accepts => Ok(Choice::Existing(target.id)),
            Some(Row::Target(target)) => Err(PickError::NotAccepted(target.name, target.why.unwrap_or(Why::ReadOnly))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: i64, name: &str, accepts: bool) -> Target {
        Target { id, name: name.into(), present: 0, accepts, origin: String::new(), why: (!accepts).then_some(Why::ReadOnly) }
    }

    #[test]
    fn escape_in_the_text_is_not_added_and_an_empty_list_offers_the_name() {
        let mut picker = Picker::new(Vec::new(), "");
        assert_eq!(picker.choice(), Err(PickError::NoRow));
        for c in "Road\u{1b}\u{200B}".chars() {
            picker.push(c);
        }
        assert_eq!(picker.text(), "Road");
        assert_eq!(picker.rows(), vec![Row::Create("Road".into())]);
        assert_eq!(picker.choice(), Ok(Choice::New("Road".into())));
    }

    #[test]
    fn a_typed_duplicate_of_a_playlist_offers_no_second_one() {
        let picker = Picker::new(vec![target(1, "Road", true)], "ROAD");
        assert_eq!(picker.rows(), vec![Row::Target(target(1, "Road", true))]);
        assert_eq!(picker.choice(), Ok(Choice::Existing(1)));
        let picker = Picker::new(vec![target(2, "Road", false)], "road");
        assert_eq!(picker.choice(), Err(PickError::NotAccepted("Road".into(), Why::ReadOnly)));
    }

    #[test]
    fn narrowing_and_making() {
        let mut picker = Picker::new(vec![target(1, "Evening Jazz", true), target(2, "Road", true), target(3, "Server list", false)], "");
        assert_eq!(picker.rows().len(), 3);
        for c in "jazz".chars() {
            picker.push(c);
        }
        assert_eq!(picker.rows(), vec![Row::Target(target(1, "Evening Jazz", true)), Row::Create("jazz".into())]);
        assert_eq!(picker.choice(), Ok(Choice::Existing(1)));
        picker.down();
        assert_eq!(picker.choice(), Ok(Choice::New("jazz".into())));
        let mut picker = Picker::new(vec![target(3, "Server list", false)], "server");
        assert_eq!(picker.choice(), Err(PickError::NotAccepted("Server list".into(), Why::ReadOnly)));
        picker.push('\u{1b}');
        assert_eq!(picker.text(), "server");
    }

    #[test]
    fn page_home_and_end_clamp_to_the_visible_rows() {
        let targets: Vec<Target> = (0..12).map(|i| target(i + 1, &format!("List {i:02}"), true)).collect();
        let mut picker = Picker::new(targets, "");
        assert_eq!(picker.cursor(), 0);
        picker.page_down(5);
        assert_eq!(picker.cursor(), 5);
        picker.last();
        assert_eq!(picker.cursor(), 11);
        picker.page_up(4);
        assert_eq!(picker.cursor(), 7);
        picker.first();
        assert_eq!(picker.cursor(), 0);
        picker.page_up(4);
        assert_eq!(picker.cursor(), 0);
        picker.page_down(0);
        assert_eq!(picker.cursor(), 1);
    }
}
