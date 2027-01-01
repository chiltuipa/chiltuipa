//! Where phrases begin: every 4, 8 or 16 bars, on the bars where the four bars behind differ from the four ahead
//! in notes and colour. A loop of chords that only repeats has no such place, and then there is no phrase.
use crate::bar::Bars;
use crate::beat::Found;
use crate::maths::{mean, mean_row, peak, ramp, spread, unlike};
use crate::spectrum::Sound;

/// Bars on each side that are compared.
const SIDE: usize = 4;
/// The least difference that is a new part.
const NEW: f64 = 0.15;

/// The beats on which phrases begin, the length in bars, and how sure it is if the bars are right.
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
        let brighter = mean_row(&colour[before.clone()]).iter().zip(mean_row(&colour[after.clone()]))
            .map(|(a, b)| (a - b) * (a - b)).sum::<f64>() / colour[bar].len() as f64;
        3.0 * unlike(&mean_row(&notes[before]), &mean_row(&notes[after])) + brighter.sqrt()
    }).collect();
    let (usual, spread) = (mean(&news), spread(&news));
    if spread < 1e-9 { return Vec::new(); }
    // Only the top of a rise is a place where something begins; its slopes count against a length, never for it.
    let top = |i: usize| (i == 0 || news[i] >= news[i - 1]) && news.get(i + 1).is_none_or(|next| news[i] >= *next);
    let worth: Vec<f64> = (0..news.len()).map(|i| {
        let above = (news[i] - usual) / spread;
        if top(i) { above } else { above.min(0.0) }
    }).collect();
    // The clearest place, with a bar on both sides to show that it is a top. Every phrase is counted from it.
    let inner = (0..news.len()).map(|i| if i > 0 && i + 1 < news.len() && top(i) { news[i] } else { 0.0 });
    let Some((clearest, most)) = peak(inner) else { return Vec::new() };
    if most < NEW || worth[clearest] <= 0.5 { return Vec::new(); }

    let mut grids: Vec<(f64, usize, usize)> = Vec::new();
    for length in [4, 8, 16] {
        for offset in 0..length {
            let on: Vec<f64> = (offset..=count).step_by(length).filter_map(|bar| worth.get(bar.checked_sub(SIDE)?).copied()).collect();
            if on.len() >= 2 { grids.push((on.iter().sum::<f64>() / (on.len() as f64).sqrt(), length, offset)); }
        }
    }
    let fits: Vec<_> = grids.iter().filter(|(_, length, offset)| (clearest + SIDE) % length == *offset).copied().collect();
    let Some((best, score)) = peak(fits.iter().map(|g| g.0)) else { return Vec::new() };
    let (_, length, offset) = fits[best];
    let rival = grids.iter()
        .filter(|(_, l, o)| o.abs_diff(offset) % length.min(*l) != 0)
        .map(|g| g.0)
        .fold(0.0, f64::max);
    let certainty = ramp(score - rival, 0.0, 1.0) * ramp(most, NEW, 0.6);
    (offset..=count).step_by(length).map(|bar| {
        let shows = bar.checked_sub(SIDE).and_then(|i| news.get(i)).is_some_and(|n| *n >= usual);
        (starts[bar], length as u8, if shows { certainty } else { certainty / 2.0 })
    }).collect()
}
