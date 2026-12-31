//! Which beat is the first of the bar. Two signs are asked, a change of chord and the bass drum, and it is only
//! called sure where both name the same beat.
use crate::beat::{around, Found};
use crate::maths::{largest, mean_row, peak, ramp, spread, unlike};
use crate::spectrum::{Sound, FRAMES};

/// Beats on each side of a beat that are asked about its place: 32 in all, eight bars of four.
const NEAR: usize = 16;
/// How far a place has to stand out before a sign says anything, and how near a second one may come, both in
/// spreads of the values.
const SPEAKS: f64 = 0.5;
const CLOSE: f64 = 0.35;

pub struct Bars {
    /// Beats in a bar: 4 or 3.
    pub length: usize,
    /// The first beat that is the first of a bar.
    pub first: usize,
    /// For each beat, how sure its place is, from 0 to 1, if the beat itself is right.
    pub certainty: Vec<f64>,
}

impl Bars {
    /// The place of a beat in its bar, from 1.
    pub fn place(&self, beat: usize) -> u8 { ((beat + self.length - self.first) % self.length + 1) as u8 }
}

/// What the two signs measure at each beat.
struct Signs {
    chord: Vec<f64>,
    bass: Vec<f64>,
}

impl Signs {
    /// For each place of the bar, how far the chord changes and the bass at it stand above the rest.
    fn ask(&self, near: core::ops::Range<usize>, length: usize) -> (Vec<f64>, Vec<f64>) {
        let (chord, bass) = (&self.chord[near.clone()], &self.bass[near.clone()]);
        // A sign that hardly moves says nothing, however regular it is.
        (stand_out(chord, near.start, length, ramp(largest(chord), 0.0, 0.1)), stand_out(bass, near.start, length, ramp(spread(bass), 0.0, 0.3)))
    }
}

pub fn find(beats: &[Found], sound: &Sound, bass: &[f64]) -> Bars {
    let signs = signs(beats, sound, bass);
    let mut best: Option<(f64, usize, usize)> = None;
    for length in [4, 3] {
        let (chord, bass) = signs.ask(0..beats.len(), length);
        let Some((first, most)) = peak(chord.iter().zip(&bass).map(|(c, b)| c + b)) else { continue };
        // By chance alone a longer bar stands out more, by the root of its length. Four is the usual one.
        let score = most / (length as f64).sqrt() + if length == 4 { 0.1 } else { 0.0 };
        if best.is_none_or(|(b, ..)| score > b) { best = Some((score, length, first)); }
    }
    let (_, length, first) = best.unwrap_or((0.0, 4, 0));
    let certainty = (0..beats.len()).map(|i| {
        let (chord, bass) = signs.ask(around(i, NEAR, beats.len()), length);
        let mut both: Vec<f64> = chord.iter().zip(&bass).map(|(c, b)| c + b).collect();
        let own = both.remove(first);
        let rival = both.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let agreed = match (says(&chord, first), says(&bass, first)) {
            (None, None) => 0.0,
            (Some(true), Some(true)) => 0.95,
            (Some(true), None) => 0.55,
            // A bass drum alone is as often on the third beat.
            (None, Some(true)) => 0.4,
            _ => 0.15,
        };
        if own - rival > CLOSE { agreed } else { agreed / 2.0 }
    }).collect();
    Bars { length, first, certainty }
}

fn signs(beats: &[Found], sound: &Sound, bass: &[f64]) -> Signs {
    let count = beats.len();
    let notes: Vec<[f64; 12]> = (0..count).map(|i| {
        // The last beat is taken to be as long as the one before it.
        let next = (i + 1).min(count - 1).max(1);
        let length = if count > 1 { beats[next].time - beats[next - 1].time } else { 0.5 };
        sound.notes(beats[i].time + 0.05, beats[i].time + length)
    }).collect();
    let chord = (0..count).map(|i| {
        if i < 2 || i + 2 > count { return 0.0; }
        unlike(&mean_row(&notes[i - 2..i]), &mean_row(&notes[i..i + 2]))
    }).collect();
    let bass = beats.iter().map(|b| {
        let from = (((b.time * FRAMES).round() - 1.0).max(0.0) as usize).min(bass.len());
        (largest(&bass[from..(from + 9).min(bass.len())]) + 0.05).ln()
    }).collect();
    Signs { chord, bass }
}

/// For each place in the bar, the mean of the values there less the mean of the others, in spreads of them all,
/// times `weight`. The first value belongs to beat `from`.
fn stand_out(values: &[f64], from: usize, length: usize, weight: f64) -> Vec<f64> {
    let spread = spread(values);
    if spread < 1e-9 { return vec![0.0; length]; }
    (0..length).map(|place| {
        let (mut on, mut off) = ((0.0, 0.0), (0.0, 0.0));
        for (i, v) in values.iter().enumerate() {
            let sum = if (from + i) % length == place { &mut on } else { &mut off };
            sum.0 += v;
            sum.1 += 1.0;
        }
        if on.1 == 0.0 || off.1 == 0.0 { return 0.0; }
        (on.0 / on.1 - off.0 / off.1) / spread * weight
    }).collect()
}

/// Whether a sign speaks for this place, against it, or says nothing.
fn says(places: &[f64], first: usize) -> Option<bool> {
    let most = places.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (most >= SPEAKS).then(|| places[first] >= most - CLOSE)
}
