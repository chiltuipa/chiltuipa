//! Which beat is the first of the bar. Without the model two signs are asked, a change of chord and the bass drum, and
//! it is only called sure where both name the same beat. With the model its answers name it and the signs are asked too.
use crate::beat::{around, chance, first_heard, Found};
use crate::maths::{largest, mean, mean_row, peak, ramp, spread, unlike};
use crate::model::Answer;
use crate::spectrum::{Sound, FRAMES};

/// Beats on each side of a beat that are asked about its place: 32 in all, eight bars of four.
const NEAR: usize = 16;
/// How far a place has to stand out before a sign says anything, and how near a second one may come, both in
/// spreads of the values.
const SPEAKS: f64 = 0.5;
const CLOSE: f64 = 0.35;
/// What a bar of another length costs, in the model's logarithms of odds.
const JUMP: f64 = 10.0;
/// What a bar of two costs on each of its beats, in the same measure: the model often hears the third beat as a first one.
const TWO: f64 = 2.5;
/// How far the low sound after every second beat has to stand above that after the others before it counts (in logarithms
/// of the loudness), how much further it counts more, and how much. In half of the sambas this was learnt from it stood
/// 1.8 above, in nine of ten other pieces less than 1.
const LONG: f64 = 0.7;
const LONGEST: f64 = 2.0;
const WEIGHT: f64 = 8.0;

pub struct Bars {
    /// For each beat its place in the bar, from 1.
    pub places: Vec<u8>,
    /// For each beat, how sure its place is, from 0 to 1, if the beat itself is right.
    pub certainty: Vec<f64>,
}

/// What the two signs measure at each beat.
struct Signs {
    chord: Vec<f64>,
    bass: Vec<f64>,
}

impl Signs {
    /// For each place of the bar, how far the chord changes and the bass at it stand above the rest.
    fn ask(&self, near: core::ops::Range<usize>, place: impl Fn(usize) -> usize, length: usize) -> (Vec<f64>, Vec<f64>) {
        let (chord, bass) = (&self.chord[near.clone()], &self.bass[near.clone()]);
        let places: Vec<usize> = near.map(place).collect();
        // A sign that hardly moves says nothing, however regular it is.
        (stand_out(chord, &places, length, ramp(largest(chord), 0.0, 0.1)), stand_out(bass, &places, length, ramp(spread(bass), 0.0, 0.3)))
    }
}

