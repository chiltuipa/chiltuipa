//! The checks both texts share. The place is only put into words when something is wrong.
use crate::{Error, Result};
use core::fmt::Arguments;

/// The latest time either text can hold, in seconds (about 115 days). Keeps every sum of times a number.
pub const LONGEST: f64 = 1e7;

/// Times that are calculated from speeds may miss each other by this much (a microsecond).
pub(crate) const ROUNDING: f64 = 1e-6;

pub(crate) fn within(place: Arguments<'_>, value: f64, least: f64, most: f64) -> Result<()> {
    // Not a number is in no range.
    if (least..=most).contains(&value) { return Ok(()); }
    Err(Error::Range { place: place.to_string(), value, least, most })
}

/// `value` is no later than `end`. `slack` is 0, or [`ROUNDING`] where one of the two was calculated.
pub(crate) fn not_behind(place: Arguments<'_>, value: f64, end: f64, slack: f64) -> Result<()> {
    if value <= end + slack { return Ok(()); }
    Err(Error::BehindEnd { place: place.to_string(), value, end })
}

/// A time in a song, whose end is known or not.
pub(crate) fn time(place: Arguments<'_>, value: f64, end: Option<f64>) -> Result<()> {
    within(place, value, 0.0, LONGEST)?;
    end.map_or(Ok(()), |end| not_behind(place, value, end, 0.0))
}

/// `value` comes later than `after`.
pub(crate) fn later(place: Arguments<'_>, value: f64, after: f64) -> Result<()> {
    if value > after { return Ok(()); }
    Err(Error::Order { place: place.to_string(), value, after })
}

/// `value` comes later than `after`, or at the same time. `slack` as in [`not_behind`].
pub(crate) fn not_before(place: Arguments<'_>, value: f64, after: f64, slack: f64) -> Result<()> {
    if value >= after - slack { return Ok(()); }
    Err(Error::Order { place: place.to_string(), value, after })
}
