//! From how surely a voice is heard to lines and safe places.

/// Seconds from one value of a [`Curve`] to the next.
pub const STEP: f64 = 0.01;

/// Values of the curve beyond this say nothing more: sure is sure.
const SURE: f32 = 5.0;
/// How far the curve has to fall and rise again for a pause, counted from [`FULL`] at the most. In the logarithm of the
/// odds: 1 is a factor of 2.7.
const DEPTH: f32 = 1.0;
/// Something that never gets louder than this in the curve is no voice.
const VOICE_LEAST: f32 = -1.0;
/// Where a line ends and where the next begins, on the way from the pause (0) to the voice (1). Found by comparing
/// with the marks of people, whose lines begin a little later than the first breath the model hears.
const ENDS_AT: f32 = 0.5;
const BEGINS_AT: f32 = 0.6;
/// Above this level a voice counts as fully there: what the curve does up there is neither a pause nor a measure.
const FULL: f32 = 3.0;
/// A place that is no better than this is not worth naming.
const PLACE_LEAST: f64 = 0.3;

/// One line that is sung, rapped or spoken without a pause. Seconds of what was listened to; the same fields as in the
/// notes of a song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    pub from: f64,
    pub to: f64,
    /// From 0 to 1: how likely it is a voice at all.
    pub certainty: f64,
}

/// A moment at which nobody is in the middle of a word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The middle of the pause, the farthest from both voices.
    pub time: f64,
    /// The pause: end of the line before, beginning of the line after.
    pub from: f64,
    pub to: f64,
    /// From 0 to 1: how likely no voice is heard within 50 ms of `time`.
    pub certainty: f64,
}

/// What was found out about the voices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// In the order they begin. None at all in an instrumental.
    pub voices: Vec<Voice>,
    /// The best first.
    pub places: Vec<Place>,
}

/// How surely a voice is heard, every [`STEP`] seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub(crate) values: Vec<f32>,
}

/// A pause between two voices, or before the first or behind the last one. In steps of the curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pause {
    pub from: f64,
    pub to: f64,
}

/// A stretch between two pauses, and the highest value in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sung {
    pub from: f64,
    pub to: f64,
    pub top: f32,
}

impl Curve {
    /// From one answer for each 40 ms, for `steps` steps.
    pub(crate) fn from_answers(answers: &[f32], steps: usize) -> Curve {
        let clean: Vec<f32> = answers.iter().map(|a| if a.is_nan() { -SURE } else { a.clamp(-SURE, SURE) }).collect();
        let at = |n: usize| {
            // An answer stands for the middle of its 40 ms.
            let place = (n as f32 - 2.0).max(0.0) / 4.0;
            let (first, part) = (place as usize, place.fract());
            let get = |n: usize| clean.get(n).or(clean.last()).copied().unwrap_or(-SURE);
            get(first) * (1.0 - part) + get(first + 1) * part
        };
        let rough: Vec<f32> = (0..steps).map(at).collect();
        // Rounded over about 0.1 s, so that a single answer makes no pause.
        let bell: Vec<f32> = (-16i32..=16).map(|k| (-(k * k) as f32 / 32.0).exp()).collect();
        let sum: f32 = bell.iter().sum();
        let last = steps.saturating_sub(1);
        let values = (0..steps)
            .map(|n| bell.iter().enumerate().map(|(k, b)| b * rough[(n + k).saturating_sub(16).min(last)]).sum::<f32>() / sum)
            .collect();
        Curve { values }
    }

    /// The logarithm of the odds that a voice is there, every [`STEP`] seconds: above 0 more likely than not.
    pub fn values(&self) -> &[f32] { &self.values }

    /// Lines and places from the sound alone.
    pub fn look(&self) -> Found {
        let (sung, pauses) = self.stretches();
        let mut found = Found {
            voices: sung.iter().map(|s| Voice { from: s.from * STEP, to: s.to * STEP, certainty: voice_certainty(s.top) }).collect(),
            places: pauses.iter().map(|p| self.place(p.from, p.to)).collect(),
        };
        found.sort();
        found
    }

