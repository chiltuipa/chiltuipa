//! The order of an endless theme: every song once, then a new order. No song comes twice before all of
//! them were played; what the rules answer later (music added) joins the round that is going on.
//!
//! The deck keeps the answer of the rules in memory, so a refill is a slice of it and a new order a
//! shuffle: it never asks the library.

use std::collections::{HashMap, HashSet};

/// A small generator (xorshift64*): the order must be mixed, not secret, and a seed makes a test repeatable.
struct Mixer(u64);

impl Mixer {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub struct Deck {
    mixer: Mixer,
    pool: Vec<String>,
    /// Indices into `pool`, so a shuffle swaps numbers instead of cloning every path.
    order: Vec<usize>,
    next: usize,
    /// One flag per entry in `pool` for songs already returned in this round.
    played: Vec<bool>,
}

impl Deck {
    pub fn new(seed: u64, pool: Vec<String>) -> Deck {
        Deck { mixer: Mixer(seed | 1), pool, order: Vec::new(), next: 0, played: Vec::new() }
    }

    /// How many songs the rules give.
    pub fn len(&self) -> usize {
        self.pool.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pool.is_empty()
    }

    /// Every song of the round was given: the next one starts a new order.
    pub fn round_over(&self) -> bool {
        self.next >= self.order.len()
    }

    fn shuffled(&mut self) {
        self.order.clear();
        self.order.extend(0..self.pool.len());
        for i in (1..self.order.len()).rev() {
            let j = self.mixer.below(i + 1);
            self.order.swap(i, j);
        }
        self.next = 0;
        self.played.clear();
        self.played.resize(self.pool.len(), false);
    }

