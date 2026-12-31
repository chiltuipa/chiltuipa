//! The fixed set of 40 pairs: eight kinds of pairs, five of each, and two candidates that change between them.
//!
//! The first candidate is a plain crossfade of 10 s that asks nothing about the songs; it is what every kind of
//! change has to beat. The second is the crossfade of `chilpa-chiltuipa-mixer`, whose bass changes over once. Their
//! figures are printed (`cargo test -p chilpa-chiltuipa-dj-judge --test pairs -- --nocapture`), and what is known
//! to be true about the pairs is compared with what the judge measured.
//!
//! Under `cargo llvm-cov` only the last pair of each kind is judged: that is many times slower, and one of a kind
//! is enough to see which lines are reached.
mod common;

use chilpa_chiltuipa_dj_judge::{Check, Take, Verdict};
use chilpa_chiltuipa_mixer::{Format, Mixer};
use common::{judge, take, Ending, Song, Voice, RATE};
use std::f64::consts::PI;

/// The seconds of the crossfade, and what is heard before and after it.
const FADE: f64 = 10.0;
const AROUND: f64 = 8.0;

/// The pairs of a kind that are judged.
const PAIRS: std::ops::Range<usize> = if cfg!(coverage) { 4..5 } else { 0..5 };

struct Pair {
    old: Song,
    new: Song,
    /// The second of the old song at which the crossfade begins. The new song begins at its first sample.
    leaves: f64,
}

/// The samples of the old record from where the change begins.
fn left<'a>(pair: &Pair, old: &'a Take) -> &'a [f32] { &old.samples()[frames(pair.leaves - AROUND)..] }

fn frames(seconds: f64) -> usize { (seconds * f64::from(RATE)) as usize }

/// `old` from where the change begins, `new` from its first sample.
fn plain(old: &[f32], new: &[f32]) -> Take {
    let count = frames(2.0 * AROUND + FADE);
    let sample = |song: &[f32], i: Option<usize>| i.and_then(|i| song.get(i)).map_or(0.0, |s| f64::from(*s));
    take((0..count).map(|i| {
        let way = ((i as f64 / f64::from(RATE) - AROUND) / FADE).clamp(0.0, 1.0) * PI / 2.0;
        way.cos() * sample(old, Some(i)) + way.sin() * sample(new, i.checked_sub(frames(AROUND)))
    }).collect())
}

fn mixer(old: &[f32], new: &[f32]) -> Take {
    let format = Format { rate: RATE, channels: 1 };
    let mut mixer = Mixer::new(format).unwrap();
    mixer.cue(format, 1.0).unwrap();
    mixer.crossfade(frames(AROUND) as u64, frames(FADE) as u64).unwrap();
    let mut out = vec![0.0f32; frames(2.0 * AROUND + FADE)];
    mixer.process(old, new, &mut out);
    Take::new(RATE, 1, out).unwrap()
}

/// Judges both candidates for the pairs of a kind and prints a row for each.
fn kind(name: &str, pair: impl Fn(usize) -> Pair) -> Vec<(Pair, [Verdict; 2])> {
    let mut table = String::new();
    let judged = PAIRS.map(|n| {
        let pair = pair(n);
        // Each record is made once: to calculate its sound takes longer than to mix it.
        let (old, new) = (pair.old.record(), pair.new.record());
        let from = left(&pair, &old);
        let verdicts = [("plain", plain(from, new.samples())), ("mixer", mixer(from, new.samples()))].map(|(candidate, change)| {
            let verdict = judge(&change, &old, &new, None).unwrap_or_else(|e| panic!("{name} {n}, {candidate}: {e}"));
            table += &format!("{:<16} {candidate}", format!("{name} {}", n + 1));
            for line in &verdict.lines {
                let sign = if line.passed() { ' ' } else { '!' };
                table += &line.figure.map_or(format!("{:>8} ", "-"), |f| format!("{f:>8.2}{sign}"));
            }
            table.push('\n');
            // Where the songs are is known.
            assert!((verdict.heading.old - (pair.leaves - AROUND)).abs() < 0.02, "{name} {n}, {candidate}, true {:.2}\n{table}{verdict}", pair.leaves - AROUND);
            assert!((verdict.heading.new - (FADE + AROUND)).abs() < 0.02, "{name} {n}, {candidate}, true {:.2}\n{table}{verdict}", pair.leaves - AROUND);
            // Neither candidate bends a song, cuts one off, leaves a hole or clicks.
            for check in [Check::Click, Check::Word, Check::Speed, Check::SpeedUnderVoice, Check::Clipping] {
                assert!(verdict.line(check).unwrap().passed(), "{name} {n}, {candidate}, true {:.2}\n{table}{verdict}", pair.leaves - AROUND);
            }
            verdict
        });
        (pair, verdicts)
    }).collect();
    let head: String = Check::ALL.iter().map(|c| format!("{:>8} ", if *c == Check::SpeedUnderVoice { "bend" } else { c.name() })).collect();
    println!("{:<16} change{}\n{table}", "pair", &head[1..]);
    judged
}

fn figure(verdict: &Verdict, check: Check) -> Option<f64> { verdict.line(check).unwrap().figure }

/// Both have a bass line: the plain crossfade plays the two at once, the mixer does not.
fn the_bass_tells_them_apart(judged: &[(Pair, [Verdict; 2])]) {
    for (_, [plain, mixer]) in judged {
        assert!(!plain.line(Check::Bass).unwrap().passed(), "{plain}");
        assert!(mixer.line(Check::Bass).unwrap().passed(), "{mixer}");
    }
}

