//! Lyrics with times, checked against the sound.
use crate::curve::{Curve, Found, Voice, STEP};

/// Lyrics that are shifted by more than this many seconds are not put right.
pub const SHIFT_MOST: f64 = 5.0;
/// Fewer lines than this say nothing about a shift.
const LINES_LEAST: usize = 4;
/// Below this certainty the lyrics are left alone. At 0.8 nearly half of the lyrics of another song passed, here one in
/// sixteen does.
const FITS: f64 = 0.9;
/// How far before and behind the beginning of a line the voice is compared, in steps.
const AROUND: usize = 40;
/// A line of the lyrics and a beginning the sound shows are the same when they are this near, in steps.
const NEAR: f64 = 35.0;

/// One line of the lyrics, in seconds of what was listened to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub from: f64,
    /// Where the lyrics say so.
    pub to: Option<f64>,
    /// Where the lyrics have them.
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word {
    pub from: f64,
    pub to: Option<f64>,
}

/// How the lyrics lie beside the sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    /// The lyrics are this many seconds late; before 0 they are early.
    pub seconds: f64,
    /// From 0 to 1. Low when they fit nowhere, or in several places.
    pub certainty: f64,
}

impl Curve {
    /// Lines and places from the sound and the lyrics. The sound decides where somebody sings. The lyrics add where a
    /// line ends and the next one begins without a pause, and which moments lie inside a word. When they do not fit
    /// the sound they are not used, and the shift says so.
    pub fn with_lyrics(&self, lines: &[Line]) -> (Found, Option<Shift>) {
        let mut found = self.look();
        let shift = self.shift(lines);
        let Some(fits) = shift.filter(|s| s.certainty >= FITS) else { return (found, shift) };
        let end = self.values.len() as f64;
        let place = |seconds: f64| (seconds - fits.seconds) / STEP;

        let mut starts: Vec<f64> = lines.iter().map(|l| place(l.from)).filter(|s| *s > 0.0 && *s < end).collect();
        starts.sort_by(f64::total_cmp);
        for start in starts {
            let Some(n) = found.voices.iter().position(|v| v.from / STEP + NEAR < start && start < v.to / STEP - NEAR) else { continue };
            // The quietest moment near the time of the lyrics.
            let near = (start as usize).saturating_sub(NEAR as usize / 2)..(start + NEAR / 2.0) as usize;
            let Some(cut) = near.filter(|k| *k < self.values.len()).min_by(|a, b| self.values[*a].total_cmp(&self.values[*b])) else { continue };
            let (cut, whole) = (cut as f64, found.voices[n]);
            found.voices[n].to = cut * STEP;
            found.voices.insert(n + 1, Voice { from: cut * STEP, ..whole });
            found.places.push(self.place(cut, cut));
        }
        // A place inside a word is none, whatever the sound says.
        let words: Vec<(f64, f64)> = lines.iter().flat_map(|l| &l.words).filter_map(|w| Some((w.from - fits.seconds, w.to? - fits.seconds))).collect();
        for place in &mut found.places {
            if words.iter().any(|w| w.0 + 0.05 < place.time && place.time < w.1 - 0.05) { place.certainty *= 1.0 - fits.certainty; }
        }
        found.sort();
        (found, shift)
    }

