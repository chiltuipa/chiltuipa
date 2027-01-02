//! Where phrases begin: every 4, 8 or 16 bars, counted from where a bar differs most from the one before it and the four
//! bars ahead from the four behind. A loop of chords that only repeats has no such place, and then there is no phrase.
use crate::bar::Bars;
use crate::beat::{chance, Found};
use crate::maths::{largest, mean, mean_row, peak, spread, unlike};
use crate::spectrum::{Sound, COLOURS};

/// Bars on each side that are compared to see whether there is a new part.
const SIDE: usize = 4;
/// The least difference that is a new part.
const NEW: f64 = 0.15;
/// No phrase claims more than this: in music marked by people higher claims were not right more often.
const MOST: f64 = 0.8;

/// The beats on which phrases begin, the length in bars, and how sure it is. How sure the bar itself is counts in it.
pub fn find(beats: &[Found], bars: &Bars, sound: &Sound) -> Vec<(usize, u8, f64)> {
    let starts: Vec<usize> = (0..beats.len()).filter(|i| bars.places[*i] == 1).collect();
    let (notes, colour): (Vec<_>, Vec<_>) = starts.windows(2).map(|w| {
        let (from, to) = (beats[w[0]].time, beats[w[1]].time);
        (sound.notes(from, to), sound.colour(from, to))
    }).unzip();
    let count = notes.len();
    // Two places are the least that can be told apart.
    if count < 2 * SIDE + 1 { return Vec::new(); }
    let news: Vec<f64> = (SIDE..=count - SIDE).map(|bar| {
        let (before, after) = (bar - SIDE..bar, bar..bar + SIDE);
        3.0 * unlike(&mean_row(&notes[before.clone()]), &mean_row(&notes[after.clone()]))
            + brighter(&mean_row(&colour[before]), &mean_row(&colour[after]))
    }).collect();
    if largest(&news) < NEW { return Vec::new(); }

    // Where exactly it begins shows best from one bar to the next, and that it is a new part from four to four.
    let sounds = even(&colour.windows(2).map(|w| brighter(&w[0], &w[1])).collect::<Vec<_>>());
    let chords = even(&notes.windows(2).map(|w| unlike(&w[0], &w[1])).collect::<Vec<_>>());
    let change = even(&sounds.iter().zip(&chords).map(|(s, c)| s + 0.5 * c).collect::<Vec<_>>());
    let news = even(&news);
    // Near the edges of the piece one side is missing, which says nothing for a bar and nothing against it.
    let at = |values: &[f64], bar: usize, first: usize| bar.checked_sub(first).and_then(|i| values.get(i)).copied().unwrap_or(0.0);
    let (next, four) = (|bar: usize| at(&change, bar, 1), |bar: usize| at(&news, bar, SIDE));
    // What stands on every so many bars from one on; by chance alone a longer list has a larger sum.
    let on = |length: usize, offset: usize| {
        let on: Vec<f64> = (offset..count).step_by(length).filter(|bar| *bar > 0).map(|bar| next(bar) + 0.5 * four(bar)).collect();
        on.iter().sum::<f64>() / (on.len().max(1) as f64).sqrt()
    };
    let Some((first, most)) = peak((0..4).map(|offset| on(4, offset))) else { return Vec::new() };
    let rival = (0..4).filter(|o| *o != first).map(|o| on(4, o)).fold(f64::NEG_INFINITY, f64::max);
    let grids: Vec<(usize, usize)> = [4, 8, 16].into_iter()
        .flat_map(|length| (first..length).step_by(4).map(move |offset| (length, offset)))
        .filter(|(length, offset)| offset + length <= count).collect();
    let Some((best, _)) = peak(grids.iter().map(|(length, offset)| on(*length, *offset))) else { return Vec::new() };
    let (length, offset) = grids[best];
    (offset..=count).step_by(length).map(|bar| {
        let sure = bars.certainty[starts[bar]].clamp(0.02, 0.98);
        // Learnt (logistic regression) from parts of songs that people marked; the README has what it gives on others.
        let odds = 0.36 * (most - rival) + 0.15 * next(bar) + 0.35 * four(bar) + 0.42 * (sure / (1.0 - sure)).ln() - 1.06;
        (starts[bar], length as u8, chance(odds).min(MOST))
    }).collect()
}

/// How far the colours of two pieces are apart.
fn brighter(a: &[f64; COLOURS], b: &[f64; COLOURS]) -> f64 {
    (a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f64>() / COLOURS as f64).sqrt()
}

/// The values less their mean, in spreads; all 0 when they do not move.
fn even(values: &[f64]) -> Vec<f64> {
    let (mean, spread) = (mean(values), spread(values));
    values.iter().map(|v| if spread > 1e-9 { (v - mean) / spread } else { 0.0 }).collect()
}
