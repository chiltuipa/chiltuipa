//! The chain of beats: hits at the distance the tempo asks for, each moved onto the hit itself, and how sure it is.
use crate::maths::{largest, mean, peak, ramp};
use crate::spectrum::FRAMES;
use crate::tempo::Tempo;
use crate::{Piece, CERTAIN_MOST};

/// How much a beat that comes early or late has to be worth: the larger, the steadier the chain.
const STEADY: f64 = 60.0;
/// How far the hit may be from the frame that found it, in ms.
const REACH: i64 = 50;
/// A beat this far from where its neighbours put it, in seconds, sits on another hit (a swung note, an upbeat).
const STRAY: f64 = 0.04;
/// The least jump in energy that is a hit: `ln` of after over before.
const HIT: f64 = 0.7;
/// A jump counts as struck when the onset there is at least this much of the usual one: the beating of two held
/// notes jumps as well, but hardly.
const FAINT: f64 = 0.25;

pub struct Found {
    pub time: f64,
    pub certainty: f64,
}

#[derive(Clone, Copy)]
struct Placed {
    time: f64,
    hit: bool,
}

pub fn find(piece: &Piece, hits: &[f64], tempo: &Tempo) -> Vec<Found> {
    let frames = chain(hits, tempo);
    let first: Vec<Placed> = frames.iter().map(|k| place(piece, *k as f64 / FRAMES, REACH)).collect();
    let mut placed = first.clone();
    for i in 1..first.len().saturating_sub(1) {
        let Some(time) = expected(&first, i).filter(|time| (first[i].time - time).abs() > STRAY) else { continue };
        let again = place(piece, time, 30);
        // Never past a neighbour: the beats stay in order.
        if placed[i - 1].time < again.time && again.time < first[i + 1].time { placed[i] = again; }
    }
    let strengths: Vec<f64> = placed.iter().map(|b| strength(hits, b.time)).collect();
    let usual = mean(&strengths);
    let struck: Vec<bool> = placed.iter().zip(&strengths).map(|(b, s)| b.hit && *s >= FAINT * usual).collect();
    let levels = levels(hits, &placed, &strengths);
    frames.iter().zip(&placed).enumerate().map(|(i, (frame, beat))| {
        let (repeats, rival) = tempo.sure_at(*frame);
        let near = &struck[around(i, 4, struck.len())];
        let share = near.iter().filter(|s| **s).count() as f64 / near.len() as f64;
        let level = levels[i].min(1.0 - 0.6 * ramp(rival, 0.7, 0.9));
        let own = if struck[i] { 1.0 } else { 0.5 };
        let certainty = CERTAIN_MOST * ramp(repeats, 0.2, 0.65) * level * ramp(share, 0.3, 0.8) * own;
        Found { time: beat.time, certainty }
    }).collect()
}

/// The places from `half` before `i` to `half` behind it; at an edge as many, moved inwards.
pub fn around(i: usize, half: usize, len: usize) -> core::ops::Range<usize> {
    let from = i.saturating_sub(half).min(len.saturating_sub(half * 2));
    from..(from + half * 2).min(len)
}

/// The best chain of frames (dynamic programming): the hits it meets, less a penalty for every uneven step.
fn chain(hits: &[f64], tempo: &Tempo) -> Vec<usize> {
    let mut score = hits.to_vec();
    let mut before: Vec<Option<usize>> = vec![None; hits.len()];
    for (k, before) in before.iter_mut().enumerate() {
        let beat = tempo.beat_at(k);
        if (k as f64) < 0.6 * beat { continue; }
        let (from, to) = ((k as f64 - 1.6 * beat).max(0.0) as usize, (k as f64 - 0.6 * beat) as usize);
        let steps = (from..=to).map(|j| score[j] - STEADY * ((k - j) as f64 / beat).ln().powi(2));
        if let Some((step, best)) = peak(steps).filter(|(_, best)| *best > 0.0) {
            score[k] += best;
            *before = Some(from + step);
        }
    }
    // The end: the best of the last beat's length.
    let tail = hits.len().saturating_sub(tempo.beat_at(hits.len().saturating_sub(1)) as usize);
    let mut at = peak(score[tail..].iter().copied()).map(|(k, _)| tail + k);
    let mut chain = Vec::new();
    while let Some(k) = at {
        chain.push(k);
        at = before[k];
    }
    chain.reverse();
    chain
}

