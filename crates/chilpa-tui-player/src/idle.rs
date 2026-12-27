//! The quiet period: the player ends itself after some time with no window and nothing playing.
//!
//! A pure timer. The times come in as arguments and nothing here reads a clock or sleeps, so it
//! is tested with made-up instants; the host's loop asks it when to wake next, so a quiet player
//! sleeps until then and does not poll.

use std::time::{Duration, Instant};

/// Counts how long the player has been unused. Paused counts as not playing.
#[derive(Clone, Copy, Debug)]
pub struct Quiet {
    period: Duration,
    since: Option<Instant>,
}

impl Quiet {
    /// `period` zero means never.
    pub fn new(period: Duration) -> Quiet {
        Quiet {
            period,
            since: None,
        }
    }

    /// Tells the timer how things are at `now`: `busy` is "a window is connected or something
    /// plays". Returns true once the player has been unused for the whole period.
    pub fn update(&mut self, now: Instant, busy: bool) -> bool {
        if self.period.is_zero() || busy {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.saturating_duration_since(since) >= self.period
    }

    /// When the period ends if nothing changes before; `None` while busy or with no period.
    pub fn deadline(&self) -> Option<Instant> {
        if self.period.is_zero() {
            return None;
        }
        self.since.map(|s| s + self.period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_after_the_period_without_use() {
        let t = Instant::now();
        let mut q = Quiet::new(Duration::from_secs(60));
        assert!(!q.update(t, false));
        assert_eq!(q.deadline(), Some(t + Duration::from_secs(60)));
        assert!(!q.update(t + Duration::from_secs(59), false));
        assert!(q.update(t + Duration::from_secs(60), false));
    }

    #[test]
    fn use_starts_the_count_again() {
        let t = Instant::now();
        let mut q = Quiet::new(Duration::from_secs(60));
        q.update(t, false);
        assert!(!q.update(t + Duration::from_secs(50), true));
        assert_eq!(q.deadline(), None);
        assert!(!q.update(t + Duration::from_secs(70), false));
        assert!(!q.update(t + Duration::from_secs(129), false));
        assert!(q.update(t + Duration::from_secs(130), false));
    }

    #[test]
    fn zero_is_never() {
        let t = Instant::now();
        let mut q = Quiet::new(Duration::ZERO);
        assert!(!q.update(t, false));
        assert!(!q.update(t + Duration::from_secs(1_000_000), false));
        assert_eq!(q.deadline(), None);
    }

    #[test]
    fn a_clock_that_goes_back_is_not_a_timeout() {
        let t = Instant::now();
        let mut q = Quiet::new(Duration::from_secs(1));
        q.update(t + Duration::from_secs(10), false);
        assert!(!q.update(t, false));
    }
}