    /// The next `n` songs; at the end of the order, a new one is made of all of them. Fewer than `n`
    /// only when the rules give no song at all.
    pub fn take(&mut self, n: usize) -> Vec<String> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            if self.next >= self.order.len() {
                let last = self.order.last().copied().and_then(|i| self.pool.get(i).cloned());
                self.shuffled();
                // The new order does not start with the song that ended the old one.
                if self.order.len() > 1 && last.as_deref() == self.order.first().map(|&i| self.pool[i].as_str()) {
                    let at = 1 + self.mixer.below(self.order.len() - 1);
                    self.order.swap(0, at);
                }
                if self.order.is_empty() {
                    break;
                }
            }
            let idx = self.order[self.next];
            self.next += 1;
            self.played[idx] = true;
            out.push(self.pool[idx].clone());
        }
        out
    }

    /// A window came back to music that was queued before it left: these songs were given already, so the order goes
    /// on with the others and none of them comes before all were played. When all were given, a new round starts.
    pub fn mark_given(&mut self, given: &HashSet<String>) {
        let mut rest = Vec::with_capacity(self.pool.len());
        self.played.clear();
        self.played.resize(self.pool.len(), false);
        for (idx, song) in self.pool.iter().enumerate() {
            if given.contains(song) {
                self.played[idx] = true;
            } else {
                rest.push(idx);
            }
        }
        for i in (1..rest.len()).rev() {
            let j = self.mixer.below(i + 1);
            rest.swap(i, j);
        }
        self.order = rest;
        self.next = 0;
    }

    /// The rules answered again: songs that are gone leave the round, songs that came in are put in it
    /// at places of their own, and what was played in this round stays played.
    pub fn refresh(&mut self, pool: Vec<String>) {
        // At the end of a round nothing counts as played any more: the new answer is a new round.
        if self.round_over() {
            self.played.fill(false);
        }
        let new_index: HashMap<&str, usize> = pool.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
        let mut played = vec![false; pool.len()];
        for (old_idx, song) in self.pool.iter().enumerate() {
            if self.played.get(old_idx).copied().unwrap_or(false) {
                if let Some(&new_idx) = new_index.get(song.as_str()) {
                    played[new_idx] = true;
                }
            }
        }
        let mut rest = Vec::with_capacity(pool.len());
        let mut in_rest = vec![false; pool.len()];
        for &old_idx in &self.order[self.next.min(self.order.len())..] {
            if let Some(&new_idx) = new_index.get(self.pool[old_idx].as_str()) {
                if !in_rest[new_idx] {
                    in_rest[new_idx] = true;
                    rest.push(new_idx);
                }
            }
        }
        for (new_idx, song) in pool.iter().enumerate() {
            if !in_rest[new_idx] && !played[new_idx] && new_index.get(song.as_str()) == Some(&new_idx) {
                let at = self.mixer.below(rest.len() + 1);
                rest.insert(at, new_idx);
            }
        }
        self.played = played;
        self.order = rest;
        self.next = 0;
        self.pool = pool;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("/music/{i:03}.flac")).collect()
    }

    #[test]
    fn a_thousand_refills_stay_on_the_theme_and_never_come_early() {
        let theme = songs(47);
        let set: HashSet<&String> = theme.iter().collect();
        let mut deck = Deck::new(7, theme.clone());
        let mut seen: HashSet<String> = HashSet::new();
        let mut given = 0usize;
        for refill in 0..1000 {
            for song in deck.take(10 + refill % 7) {
                assert!(set.contains(&song), "off the theme: {song}");
                assert!(seen.insert(song.clone()), "{song} came again before all were played (song {given})");
                given += 1;
                if seen.len() == theme.len() {
                    seen.clear();
                }
            }
        }
        assert!(given > 10_000);
    }

    #[test]
    #[cfg_attr(windows, ignore = "a time limit measured on Linux; GitHub's Windows machine is slower")]
    fn a_refill_of_a_hundred_thousand_songs_takes_under_fifty_milliseconds() {
        let theme = songs(100_000);
        let mut deck = Deck::new(11, theme.clone());
        let slowest = |f: &mut dyn FnMut()| {
            let started = std::time::Instant::now();
            f();
            started.elapsed()
        };
        // The first order (a shuffle of all), a refill inside the round, and the end of the round with a new order.
        let first = slowest(&mut || assert_eq!(deck.take(25).len(), 25));
        let inside = slowest(&mut || assert_eq!(deck.take(1).len(), 1));
        assert_eq!(deck.take(99_974).len(), 99_974);
        let end = slowest(&mut || assert_eq!(deck.take(2).len(), 2));
        let limit = std::time::Duration::from_millis(50);
        assert!(first < limit && inside < limit && end < limit, "{first:?} {inside:?} {end:?}");
    }

    #[test]
    fn the_new_order_is_a_new_order_and_does_not_start_with_the_last_song() {
        let mut deck = Deck::new(3, songs(5));
        let first: Vec<String> = deck.take(5);
        let second: Vec<String> = deck.take(5);
        let mut a = first.clone();
        let mut b = second.clone();
        a.sort();
        b.sort();
        assert_eq!(a, b, "every song again");
        assert_ne!(first.last(), second.first());
        let mut one = Deck::new(1, songs(1));
        assert_eq!(one.take(3).len(), 3, "one song repeats, there is no other");
        assert!(Deck::new(1, Vec::new()).take(4).is_empty());
    }

    #[test]
    fn music_added_later_joins_the_round_and_music_taken_away_leaves_it() {
        let mut deck = Deck::new(5, songs(20));
        let played = deck.take(8);
        let mut now = songs(20);
        now.retain(|s| *s != "/music/003.flac");
        now.push("/music/new.flac".into());
        deck.refresh(now.clone());
        let rest = deck.take(12);
        assert!(rest.contains(&"/music/new.flac".to_string()), "the new song comes in this round");
        assert!(!rest.contains(&"/music/003.flac".to_string()));
        assert!(rest.iter().all(|s| !played.contains(s)), "nothing played comes again in this round");
        assert_eq!(rest.len(), 12);
        assert_eq!(deck.len(), 20);
    }

    #[test]
    fn mark_given_skips_already_given_songs_until_the_next_round() {
        let pool = songs(6);
        let mut deck = Deck::new(9, pool.clone());
        let given: HashSet<String> = pool[..4].iter().cloned().collect();
        deck.mark_given(&given);
        let rest = deck.take(2);
        assert!(rest.iter().all(|s| !given.contains(s)), "{rest:?}");
        assert!(deck.round_over());
        let next_round = deck.take(6);
        assert_eq!(next_round.len(), 6);
        assert_ne!(rest.last(), next_round.first());
        let all: HashSet<String> = pool.into_iter().collect();
        deck.mark_given(&all);
        assert!(deck.round_over());
        assert_eq!(deck.take(6).len(), 6);
    }

    #[test]
    fn refresh_after_round_over_starts_a_new_round() {
        let pool = songs(5);
        let mut deck = Deck::new(13, pool.clone());
        assert_eq!(deck.take(5).len(), 5);
        assert!(deck.round_over());
        deck.refresh(pool.clone());
        let mut next_round = deck.take(5);
        next_round.sort();
        assert_eq!(next_round, pool);
    }

    #[test]
    fn refresh_with_shrinking_pool_and_duplicates_keeps_round_bounded() {
        let mut deck = Deck::new(17, vec!["a".into(), "b".into(), "a".into(), "c".into()]);
        let first = deck.take(2);
        deck.refresh(vec!["a".into(), "a".into(), "d".into()]);
        let rest = deck.take(3);
        assert!(rest.len() == 3);
        assert!(rest.contains(&"d".to_string()));
        assert!(deck.len() == 3);
        assert!(first.iter().chain(&rest).all(|s| ["a", "b", "c", "d"].contains(&s.as_str())));
    }
}
