//! How much the notes of two songs rub while both play.
//!
//! The likeness of two stretches is a mean: two songs with the same chords are the same by it, also when one plays C
//! while the other one plays D flat. What is heard is each moment, so this looks at the worst two seconds.
use crate::format::{Change, Chroma, Point, SongNotes};
use crate::song::strengths;

/// The seconds that are compared at once, as long as a bar at 120 beats a minute.
const WINDOW: f64 = 2.0;
/// From one of them to the next.
const STEP: f64 = 0.5;
/// More of a change is not looked at, in seconds: no blend is nearly as long.
const LONGEST: f64 = 600.0;
/// Drums and the noise between the notes are in all twelve; of a chord this many are free of anything else.
const FREE: usize = 4;

/// How much of the notes of both songs lies a half tone beside a note of the other one, in the worst two seconds of the
/// first `seconds` of a change: 0 is not at all, two equal chords a half tone apart are at about 0.33. A moment in which
/// one song is much quieter counts less. `None` when the notes of no moment are known.
///
/// It is the figure `notes` of `chilpa-chiltuipa-dj-judge`, told beforehand from what was found out about the songs. The
/// speed is taken to be that of the beginning, as the planner writes it.
pub fn rub(old: &SongNotes, new: &SongNotes, change: &Change, seconds: f64) -> Option<f64> {
    let (leave, enter) = (&change.leave, &change.enter);
    let speed = enter.speed.first().map_or(1.0, |p| p.value);
    let both = leave.end - leave.begin - enter.after;
    // A time that is no number is not above another one either.
    if !(both > 0.0 && seconds > enter.after) { return None; }
    let length = both.min(seconds - enter.after).min(LONGEST);
    let (old, new) = (near(old, leave.begin, leave.end), near(new, enter.from, enter.from + length * speed));
    let window = WINDOW.min(length);
    let count = ((length - window) / STEP + 1e-6) as usize + 1;
    let moments = (0..count).filter_map(|n| {
        let from = n as f64 * STEP;
        let at = enter.after + from;
        let old = free(strengths(&old, leave.begin + at, leave.begin + at + window)?)?;
        let new = free(strengths(&new, enter.from + from * speed, enter.from + (from + window) * speed)?)?;
        let beside = |n: usize| [1, 11].iter().filter_map(|by| new.get((n + by) % 12)).sum::<f64>();
        let rub: f64 = old.iter().enumerate().map(|(n, strength)| strength * beside(n)).sum();
        let [a, b] = [&leave.gain, &enter.gain].map(|points| gain(points, at + window / 2.0).powi(2));
        let balance = if a + b > 0.0 { 4.0 * a * b / (a + b).powi(2) } else { 0.0 };
        Some(rub * balance)
    });
    moments.reduce(f64::max)
}

/// The pieces that reach into a stretch, so that the others are not asked for each moment of it.
fn near(notes: &SongNotes, from: f64, to: f64) -> Vec<Chroma> {
    notes.notes.iter().flatten().filter(|n| n.from < to && n.to > from).copied().collect()
}

/// The share of each note in what stands out.
fn free(strength: [f64; 12]) -> Option<[f64; 12]> {
    let mut sorted = strength;
    sorted.sort_by(f64::total_cmp);
    let floor = sorted.get(FREE)?;
    let out = strength.map(|s| (s - floor).max(0.0));
    let whole: f64 = out.iter().sum();
    // Noise alone rubs with nothing.
    Some(if whole > 1e-9 { out.map(|s| s / whole) } else { [0.0; 12] })
}

