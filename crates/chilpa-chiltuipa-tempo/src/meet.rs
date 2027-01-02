//! Which beat of a song falls on which beat of the one that plays, and the calmest speeds that keep them there.
//!
//! Beats that were found are not exact, some are missing and some are wrong. A speed for each of them would pass every
//! mistake on to the ear. So each beat may be a few milliseconds beside its place, and a string is pulled tight through
//! that room: between two steady songs it is one straight speed, and with a drummer who moves it bends only where it has to.
use crate::{Error, Result, Speeds};

/// The most a song is played faster or slower to meet another one, as a part of its own speed.
pub const MEET_MOST: f64 = 0.06;
/// The most the speed changes within a second while two songs are held together. A voice shows more than that.
pub const BEND_MOST: f64 = 0.02;
/// How far beside its place a beat may be, in milliseconds. The smallest that [`BEND_MOST`] allows is taken.
const BESIDE: core::ops::RangeInclusive<u32> = 5..=15;
/// A beat further than this from the line through its neighbours was not found right, in seconds.
const WRONG: f64 = 0.030;
/// So many neighbours on each side make that line.
const NEIGHBOURS: usize = 4;
/// Fewer beats than this that meet are no beat.
const LEAST: usize = 4;
/// Of so many beats one may be wrong or beside the count.
const ONE_WRONG_IN: usize = 8;
/// A sound this far from a whole number of beats behind the last one is not counted, as a part of a beat.
const BETWEEN: f64 = 0.25;
/// After a gap of more beats nobody knows how many went by.
const GAP_MOST: f64 = 16.0;
/// What one song has so many seconds after the other one has ended meets nothing, at whatever speed.
const BEHIND: f64 = 1.0;

/// The moment a beat of the song that plays is heard, and the place of the other song's beat in its file.
type Pair = (f64, f64);
/// A beat with its number.
type Counted = (u32, f64);

/// The beats of a song with their numbers, until the first break that is too long to count over.
struct Count {
    beats: Vec<Counted>,
    /// When the beats were that stood between two others and have no number.
    left: Vec<f64>,
    /// About which number the first beat behind the break has, if there is a break.
    behind: Option<f64>,
}

impl Count {
    /// The number up to which there are beats, at the least.
    fn reach(&self) -> f64 { self.behind.unwrap_or(f64::from(self.beats[self.beats.len() - 1].0)) }

    /// How many without a number stood before `end`.
    fn left_before(&self, end: f64) -> usize { self.left.iter().filter(|at| **at < end).count() }
}

/// A song that is played beat on beat with another one.
#[derive(Debug, Clone, PartialEq)]
pub struct Meeting {
    /// The place in the song that is heard at the first beat of the one that plays, in seconds.
    pub from: f64,
    /// The speeds from there on, until the last beats that meet. [`Speeds::and_then`] leads back to the song's own.
    pub speeds: Speeds,
    /// So many beats of the one that plays last as long as so many of the song: 1 and 1, or 2 and 1, or 1 and 2.
    pub steps: (u32, u32),
    /// How far apart two beats that meet are at the most, in seconds. What [`crate::Stretch`] adds is not in it.
    pub apart: f64,
    /// How many beats were left out because they fit nowhere, up to the last beats that meet.
    pub wrong: usize,
}

