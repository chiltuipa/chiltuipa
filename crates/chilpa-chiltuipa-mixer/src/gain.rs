//! The gain of a deck, moved in a straight line instead of a step.
use crate::{Error, Result};

/// The most a deck can be raised (12 dB).
pub const GAIN_MOST: f64 = 4.0;
/// How long a move takes, whatever its size.
pub const GAIN_SECONDS: f64 = 0.05;

pub(crate) fn checked(gain: f64) -> Result<f64> {
    if (0.0..=GAIN_MOST).contains(&gain) { Ok(gain) } else { Err(Error::Gain(gain)) }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Gain {
    now: f64,
    to: f64,
    step: f64,
    left: u32,
}

impl Gain {
    pub fn new(gain: f64) -> Gain { Gain { now: gain, to: gain, step: 0.0, left: 0 } }

    pub fn move_to(&mut self, to: f64, rate: u32) {
        let frames = (f64::from(rate) * GAIN_SECONDS) as u32;
        *self = Gain { now: self.now, to, step: (to - self.now) / f64::from(frames), left: frames };
    }

    /// At rest at exactly 1.
    pub fn is_one(&self) -> bool { self.left == 0 && self.now == 1.0 }

    /// The gain of the next frame.
    pub fn next(&mut self) -> f64 {
        if self.left > 0 {
            self.left -= 1;
            // The last step lands on the target itself, not on what the rounding left.
            self.now = if self.left == 0 { self.to } else { self.now + self.step };
        }
        self.now
    }
}
