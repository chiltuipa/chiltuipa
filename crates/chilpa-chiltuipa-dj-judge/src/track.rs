//! Where in a song the change is at each moment.
//!
//! Nobody is asked: the rises of loudness in 16 bands are laid over those of the record, first with a long piece
//! at the beginning (the old song) or at the end (the new one), then step by step from there. So the speed of
//! a song is measured and not read from a sheet. While both songs sound, each is followed in what the other one
//! does not explain, or the drums of the louder song would pull the other one along.
use crate::heard::{Rises, Rows, BANDS, RISE_STEP};

/// Seconds between two places of a track.
const STEP: f64 = 0.25;
/// Half of the piece that is compared at each step.
const HALF: f64 = 1.0;
/// How far a place may be from where it is expected.
const REACH: f64 = 0.05;
/// Less likeness than this says nothing about the place.
const LIKE_LEAST: f64 = 0.35;
/// How much more like the change the best place is than those around it. Under a chord that is held every place is
/// as good as the next, and none of them says anything.
const SHARP_LEAST: f64 = 0.2;
/// A song that is less like the change than this is not in it.
const FOUND_LEAST: f64 = 0.3;

/// The second of the song at each moment of the change.
#[derive(Clone)]
pub struct Track {
    places: Vec<f64>,
    /// How like the song the change was there; 0 where the place is only expected.
    likeness: Vec<f64>,
}

impl Track {
    /// The second of the song at a time of the change.
    pub fn at(&self, time: f64) -> f64 {
        let x = time / STEP;
        let i = (x.max(0.0) as usize).min(self.places.len() - 2);
        self.places[i] + (self.places[i + 1] - self.places[i]) * (x - i as f64)
    }

    /// The same track for a piece of the song that begins at `by`.
    pub fn cut(mut self, by: f64) -> Track {
        for p in &mut self.places { *p -= by; }
        self
    }

    /// The speed from one time to another, where the song was heard all the time and its places lie on a line. Where
    /// they do not, one of them is wrong, as can happen in calm music, or the speed is just changing.
    pub fn speed(&self, from: f64, to: f64) -> Option<f64> {
        /// Seconds beside the line; 4 % more speed from one moment to the next stays inside it.
        const BESIDE: f64 = 0.012;
        let speed = (self.at(to) - self.at(from)) / (to - from);
        let known = |i: usize| {
            let time = (i as f64 * STEP).clamp(from, to);
            self.likeness.get(i).is_some_and(|l| *l > 0.0) && (self.at(time) - self.at(from) - speed * (time - from)).abs() < BESIDE
        };
        let steps = (from / STEP).round() as usize..=(to / STEP).round() as usize;
        (from >= 0.0 && steps.into_iter().all(known)).then_some(speed)
    }
}

/// What is compared, in one row after the other.
struct Piece {
    values: Vec<f32>,
    /// Its size, never 0.
    size: f64,
}

impl Piece {
    fn new(values: Vec<f32>) -> Piece {
        let size = dot(&values, &values).sqrt().max(1e-6);
        Piece { values, size }
    }

    fn like(&self, other: &Piece) -> f64 { dot(&self.values, &other.values) / (self.size * other.size) }
}

/// The sum of the products, in eight sums side by side: nearly all the time of the judge is spent here.
fn dot(a: &[f32], b: &[f32]) -> f64 {
    // Both are whole rows of 16 bands, so no rest is lost.
    let mut sums = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for ((s, a), b) in sums.iter_mut().zip(a).zip(b) { *s += a * b; }
    }
    sums.iter().map(|s| f64::from(*s)).sum()
}

/// The rows around `place`, `half` seconds to each side on the clock of the change, played at `speed`. Between two
/// rows a straight line is drawn: a place in the middle of them must not look worse than one that falls on a row.
fn piece(rows: &Rows, place: f64, speed: f64, half: f64) -> Piece { every(1, rows, place, speed, half) }

