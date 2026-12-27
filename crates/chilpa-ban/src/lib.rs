//! Whether a song names somebody on a list of artists, by the names already in hand.
//!
//! Chilpa compares names without case and accents only; this also knows "The Fen" and "Fen, The", letters like
//! "ø" and "ß", and the kinds of quotes and dashes as one name ([`key`]). The list is Chilpa's and nothing here
//! keeps one: the caller gives the names on it.
//!
//! Invariants: names are compared as a whole and never in part, so a short name never hits a longer one; with nobody
//! on the list nobody is named; no file is read.

mod name;
mod song;

pub use name::key;
use std::collections::{HashMap, HashSet};

/// The names on the list: as a set, and by their first three letters (a name of fewer letters: by all of them), so that
/// the question whether a credit has a listed name inside it is asked of the few names that begin where the credit has
/// a letter, and not of all of them.
#[derive(Clone, Debug, Default)]
pub struct Names {
    set: HashSet<String>,
    by_start: HashMap<String, Vec<String>>,
    /// The ASCII letters some name begins with, one bit each: most places in a credit are passed without a lookup.
    ascii_starts: u128,
}

impl PartialEq for Names {
    fn eq(&self, other: &Names) -> bool {
        self.set == other.set
    }
}

impl Eq for Names {}

/// The first three letters of a name, or all of it when it has fewer.
fn start_of(name: &str) -> &str {
    name.char_indices()
        .nth(3)
        .map_or(name, |(at, _)| &name[..at])
}

impl<S: AsRef<str>> FromIterator<S> for Names {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Names {
        let set: HashSet<String> = names
            .into_iter()
            .map(|name| key(name.as_ref()))
            .filter(|name| !name.is_empty())
            .collect();
        let mut by_start: HashMap<String, Vec<String>> = HashMap::new();
        for name in &set {
            by_start
                .entry(start_of(name).to_string())
                .or_default()
                .push(name.clone());
        }
        let ascii_starts = set
            .iter()
            .filter_map(|name| name.chars().next())
            .filter(char::is_ascii)
            .fold(0u128, |bits, c| bits | 1 << c as u32);
        Names {
            set,
            by_start,
            ascii_starts,
        }
    }
}

impl Names {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Whether the list holds a name that `before` did not: only then can a song that was allowed be banned now.
    pub fn adds_to(&self, before: &Names) -> bool {
        self.set.iter().any(|name| !before.set.contains(name))
    }

    /// Whether `name`, as a whole, is on the list.
    pub fn named(&self, name: &str) -> bool {
        !self.set.is_empty() && self.set.contains(&key(name))
    }

    /// Whether the song is by somebody on the list, as its artist or as a guest it states. `parts` is asked only
    /// when a name of the list stands inside the credit, to learn whether the credit is made of several artists
    /// ("A & B"); what it answers is names too.
    pub fn bans(&self, credit: &str, title: &str, parts: impl FnOnce(&str) -> Vec<String>) -> bool {
        if self.set.is_empty() {
            return false;
        }
        if song::stated(credit, title)
            .iter()
            .any(|name| self.named(name))
        {
            return true;
        }
        let inside = key(credit);
        self.inside(&inside) && parts(credit).iter().any(|name| self.named(name))
    }

    /// Whether a name of the list stands anywhere inside `text` (already a key): looked up from each place in it by the
    /// letters found there, never compared with every name.
    fn inside(&self, text: &str) -> bool {
        text.char_indices().any(|(at, c)| {
            if c.is_ascii() && self.ascii_starts >> c as u32 & 1 == 0 {
                return false;
            }
            let rest = &text[at..];
            let mut ends = rest.char_indices().map(|(i, c)| i + c.len_utf8());
            (0..3).filter_map(|_| ends.next()).any(|end| {
                self.by_start
                    .get(&rest[..end])
                    .is_some_and(|names| names.iter().any(|name| rest.starts_with(name.as_str())))
            })
        })
    }

    /// Whether the title may state a guest at all; when it cannot, the credit alone decides and can be remembered.
    pub fn title_matters(title: &str) -> bool {
        song::has_guest_word(title)
    }
}
