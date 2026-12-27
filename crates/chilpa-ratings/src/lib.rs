//! The scale of a rating and what a number key does to it.
//!
//! Chilpa keeps whole stars from 1 to 5 and 0 for a track that has none
//! (`ratings/scale.rs` in Chilpa); a source on another scale is mapped by
//! Chilpa before it gets here. This crate holds that scale and nothing of
//! how it is stored or drawn: the rating itself is read and written through
//! `chilpa-api`, and never goes into a music file.
//!
//! The rule for a key: `1` to `5` set that many stars, `0` clears, and the
//! same number as the track already has clears it again, so one key undoes
//! itself. Anything else is not a rating key and is left to the caller.

/// The most stars a rating has.
pub const MOST: u8 = 5;

/// A rating: 0 (none) to [`MOST`] whole stars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stars(u8);

impl Stars {
    /// Not rated.
    pub const NONE: Stars = Stars(0);

    /// `Some` for 0 to [`MOST`].
    pub fn new(stars: u8) -> Option<Stars> {
        (stars <= MOST).then_some(Stars(stars))
    }

    /// What Chilpa's facade gives back, kept inside the scale: below 0 is none, above [`MOST`] is [`MOST`].
    pub fn from_chilpa(stars: i32) -> Stars {
        Stars(stars.clamp(0, i32::from(MOST)) as u8)
    }

    /// The number as Chilpa's `rate` takes it.
    pub fn count(self) -> u8 {
        self.0
    }

    pub fn is_none(self) -> bool {
        self.0 == 0
    }

    /// The rating a key gives: the digits `0` to `5`; nothing for any other character, including the
    /// digits `6` to `9`, the full-width digits and the superscript ones.
    pub fn from_key(key: char) -> Option<Stars> {
        key.to_digit(10)
            .and_then(|digit| u8::try_from(digit).ok())
            .and_then(Stars::new)
    }

    /// What a track has after `pressed` is pressed on it: the same number again clears, 0 clears.
    pub fn after(self, pressed: Stars) -> Stars {
        if pressed == self {
            Stars::NONE
        } else {
            pressed
        }
    }

    /// The stars as a list shows them, short: the number and one star ("3★"), nothing when unrated.
    /// A screen reader says two words for it, not five.
    pub fn compact(self) -> String {
        if self.is_none() {
            String::new()
        } else {
            format!("{}\u{2605}", self.0)
        }
    }

    /// The stars as a row of signs ("★★★☆☆"), for a wide place that has room and no reader behind it.
    pub fn row(self) -> String {
        let (full, rest) = (usize::from(self.0), usize::from(MOST - self.0));
        "\u{2605}".repeat(full) + &"\u{2606}".repeat(rest)
    }
}

impl std::fmt::Display for Stars {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}", self.0)
    }
}