/// Moves a beat onto the hit next to it: the ms with the largest jump in energy, 8 ms after against 8 ms before.
/// The nearest wins when two are alike. Without a hit it stays.
fn place(piece: &Piece, time: f64, reach: i64) -> Placed {
    const SIDE: i64 = 8;
    let from = (time * 1000.0).round() as i64 - reach - SIDE;
    let steps = 2 * (reach + SIDE);
    let len = piece.samples.len();
    let sample = |ms: i64| ((ms as f64 * piece.rate / 1000.0).round().max(1.0) as usize).min(len);
    let mut sums = vec![0.0];
    let mut sum = 0.0;
    for ms in from..from + steps {
        // The difference to the sample before lifts the highs, where a hit is sharp.
        for i in sample(ms)..sample(ms + 1) {
            let (now, then) = (piece.samples[i], piece.samples[i - 1]);
            sum += now * now + 4.0 * (now - then) * (now - then);
        }
        sums.push(sum);
    }
    let floor = 0.02 * sum / steps as f64 + 1e-15;
    let last = (piece.seconds() * 1000.0) as i64;
    let mut best = Placed { time, hit: false };
    let mut most = HIT;
    for i in SIDE..=steps - SIDE {
        let ms = from + i;
        // Where the piece was cut out of the song, its edge is not a hit.
        if ms + SIDE > last || (ms < SIDE && !piece.from_start) || ms < 0 { continue; }
        let energy = |a: i64, b: i64| (sums[b as usize] - sums[a as usize]) / SIDE as f64 + floor;
        let away = (ms - (from + SIDE + reach)).abs() as f64 / reach as f64;
        let jump = (energy(i, i + SIDE) / energy(i - SIDE, i)).ln() - 0.3 * away;
        if jump > most {
            most = jump;
            best = Placed { time: ms as f64 / 1000.0, hit: true };
        }
    }
    best
}

/// Where the neighbours put beat `i`: the median of the middles between the first, second, third and fourth on
/// both sides.
fn expected(beats: &[Placed], i: usize) -> Option<f64> {
    let mut middles: Vec<f64> = (1..=4usize)
        .filter(|j| *j <= i && i + j < beats.len())
        .map(|j| (beats[i - j].time + beats[i + j].time) / 2.0)
        .collect();
    middles.sort_by(f64::total_cmp);
    let half = middles.len() / 2;
    match middles.len() {
        0..=2 => None,
        n if n % 2 == 1 => Some(middles[half]),
        _ => Some((middles[half - 1] + middles[half]) / 2.0),
    }
}

/// The strongest onset within 40 ms of a time.
fn strength(hits: &[f64], time: f64) -> f64 {
    let k = ((time * FRAMES).round().max(0.0) as usize).min(hits.len());
    largest(&hits[k.saturating_sub(4)..(k + 5).min(hits.len())])
}

/// How much is left of the certainty that this is the beat and not its half or double. Every second beat weak
/// speaks for half the tempo; hits as strong in the middle between beats speak for the double.
fn levels(hits: &[f64], beats: &[Placed], on: &[f64]) -> Vec<f64> {
    let middle: Vec<f64> = beats.windows(2).map(|w| strength(hits, (w[0].time + w[1].time) / 2.0)).collect();
    (0..beats.len()).map(|i| {
        let near = around(i, 8, beats.len());
        let every_second = |from: usize| mean(&on[near.clone()].iter().skip(from).step_by(2).copied().collect::<Vec<_>>());
        let (even, odd) = (every_second(0), every_second(1));
        let alike = even.min(odd) / even.max(odd).max(1e-9);
        let between = mean(&middle[near.start.min(middle.len())..near.end.min(middle.len())]) / mean(&on[near]).max(1e-9);
        (0.4 + 0.6 * ramp(alike, 0.25, 0.45)).min(1.0 - 0.6 * ramp(between, 0.65, 0.9))
    }).collect()
}
