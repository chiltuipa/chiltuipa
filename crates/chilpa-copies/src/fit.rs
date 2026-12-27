//! First fit without scanning: the lowest bin that holds none of some keys.
//! Bins are numbered from 0 in the order they are made; a bin is blocked for
//! a key once something with that key is put in it. Each key keeps its
//! blocked bins as a union-find over "the next bin that is not blocked", so
//! a search costs what the blocked runs it jumps over cost once, not what
//! the bins number each time.

use std::collections::HashMap;
use std::hash::Hash;

pub(crate) struct FirstFit<K> {
    skip: HashMap<K, HashMap<usize, usize>>,
}

impl<K: Hash + Eq + Clone> FirstFit<K> {
    pub(crate) fn new() -> Self {
        FirstFit {
            skip: HashMap::new(),
        }
    }

    /// The first bin at or after `from` that is not blocked for `key`.
    fn free(&mut self, key: &K, from: usize) -> usize {
        let Some(next) = self.skip.get_mut(key) else {
            return from;
        };
        let mut at = from;
        while let Some(&n) = next.get(&at) {
            at = n;
        }
        // Compress the path.
        let mut walk = from;
        while let Some(&n) = next.get(&walk) {
            next.insert(walk, at);
            walk = n;
        }
        at
    }

    /// The lowest bin blocked for none of `keys`.
    pub(crate) fn first<'a>(&mut self, keys: impl Iterator<Item = &'a K> + Clone) -> usize
    where
        K: 'a,
    {
        let mut at = 0;
        loop {
            let before = at;
            for key in keys.clone() {
                at = self.free(key, at);
            }
            if at == before {
                return at;
            }
        }
    }

    /// Puts something with these keys in `bin`.
    pub(crate) fn block<'a>(&mut self, bin: usize, keys: impl Iterator<Item = &'a K>)
    where
        K: 'a,
    {
        for key in keys {
            self.skip
                .entry(key.clone())
                .or_default()
                .insert(bin, bin + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bin_with_none_of_the_keys() {
        let mut fit: FirstFit<u8> = FirstFit::new();
        assert_eq!(fit.first([1u8, 2].iter()), 0);
        fit.block(0, [1u8].iter());
        assert_eq!(fit.first([2u8].iter()), 0);
        assert_eq!(fit.first([1u8, 2].iter()), 1);
        fit.block(1, [2u8].iter());
        assert_eq!(
            fit.first([1u8, 2].iter()),
            2,
            "bin 0 holds 1 and bin 1 holds 2"
        );
        fit.block(2, [1u8].iter());
        assert_eq!(
            fit.first([1u8].iter()),
            1,
            "bins 0 and 2 hold 1, bin 1 does not"
        );
        assert_eq!(fit.first([2u8].iter()), 0);
        assert_eq!(fit.first([3u8].iter()), 0);
        assert_eq!(fit.first(std::iter::empty()), 0);
    }

    #[test]
    fn a_bin_taking_a_key_again_stays_blocked() {
        let mut fit: FirstFit<u8> = FirstFit::new();
        fit.block(0, [1u8].iter());
        fit.block(0, [1u8, 2].iter());
        assert_eq!(fit.first([2u8].iter()), 1);
        assert_eq!(fit.first([1u8].iter()), 1);
    }
}