/// Plays a song so that its beats fall on those of another one. `playing` are the seconds at which the beats of that one
/// are heard, `song` the beats of this song in its file; the first two meet. Twice and half the tempo count as the same.
/// Beats may be missing in both. Either list may go on behind the end of the other one: what meets nothing decides nothing.
///
/// A wrong beat is left out, also the first or the last. But all others are counted from the first one: when that is more
/// than a quarter of a beat beside its place, the songs are mostly refused.
///
/// Refused are tempos more than [`MEET_MOST`] apart, also those three to four or two to three, and beats that move too
/// much to be held together within 15 ms by [`BEND_MOST`].
pub fn meet(playing: &[f64], song: &[f64]) -> Result<Meeting> {
    for beats in [playing, song] {
        if beats.len() < 2 { return Err(Error::Beats { heard: playing.len(), song: song.len() }); }
        let wrong = |n: usize| !beats[n].is_finite() || beats[n] < 0.0 || n > 0 && beats[n] <= beats[n - 1];
        if let Some(n) = (0..beats.len()).find(|n| wrong(*n)) { return Err(Error::Time(n)); }
    }
    let (theirs, ours) = (count(until_end_of(song, playing)), count(until_end_of(playing, song)));
    let (steps, pairs) = pair(&theirs.beats, &ours.beats).ok_or(Error::Beats { heard: playing.len(), song: song.len() })?;
    let (first, last) = (pairs[0], pairs[pairs.len() - 1]);

    let lines: Vec<f64> = (0..pairs.len()).map(|i| line(&pairs[i.saturating_sub(NEIGHBOURS)..(i + NEIGHBOURS + 1).min(pairs.len())], pairs[i].0)).collect();
    // From the lines and not from the two beats, of which one may be wrong.
    let tempo = slope((first.0, lines[0]), (last.0, lines[lines.len() - 1]));
    let off = (tempo - 1.0).abs();
    if off.is_nan() || off > MEET_MOST { return Err(Error::TempoApart(tempo)); }

    // A break does harm only when both songs have beats behind it.
    let (a, b) = (f64::from(steps.0), f64::from(steps.1));
    let broken = theirs.behind.is_some_and(|n| n / a <= ours.reach() / b) || ours.behind.is_some_and(|n| n / b <= theirs.reach() / a);
    let right = |i: usize| (pairs[i].1 - lines[i]).abs() <= WRONG;
    let wrong = theirs.left_before(last.0) + ours.left_before(last.1) + (0..pairs.len()).filter(|i| !right(*i)).count();
    if broken || wrong * ONE_WRONG_IN > pairs.len() { return Err(Error::Unsteady); }

    for beside in BESIDE.map(|ms| f64::from(ms) / 1000.0) {
        let room: Vec<Room> = pairs.iter().enumerate().filter_map(|(i, (at, place))| {
            let (low, high) = (place - beside * tempo, place + beside * tempo);
            if i == 0 || i == pairs.len() - 1 {
                // The string is tied at both ends, where the line through the neighbours is.
                let end = if right(i) { lines[i].clamp(low, high) } else { lines[i] }.max(0.0);
                return Some(Room { at: *at, low: end, high: end });
            }
            right(i).then_some(Room { at: *at, low, high })
        }).collect();
        let bends = string(&room);
        if !calm(&bends) { continue; }
        let (heard, places): (Vec<f64>, Vec<f64>) = bends.into_iter().unzip();
        let (begin, from, speeds) = (heard[0], places[0], Speeds::beats(&heard, &places)?);
        let apart = (0..pairs.len()).filter(|i| right(*i)).map(|i| {
            let at = pairs[i].0 - begin;
            (from + speeds.song_at(at) - pairs[i].1).abs() / speeds.speed(at)
        }).fold(0.0, f64::max);
        return Ok(Meeting { from, speeds, steps, apart, wrong });
    }
    Err(Error::Unsteady)
}

/// The beats that can meet one of `other`, and a few more.
fn until_end_of<'a>(other: &[f64], beats: &'a [f64]) -> &'a [f64] {
    let most = (other[other.len() - 1] - other[0]) / (1.0 - MEET_MOST) + BEHIND;
    &beats[..beats.partition_point(|b| b - beats[0] <= most)]
}