/// Only each `n`th row.
fn every(n: usize, rows: &Rows, place: f64, speed: f64, half: f64) -> Piece {
    let reach = (half / rows.step()).round() as i64;
    let mut values = Vec::with_capacity((2 * reach as usize + 1) * BANDS);
    for i in (-reach..=reach).step_by(n) {
        let at = place / rows.step() + speed * i as f64;
        let row = |i: f64| if i >= 0.0 { rows.row(i as usize) } else { None };
        match (row(at.floor()), row(at.floor() + 1.0)) {
            (Some(a), Some(b)) => {
                let part = (at - at.floor()) as f32;
                values.extend(a.iter().zip(b).map(|(a, b)| a + (b - a) * part));
            }
            _ => values.extend_from_slice(&[0.0; BANDS]),
        }
    }
    Piece::new(values)
}

/// Where the rows of `song` and of `other` are like the change around one moment.
struct Moment {
    change: Piece,
    /// The other song at this moment, and how like the change it is.
    other: Option<(Piece, f64)>,
}

impl Moment {
    /// How like the change the song is, in what the other song does not explain.
    fn like(&self, song: &Piece) -> f64 {
        let like = song.like(&self.change);
        let Some((other, known)) = &self.other else { return like };
        let both = song.like(other);
        let left = (1.0 - known * known) * (1.0 - both * both);
        if left < 1e-3 { 0.0 } else { (like - known * both) / left.sqrt() }
    }
}

/// Where a song is looked for.
pub struct Place {
    /// The second of the change around which it is looked for, and how far to each side is compared.
    pub around: f64,
    pub half: f64,
    /// The seconds of the song that are possible.
    pub from: f64,
    pub to: f64,
}

/// Finds a song in the change and follows it from there in both directions. `mono` are the samples of the song.
pub fn find(change: &Rises, song: &Rises, mono: &[f32], place: &Place) -> Option<Track> {
    let (at, speed) = search(&change.rows, song, mono, place)?;
    Some(follow(&change.rows, &song.rows, None, (place.around, at, speed)))
}

/// Follows a song again, now that the place of the other one is known.
pub fn again(change: &Rows, song: &Rows, track: &Track, other: (&Rows, &Track)) -> Track {
    // From where it was heard best.
    let best = (0..track.likeness.len()).max_by(|a, b| track.likeness[*a].total_cmp(&track.likeness[*b])).unwrap_or(0);
    let time = best as f64 * STEP;
    let speed = track.speed(time - 1.0, time + 1.0).unwrap_or(1.0);
    follow(change, song, Some(other), (time, track.at(time), speed))
}

/// The place and the speed with the greatest likeness: roughly first, then to a millisecond. Music repeats itself, and
/// the rough look cannot tell one round from the next, so the best places of it are all looked at closely, and the best
/// of these with frames that lie exactly on those of the change: often a single hat is all that differs.
fn search(change: &Rows, rises: &Rises, mono: &[f32], place: &Place) -> Option<(f64, f64)> {
    // A minute of a loop is alike every two beats.
    const CLOSER: usize = 200;
    const CLOSEST: usize = 12;
    let song = &rises.rows;
    let (rough_change, rough_song) = (change.sums(4), song.sums(4));
    let step = rough_song.step();
    let whole = piece(&rough_change, place.around, 1.0, place.half);
    let first = (place.from.max(0.0) / step) as usize;
    let last = ((place.to / step) as usize).min(rough_song.len());
    let mut found = roughly(&whole, &rough_song, first..last + 1);
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut rough: Vec<(f64, f64, f64)> = Vec::new();
    for f in found {
        if rough.len() == CLOSER { break; }
        if rough.iter().all(|r| (r.1 - f.1).abs() > 0.05) { rough.push(f); }
    }
    type Found = (f64, f64, f64);
    let better = |best: Found, l: Found| if l.0 > best.0 { l } else { best };
    let halves = every(2, change, place.around, 1.0, place.half);
    let like = |at: f64, speed: f64| (every(2, song, at, speed, place.half).like(&halves), at, speed);
    let places = |(_, at, speed): Found, fine: f64| {
        (-8i32..=8).map(|i| like(at + f64::from(i) * fine * RISE_STEP / 2.0, speed)).fold((f64::MIN, at, speed), better)
    };
    let speeds = |(_, at, speed): Found, fine: f64| {
        (-8i32..=8).map(|i| like(at, speed + f64::from(i) * fine * 0.0015)).fold((f64::MIN, at, speed), better)
    };
    let mut close: Vec<Found> = rough.into_iter().map(|r| places(r, 2.0)).collect();
    close.sort_by(|a, b| b.0.total_cmp(&a.0));
    let whole = piece(change, place.around, 1.0, place.half);
    let reach = (place.half / RISE_STEP).round() as i64;
    let exactly = |at: f64, speed: f64| {
        // Two frames more in front, as a rise is measured against them.
        let rows = rises.at(mono, (-reach - 2..=reach).map(|i| at + speed * i as f64 * RISE_STEP));
        (Piece::new(rows.from(2).to_vec()).like(&whole), at, speed)
    };
    let best = close.into_iter().take(CLOSEST).map(|c| {
        let (_, at, speed) = places(speeds(places(speeds(c, 2.0), 1.0), 1.0), 0.5);
        [-0.001, 0.0, 0.001].into_iter().map(|off| exactly(at + off, speed)).fold((f64::MIN, at, speed), better)
    }).fold((f64::MIN, 0.0, 1.0), better);
    (best.0 >= FOUND_LEAST).then_some((best.1, best.2))
}

