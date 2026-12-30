//! The draw: another list each time, from the songs that fit best.
//!
//! The best list is always the same, so a listener who asks for a swarm from one song every day hears the same
//! twenty-five. A draw takes a pot of the best songs (never one below the least worth of the best list), gives
//! each a weight by its points, lets what the last swarms had step back, and draws without putting back. The rules
//! on artists, albums and versions are applied to the drawn order afterwards, by the caller.
//!
//! No clock and no roll of its own: the seed and what was recent come from the program.
use crate::index::Row;
use crate::{mixing, Recent};
use std::collections::{HashMap, HashSet};

/// The pot is five songs for each of the list, but 100 to 150 whatever the length: of the best songs, and none
/// below the least worth of the best list.
const POT_LEAST: usize = 100;
const POT_MOST: usize = 150;
const POT_PER_SONG: usize = 5;
/// Songs never played that only the missing play points keep out of the pot: at most this many join it.
const POT_FRESH: usize = 30;
/// How steeply the weight falls from the best song to the least: a song with half the points of the best has
/// this power of a half as its weight.
const STEEP: i32 = 4;
/// What a song of an earlier list from the same song, and from another, keeps of its weight on the day it
/// was in a list, and how many days until it has all of it again.
const SAME_KEEPS: f64 = 0.05;
const SAME_DAYS: f64 = 14.0;
const OTHER_KEEPS: f64 = 0.3;
const OTHER_DAYS: f64 = 7.0;

/// The pot, drawn: the songs in the order they were drawn, and how many of the first are the never-played ones.
pub struct Drawn<'a> {
    pub order: Vec<&'a Row>,
    /// The never-played songs drawn first, as ids.
    pub fresh: Vec<&'a Row>,
}

/// How much of its weight a song keeps after it was in a list.
pub(crate) fn keeps(days: u32, same_song: bool) -> f64 {
    let (floor, span) = if same_song { (SAME_KEEPS, SAME_DAYS) } else { (OTHER_KEEPS, OTHER_DAYS) };
    floor + (1.0 - floor) * (f64::from(days) / span).min(1.0)
}

/// A number in (0, 1) from the roll of one song.
pub(crate) fn unit(roll: u64, id: i64) -> f64 {
    ((mixing(roll, id) >> 11) as f64 + 0.5) / (1u64 << 53) as f64
}

/// What the best list sets: its least points, the points that playing gives, and the limits on artists and albums.
pub struct Bar {
    pub floor: u32,
    pub credit: u32,
    pub caps: (usize, usize),
}

/// `scored` is every song that may be chosen with its points, best first; `floor` the least points of the
/// best list.
pub fn draw<'a>(scored: &[(u32, &'a Row)], bar: Bar, len: usize, roll: u64, recent: &[Recent], fresh: usize) -> Drawn<'a> {
    let Bar { floor, credit, caps } = bar;
    // Never played: only where there is a history at all (else every song would be one).
    let history = scored.iter().any(|s| s.1.plays > 0 || s.1.hours_since_played.is_some());
    let never = |r: &Row| history && r.plays == 0 && r.hours_since_played.is_none();
    // A song never played has none of the points that playing gives (the `credit`), and is not held back by that.
    let worth = |s: &(u32, &Row)| s.0 + if never(s.1) { credit } else { 0 };
    // An artist with many songs of one worth would fill the pot, and the rules would cut it down to a few afterwards:
    // so no artist brings more than twice what the rules let in, and no album either.
    let (mut by_artist, mut by_album): (HashMap<u32, usize>, HashMap<u32, usize>) = Default::default();
    let mut seen_songs: HashSet<u32> = HashSet::new();
    let room = |n: u32, cap: usize, seen: &mut HashMap<u32, usize>| {
        let c = seen.entry(n).or_default();
        *c += 1;
        n == 0 || cap == 0 || *c <= cap.saturating_mul(4)
    };
    let eligible: Vec<&(u32, &Row)> = scored
        .iter()
        .filter(|s| s.0 >= floor)
        .filter(|s| {
            if s.1.song != 0 && seen_songs.contains(&s.1.song) {
                return false;
            }
            // It counts under each of its names, also when the first one is full.
            let mut free = true;
            for n in s.1.counted() {
                free &= room(n, caps.0, &mut by_artist);
            }
            free
                && room(s.1.album, caps.1, &mut by_album)
                && (s.1.song == 0 || seen_songs.insert(s.1.song))
        })
        .collect();
    let pot: Vec<&(u32, &Row)> = eligible.into_iter().take((len * POT_PER_SONG).clamp(POT_LEAST, POT_MOST)).collect();
    let in_pot: HashSet<i64> = pot.iter().map(|s| s.1.id).collect();
    // These only come as the never-played ones of a draw, with that as their reason.
    let extra: Vec<&(u32, &Row)> = scored
        .iter()
        .filter(|s| !in_pot.contains(&s.1.id) && never(s.1) && worth(s) >= floor && (s.1.song == 0 || seen_songs.insert(s.1.song)))
        .take(POT_FRESH)
        .collect();
    let top = pot.iter().map(|s| worth(s)).max().unwrap_or(1).max(1);
    let mut step: HashMap<i64, f64> = HashMap::new();
    for r in recent {
        let k = keeps(r.days, r.same_song);
        step.entry(r.id).and_modify(|have| *have = have.min(k)).or_insert(k);
    }
    // Efraimidis and Spirakis: the song with the largest u^(1/w) is the next of a draw by weight.
    let mut keyed: Vec<(f64, &Row, u32)> = pot
        .iter()
        .chain(&extra)
        .map(|&&(points, r)| {
            let share = f64::from(worth(&(points, r))) / f64::from(top);
            let weight = (share.powi(STEEP) * step.get(&r.id).copied().unwrap_or(1.0)).max(1e-12);
            (unit(roll, r.id).ln() / weight, r, points)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    let first: Vec<&Row> = keyed.iter().map(|k| k.1).filter(|r| never(r)).take(fresh).collect();
    let mut seen: HashSet<i64> = first.iter().map(|r| r.id).collect();
    let mut order = first.clone();
    for (_, r, _) in &keyed {
        if in_pot.contains(&r.id) && seen.insert(r.id) {
            order.push(r);
        }
    }
    Drawn { order, fresh: first }
}