/// The gain at a time of the change: 1 before the first point, straight lines between them.
fn gain(points: &[Point], at: f64) -> f64 {
    let mut before = Point { at: 0.0, value: 1.0 };
    for point in points {
        if point.at > at { return before.value + (point.value - before.value) * (at - before.at) / (point.at - before.at); }
        before = *point;
    }
    before.value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Enter, Kind, Leave};

    /// A bar of two seconds for each chord, over a little noise in all notes.
    fn bars(chords: &[&[usize]]) -> SongNotes {
        let bar = |(n, chord): (usize, &&[usize])| {
            let strength = std::array::from_fn(|note| if chord.contains(&note) { 1.0 } else { 0.1 });
            Chroma { from: n as f64 * 2.0, to: n as f64 * 2.0 + 2.0, strength, certainty: 0.9 }
        };
        SongNotes { notes: Some(chords.iter().enumerate().map(bar).collect()), ..SongNotes::default() }
    }

    fn both(seconds: f64) -> Change {
        Change {
            kind: Kind::LongBlend, reason: String::new(), leave: Leave { begin: 0.0, end: seconds, gain: vec![] },
            enter: Enter::default(), bass: None, repeats: vec![],
        }
    }

    const C: &[usize] = &[0, 4, 7];
    const D_FLAT: &[usize] = &[1, 5, 8];
    const G: &[usize] = &[7, 11, 2];
    /// Nothing but what is in all twelve.
    const NOISE: &[usize] = &[];

    #[test]
    fn the_same_chords_a_bar_apart_rub_and_together_they_do_not() {
        let (one, other) = (bars(&[C, G, C, G]), bars(&[G, C, G, C]));
        let (low, high) = (bars(&[C, C, D_FLAT, D_FLAT]), bars(&[D_FLAT, D_FLAT, C, C]));
        assert_eq!(rub(&bars(&[C; 4]), &bars(&[C; 4]), &both(8.0), 8.0), Some(0.0));
        // C beside B is one pair of nine.
        assert!((rub(&one, &other, &both(8.0), 8.0).unwrap() - 1.0 / 9.0).abs() < 1e-9);
        assert!((rub(&low, &high, &both(8.0), 8.0).unwrap() - 1.0 / 3.0).abs() < 1e-9);
        // Only what sounds together counts, and only as long as it is asked for.
        let late = bars(&[C, C, C, D_FLAT]);
        assert_eq!(rub(&bars(&[C; 4]), &late, &both(8.0), 6.0), Some(0.0));
        assert!(rub(&bars(&[C; 4]), &late, &both(8.0), 8.0).unwrap() > 0.3);
    }

    #[test]
    fn a_song_that_is_played_faster_is_read_faster() {
        let mut change = both(4.0);
        change.enter.speed = vec![Point { at: 0.0, value: 1.05 }, Point { at: 4.0, value: 1.05 }];
        let new = bars(&[C, C, D_FLAT]);
        assert_eq!(rub(&bars(&[C; 3]), &new, &both(4.0), 4.0), Some(0.0));
        assert!(rub(&bars(&[C; 3]), &new, &change, 4.0).unwrap() > 0.0);
    }

    #[test]
    fn a_quiet_song_rubs_less_and_silence_and_noise_do_not() {
        let (old, new) = (bars(&[C; 2]), bars(&[D_FLAT; 2]));
        let mut change = both(4.0);
        let at = |value| vec![Point { at: 0.0, value }];
        change.enter.gain = at(0.5);
        // A quarter of the power: 4 * 0.2 * 0.8 of a third.
        assert!((rub(&old, &new, &change, 4.0).unwrap() - 0.64 / 3.0).abs() < 1e-9);
        change.enter.gain = at(0.0);
        assert_eq!(rub(&old, &new, &change, 4.0), Some(0.0));
        assert_eq!(rub(&old, &bars(&[NOISE; 2]), &both(4.0), 4.0), Some(0.0));
    }

    #[test]
    fn what_is_not_known_has_no_figure() {
        let song = bars(&[C; 2]);
        assert_eq!(rub(&song, &SongNotes::default(), &both(4.0), 4.0), None);
        for seconds in [0.0, -1.0, f64::NAN] { assert_eq!(rub(&song, &song, &both(seconds), 4.0), None); }
    }
}