/// For each of the `places` (rows of the song) how like `whole` the song is around it at its best speed, its second,
/// and that speed.
///
/// What [`piece`] and [`Piece::like`] would say, for all places side by side: a row between two rows of the song is so
/// much of the one and so much of the other, and so are its products. So each row of the song is multiplied with each
/// row of `whole` once, and not again for every speed.
fn roughly(whole: &Piece, song: &Rows, places: core::ops::Range<usize>) -> Vec<(f64, f64, f64)> {
    /// One speed, and for each place the sum of the products and the square of the size.
    struct Speed {
        speed: f64,
        /// The speed of the record is the likely one.
        unlikely: f64,
        products: Vec<f32>,
        squares: Vec<f32>,
    }
    let rows = song.from(0).as_chunks::<BANDS>().0;
    let own: Vec<f32> = rows.iter().map(|r| dot(r, r) as f32).collect();
    let next: Vec<f32> = rows.windows(2).map(|r| dot(&r[0], &r[1]) as f32).collect();
    let mut speeds: Vec<Speed> = (-5i32..=5).map(|n| Speed {
        speed: 1.0 + 0.02 * f64::from(n), unlikely: 0.004 * f64::from(n.abs()),
        products: vec![0.0; places.len()], squares: vec![0.0; places.len()],
    }).collect();
    let parts = whole.values.as_chunks::<BANDS>().0;
    for (k, part) in parts.iter().enumerate() {
        let with: Vec<f32> = rows.iter().map(|r| dot(r, part) as f32).collect();
        for s in &mut speeds {
            let off = s.speed * (k as f64 - (parts.len() / 2) as f64);
            let (b, off) = ((off - off.floor()) as f32, off.floor() as i64);
            let a = 1.0 - b;
            // The places for which both rows are in the song; outside it is silence.
            let from = (places.start as i64).max(-off);
            let to = (places.end as i64).min(rows.len() as i64 - 1 - off);
            if from >= to { continue; }
            let (first, row, count) = (from as usize - places.start, (from + off) as usize, (to - from) as usize);
            let (here, after) = (&with[row..row + count], &with[row + 1..row + 1 + count]);
            for ((sum, h), n) in s.products[first..first + count].iter_mut().zip(here).zip(after) { *sum += a * h + b * n; }
            let (here, after, both) = (&own[row..row + count], &own[row + 1..row + 1 + count], &next[row..row + count]);
            for (((sum, h), n), m) in s.squares[first..first + count].iter_mut().zip(here).zip(after).zip(both) {
                *sum += a * a * h + b * b * n + 2.0 * a * b * m;
            }
        }
    }
    places.clone().enumerate().map(|(n, row)| {
        let at = row as f64 * song.step();
        speeds.iter().map(|s| {
            let size = f64::from(s.squares[n].max(0.0)).sqrt().max(1e-6);
            (f64::from(s.products[n]) / (size * whole.size) - s.unlikely, at, s.speed)
        }).fold((f64::MIN, at, 1.0), |best, l| if l.0 > best.0 { l } else { best })
    }).collect()
}