    /// How far all lines are shifted: where most of them begin when a voice does. `None` when there are too few lines
    /// or nothing to compare them with.
    pub fn shift(&self, lines: &[Line]) -> Option<Shift> {
        let steps = self.values.len();
        let most = (SHIFT_MOST / STEP) as isize;
        // A line may lie outside by itself and be right once the shift is known.
        let starts: Vec<isize> = lines
            .iter()
            .filter(|l| l.from.is_finite() && (-SHIFT_MOST..steps as f64 * STEP + SHIFT_MOST).contains(&l.from))
            .map(|l| (l.from / STEP).round() as isize)
            .collect();
        if starts.len() < LINES_LEAST { return None; }
        let mut sums = Vec::with_capacity(steps + 1);
        sums.push(0.0f64);
        for v in &self.values { sums.push(sums.last().copied().unwrap_or_default() + f64::from(v.clamp(-4.0, 3.0))); }
        let sum = |at: isize| sums[at.clamp(0, steps as isize) as usize];
        let around = AROUND as isize;
        let rise = |at: isize| sum(at + around) - 2.0 * sum(at) + sum(at - around);
        let fits: Vec<(isize, f64)> = (-most..=most)
            .step_by(2)
            .map(|by| (by, starts.iter().map(|s| rise(s - by)).sum::<f64>() / starts.len() as f64))
            .collect();
        let best = fits.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let second = fits.iter().filter(|f| (f.0 - best.0).abs() > around).map(|f| f.1).fold(f64::MIN, f64::max);
        let mean = fits.iter().map(|f| f.1).sum::<f64>() / fits.len() as f64;
        let spread = (fits.iter().map(|f| (f.1 - mean).powi(2)).sum::<f64>() / fits.len() as f64).sqrt();
        if spread < 1e-6 { return None; }
        let ahead = (best.1 - second) / spread;
        Some(Shift { seconds: best.0 as f64 * STEP, certainty: 1.0 - 0.5 * (-1.8 * ahead).exp() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voices of different lengths with different pauses between them, and where they begin.
    fn song() -> (Curve, Vec<f64>) {
        let (mut values, mut starts) = (vec![-4.0; 300], Vec::new());
        for (sung, pause) in [(210, 90), (150, 260), (320, 70), (180, 130), (240, 410), (130, 60), (270, 200)] {
            starts.push(values.len() as f64 * STEP);
            values.extend(std::iter::repeat_n(3.0, sung));
            values.extend(std::iter::repeat_n(-4.0, pause));
        }
        (Curve { values }, starts)
    }

    fn lines(starts: &[f64], late: f64) -> Vec<Line> { starts.iter().map(|s| Line { from: s + late, ..Line::default() }).collect() }

    #[test]
    fn a_shift_is_found_either_way() {
        let (curve, starts) = song();
        for late in [-4.2, -0.5, 0.0, 0.7, 3.0, 4.9] {
            let shift = curve.shift(&lines(&starts, late)).unwrap();
            assert!((shift.seconds - late).abs() <= 0.02 && shift.certainty > FITS, "{late}: {shift:?}");
        }
    }

    #[test]
    fn lyrics_of_another_song_are_not_used() {
        let (curve, _) = song();
        let other = lines(&[1.0, 2.1, 3.2, 4.3, 5.4, 6.5, 7.6, 8.7, 9.8, 10.9, 12.0, 13.1, 14.2, 15.3, 16.4, 17.5], 0.0);
        let (found, shift) = curve.with_lyrics(&other);
        assert!(shift.unwrap().certainty < FITS, "{shift:?}");
        assert_eq!(found, curve.look());
        assert_eq!(curve.shift(&other[..3]), None);
    }

    #[test]
    fn a_line_that_follows_without_a_pause_is_one_of_its_own() {
        let (curve, mut starts) = song();
        let middle = starts[2] + 1.6;
        starts.push(middle);
        let (found, shift) = curve.with_lyrics(&lines(&starts, 1.0));
        assert!((shift.unwrap().seconds - 1.0).abs() < 0.03);
        assert_eq!(found.voices.len(), 8);
        assert!((found.voices[3].from - middle).abs() < 0.2 && found.voices[2].to == found.voices[3].from, "{:?}", found.voices);
    }

    #[test]
    fn no_place_inside_a_word() {
        let (curve, starts) = song();
        let free = curve.look().places[0];
        let mut said = lines(&starts, 0.0);
        said[0].words = vec![Word { from: free.time - 0.3, to: Some(free.time + 0.3) }, Word { from: 0.0, to: None }];
        let (found, _) = curve.with_lyrics(&said);
        assert!(found.places.iter().all(|p| p.time != free.time), "{found:?}");
    }
}
