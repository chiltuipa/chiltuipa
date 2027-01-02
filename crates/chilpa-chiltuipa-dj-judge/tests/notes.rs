//! The planner says before a change is made how much the notes of two songs will rub, from what `chiltuipa-dj look` finds
//! in them. Here the change is made and the judge listens to it: both figures have to tell the same.
//! The figures are printed: `cargo test -p chilpa-chiltuipa-dj-judge --test notes -- --nocapture`.
mod common;

use chilpa_chiltuipa_dj_judge::{Check, Take};
use chilpa_chiltuipa_dj_plan::{rub, Change, Enter, Kind, Leave, Point, SongNotes, NOTES_RUB};
use chilpa_chiltuipa_dj_stream::{look_source, notes_to_plan, AudioFormat, AudioSource, LookOptions, ReadState};
use common::{judge, take, Song, RATE};

const TEMPO: f64 = 118.0;
const AROUND: f64 = 6.0;
/// Both play for so many beats.
const BEATS: usize = 16;
/// The two figures are never further apart.
const APART: f64 = 0.06;
/// A figure this near to the limit may be on either side of it.
const NEAR: f64 = 0.03;
/// C and D flat in turn: the mean of the notes is the same from any bar on.
const TWO_CHORDS: [[i32; 3]; 4] = [[0, 4, 7], [1, 5, 8], [0, 4, 7], [1, 5, 8]];

struct Record<'a>(&'a [f32]);

impl AudioSource for Record<'_> {
    fn format(&self) -> AudioFormat { AudioFormat { rate: RATE, channels: 1 } }
    fn total_frames(&self) -> Option<u64> { None }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        if self.0.is_empty() { return ReadState::Ended; }
        let (now, later) = self.0.split_at(self.0.len().min(out.len()));
        for (to, s) in out.iter_mut().zip(now) { *to = f64::from(*s); }
        self.0 = later;
        ReadState::Frames(now.len())
    }
}

fn notes(record: &Take) -> SongNotes {
    let look = LookOptions { beats: true, ..LookOptions::default() };
    notes_to_plan(&look_source(&mut Record(record.samples()), &look).unwrap())
}

fn gain(points: &[Point], at: f64) -> f64 {
    let after = points.iter().position(|p| p.at > at);
    match after {
        Some(0) => points[0].value,
        Some(n) => {
            let (a, b) = (points[n - 1], points[n]);
            a.value + (b.value - a.value) * (at - a.at) / (b.at - a.at)
        }
        None => points.last().map_or(1.0, |p| p.value),
    }
}

/// The blend of the planner from each of four bars of the old song on: what it says beforehand, and what is heard.
fn blends(name: &str, old: &Song, new: &Song) -> Vec<(f64, f64)> {
    let (before, behind) = (old.record(), new.record());
    let (known, next) = (notes(&before), notes(&behind));
    let hits = old.hits();
    let bars = if cfg!(coverage) { 1..2 } else { 0..4 };
    bars.map(|bar| {
        let first = 32 + 4 * bar;
        let (begin, end) = (hits[first], hits[first + BEATS]);
        let length = end - begin;
        let p = |at: f64, value: f64| Point { at, value };
        let change = Change {
            kind: Kind::BassHandover,
            reason: String::new(),
            leave: Leave { begin, end, gain: vec![p(0.0, 1.0), p(length / 2.0, 0.75), p(length, 0.0)] },
            enter: Enter { gain: vec![p(0.0, 0.4), p(length / 2.0, 0.75), p(length, 1.0)], ..Enter::default() },
            bass: None,
            repeats: vec![],
        };
        let said = rub(&known, &next, &change, length).unwrap();
        let sample = |song: &Take, at: f64| if at < 0.0 { 0.0 } else { song.samples().get((at * f64::from(RATE)).round() as usize).map_or(0.0, |s| f64::from(*s)) };
        let count = ((2.0 * AROUND + length) * f64::from(RATE)) as usize;
        let heard = take((0..count).map(|i| {
            let at = i as f64 / f64::from(RATE) - AROUND;
            gain(&change.leave.gain, at) * sample(&before, begin + at) + gain(&change.enter.gain, at) * sample(&behind, at)
        }).collect());
        let verdict = judge(&heard, &before, &behind, None).unwrap_or_else(|e| panic!("{name}, bar {bar}: {e}"));
        let heard = verdict.line(Check::Notes).unwrap().figure.unwrap();
        println!("{name}, bar {bar}: {said:.3} beforehand, {heard:.3} heard");
        assert!((said - heard).abs() <= APART, "{name}, bar {bar}: {said} beforehand\n{verdict}");
        // What the judge clearly refuses is not planned.
        assert!(heard <= Check::Notes.limit() + NEAR || said > NOTES_RUB, "{name}, bar {bar}: {said} beforehand\n{verdict}");
        (said, heard)
    }).collect()
}

fn keys(key: i32) -> Vec<(f64, f64)> {
    let song = |seed| Song::new(TEMPO, seed);
    blends(&format!("{key} half tones"), &song(300), &Song { key, ..song(310) })
}

#[test]
fn the_same_key() { assert!(keys(0).iter().all(|(said, _)| *said <= NOTES_RUB)); }

#[test]
fn a_half_tone_apart() { assert!(keys(1).iter().all(|(said, _)| *said > NOTES_RUB)); }

#[test]
fn a_third_apart() { keys(3); }

#[test]
fn a_fifth_apart() { assert!(keys(7).iter().all(|(said, _)| *said <= NOTES_RUB)); }

/// Two songs with the same two chords: what the mean cannot tell.
#[test]
fn the_same_chords_at_another_moment() {
    let song = |seed| Song { harmony: TWO_CHORDS, ..Song::new(TEMPO, seed) };
    let figures = blends("two chords", &song(320), &song(330));
    for (n, (said, heard)) in figures.iter().enumerate() {
        let apart = cfg!(coverage) || n % 2 == 1;
        assert_eq!((*said > NOTES_RUB, *heard > Check::Notes.limit()), (apart, apart), "bar {n}");
    }
}
