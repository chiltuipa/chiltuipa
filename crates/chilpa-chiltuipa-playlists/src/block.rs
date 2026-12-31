//! Where several songs of a playlist go when they are moved together, and the
//! single moves that take them there.
//!
//! Chilpa's facade moves one song at a time in a playlist of the library, and
//! writes the whole playlist for each move. So the steps are kept few: the
//! songs that stand in the right order already stay, and each other song moves
//! once ([`steps`]).
//!
//! An order is a list of old places: `order[i]` is where the song that comes to
//! stand at `i` stood before.
//!
//! Invariants: [`gathered`] and [`with_new`] give every place exactly once;
//! doing the [`steps`] of an order one after another gives that order; nothing
//! here panics on rows that are not in the list, they are left out.

use std::collections::{BTreeSet, HashMap};

/// Where the marked songs go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// One place up from the first of them.
    Up,
    /// One place down from the last of them.
    Down,
    /// Right after the song at this place.
    After(usize),
}

/// The row the block is dropped on, as Chilpa's group move takes it: rows from above land after it, rows from
/// below before it, and when it is one of them the block forms around it. `None` when the songs stand there already.
pub fn target(len: usize, rows: &BTreeSet<usize>, go: Go) -> Option<usize> {
    let (first, last) = (*rows.first()?, *rows.last()?);
    if last >= len {
        return None;
    }
    let to = match go {
        Go::Up => first.saturating_sub(1),
        Go::Down => (last + 1).min(len - 1),
        Go::After(at) if at >= len => return None,
        Go::After(at) if rows.contains(&at) || first < at => at,
        // Only rows from below: they land before the row that follows.
        Go::After(at) => at + 1,
    };
    let order = gathered(len, rows, to);
    order.iter().enumerate().any(|(i, &old)| i != old).then_some(to)
}

/// The order after the rows were dropped on `to` as one block, in the order they had.
pub fn gathered(len: usize, rows: &BTreeSet<usize>, to: usize) -> Vec<usize> {
    let block: Vec<usize> = rows.iter().copied().filter(|&row| row < len).collect();
    let after = !rows.contains(&to) && block.first().is_some_and(|&first| first < to);
    let above = |row: usize| if after { row <= to } else { row < to };
    let rest = |keep: bool| (0..len).filter(move |&row| !rows.contains(&row) && above(row) == keep);
    rest(true).chain(block.iter().copied()).chain(rest(false)).collect()
}

/// The order that puts songs just added at the end of a list of `len` at their `places` (ascending, as they will
/// be in the longer list). A place past the end is the end.
pub fn with_new(len: usize, places: &[usize]) -> Vec<usize> {
    let mut order = Vec::with_capacity(len + places.len());
    let mut old = 0..len;
    for (nth, &place) in places.iter().enumerate() {
        while order.len() < place {
            let Some(row) = old.next() else { break };
            order.push(row);
        }
        order.push(len + nth);
    }
    order.extend(old);
    order
}

/// How many single moves [`steps`] gives for `order`, without working them out: on a very long list that takes long.
pub fn moves_needed(order: &[usize]) -> usize {
    order.len() - longest_rising(order).len()
}

/// The single moves, each `(from, to)`, that turn a list into `order`: as few as there can be.
pub fn steps(order: &[usize]) -> Vec<(usize, usize)> {
    let stay = longest_rising(order);
    let mut now: Vec<usize> = (0..order.len()).collect();
    let mut moves = Vec::new();
    for (i, row) in order.iter().enumerate() {
        if stay.contains(row) {
            continue;
        }
        let Some(from) = now.iter().position(|r| r == row) else { continue };
        now.remove(from);
        // The one it follows is in its place among those that stay or have moved.
        let to = i.checked_sub(1).and_then(|before| now.iter().position(|r| *r == order[before])).map_or(0, |at| at + 1);
        now.insert(to, *row);
        if from != to {
            moves.push((from, to));
        }
    }
    moves
}

