//! What the ear gets from the samples: where something is struck, how loud the bass is, which notes sound and how
//! bright they are.
use crate::fft::Fft;
use crate::maths::{mean_row, spread};
use crate::Piece;

/// Frames in a second for hits and bass.
pub const FRAMES: f64 = 100.0;
/// Rows in a second for notes and colour.
const ROWS: f64 = 10.0;
/// Frequency bands, evenly spaced to the ear, in which a rise is looked for.
const BANDS: usize = 24;
const COLOURS: usize = 8;
/// So that a rise counts in a quiet band as well: loudness is `ln(1 + LIFT * power / usual power)`.
const LIFT: f64 = 100.0;

/// Calls `each` with the power spectrum around every `1 / per_second` s, and returns the width of a frequency in Hz.
fn frames(piece: &Piece, per_second: f64, window_seconds: f64, mut each: impl FnMut(&[f64], f64)) {
    let mut fft = Fft::new(window_seconds * piece.rate);
    let width = piece.rate / fft.len() as f64;
    let mut power = Vec::new();
    for k in 0..=(piece.seconds() * per_second) as usize {
        fft.power(&piece.samples, (k as f64 * piece.rate / per_second).round() as usize, &mut power);
        each(&power, width);
    }
}

pub struct Onsets {
    /// How much is struck in each frame, above what is usual around it; the spread of the whole is 1.
    pub hits: Vec<f64>,
    /// The level below 150 Hz in each frame.
    pub bass: Vec<f64>,
}

pub fn onsets(piece: &Piece) -> Onsets {
    let (low, high) = (40.0f64, (piece.rate / 2.0).min(16_000.0));
    let mut bands: Vec<[f64; BANDS]> = Vec::new();
    let mut bass = Vec::new();
    let mut used = [false; BANDS];
    frames(piece, FRAMES, 0.04, |power, width| {
        let (mut row, mut deep) = ([0.0; BANDS], 0.0f64);
        for (i, p) in power.iter().enumerate() {
            let hz = i as f64 * width;
            if (30.0..150.0).contains(&hz) { deep += p; }
            if (low..high).contains(&hz) {
                let band = ((hz / low).ln() / (high / low).ln() * BANDS as f64) as usize;
                let band = band.min(BANDS - 1);
                row[band] += p;
                used[band] = true;
            }
        }
        bands.push(row);
        bass.push(deep);
    });
    // In a narrow band at the bottom there may be no frequency at all.
    let count = used.iter().filter(|u| **u).count().max(1) as f64;
    let usual = (bands.iter().flatten().sum::<f64>() / bands.len() as f64 / count).max(1e-30);
    let loud: Vec<[f64; BANDS]> = bands.iter().map(|row| row.map(|p| (LIFT * p / usual).ln_1p())).collect();
    let silence = [0.0; BANDS];
    let rise = |k: usize| {
        let before = match k.checked_sub(2) {
            Some(before) => &loud[before],
            None if piece.from_start => &silence,
            None => return 0.0,
        };
        loud[k].iter().zip(before).map(|(now, then)| (now - then).max(0.0)).sum::<f64>() / count
    };
    let rises: Vec<f64> = (0..loud.len()).map(rise).collect();
    Onsets { hits: stand_out(&rises), bass: bass.iter().map(|p| (p / usual).sqrt()).collect() }
}

/// Only what is above the mean of the half second on both sides, smoothed over three frames.
fn stand_out(rises: &[f64]) -> Vec<f64> {
    let around = (FRAMES / 2.0) as usize;
    let mut sums = vec![0.0];
    for r in rises { sums.push(sums[sums.len() - 1] + r); }
    let above: Vec<f64> = rises.iter().enumerate().map(|(k, r)| {
        let (from, to) = (k.saturating_sub(around), (k + around + 1).min(rises.len()));
        (r - (sums[to] - sums[from]) / (to - from) as f64).max(0.0)
    }).collect();
    let near = |k: Option<usize>| k.and_then(|k| above.get(k)).copied().unwrap_or(0.0);
    let smooth: Vec<f64> = (0..above.len())
        .map(|k| 0.25 * near(k.checked_sub(1)) + 0.5 * above[k] + 0.25 * near(Some(k + 1)))
        .collect();
    let spread = spread(&smooth);
    smooth.iter().map(|v| if spread > 1e-9 { v / spread } else { 0.0 }).collect()
}

/// Notes and colour, ten rows a second.
pub struct Sound {
    notes: Vec<[f64; 12]>,
    colour: Vec<[f64; COLOURS]>,
}

pub fn sound(piece: &Piece) -> Sound {
    let bright = (piece.rate / 2.0).min(12_000.0);
    let (mut notes, mut colour, mut all) = (Vec::new(), Vec::new(), 0.0f64);
    frames(piece, ROWS, 0.17, |power, width| {
        let (mut note, mut row) = ([0.0; 12], [0.0; COLOURS]);
        for (i, p) in power.iter().enumerate() {
            let hz = i as f64 * width;
            if (110.0..=2000.0).contains(&hz) {
                // 261.63 Hz is C.
                let semitone = (12.0 * (hz / 261.625_565_3).log2()).round() as i64;
                note[semitone.rem_euclid(12) as usize] += p.sqrt();
            }
            if (60.0..bright).contains(&hz) {
                let band = ((hz / 60.0).ln() / 200f64.ln() * COLOURS as f64) as usize;
                row[band.min(COLOURS - 1)] += p;
            }
            all += p;
        }
        notes.push(note);
        colour.push(row);
    });
    let usual = (all / notes.len() as f64).max(1e-30);
    for row in &mut colour { *row = row.map(|p| (LIFT * p / usual).ln_1p()); }
    Sound { notes, colour }
}

impl Sound {
    pub fn notes(&self, from: f64, to: f64) -> [f64; 12] { mean_row(between(&self.notes, from, to)) }

    pub fn colour(&self, from: f64, to: f64) -> [f64; COLOURS] { mean_row(between(&self.colour, from, to)) }
}

/// The rows from one time to another, at least one.
fn between<T>(rows: &[T], from: f64, to: f64) -> &[T] {
    let from = ((from.max(0.0) * ROWS).round() as usize).min(rows.len() - 1);
    let to = ((to.max(0.0) * ROWS).round() as usize).clamp(from + 1, rows.len());
    &rows[from..to]
}