fn follow(change: &Rows, song: &Rows, other: Option<(&Rows, &Track)>, start: (f64, f64, f64)) -> Track {
    let seconds = change.len() as f64 * change.step();
    let count = (seconds / STEP) as usize + 2;
    let (time, place, speed) = start;
    let first = ((time / STEP).round() as usize).min(count - 1);
    let place = place + (first as f64 * STEP - time) * speed;
    let mut track = Track { places: vec![0.0; count], likeness: vec![0.0; count] };
    let moment = |time: f64| {
        let piece_of_change = piece(change, time, 1.0, HALF);
        let other = other.map(|(rows, track)| {
            let speed = (track.at(time + 0.5) - track.at(time - 0.5)).clamp(0.5, 2.0);
            let other = piece(rows, track.at(time), speed, HALF);
            let like = other.like(&piece_of_change);
            (other, like)
        });
        Moment { change: piece_of_change, other }
    };
    for step in [1i64, -1] {
        let (mut expected, mut speed) = (place, speed);
        // The last places that were heard: time and second of the song.
        let mut heard: Vec<(f64, f64)> = Vec::new();
        let mut i = first as i64;
        while (0..count as i64).contains(&i) {
            let time = i as f64 * STEP;
            let (off, like) = nearest(&moment(time), song, expected, speed);
            let known = like >= LIKE_LEAST;
            let at = if known { expected + off } else { expected };
            track.places[i as usize] = at;
            track.likeness[i as usize] = if known { like } else { 0.0 };
            if known {
                heard.push((time, at));
                if heard.len() > 6 { heard.remove(0); }
                if heard.len() >= 4 { speed = slope(&heard).clamp(0.8, 1.25); }
            }
            expected = at + speed * STEP * step as f64;
            i += step;
        }
    }
    smooth(&mut track);
    track
}

/// How far from the expected place the song is most like the change, and how much; 0 where that cannot be said.
fn nearest(moment: &Moment, song: &Rows, expected: f64, speed: f64) -> (f64, f64) {
    let steps = (REACH / RISE_STEP) as i32;
    let like = |n: i32, speed: f64| moment.like(&piece(song, expected + f64::from(n) * RISE_STEP, speed, HALF));
    // What is expected is a little more likely.
    let worth = |like: f64, n: i32, turn: f64| like - 0.05 * (f64::from(n) / f64::from(steps)).powi(2) - 0.2 * turn.abs();
    let likes: Vec<f64> = (-steps..=steps).map(|n| like(n, speed)).collect();
    let usual = likes.iter().sum::<f64>() / likes.len() as f64;
    let mut best = (f64::MIN, 0, 0.0);
    for (n, like) in (-steps..=steps).zip(&likes) {
        let worth = worth(*like, n, 0.0);
        if worth > best.0 { best = (worth, n, 0.0); }
    }
    // Another speed moves the best place by little.
    let first = best.1;
    for turn in [-0.02, 0.02, -0.04, 0.04] {
        for n in (first - 2).max(-steps)..=(first + 2).min(steps) {
            let worth = worth(like(n, speed + turn), n, turn);
            if worth > best.0 { best = (worth, n, turn); }
        }
    }
    let (_, n, turn) = best;
    let bend = top(like(n - 1, speed + turn), like(n, speed + turn), like(n + 1, speed + turn));
    let best = (best.0, (f64::from(n) + bend) * RISE_STEP);
    if best.0 - usual < SHARP_LEAST { return (0.0, 0.0); }
    let at = piece(song, expected + best.1, speed, HALF);
    (best.1, moment.like(&at).max(best.0))
}

