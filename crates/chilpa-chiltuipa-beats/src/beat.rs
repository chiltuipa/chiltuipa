//! The chain of beats: hits at the distance the tempo asks for, each moved onto the hit itself, and how sure it is.
use crate::maths::{largest, mean, peak, ramp};
use crate::spectrum::FRAMES;
use crate::tempo::Tempo;
use crate::model::Answer;
use crate::{Piece, CERTAIN_MOST, CERTAIN_MOST_WITH_MODEL};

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

/// What the model's chances count beside the penalty for an uneven step, in the measure of the hits.
const HEARD: f64 = 5.0;
/// The model answers this often in a second; there are two frames to an answer.
const ANSWERS: f64 = FRAMES / 2.0;

/// The chain of beats through the answers of the model. `alone` is what was found without it, the second opinion.
pub fn follow(piece: &Piece, onsets: &[f64], answers: &[Answer], alone: &[Found]) -> Vec<Found> {
    let at = |k: usize| chance(answers[k.min(answers.len() - 1)].beat);
    let hits: Vec<f64> = (0..(answers.len() * 2).saturating_sub(1)).map(|k| HEARD * (at(k / 2) + at(k.div_ceil(2))) / 2.0).collect();
    let tempo = crate::tempo::follow(&hits);
    let frames = chain(&hits, &tempo);
    let placed: Vec<Placed> = frames.iter().map(|k| place(piece, *k as f64 / FRAMES, 30)).collect();
    let on: Vec<f64> = placed.iter().map(|b| strength(onsets, b.time)).collect();
    let levels = levels(onsets, &placed, &on);
    (0..frames.len()).map(|i| {
        let (repeats, rival) = tempo.sure_at(frames[i]);
        let near = around(i, 4, frames.len());
        let (agreed, alone) = second_opinion(&placed[around(i, 8, frames.len())], alone);
        let (beat, uneven) = steps(&placed[near.clone()]);
        let signs = Signs {
            own: heard(answers, frames[i]),
            least: near.clone().map(|j| heard(answers, frames[j])).fold(f64::INFINITY, f64::min),
            between: near.skip(1).map(|j| between(answers, frames[j - 1], frames[j])).fold(f64::NEG_INFINITY, f64::max),
            uneven, agreed, alone, repeats, rival, beat,
            level: levels[i],
        };
        Found { time: placed[i].time.min(piece.seconds()), certainty: signs.certainty() }
    }).collect()
}

/// What speaks for a beat of the model and against it.
struct Signs {
    /// The model's odds for this beat, the least of the eight around it, and the most between them (logarithms).
    own: f64,
    least: f64,
    between: f64,
    /// How far the most uneven step is from the usual one, as a share of it.
    uneven: f64,
    /// How many beats were found without the model as well, from 0 to 1, and how sure those are.
    agreed: f64,
    alone: f64,
    /// As in [`Tempo::sure_at`].
    repeats: f64,
    rival: f64,
    /// As in [`levels`].
    level: f64,
    /// Seconds from beat to beat.
    beat: f64,
}

impl Signs {
    /// Two questions, one after the other: is there a beat at all, or a half or double of it; and is it the one that
    /// people tap. The numbers were learnt (logistic regression) from beats that people marked in 305 pieces of music
    /// of three collections, each collection counting the same. The README has what they give on 908 other pieces.
    fn certainty(&self) -> f64 {
        let odds = |x: f64| x.clamp(-4.0, 6.0);
        let some = 0.208 * odds(self.own) + 0.188 * odds(self.least) - 5.95 * self.uneven.min(0.2) + 0.891 * self.agreed + 2.614 * self.repeats - 2.313;
        // How many times slower or faster than two beats a second, in octaves; a tenth is free.
        let slow = (self.beat / 0.5).log2();
        let (slower, faster) = ((slow - 0.1).max(0.0), (-slow - 0.1).max(0.0));
        let this = 2.057 - 3.899 * self.rival.min(1.2) + 2.642 * self.level + 0.157 * self.between.clamp(-6.0, 4.0) + 3.442 * self.alone
            - 1.374 * self.agreed + 2.589 * slower - 2.123 * faster;
        (chance(some) * chance(this)).min(CERTAIN_MOST_WITH_MODEL)
    }
}

/// A chance from the logarithm of its odds.
pub fn chance(odds: f64) -> f64 { 1.0 / (1.0 + (-odds).exp()) }

/// The model's odds for a beat at a frame, or right beside it.
fn heard(answers: &[Answer], frame: usize) -> f64 { most(answers, (frame / 2).saturating_sub(1), frame / 2 + 2) }

/// The model's odds for one more beat between two.
fn between(answers: &[Answer], from: usize, to: usize) -> f64 { most(answers, from / 2 + 4, (to / 2).saturating_sub(3)) }

fn most(answers: &[Answer], from: usize, to: usize) -> f64 {
    answers.get(from..to.min(answers.len())).unwrap_or_default().iter().map(|a| a.beat).fold(-20.0, f64::max)
}

/// The usual step from beat to beat, and how far the most uneven one is from it.
fn steps(beats: &[Placed]) -> (f64, f64) {
    let mut steps: Vec<f64> = beats.windows(2).map(|w| w[1].time - w[0].time).collect();
    steps.sort_by(f64::total_cmp);
    let Some(usual) = steps.get(steps.len() / 2).copied().filter(|s| *s > 0.0) else { return (1.0, 0.0) };
    (usual, steps.iter().map(|s| (s / usual - 1.0).abs()).fold(0.0, f64::max))
}

/// How many of these beats and of those found without the model are the same, and how sure the latter are.
fn second_opinion(beats: &[Placed], alone: &[Found]) -> (f64, f64) {
    let (from, to) = (beats[0].time - 0.05, beats[beats.len() - 1].time + 0.05);
    let others: Vec<&Found> = alone.iter().filter(|b| (from..to).contains(&b.time)).collect();
    let both = beats.iter().filter(|b| others.iter().any(|o| (o.time - b.time).abs() <= 0.04)).count();
    let sure: Vec<f64> = others.iter().map(|b| b.certainty).collect();
    (2.0 * both as f64 / (beats.len() + others.len()) as f64, mean(&sure))
}

/// The odds for the first beat of a bar at a time, as the model hears it.
pub fn first_heard(answers: &[Answer], time: f64) -> f64 {
    let k = ((time * ANSWERS).round() as usize).min(answers.len().saturating_sub(1));
    answers[k.saturating_sub(2)..(k + 3).min(answers.len())].iter().map(|a| a.first).fold(-20.0, f64::max)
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
            let (now, then) = (f64::from(piece.samples[i]), f64::from(piece.samples[i - 1]));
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
