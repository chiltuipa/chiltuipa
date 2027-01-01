//! Made-up music: drums, chords, noise and something like speech, with the true beats beside it.
#![allow(dead_code)]
use std::f64::consts::TAU;

pub const RATE: u32 = 22_050;

/// White noise between -1 and 1 (xorshift); the same seed is the same noise.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Noise { Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1) }

    pub fn draw(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    pub fn between(&mut self, from: f64, to: f64) -> f64 { from + (to - from) * (self.draw() + 1.0) / 2.0 }
}

/// The samples of a piece, added to one sound after the other.
pub struct Tape {
    pub samples: Vec<f64>,
    rate: f64,
    noise: Noise,
}

impl Tape {
    pub fn new(seconds: f64, rate: u32, hiss: f64, seed: u64) -> Tape {
        let mut noise = Noise::new(seed);
        let samples = (0..(seconds * f64::from(rate)) as usize).map(|_| hiss * noise.draw()).collect();
        Tape { samples, rate: f64::from(rate), noise }
    }

    /// Adds `seconds` of a sound from `at` on; `sound` gets the time since then and a noise value.
    fn add(&mut self, at: f64, seconds: f64, sound: impl Fn(f64, f64) -> f64) {
        let from = (at * self.rate).round() as usize;
        for i in 0..(seconds * self.rate) as usize {
            let noise = self.noise.draw();
            if let Some(s) = self.samples.get_mut(from + i) { *s += sound(i as f64 / self.rate, noise); }
        }
    }

    pub fn kick(&mut self, at: f64) {
        self.add(at, 0.18, |t, _| 0.9 * (-18.0 * t).exp() * (TAU * (50.0 * t + (1.0 - (-40.0 * t).exp()) * 1.75)).sin());
    }

    pub fn snare(&mut self, at: f64) { self.add(at, 0.15, |t, noise| 0.5 * (-25.0 * t).exp() * noise); }

    pub fn hat(&mut self, at: f64) { self.add(at, 0.05, |t, noise| 0.12 * (-80.0 * t).exp() * noise); }

    /// Three notes (0 is C) with two overtones each.
    pub fn chord(&mut self, at: f64, seconds: f64, notes: [i32; 3], level: f64) {
        self.add(at, seconds, |t, _| {
            let edge = (t / 0.03).min((seconds - t) / 0.03).min(1.0);
            let sum: f64 = notes.iter().map(|n| {
                let turn = TAU * 261.63 * 2f64.powf(f64::from(*n) / 12.0) * t;
                turn.sin() + 0.4 * (2.0 * turn).sin() + 0.2 * (3.0 * turn).sin()
            }).sum();
            level * edge * sum
        });
    }

    /// Something like a syllable: a buzz that swells and falls.
    pub fn syllable(&mut self, at: f64, seconds: f64, hz: f64, level: f64) {
        self.add(at, seconds, |t, _| {
            let buzz: f64 = (1..12).map(|h| (TAU * hz * f64::from(h) * t).sin() / f64::from(h)).sum();
            level * buzz * (std::f64::consts::PI * t / seconds).sin().max(0.0).sqrt()
        });
    }

    pub fn finish(self) -> Vec<f32> { self.samples.into_iter().map(|s| s as f32).collect() }
}

pub const LOOP: [[i32; 3]; 4] = [[0, 4, 7], [9, 0, 4], [5, 9, 0], [7, 11, 2]];

/// A song of kick, snare, hats and a loop of four chords, one for each bar.
pub struct Song {
    pub seconds: f64,
    pub rate: u32,
    /// Beats a minute at the start and at the end.
    pub tempo: (f64, f64),
    pub start: f64,
    /// Beats in a bar.
    pub bar: usize,
    /// Beats before the first whole bar.
    pub upbeat: usize,
    /// The places of the bar (from 0) with a kick; the others have a snare.
    pub kicks: Vec<usize>,
    pub hats: bool,
    pub chords: bool,
    /// The seconds with drums.
    pub drums: (f64, f64),
    /// How far a beat may be early or late, in seconds.
    pub wobble: f64,
    /// Every so many bars other chords, and louder. 0 is never.
    pub part: usize,
    pub hiss: f64,
}