/// Gives each beat its number, over gaps too.
fn count(beats: &[f64]) -> Count {
    let mut lengths: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    lengths.sort_by(f64::total_cmp);
    // A single beat has no length, and needs none.
    let mut length = lengths.get(lengths.len() / 2).copied().unwrap_or(1.0);
    let mut last = (0, beats[0]);
    let mut counted = Count { beats: vec![last], left: Vec::new(), behind: None };
    for at in &beats[1..] {
        let passed = (at - last.1) / length;
        let whole = passed.round();
        if whole > GAP_MOST { counted.behind = Some(f64::from(last.0) + whole); break; }
        if whole < 1.0 || (passed - whole).abs() > BETWEEN { counted.left.push(*at); continue; }
        // The length follows a drummer who gets faster or slower.
        length += 0.2 * ((at - last.1) / whole - length);
        last = (last.0 + whole as u32, *at);
        counted.beats.push(last);
    }
    counted
}

/// The beats that meet: one to one, or every second beat of one of the two, whichever needs the least change of speed.
fn pair(playing: &[Counted], song: &[Counted]) -> Option<((u32, u32), Vec<Pair>)> {
    let ways = [(1, 1), (2, 1), (1, 2)].into_iter().filter_map(|(a, b)| {
        let mut ours = song.iter().filter(|s| s.0 % b == 0).peekable();
        let pairs: Vec<Pair> = playing.iter().filter(|p| p.0 % a == 0).filter_map(|p| {
            while ours.next_if(|s| s.0 / b < p.0 / a).is_some() {}
            ours.next_if(|s| s.0 / b == p.0 / a).map(|s| (p.1, s.1))
        }).collect();
        (pairs.len() >= LEAST).then_some(((a, b), pairs))
    });
    let far = |pairs: &[Pair]| (slope(pairs[0], pairs[pairs.len() - 1]) - 1.0).abs();
    ways.min_by(|x, y| far(&x.1).total_cmp(&far(&y.1)))
}

fn slope(a: Pair, b: Pair) -> f64 { (b.1 - a.1) / (b.0 - a.0) }

/// The height at `at` of the line through some points that a few wrong ones do not move: the middle one of all slopes, and
/// the middle one of all heights.
fn line(points: &[Pair], at: f64) -> f64 {
    let mut slopes: Vec<f64> = points.iter().enumerate().flat_map(|(i, a)| points[i + 1..].iter().map(|b| slope(*a, *b))).collect();
    let slope = middle(&mut slopes);
    middle(&mut points.iter().map(|p| p.1 + slope * (at - p.0)).collect::<Vec<f64>>())
}

fn middle(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
}

/// Where the string has to pass at a moment.
struct Room { at: f64, low: f64, high: f64 }

/// The shortest way through the room, as the points where it bends, both ends included.
fn string(room: &[Room]) -> Vec<Pair> {
    let mut bends = vec![(room[0].at, room[0].low)];
    let mut from = 0;
    while from + 1 < room.len() {
        let here = bends[bends.len() - 1];
        // The steepest and the flattest way that still pass everywhere, and where each of them touches.
        let (mut least, mut most) = ((f64::NEG_INFINITY, from), (f64::INFINITY, from));
        let mut next = (room.len() - 1, room[room.len() - 1].low);
        for (i, r) in room.iter().enumerate().skip(from + 1) {
            let (low, high) = (slope(here, (r.at, r.low)), slope(here, (r.at, r.high)));
            if low > most.0 { next = (most.1, room[most.1].high); break; }
            if high < least.0 { next = (least.1, room[least.1].low); break; }
            if low >= least.0 { least = (low, i); }
            if high <= most.0 { most = (high, i); }
        }
        from = next.0;
        bends.push((room[from].at, next.1));
    }
    bends
}