/// The most rows that already stand in rising order.
fn longest_rising(order: &[usize]) -> BTreeSet<usize> {
    // `ends[n]`: the smallest row a rising run of n + 1 rows can end with; `before`: the row in front of each in its run.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: HashMap<usize, usize> = HashMap::new();
    for &row in order {
        let at = ends.partition_point(|&end| end < row);
        if let Some(&front) = at.checked_sub(1).and_then(|n| ends.get(n)) {
            before.insert(row, front);
        }
        if at == ends.len() { ends.push(row) } else { ends[at] = row }
    }
    let mut stay = BTreeSet::new();
    let mut next = ends.last().copied();
    while let Some(row) = next {
        stay.insert(row);
        next = before.get(&row).copied();
    }
    stay
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(rows: &[usize]) -> BTreeSet<usize> {
        rows.iter().copied().collect()
    }

    fn moved(len: usize, rows: &[usize], go: Go) -> Option<Vec<usize>> {
        target(len, &set(rows), go).map(|to| gathered(len, &set(rows), to))
    }

    #[test]
    fn a_block_goes_one_place_up_or_down() {
        assert_eq!(moved(5, &[2, 3], Go::Up), Some(vec![0, 2, 3, 1, 4]));
        assert_eq!(moved(5, &[1, 2], Go::Down), Some(vec![0, 3, 1, 2, 4]));
        assert_eq!(moved(5, &[0, 1], Go::Up), None);
        assert_eq!(moved(5, &[3, 4], Go::Down), None);
        assert_eq!(moved(3, &[], Go::Up), None);
        assert_eq!(moved(3, &[7], Go::Up), None);
    }

    #[test]
    fn songs_that_stand_apart_come_together() {
        assert_eq!(moved(6, &[2, 5], Go::Up), Some(vec![0, 2, 5, 1, 3, 4]));
        assert_eq!(moved(6, &[0, 3], Go::Up), Some(vec![0, 3, 1, 2, 4, 5]));
        assert_eq!(moved(6, &[0, 3], Go::Down), Some(vec![1, 2, 4, 0, 3, 5]));
        assert_eq!(moved(6, &[1, 5], Go::Down), Some(vec![0, 2, 3, 4, 1, 5]));
    }

    #[test]
    fn a_block_goes_right_after_the_song_that_was_chosen() {
        assert_eq!(moved(6, &[0, 1], Go::After(3)), Some(vec![2, 3, 0, 1, 4, 5]));
        assert_eq!(moved(6, &[4, 5], Go::After(0)), Some(vec![0, 4, 5, 1, 2, 3]));
        assert_eq!(moved(6, &[0, 5], Go::After(2)), Some(vec![1, 2, 0, 5, 3, 4]));
        assert_eq!(moved(6, &[1, 4], Go::After(4)), Some(vec![0, 2, 3, 1, 4, 5]));
        assert_eq!(moved(6, &[2, 3], Go::After(1)), None, "they stand there");
        assert_eq!(moved(6, &[2, 3], Go::After(9)), None);
    }

    #[test]
    fn new_songs_get_their_places() {
        assert_eq!(with_new(3, &[1, 2]), [0, 3, 4, 1, 2]);
        assert_eq!(with_new(3, &[0, 4]), [3, 0, 1, 2, 4]);
        assert_eq!(with_new(2, &[2, 3]), [0, 1, 2, 3]);
        assert_eq!(with_new(0, &[5]), [0]);
    }

    #[test]
    fn a_long_block_that_steps_over_one_song_is_one_move() {
        let rows: BTreeSet<usize> = (1..500).collect();
        let order = gathered(1000, &rows, 0);
        assert_eq!(steps(&order), [(0, 499)]);
        assert!(steps(&[0, 1, 2]).is_empty());
        assert!(steps(&[]).is_empty());
    }
}