    /// A pause as a place, with the certainty of its middle.
    pub(crate) fn place(&self, from: f64, to: f64) -> Place {
        let middle = (from + to) / 2.0;
        let value = self.values.get(middle as usize).or(self.values.last()).copied().unwrap_or(-SURE);
        Place { time: middle * STEP, from: from * STEP, to: to * STEP, certainty: place_certainty(value) }
    }

    /// The voices and the pauses between them, by turns.
    pub(crate) fn stretches(&self) -> (Vec<Sung>, Vec<Pause>) {
        let turns = self.turns();
        let end = self.values.len() as f64;
        let (mut sung, mut pauses, mut from) = (Vec::new(), Vec::new(), 0.0);
        for (n, &(at, high)) in turns.iter().enumerate() {
            if high {
                let to = turns.get(n + 1).map_or(end, |low| self.crossing(low.0, at, ENDS_AT));
                sung.push(Sung { from, to, top: self.values[at] });
                from = to;
            } else {
                let to = turns.get(n + 1).map_or(end, |peak| self.crossing(at, peak.0, BEGINS_AT));
                if to > from { pauses.push(Pause { from, to }); }
                from = to;
            }
        }
        sung.retain(|s| s.to > s.from);
        (sung, pauses)
    }

    /// Where the curve is lowest and highest, by turns, each [`DEPTH`] away from the one before. What never gets as
    /// high as a voice belongs to the pause around it, and what stays near [`FULL`] or above it to the voice.
    fn turns(&self) -> Vec<(usize, bool)> {
        let Some(&first) = self.values.first() else { return Vec::new() };
        let mut turns: Vec<(usize, bool)> = Vec::new();
        let (mut low, mut high, mut rising) = ((0, first), (0, first), None);
        for (n, &v) in self.values.iter().enumerate() {
            if v < low.1 { low = (n, v); }
            if v > high.1 { high = (n, v); }
            if rising != Some(true) && v.min(FULL) >= low.1.min(FULL) + DEPTH {
                turns.push((low.0, false));
                (rising, high) = (Some(true), (n, v));
            } else if rising != Some(false) && v.min(FULL) <= high.1.min(FULL) - DEPTH {
                turns.push((high.0, true));
                (rising, low) = (Some(false), (n, v));
            }
        }
        turns.push(match rising {
            Some(true) => (high.0, true),
            Some(false) => (low.0, false),
            None => (high.0, high.1 >= VOICE_LEAST),
        });
        let mut kept: Vec<(usize, bool)> = Vec::with_capacity(turns.len());
        for turn in turns {
            if turn.1 && self.values[turn.0] < VOICE_LEAST { continue; }
            match kept.last_mut() {
                // Two pauses with nothing between them are one.
                Some(last) if !last.1 && !turn.1 => { if self.values[turn.0] < self.values[last.0] { last.0 = turn.0; } }
                _ => kept.push(turn),
            }
        }
        kept
    }

    /// Where the curve, going from the lowest place of a pause to the highest of the voice beside it, has made `part`
    /// of the way.
    fn crossing(&self, low: usize, high: usize, part: f32) -> f64 {
        let (bottom, top) = (self.values[low], self.values[high].min(FULL));
        let level = bottom + part * (top - bottom);
        let mut at = low;
        while at != high {
            let next = if high > low { at + 1 } else { at - 1 };
            let (a, b) = (self.values[at], self.values[next]);
            if b >= level {
                let part = if b > a { f64::from(((level - a) / (b - a)).clamp(0.0, 1.0)) } else { 0.0 };
                return at as f64 + part * (next as f64 - at as f64);
            }
            at = next;
        }
        high as f64
    }
}

impl Found {
    pub(crate) fn sort(&mut self) {
        self.places.retain(|p| p.certainty >= PLACE_LEAST);
        // Of two that are equally sure the longer pause is the better one.
        self.places.sort_by(|a, b| b.certainty.total_cmp(&a.certainty).then((b.to - b.from).total_cmp(&(a.to - a.from))));
    }
}

/// Fitted to how often the middle of a pause was free in half of the marked songs, checked on the other half.
fn place_certainty(value: f32) -> f64 { odds(-0.98 * f64::from(value) - 0.2) }