impl Default for Song {
    fn default() -> Song {
        Song {
            seconds: 32.0, rate: RATE, tempo: (100.0, 100.0), start: 0.4, bar: 4, upbeat: 0, kicks: vec![0, 2], hats: true,
            chords: true, drums: (0.0, f64::MAX), wobble: 0.0, part: 0, hiss: 0.003,
        }
    }
}

impl Song {
    pub fn at(tempo: f64) -> Song { Song { tempo: (tempo, tempo), ..Song::default() } }

    /// The samples and the true beats: time, and place in the bar from 1.
    pub fn play(&self) -> (Vec<f32>, Vec<(f64, u8)>) {
        let mut noise = Noise::new(7);
        let mut beats = Vec::new();
        let mut at = self.start;
        // The last beat is far enough from the end that the piece holds the sound of it.
        while at < self.seconds - 0.2 {
            let place = (beats.len() + self.bar - self.upbeat) % self.bar;
            beats.push((at + self.wobble * noise.draw(), place as u8 + 1));
            at += 60.0 / (self.tempo.0 + (self.tempo.1 - self.tempo.0) * at / self.seconds);
        }
        let mut tape = Tape::new(self.seconds, self.rate, self.hiss, 1);
        for (i, (time, place)) in beats.iter().enumerate() {
            let next = beats.get(i + 1).map_or(self.seconds, |b| b.0);
            if (self.drums.0..self.drums.1).contains(time) {
                if self.kicks.contains(&(usize::from(*place) - 1)) { tape.kick(*time) } else { tape.snare(*time) }
                if self.hats {
                    tape.hat(*time);
                    if i + 1 < beats.len() { tape.hat((time + next) / 2.0); }
                }
            }
            if self.chords && *place == 1 {
                let bar = i.saturating_sub(self.upbeat) / self.bar;
                let end = beats.get(i + self.bar).map_or(self.seconds, |b| b.0);
                let other = self.part > 0 && bar / self.part % 2 == 1;
                let notes = if other { LOOP[bar * 3 % 4].map(|n| (n + 3) % 12) } else { LOOP[bar % 4] };
                tape.chord(*time, end - time, notes, if other { 0.108 } else { 0.06 });
            }
        }
        (tape.finish(), beats)
    }
}

/// Pieces in which nothing repeats: silence, noise, and three each of speech, knocks at any distance and held chords.
pub fn without_beat() -> Vec<(String, Vec<f32>)> {
    let seconds = 32.0;
    let mut pieces: Vec<(String, Vec<f32>)> = vec![
        ("nothing".into(), Vec::new()),
        ("one sample".into(), vec![0.5]),
        ("silence".into(), vec![0.0; RATE as usize * 20]),
        ("no numbers".into(), vec![f32::NAN; RATE as usize * 20]),
        ("noise".into(), Tape::new(seconds, RATE, 0.3, 3).finish()),
    ];
    for seed in [4, 9, 19] {
        let mut noise = Noise::new(seed);
        let (mut speech, mut knocks, mut chords) =
            (Tape::new(seconds, RATE, 0.002, seed), Tape::new(seconds, RATE, 0.002, seed), Tape::new(seconds, RATE, 0.001, seed));
        let mut at = 0.3;
        while at < seconds {
            let long = noise.between(0.08, 0.3);
            speech.syllable(at, long, noise.between(100.0, 180.0), noise.between(0.08, 0.2));
            let breath = noise.between(0.0, 1.0) < 0.2;
            at += long + if breath { noise.between(0.3, 1.0) } else { noise.between(0.02, 0.12) };
        }
        at = 0.3;
        while at < seconds {
            knocks.snare(at);
            at += noise.between(0.15, 1.1);
        }
        at = 0.0;
        while at < seconds {
            let long = noise.between(1.5, 4.0);
            chords.chord(at, long, LOOP[noise.between(0.0, 3.99) as usize], 0.1);
            at += long;
        }
        for (what, tape) in [("speech", speech), ("knocks", knocks), ("held chords", chords)] {
            pieces.push((format!("{what} {seed}"), tape.finish()));
        }
    }
    pieces
}
