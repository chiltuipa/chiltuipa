//! Where somebody speaks or sings on a record, as far as arithmetic can tell.
//!
//! What stands still for more than a second (chords, a drone) is taken away. In what is left a voice is a row of
//! overtones above one tone. A melody of a single instrument looks the same and counts as a voice: that errs on
//! the careful side. A note held for longer than about a second does not count.
use crate::heard::{Heard, Rows};
use crate::take::RATE;

/// Seconds between two frames.
const STEP: f64 = 0.01;
/// Short, because the tone of somebody who speaks does not stand still.
const LEN: usize = 1024;
/// The lowest tone of a voice in Hz, and how many tones are tried: 36 for each octave.
const LOWEST: f64 = 80.0;
const TONES: usize = 90;
const OVERTONES: usize = 10;
/// Overtones below this say more about a bass than about a voice, in Hz.
const FROM_HZ: f64 = 240.0;
const TO_HZ: f64 = 3_800.0;
/// How much of what moves has to be the overtones of one tone.
const CLEAR_LEAST: f64 = 0.4;
/// How much of all that is heard between the two frequencies the voice is at least.
const PART_LEAST: f64 = 0.08;
/// A gap up to this is inside a word, up to the other one inside a line.
const IN_A_WORD: f64 = 0.06;
const IN_A_LINE: f64 = 0.35;
/// The shortest thing that is a voice.
const SHORTEST: f64 = 0.08;
/// A voice whose tone moves by more half tones than this in 50 ms, half of the time, speaks; else it sings.
const SPEAKS: f64 = 0.45;

/// A stretch of voice, in seconds of the record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    /// Spoken or rapped, not sung.
    pub spoken: bool,
}

pub struct Voices {
    /// Without a pause longer than [`IN_A_WORD`].
    pub words: Vec<Stretch>,
    pub lines: Vec<Stretch>,
}

impl Voices {
    pub fn find(song: &Heard) -> Voices {
        let tones = tones(&song.mono);
        let words = stretches(&tones, IN_A_WORD);
        let lines = stretches(&tones, IN_A_LINE);
        Voices { words, lines }
    }

    pub fn line(&self, time: f64) -> Option<&Stretch> { self.lines.iter().find(|l| (l.from..l.to).contains(&time)) }

    pub fn near(&self, time: f64, reach: f64) -> bool { self.lines.iter().any(|l| time > l.from - reach && time < l.to + reach) }
}

/// The tone of the voice in each frame, in half tones above [`LOWEST`], where there is one.
fn tones(mono: &[f32]) -> Vec<Option<f64>> {
    let bin = RATE / LEN as f64;
    let width = (TO_HZ / bin) as usize + 2;
    let rows = Rows::power(mono, LEN, (STEP * RATE) as usize, width);
    let places: Vec<Vec<(f64, f64)>> = (0..TONES).map(|n| {
        let hz = LOWEST * 2f64.powf(n as f64 / 36.0);
        let teeth = (1..=OVERTONES).map(|h| h as f64 * hz).filter(|t| (FROM_HZ..TO_HZ - hz).contains(t));
        teeth.map(|t| (t / bin, hz / 2.0 / bin)).collect()
    }).collect();
    let (mut found, mut strengths) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    let mut still = vec![0.0f32; width];
    let mut moving = vec![0.0f64; width];
    for i in 0..rows.len() {
        if i % 5 == 0 { stand_still(&rows, i, &mut still); }
        let Some(row) = rows.row(i) else { break };
        for ((m, p), s) in moving.iter_mut().zip(row).zip(&still) { *m = f64::from((p - 2.0 * s).max(0.0)).sqrt(); }
        let from = (FROM_HZ / bin) as usize;
        // Only tops are counted: how wide they are says how fast the tone moves, and nothing more.
        let all: f64 = (from..width - 1).filter(|k| moving[*k] > moving[k - 1] && moving[*k] >= moving[k + 1]).map(|k| moving[k]).sum();
        let whole: f64 = row[from..].iter().map(|p| f64::from(*p).sqrt()).sum();
        let at = |x: f64| {
            let i = x as usize;
            let part = x - i as f64;
            moving.get(i).copied().unwrap_or(0.0) * (1.0 - part) + moving.get(i + 1).copied().unwrap_or(0.0) * part
        };
        // An overtone counts by how far it stands above what lies half way to its neighbours.
        let clear: Vec<f64> = places.iter().map(|teeth| {
            teeth.iter().map(|(x, half)| at(*x) - 0.5 * (at(x - half) + at(x + half))).sum::<f64>() / all.max(1e-3)
        }).collect();
        let best = (0..TONES).max_by(|a, b| clear[*a].total_cmp(&clear[*b])).unwrap_or(0);
        strengths.push(all * clear[best].max(0.0));
        let voice = clear[best] >= CLEAR_LEAST && all * clear[best] >= PART_LEAST * whole;
        found.push(voice.then(|| {
            let bend = if best > 0 && best + 1 < TONES { (clear[best - 1] - clear[best + 1]) / (2.0 * (clear[best - 1] - 2.0 * clear[best] + clear[best + 1]).min(-1e-9)) } else { 0.0 };
            (best as f64 + bend.clamp(-0.5, 0.5)) / 3.0
        }));
    }
    // What is far weaker than the voice at its usual strength is its echo, or something else.
    let mut sorted: Vec<f64> = strengths.iter().zip(&found).filter(|(_, f)| f.is_some()).map(|(s, _)| *s).collect();
    sorted.sort_by(f64::total_cmp);
    let usual = sorted.get(sorted.len() * 3 / 4).copied().unwrap_or(0.0);
    for (f, s) in found.iter_mut().zip(&strengths) {
        if *s < 0.2 * usual { *f = None; }
    }
    found
}

/// The power that each frequency has for at least half of the 1.4 s around a frame.
fn stand_still(rows: &Rows, i: usize, still: &mut [f32]) {
    const REACH: usize = 70;
    const EVERY: usize = 7;
    let near: Vec<&[f32]> = (i.saturating_sub(REACH)..(i + REACH + 1).min(rows.len())).step_by(EVERY).filter_map(|n| rows.row(n)).collect();
    let mut values = Vec::with_capacity(near.len());
    for (k, s) in still.iter_mut().enumerate() {
        values.clear();
        values.extend(near.iter().map(|r| r[k]));
        let half = values.len() / 2;
        *s = *values.select_nth_unstable_by(half, f32::total_cmp).1;
    }
}

fn stretches(tones: &[Option<f64>], gap: f64) -> Vec<Stretch> {
    let gap = (gap / STEP).round() as usize;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in (0..tones.len()).filter(|i| tones[*i].is_some()) {
        match runs.last_mut() {
            Some(run) if i - run.1 <= gap => run.1 = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    let known = |run: &(usize, usize)| tones[run.0..run.1].iter().flatten().count() as f64 * STEP >= SHORTEST;
    runs.into_iter().filter(known).map(|(from, to)| {
        let mut moves: Vec<f64> = (from..to.saturating_sub(5)).filter_map(|i| Some((tones[i + 5]? - tones[i]?).abs())).collect();
        moves.sort_by(f64::total_cmp);
        let spoken = moves.get(moves.len() / 2).is_some_and(|m| *m >= SPEAKS);
        Stretch { from: from as f64 * STEP, to: to as f64 * STEP, spoken }
    }).collect()
}