/// The same for how often a line that was found is a voice.
fn voice_certainty(top: f32) -> f64 { odds(2.3 * f64::from(top) + 1.7) }

fn odds(logarithm: f64) -> f64 { 1.0 / (1.0 + (-logarithm).exp()) }

#[cfg(test)]
mod tests {
    use super::*;

    /// A curve that stays at each level for so many steps.
    fn curve(levels: &[(f32, usize)]) -> Curve {
        Curve { values: levels.iter().flat_map(|(v, n)| std::iter::repeat_n(*v, *n)).collect() }
    }

    #[test]
    fn a_quiet_singer_is_measured_against_the_silence_beside_them() {
        // The second voice never gets near the level of the first one.
        let found = curve(&[(-5.0, 100), (3.0, 200), (-5.0, 100), (-0.8, 200), (-5.0, 100)]).look();
        let times: Vec<(f64, f64)> = found.voices.iter().map(|v| (v.from, v.to)).collect();
        assert_eq!(times.len(), 2, "{found:?}");
        for ((from, to), (a, b)) in times.iter().zip([(1.0, 3.0), (4.0, 6.0)]) { assert!((from - a).abs() < 0.02 && (to - b).abs() < 0.02, "{from} {to}"); }
        assert!(found.voices[0].certainty > found.voices[1].certainty);
        assert_eq!(found.places.len(), 3);
    }

    #[test]
    fn an_instrumental_has_no_voice_and_is_one_place() {
        for curve in [curve(&[(-4.0, 500)]), curve(&[(-5.0, 100), (-2.0, 50), (-5.0, 100), (-3.0, 250)])] {
            let found = curve.look();
            assert!(found.voices.is_empty(), "{found:?}");
            assert_eq!(found.places.len(), 1);
            assert_eq!((found.places[0].from, found.places[0].to), (0.0, 5.0));
        }
    }

    #[test]
    fn who_sings_all_the_time_leaves_no_place() {
        let found = curve(&[(4.0, 500)]).look();
        assert_eq!(found.voices.len(), 1);
        assert_eq!((found.voices[0].from, found.voices[0].to), (0.0, 5.0));
        assert!(found.places.is_empty());
        assert_eq!(curve(&[]).look(), Found { voices: vec![], places: vec![] });
    }

    #[test]
    fn a_dip_in_a_held_note_is_no_pause() {
        let found = curve(&[(-5.0, 50), (3.0, 100), (2.2, 20), (3.0, 100), (-5.0, 50)]).look();
        assert_eq!(found.voices.len(), 1, "{found:?}");
    }

    #[test]
    fn a_voice_that_stays_surely_there_is_not_cut() {
        // From 5.0 a fall of more than DEPTH, but at 3.9 and at 2.1 a voice is still as good as certain.
        for dip in [3.9, 3.0, 2.9, 2.1] {
            let answers: Vec<f32> = [(-5.0, 25), (5.0, 50), (dip, 8), (5.0, 50), (-5.0, 25)].iter().flat_map(|(v, n)| std::iter::repeat_n(*v, *n)).collect();
            let found = Curve::from_answers(&answers, answers.len() * 4).look();
            assert_eq!(found.voices.len(), 1, "{dip}: {found:?}");
            assert!((found.voices[0].from - 1.0).abs() < 0.1 && (found.voices[0].to - 5.32).abs() < 0.1, "{dip}: {found:?}");
            assert_eq!(found.places.len(), 2, "{dip}: {found:?}");
        }
        // A pause between two sure voices is still one.
        assert_eq!(curve(&[(-5.0, 100), (5.0, 200), (0.0, 32), (5.0, 200), (-5.0, 100)]).look().voices.len(), 2);
    }

    #[test]
    fn the_surest_place_comes_first() {
        let found = curve(&[(3.0, 100), (-1.0, 40), (3.0, 100), (-5.0, 40), (3.0, 100), (-3.0, 40), (3.0, 100)]).look();
        let order: Vec<i64> = found.places.iter().map(|p| (p.time * 10.0).round() as i64).collect();
        assert_eq!(order, [26, 40, 12]);
    }
}