/// Whether the speeds between the bends are near enough to the song's own, and to each other within a second.
fn calm(bends: &[Pair]) -> bool {
    let pieces: Vec<(f64, f64, f64)> = bends.windows(2).map(|w| (w[0].0, w[1].0, slope(w[0], w[1]))).collect();
    pieces.iter().enumerate().all(|(i, (_, end, speed))| {
        (speed - 1.0).abs() <= MEET_MOST
            && pieces[i + 1..].iter().take_while(|p| p.0 - end < 1.0).all(|p| (p.2 - speed).abs() <= BEND_MOST)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beats `length` seconds apart, each moved by `off`.
    fn beats(count: u32, length: f64, off: impl Fn(f64) -> f64) -> Vec<f64> {
        (0..count).map(|i| 1.0 + f64::from(i) * length + off(f64::from(i))).collect()
    }

    fn steady(count: u32, length: f64) -> Vec<f64> { beats(count, length, |_| 0.0) }

    /// How often the speed changes on the way.
    fn changes(m: &Meeting) -> usize { m.speeds.points().windows(2).filter(|w| (w[0].value - w[1].value).abs() > 1e-9).count() }

    #[test]
    fn two_steady_songs_need_one_speed() {
        let m = meet(&steady(33, 0.6), &steady(33, 0.624)).unwrap();
        assert_eq!((m.steps, m.wrong, changes(&m)), ((1, 1), 0, 0));
        assert!((m.speeds.speed(3.0) - 1.04).abs() < 1e-9 && (m.from - 1.0).abs() < 1e-9 && m.apart < 1e-9, "{m:?}");
    }

    #[test]
    fn half_and_double_are_the_same_tempo_and_three_to_four_is_not() {
        let double = meet(&steady(65, 0.43), &steady(33, 0.84)).unwrap();
        assert_eq!((double.steps, changes(&double)), ((2, 1), 0));
        assert!((double.speeds.speed(0.0) - 0.84 / 0.86).abs() < 1e-9);
        assert_eq!(meet(&steady(33, 0.84), &steady(65, 0.43)).unwrap().steps, (1, 2));
        for (own, other) in [(0.45, 0.6), (0.6, 0.45), (0.4, 0.6), (0.6, 0.4), (0.6, 0.64)] {
            assert!(matches!(meet(&steady(33, own), &steady(33, other)), Err(Error::TempoApart(_))), "{own} and {other}");
        }
    }

    #[test]
    fn missing_and_wrong_beats_do_not_bend_a_steady_song() {
        let (mut playing, mut song) = (steady(33, 0.6), steady(33, 0.582));
        playing.drain(7..10);
        song.remove(20);
        song[12] += 0.05;
        song.insert(15, (song[14] + song[15]) / 2.0);
        let m = meet(&playing, &song).unwrap();
        assert_eq!((m.wrong, changes(&m)), (2, 0), "{m:?}");
        assert!((m.speeds.speed(9.0) - 0.97).abs() < 1e-9 && m.apart < 1e-9);
    }

    #[test]
    fn a_wrong_first_or_last_beat_moves_nothing() {
        // As fast as the other one, and 5 % apart.
        for (count, length, late) in [(33, 0.6, 0.045), (17, 0.63, 0.1), (17, 0.57, 0.1), (9, 0.63, 0.05)] {
            for (at, late) in [(0, late), (0, -late), (count - 1, late), (count - 1, -late)] {
                let mut song = steady(count, length);
                song[at as usize] += late;
                let m = meet(&steady(count, 0.6), &song).unwrap();
                assert_eq!((m.wrong, changes(&m)), (1, 0), "{at} by {late}: {m:?}");
                assert!((m.from - 1.0).abs() < 1e-9 && m.apart < 1e-9 && (m.speeds.speed(2.0) - length / 0.6).abs() < 1e-9, "{at} by {late}: {m:?}");
            }
        }
    }

    #[test]
    fn what_comes_after_the_last_beats_that_meet_decides_nothing() {
        let short = steady(17, 0.6);
        let whole = meet(&short, &short).unwrap();
        // Right behind the end, and around minute 3: beats too many. At minute 2: a break of 20 beats.
        let mut long = steady(400, 0.6);
        long.drain(200..220);
        long.extend([16.3, 16.5, 16.7, 17.5, 300.5, 301.5, 302.5].map(|n| 1.0 + n * 0.6));
        long.sort_by(f64::total_cmp);
        assert_eq!(meet(&short, &long), Ok(whole.clone()));
        assert_eq!(meet(&long, &short), Ok(whole));
        // Another tempo from there on, for most of the song.
        let turned: Vec<f64> = steady(20, 0.6).into_iter().chain((1..400).map(|i| 12.4 + f64::from(i) * 0.42)).collect();
        assert_eq!(meet(&short, &turned).unwrap().wrong, 0);
        // Two long songs of which one stops and goes on only when the other has ended.
        let mut late = steady(300, 0.6);
        late.push(1.0 + 317.0 * 0.6);
        assert_eq!(meet(&steady(300, 0.6), &late).unwrap().wrong, 0);
        assert_eq!(meet(&late, &steady(300, 0.6)).unwrap().wrong, 0);
        // The same faults where both songs play are refused as before.
        let mut many = short.clone();
        many.extend([3.5, 7.5, 11.5].map(|n| 1.0 + n * 0.6));
        many.sort_by(f64::total_cmp);
        assert_eq!(meet(&short, &many), Err(Error::Unsteady));
    }

    #[test]
    fn a_gap_of_sixteen_beats_is_counted_also_when_the_beats_are_loose() {
        for (gap, off) in [(16, -0.004), (16, 0.004), (17, -0.004), (17, 0.004)] {
            let mut song = beats(50, 0.6, |i| if i > 20.0 { off } else { 0.0 });
            song.drain(21..20 + gap);
            let met = meet(&steady(50, 0.6), &song);
            if gap == 16 { assert_eq!(met.unwrap().wrong, 0, "{off}"); } else { assert_eq!(met, Err(Error::Unsteady), "{off}"); }
        }
    }

    #[test]
    fn drummers_who_move_are_followed_and_calmly() {
        // Early and late by up to 8 ms, and slowly in and out of tempo by 1 %.
        let playing = beats(65, 0.6, |i| 0.008 * (i * 2.4).sin() + 0.06 * (i * 0.1).sin());
        let song = beats(65, 0.61, |i| 0.008 * (i * 1.7).sin());
        let m = meet(&playing, &song).unwrap();
        assert!(m.apart < 0.0125 && m.wrong == 0 && changes(&m) > 2, "{m:?}");
        // One speed for all of it would not do.
        let one = 0.61 / 0.6;
        assert!(playing.iter().zip(&song).any(|(p, s)| ((p - playing[0]) * one - (s - song[0])).abs() > 0.03));
    }

    #[test]
    fn beats_that_cannot_be_held_together_are_refused() {
        let wild = beats(33, 0.6, |i| 0.028 * (i * 2.4).sin());
        assert_eq!(meet(&steady(33, 0.6), &wild), Err(Error::Unsteady));
        // After a long break nobody knows the count.
        let mut broken = steady(20, 0.6);
        broken.extend(steady(20, 0.6).iter().map(|b| b + 30.0));
        assert_eq!(meet(&broken, &steady(60, 0.6)), Err(Error::Unsteady));
        assert_eq!(meet(&[1.0], &steady(9, 0.6)), Err(Error::Beats { heard: 1, song: 9 }));
        assert_eq!(meet(&steady(3, 0.6), &steady(9, 0.6)), Err(Error::Beats { heard: 3, song: 9 }));
        assert_eq!(meet(&[1.0, 2.0, 1.5], &steady(9, 0.6)), Err(Error::Time(2)));
        assert_eq!(meet(&steady(9, 0.6), &[f64::NAN, 1.0]), Err(Error::Time(0)));
        assert_eq!(meet(&[-1.0, 1.0], &steady(9, 0.6)), Err(Error::Time(0)));
    }
}