pub fn find(beats: &[Found], sound: &Sound, bass: &[f64]) -> Bars {
    let signs = signs(beats, sound, bass);
    let mut best: Option<(f64, usize, usize)> = None;
    for length in [4, 3] {
        let (chord, bass) = signs.ask(0..beats.len(), |i| i % length, length);
        let Some((first, most)) = peak(chord.iter().zip(&bass).map(|(c, b)| c + b)) else { continue };
        // By chance alone a longer bar stands out more, by the root of its length. Four is the usual one.
        let score = most / (length as f64).sqrt() + if length == 4 { 0.1 } else { 0.0 };
        if best.is_none_or(|(b, ..)| score > b) { best = Some((score, length, first)); }
    }
    let (_, length, first) = best.unwrap_or((0.0, 4, 0));
    let certainty = (0..beats.len()).map(|i| {
        let (chord, bass) = signs.ask(around(i, NEAR, beats.len()), |i| i % length, length);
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
    let places = (0..beats.len()).map(|i| ((i + length - first) % length + 1) as u8).collect();
    Bars { places, certainty }
}

/// A place in a bar of four (0 to 3), of three (4 to 6) or of two (7 and 8), and the one after it.
const STATES: usize = 9;
fn next(state: usize) -> usize { match state { 3 => 0, 6 => 4, 8 => 7, s => s + 1 } }
fn place(state: usize) -> usize { match state { 0..=3 => state, 4..=6 => state - 4, _ => state - 7 } }
fn length(state: usize) -> usize { match state { 0..=3 => 4, 4..=6 => 3, _ => 2 } }

/// The best way through the bars by what the model hears, and how sure each place is.
pub fn follow(beats: &[Found], answers: &[Answer], sound: &Sound, bass: &[f64]) -> Bars {
    let first: Vec<f64> = beats.iter().map(|b| first_heard(answers, b.time).clamp(-6.0, 6.0)).collect();
    let long = long(beats, bass);
    let states = way(&first, &long);
    let places: Vec<usize> = states.iter().map(|s| place(*s)).collect();
    let signs = signs(beats, sound, bass);
    let certainty = (0..beats.len()).map(|i| {
        let length = length(states[i]);
        let near = around(i, NEAR / 2, beats.len());
        // How far the first beat stands above the best of the other places, in the model's answers.
        let heard = |p: usize| {
            let odds: Vec<f64> = near.clone().filter(|j| places[*j] == p).map(|j| first[j]).collect();
            if odds.is_empty() { -6.0 } else { mean(&odds) }
        };
        let above = heard(0) - (1..length).map(heard).fold(f64::NEG_INFINITY, f64::max);
        let jumps = near.clone().skip(1).filter(|j| next(states[j - 1]) != states[*j]).count().min(2) as f64;
        if length == 2 {
            // With the long drum all of them were right in samba; in other music it is rare, and right half of the time.
            let drum = if places[i] == 0 { -long[i] } else { long[i] };
            let sure = if drum < 0.0 { 0.3 } else { 0.6 + 0.3 * ramp(drum, 0.5, 1.5) };
            return sure / (1.0 + jumps);
        }
        let (chord, bass) = signs.ask(around(i, NEAR, beats.len()), |i| places[i], length);
        // Learnt like the certainty of a beat. A bass drum says little: it is as often on the third beat.
        let chord = match says(&chord, 0) { None => 0.0, Some(true) => 0.951, Some(false) => -0.487 };
        let bass = match says(&bass, 0) { None => 0.0, Some(true) => -0.426, Some(false) => -0.542 };
        chance(0.162 * above.clamp(-2.0, 10.0) - 0.7 * jumps + chord + bass - 0.268)
    }).collect();
    Bars { places: places.iter().map(|p| *p as u8 + 1).collect(), certainty }
}

/// The states of the beats that fit the odds for a first beat best (dynamic programming).
fn way(first: &[f64], long: &[f64]) -> Vec<usize> {
    let gain = |state: usize, odds: f64, long: f64| {
        // Four is the usual bar. Of two beats the second is the one with the long low drum.
        let usual = match length(state) { 4 => 0.1, 3 => 0.0, _ => WEIGHT * if place(state) == 0 { -long } else { long } - TWO };
        usual + if place(state) == 0 { odds } else { -odds }
    };
    let mut score = [0.0f64; STATES];
    let mut from: Vec<[usize; STATES]> = Vec::new();
    for (odds, long) in first.iter().zip(long) {
        let (best, most) = peak(score).unwrap_or((0, 0.0));
        let (mut new, mut came) = ([most - JUMP; STATES], [best; STATES]);
        for (state, s) in score.iter().enumerate().filter(|(_, s)| **s >= most - JUMP) {
            new[next(state)] = *s;
            came[next(state)] = state;
        }
        for (state, n) in new.iter_mut().enumerate() { *n += gain(state, *odds, *long); }
        score = new;
        from.push(came);
    }
    let mut state = peak(score).map_or(0, |b| b.0);
    let mut states = vec![0; first.len()];
    for (s, came) in states.iter_mut().zip(&from).rev() {
        *s = state;
        state = came[state];
    }
    states
}

/// The sign of a samba: its big drum, the surdo, sounds long on the second of two beats. For each beat, how much more low
/// sound there is in the middle between it and the next one than after the beats beside it: above 0 where it is the one
/// with the long drum, below 0 where its neighbours are, and 0 where there is no such drum.
fn long(beats: &[Found], bass: &[f64]) -> Vec<f64> {
    let after: Vec<f64> = (0..beats.len()).map(|i| {
        // The last beat is taken to be as long as the one before it.
        let length = beats.get(i + 1).map(|b| b.time - beats[i].time).or_else(|| Some(beats[i].time - beats.get(i.checked_sub(1)?)?.time));
        let middle = ((beats[i].time + length.unwrap_or(0.5) / 2.0) * FRAMES).round().max(0.0) as usize;
        (largest(bass.get(middle.saturating_sub(3)..(middle + 5).min(bass.len())).unwrap_or_default()) + 0.05).ln()
    }).collect();
    (0..beats.len()).map(|i| {
        let near = around(i, NEAR, beats.len());
        let every_second = |odd: usize| mean(&near.clone().filter(|j| j.abs_diff(i) % 2 == odd).map(|j| after[j]).collect::<Vec<_>>());
        let more = if near.len() > 1 { every_second(0) - every_second(1) } else { 0.0 };
        more.signum() * (more.abs() - LONG).clamp(0.0, LONGEST)
    }).collect()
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
/// times `weight`.
fn stand_out(values: &[f64], places: &[usize], length: usize, weight: f64) -> Vec<f64> {
    let spread = spread(values);
    if spread < 1e-9 { return vec![0.0; length]; }
    (0..length).map(|place| {
        let (mut on, mut off) = ((0.0, 0.0), (0.0, 0.0));
        for (v, p) in values.iter().zip(places) {
            let sum = if *p == place { &mut on } else { &mut off };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_go_on_through_a_beat_that_was_misheard_and_follow_a_bar_of_another_length() {
        // Four bars of four, in one of them the wrong beat is loud; then four bars of three.
        let mut first: Vec<f64> = (0..16).map(|i| if i % 4 == 0 { 3.0 } else { -3.0 }).collect();
        first[8] = -1.0;
        first[9] = 1.0;
        first.extend((0..12).map(|i| if i % 3 == 0 { 4.0 } else { -4.0 }));
        let places: Vec<usize> = way(&first, &[0.0; 28]).into_iter().map(place).collect();
        assert_eq!(places, [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2]);
        assert!(way(&[], &[]).is_empty());
    }

    #[test]
    fn without_the_long_drum_bars_are_of_two_only_where_the_model_is_as_sure_as_it_can_be() {
        let places = |first: &[f64]| way(first, &vec![0.0; first.len()]).into_iter().map(place).collect::<Vec<_>>();
        let two = |odds: f64| -> Vec<f64> { (0..16).map(|i| if i % 2 == 0 { odds } else { -odds }).collect() };
        assert_eq!(places(&two(6.0)), [0, 1].repeat(8));
        assert_eq!(places(&two(4.0)), [0, 1, 2, 3].repeat(4));
        // A third beat that is heard as a first one now and then does not make a bar of two.
        let mut four: Vec<f64> = (0..16).map(|i| if i % 4 == 0 { 4.0 } else { -4.0 }).collect();
        four[2] = 1.0;
        four[10] = 1.0;
        assert_eq!(places(&four), [0, 1, 2, 3].repeat(4));
    }

    /// 24 beats, half a second apart; the low sound after beat `i` goes on for so many seconds.
    fn drums(seconds: impl Fn(usize) -> f64) -> (Vec<Found>, Vec<f64>) {
        let beats = (0..24).map(|i| Found { time: i as f64 * 0.5, certainty: 0.8 }).collect();
        let bass = (0..(12.0 * FRAMES) as usize).map(|k| {
            let (beat, since) = ((k as f64 / FRAMES / 0.5) as usize, (k as f64 / FRAMES) % 0.5);
            if since < seconds(beat) { 2.0 } else { 0.0 }
        }).collect();
        (beats, bass)
    }

    fn heard(beats: &[Found], bass: &[f64], first: impl Fn(usize) -> f64) -> Bars {
        // The model answers 50 times a second.
        let answers: Vec<Answer> = (0..600).map(|k| Answer { beat: 4.0, first: first((k + 12) / 25) }).collect();
        let piece = crate::Piece { samples: &[0.0; 12 * 22_050], rate: 22_050.0, from_start: true };
        follow(beats, &answers, &crate::spectrum::sound(&piece, 1), bass)
    }

    #[test]
    fn the_long_drum_of_a_samba_is_on_the_second_of_two_beats() {
        let samba = drums(|i| if i % 2 == 1 { 0.4 } else { 0.1 });
        // The model is not sure, or even hears the drum itself as the first beat.
        for wrong in [-1.0, 1.0] {
            let bars = heard(&samba.0, &samba.1, |i| if i % 2 == 1 { wrong } else { -1.0 });
            assert_eq!(bars.places, [1, 2].repeat(12));
            assert!(bars.certainty.iter().all(|c| *c > 0.85), "{:?}", bars.certainty);
        }
    }

    #[test]
    fn bars_of_two_that_only_the_model_hears_are_less_sure() {
        let (beats, bass) = drums(|_| 0.1);
        let bars = heard(&beats, &bass, |i| if i % 2 == 0 { 8.0 } else { -8.0 });
        assert_eq!(bars.places, [1, 2].repeat(12));
        assert!(bars.certainty.iter().all(|c| *c == 0.6), "{:?}", bars.certainty);
    }

    #[test]
    fn a_drum_that_sounds_alike_on_every_beat_makes_no_bar_of_two() {
        for seconds in [0.1, 0.4] {
            let (beats, bass) = drums(|_| seconds);
            assert!(long(&beats, &bass).iter().all(|l| *l == 0.0));
            let bars = heard(&beats, &bass, |i| if i % 4 == 0 { 4.0 } else { -4.0 });
            assert_eq!(bars.places, [1, 2, 3, 4].repeat(6));
        }
        // One beat or none is no reason to fall.
        let (beats, bass) = drums(|_| 0.4);
        assert_eq!(long(&beats[..1], &bass), [0.0]);
        assert!(long(&[], &bass).is_empty());
    }
}
