//! The wheel: notches in, rows out.

/// Rows one notch of the wheel moves.
pub const NOTCH: i32 = 3;

/// The notches of one batch of events, added up. A trackpad can send hundreds
/// in a moment; the list moves by what they come to, at most a screenful, and
/// the rest is dropped so that the list does not run on after the hand stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wheel {
    rows: i32,
}

impl Wheel {
    /// Down is positive. Saturates.
    pub fn add(&mut self, notches: i32) {
        self.rows = self.rows.saturating_add(notches.saturating_mul(NOTCH));
    }

    /// The rows to move by, at most `limit` either way; the sum is emptied.
    pub fn take(&mut self, limit: usize) -> i32 {
        let limit = i32::try_from(limit).unwrap_or(i32::MAX);
        std::mem::take(&mut self.rows).clamp(-limit, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notches_add_up_and_cancel() {
        let mut wheel = Wheel::default();
        wheel.add(1);
        wheel.add(1);
        assert_eq!(wheel.take(100), 2 * NOTCH);
        wheel.add(2);
        wheel.add(-2);
        assert_eq!(wheel.take(100), 0);
    }

    #[test]
    fn a_flood_moves_at_most_a_screenful_and_leaves_nothing_over() {
        let mut wheel = Wheel::default();
        for _ in 0..1000 {
            wheel.add(-1);
        }
        assert_eq!(wheel.take(20), -20);
        assert_eq!(wheel.take(20), 0);
    }
}