/// The top of the curve through three neighbours, between -0.5 and 0.5.
fn top(before: f64, here: f64, after: f64) -> f64 {
    let bend = before - 2.0 * here + after;
    if bend < -1e-9 { (0.5 * (before - after) / bend).clamp(-0.5, 0.5) } else { 0.0 }
}

/// The slope of the straight line through some points.
fn slope(points: &[(f64, f64)]) -> f64 {
    let n = points.len() as f64;
    let (x, y) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
    let across = points.iter().map(|p| (p.0 - x) * (p.0 - x)).sum::<f64>();
    points.iter().map(|p| (p.0 - x) * (p.1 - y)).sum::<f64>() / across.max(1e-9)
}

/// Each heard place moves onto the line through its heard neighbours.
fn smooth(track: &mut Track) {
    let raw = track.places.clone();
    for i in 0..raw.len() {
        if track.likeness[i] == 0.0 { continue; }
        let (from, to) = (i.saturating_sub(2), (i + 3).min(raw.len()));
        let near: Vec<(f64, f64)> = (from..to).filter(|n| track.likeness[*n] > 0.0).map(|n| ((n as f64 - i as f64) * STEP, raw[n])).collect();
        // At an edge a line through one side only would lean.
        if near.len() < 5 { continue; }
        track.places[i] = near.iter().map(|p| p.1).sum::<f64>() / near.len() as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
        use crate::take::RATE;

    /// Bursts of noise at times that never repeat.
    fn bursts(seconds: f64, speed: f64, from: f64) -> Vec<f32> {
        let mut out = vec![0.0f32; (seconds * RATE) as usize];
        let (mut at, mut x) = (0.0, 1u32);
        while at < 200.0 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let begin = (at - from) / speed;
            let mut y = x | 1;
            for i in 0..(0.06 * RATE) as usize {
                y = y.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = begin * RATE + i as f64;
                if n >= 0.0 && (n as usize) < out.len() { out[n as usize] += y as i32 as f32 / 4.3e9 * (1.0 - i as f32 / 1200.0); }
            }
            at += 0.2 + f64::from(x >> 20) / 8192.0;
        }
        out
    }

    #[test]
    fn the_rough_look_says_what_a_look_at_each_place_says() {
        let (song, change) = (bursts(12.0, 1.0, 0.0), bursts(8.0, 1.04, 3.1));
        let (song, change) = (Rises::new(&song).rows.sums(4), Rises::new(&change).rows.sums(4));
        let whole = piece(&change, 4.0, 1.0, 3.0);
        let found = roughly(&whole, &song, 0..song.len() + 1);
        assert_eq!(found.len(), song.len() + 1);
        for (row, (like, at, speed)) in found.into_iter().enumerate() {
            assert!((at - row as f64 * song.step()).abs() < 1e-9);
            let each = (-5i32..=5).map(|n| {
                let speed = 1.0 + 0.02 * f64::from(n);
                (piece(&song, at, speed, 3.0).like(&whole) - 0.004 * f64::from(n.abs()), speed)
            });
            let best = each.fold((f64::MIN, 1.0), |best, l| if l.0 > best.0 { l } else { best });
            assert!((like - best.0).abs() < 1e-4, "second {at}: {like} at speed {speed} is not {} at speed {}", best.0, best.1);
        }
        assert!(roughly(&whole, &song, 5..5).is_empty());
    }

    #[test]
    fn a_song_is_found_and_its_speed_measured() {
        let song = bursts(60.0, 1.0, 0.0);
        for speed in [1.0, 1.05, 0.93] {
            let change = Rises::new(&bursts(20.0, speed, 23.4));
            let track = find(&change, &Rises::new(&song), &song, &Place { around: 4.0, half: 4.0, from: 0.0, to: 60.0 }).expect("it is there");
            for t in [0.5, 5.0, 10.0, 19.0] {
                let want = 23.4 + speed * t;
                assert!((track.at(t) - want).abs() < 0.004, "speed {speed}, second {t}: {} is not {want}", track.at(t));
            }
            let measured = track.speed(8.0, 12.0).expect("it was heard");
            assert!((measured - speed).abs() < 0.002, "{measured} is not {speed}");
        }
    }
}