fn song(tempo: f64, seed: usize) -> Song { Song::new(tempo, seed as u64 + 100) }

/// The tempo of the pairs of a kind.
fn tempo(n: usize) -> f64 { [92.0, 104.0, 118.0, 126.0, 140.0][n] }

/// The second of beat `beat` of a song.
fn beat(song: &Song, beat: f64) -> f64 { song.beat() * beat }

#[test]
fn same_tempo() {
    // The new song comes in on the beat, or beside it by a distance that is known.
    let off = [0.0, 0.01, 0.025, 0.06, 0.09];
    let judged = kind("same tempo", |n| {
        let old = song(tempo(n), n);
        let leaves = beat(&old, (28.0 / old.beat()).round()) + off[n];
        Pair { new: song(tempo(n), n + 10), old, leaves }
    });
    for ((_, verdicts), off) in judged.iter().zip(&off[PAIRS]) {
        for verdict in verdicts {
            let ms = figure(verdict, Check::Drums).unwrap();
            assert!((ms - off * 1000.0).abs() < 5.0, "{ms} ms and not {}\n{verdict}", off * 1000.0);
        }
    }
    the_bass_tells_them_apart(&judged);
}

#[test]
fn five_percent_apart() {
    let judged = kind("5 % apart", |n| {
        let old = song(tempo(n), n + 20);
        let leaves = beat(&old, (28.0 / old.beat()).round());
        Pair { new: song(tempo(n) * if n % 2 == 0 { 1.05 } else { 0.95 }, n + 30), old, leaves }
    });
    for (_, verdicts) in &judged {
        for verdict in verdicts { assert!(!verdict.line(Check::Drums).unwrap().passed(), "{verdict}"); }
    }
    the_bass_tells_them_apart(&judged);
}

#[test]
fn half_and_double() {
    let judged = kind("half and double", |n| {
        let slow = [70.0, 76.0, 80.0, 84.0, 88.0][n];
        let (from, to) = if n % 2 == 0 { (slow, 2.0 * slow) } else { (2.0 * slow, slow) };
        let old = song(from, n + 40);
        let leaves = beat(&old, (14.0 / old.beat()).round() * 2.0);
        Pair { new: song(to, n + 50), old, leaves }
    });
    for (_, verdicts) in &judged {
        for verdict in verdicts { assert!(verdict.line(Check::Drums).unwrap().passed(), "{verdict}"); }
    }
    the_bass_tells_them_apart(&judged);
}

#[test]
fn no_steady_beat() {
    let judged = kind("no beat", |n| {
        let free = |seed| Song { tempo: None, drums: false, ..song(0.0, seed) };
        Pair { old: free(n + 60), new: if n < 3 { free(n + 70) } else { song(tempo(n), n + 70) }, leaves: 28.3 }
    });
    for (_, verdicts) in &judged {
        for verdict in verdicts { assert_eq!(figure(verdict, Check::Drums), None, "{verdict}"); }
    }
}

#[test]
fn live_drummer() {
    let judged = kind("live drummer", |n| {
        let live = |seed| Song { wobble: 0.004 * (n + 1) as f64, ..song(tempo(n), seed) };
        let old = live(n + 80);
        let leaves = beat(&old, (28.0 / old.beat()).round());
        Pair { new: live(n + 90), old, leaves }
    });
    the_bass_tells_them_apart(&judged);
}

#[test]
fn a_song_that_fades() {
    let judged = kind("fade", |n| {
        // It is quiet by itself from 2 s after to 10 s before the crossfade begins.
        let from = 30.0 - 3.0 * n as f64;
        let old = Song { ending: Ending::Fade(from), seconds: 40.0, ..song(tempo(n), n + 100) };
        Pair { new: song(tempo(n), n + 110), leaves: beat(&old, (28.0 / old.beat()).round()), old }
    });
    for (_, (_, verdicts)) in PAIRS.zip(&judged).filter(|(n, _)| *n >= 2) {
        for verdict in verdicts { assert!(!verdict.line(Check::Fading).unwrap().passed(), "{verdict}"); }
    }
}

#[test]
fn a_long_last_chord() {
    let judged = kind("last chord", |n| {
        let old = song(tempo(n), n + 120);
        let last = beat(&old, (28.0 / old.beat() / 4.0).round() * 4.0);
        // The crossfade begins with the chord, and in the later pairs before it.
        let old = Song { ending: Ending::LongChord(last), seconds: last + 9.0, ..old };
        Pair { new: song(tempo(n), n + 130), leaves: last - old.beat() * n as f64, old }
    });
    for (_, verdicts) in &judged {
        for verdict in verdicts { assert!(!verdict.line(Check::Fading).unwrap().passed(), "{verdict}"); }
    }
}

#[test]
fn a_quiet_singer() {
    let judged = kind("quiet singer", |n| {
        let sings = |seed, voice, level| Song { voice: Some((voice, 0.5, 47.0, level)), ..song(tempo(n), seed) };
        let level = 0.09 - 0.01 * n as f64;
        let old = sings(n + 140, Voice::Sung, level);
        // Over a singer comes another one, or somebody who raps.
        let voice = if n % 2 == 0 { Voice::Sung } else { Voice::Rap };
        Pair { new: sings(n + 150, voice, level), leaves: beat(&old, (28.0 / old.beat()).round()), old }
    });
    for (_, verdicts) in &judged {
        // Two voices, but never two that speak.
        for verdict in verdicts { assert!(verdict.line(Check::Voices).unwrap().passed(), "{verdict}"); }
    }
}
