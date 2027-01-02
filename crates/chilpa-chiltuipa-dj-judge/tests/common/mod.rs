//! Made-up songs: drums, a bass line, chords and something like speech or singing. Nothing here is a recording.
//!
//! A song is a list of sounds with times. It is played at any speed by moving the times, so its pitch stays as it
//! is and nothing is lost: what the judge measures can be compared with what is true.
#![allow(dead_code)]
use chilpa_chiltuipa_dj_judge::speech::Recogniser;
use chilpa_chiltuipa_dj_judge::{Hint, Result, Stretch, Take, Verdict};
use std::f64::consts::TAU;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const RATE: u32 = 22_050;

/// Under `cargo llvm-cov` one test calculates at a time: all threads count in the same place there, and four of them
/// take longer than one. Otherwise nobody waits.
fn turn() -> Option<MutexGuard<'static, ()>> {
    static TURN: Mutex<()> = Mutex::new(());
    // A test that failed has nothing to do with the next one.
    cfg!(coverage).then(|| TURN.lock().unwrap_or_else(PoisonError::into_inner))
}

pub fn judge(change: &Take, old: &Take, new: &Take, hint: Option<Hint>) -> Result<Verdict> {
    let _turn = turn();
    chilpa_chiltuipa_dj_judge::judge(change, old, new, hint)
}

pub fn judge_with(change: &Take, old: &Take, new: &Take, recogniser: &mut dyn Recogniser) -> Result<Verdict> {
    let _turn = turn();
    chilpa_chiltuipa_dj_judge::judge_with(change, old, new, None, Some(recogniser))
}

pub fn words(record: &Take) -> Vec<Stretch> {
    let _turn = turn();
    chilpa_chiltuipa_dj_judge::words(record)
}

/// White noise between -1 and 1; the same place in the same row is the same value.
pub fn noise(row: u64, at: u64) -> f64 {
    let mut x = (row.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ at).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 32;
    (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// A row of numbers between 0 and 1.
struct Rng(u64, u64);

impl Rng {
    fn draw(&mut self) -> f64 {
        self.1 += 1;
        (noise(self.0, self.1) + 1.0) / 2.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// The bass drum and the bass line.
    Low,
    Drums,
    Chords,
    Voice,
}

#[derive(Debug, Clone, Copy)]
enum Sound {
    Kick,
    Snare,
    Hat,
    Bass(f64),
    Chord([f64; 3]),
    /// Its tone in Hz, the half tones it falls, how far it trembles, and its two formants.
    Syllable(f64, f64, f64, [f64; 2]),
}

#[derive(Debug, Clone, Copy)]
struct Event {
    at: f64,
    seconds: f64,
    level: f64,
    class: Class,
    sound: Sound,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Voice {
    Rap,
    Sung,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ending {
    /// The music stops.
    Stop,
    /// It gets quiet from this second to the end, down to nothing.
    Fade(f64),
    /// Within 4 s from this second on it gets quieter by so many decibels, and stays there.
    Sinks(f64, f64),
    /// From this second on one chord rings out.
    LongChord(f64),
}

#[derive(Debug, Clone)]
pub struct Song {
    pub seconds: f64,
    /// Beats a minute; None for chords of any length without a beat.
    pub tempo: Option<f64>,
    pub seed: u64,
    pub drums: bool,
    pub bass: bool,
    pub chords: bool,
    /// Half tones above C.
    pub key: i32,
    /// The chords, one a bar, over and over.
    pub harmony: [[i32; 3]; 4],
    /// How far a drummer is early or late, in seconds.
    pub wobble: f64,
    /// Who is heard from when to when, and how loud.
    pub voice: Option<(Voice, f64, f64, f64)>,
    pub ending: Ending,
    pub level: f64,
}

impl Song {
    pub fn new(tempo: f64, seed: u64) -> Song {
        Song {
            seconds: 48.0, tempo: Some(tempo), seed, drums: true, bass: true, chords: true, key: 0,
            harmony: [[0, 4, 7], [9, 0, 4], [5, 9, 0], [7, 11, 2]], wobble: 0.0, voice: None,
            ending: Ending::Stop, level: 0.5,
        }
    }

    pub fn beat(&self) -> f64 { self.tempo.map_or(0.5, |t| 60.0 / t) }

    fn note(&self, note: i32) -> f64 { 261.63 * 2f64.powf(f64::from(note + self.key) / 12.0) }

    fn music_ends(&self) -> f64 { if let Ending::LongChord(at) = self.ending { at } else { self.seconds } }

    /// The words of the voice: from when to when.
    pub fn words(&self) -> Vec<(f64, f64)> {
        let mut words: Vec<(f64, f64)> = Vec::new();
        for s in self.syllables() {
            match words.last_mut() {
                Some(word) if s.at - word.1 < 0.02 => word.1 = s.at + s.seconds,
                _ => words.push((s.at, s.at + s.seconds)),
            }
        }
        words
    }

    fn syllables(&self) -> Vec<Event> {
        let Some((voice, from, to, level)) = self.voice else { return Vec::new() };
        let mut rng = Rng(self.seed ^ 0x55, 0);
        let mut out = Vec::new();
        let mut at = from;
        loop {
            // A line of about 2 s, then breath.
            let line_ends = at + 1.6 + rng.draw() * 0.8;
            while at < line_ends {
                let formants = [380.0 + 420.0 * rng.draw(), 1_100.0 + 1_200.0 * rng.draw()];
                let (count, seconds, gap) = if voice == Voice::Rap { (1 + (rng.draw() * 3.0) as usize, 0.18, 0.1) } else { (1, 0.45, 0.1) };
                for _ in 0..count {
                    if at + seconds > to { return out; }
                    let sound = match voice {
                        Voice::Rap => Sound::Syllable(120.0 + 60.0 * rng.draw(), 5.0, 0.0, formants),
                        Voice::Sung => Sound::Syllable(self.note([0, 4, 7][(rng.draw() * 3.0) as usize % 3] - 12) * 2.0, 0.0, 0.25, formants),
                    };
                    out.push(Event { at, seconds, level, class: Class::Voice, sound });
                    at += seconds;
                }
                at += gap;
            }
            at += 0.6;
        }
    }

    fn beats(&self) -> Vec<f64> {
        let mut rng = Rng(self.seed ^ 0xAA, 0);
        let count = if self.tempo.is_some() { (self.music_ends() / self.beat()) as usize } else { 0 };
        (0..count).map(|i| (i as f64 * self.beat() + self.wobble * (2.0 * rng.draw() - 1.0)).max(0.0)).collect()
    }

    /// The seconds of the bass drum and the snare.
    pub fn hits(&self) -> Vec<f64> { if self.drums { self.beats() } else { Vec::new() } }

    fn events(&self) -> Vec<Event> {
        let harmony = self.harmony;
        let mut rng = Rng(self.seed, 0);
        let mut out = self.syllables();
        let ends = self.music_ends();
        let chord = |at: f64, seconds: f64, n: usize| Event {
            at, seconds, level: 0.07, class: Class::Chords, sound: Sound::Chord(harmony[n % 4].map(|n| self.note(n))),
        };
        let bass = |at: f64, seconds: f64, n: usize| Event {
            at, seconds, level: 0.3, class: Class::Low, sound: Sound::Bass(self.note(harmony[n % 4][0]) / if harmony[n % 4][0] > 4 { 8.0 } else { 4.0 }),
        };
        let beats = self.beats();
        for (i, at) in beats.iter().copied().enumerate() {
            let left = ends - at;
            if self.drums {
                let level = 0.8 + 0.2 * rng.draw();
                let (class, sound) = if i % 2 == 0 { (Class::Low, Sound::Kick) } else { (Class::Drums, Sound::Snare) };
                out.push(Event { at, seconds: 0.18, level, class, sound });
                // Not every hat is played, so that no bar is like another.
                for half in 0..2 {
                    if rng.draw() < 0.7 {
                        out.push(Event { at: at + f64::from(half) * self.beat() / 2.0, seconds: 0.05, level: 0.15 + 0.1 * rng.draw(), class: Class::Drums, sound: Sound::Hat });
                    }
                }
            }
            if self.bass { out.push(bass(at, (0.92 * self.beat()).min(left), i / 4)); }
            if self.chords && i % 4 == 0 { out.push(chord(at, (4.0 * self.beat()).min(left), i / 4)); }
        }
        if self.tempo.is_none() {
            let (mut at, mut n) = (0.0, 0);
            while at < ends {
                let seconds = (0.9 + 1.8 * rng.draw()).min(ends - at);
                out.push(chord(at, seconds, n));
                if self.bass { out.push(bass(at, seconds, n)); }
                at += seconds;
                n += 1 + (rng.draw() * 2.0) as usize;
            }
        }
        if let Ending::LongChord(at) = self.ending { out.push(chord(at, self.seconds - at, 0)); }
        out
    }

    /// How loud the record is at a second of it.
    fn loud(&self, at: f64) -> f64 {
        self.level * match self.ending {
            Ending::Stop => 1.0,
            // 30 dB in a straight line of decibels, and nothing at the end.
            Ending::Fade(from) => if at <= from { 1.0 } else { 10f64.powf(-1.5 * (at - from) / (self.seconds - from)) },
            Ending::Sinks(from, decibels) => 10f64.powf(-decibels / 20.0 * ramp(at, from, from + 4.0)),
            Ending::LongChord(from) => if at <= from { 1.0 } else { (-(at - from) / 3.0).exp() },
        }
    }

    /// The record.
    pub fn record(&self) -> Take {
        let mut out = vec![0.0; (self.seconds * f64::from(RATE)) as usize];
        self.play(&mut out, &Map::new(0.0, self.seconds, |_| 1.0), &|_, _| 1.0);
        take(out)
    }

    /// Adds the song to `out` as the map and the gains say.
    pub fn play(&self, out: &mut [f64], map: &Map, gain: &dyn Fn(f64, Class) -> f64) {
        let _turn = turn();
        let rate = f64::from(RATE);
        for (n, event) in self.events().into_iter().enumerate() {
            let begins = map.time(event.at);
            let seconds = match event.sound {
                Sound::Kick | Sound::Snare | Sound::Hat => event.seconds,
                _ => map.time(event.at + event.seconds) - begins,
            };
            let first = (begins * rate).ceil().max(0.0) as usize;
            for (i, o) in out.iter_mut().enumerate().skip(first).take((seconds * rate) as usize + 1) {
                let time = i as f64 / rate;
                let t = time - begins;
                if t >= seconds { break; }
                let row = self.seed.wrapping_mul(1_000) + n as u64;
                *o += event.level * self.loud(map.place(time)) * gain(time, event.class) * event.sound.at(t, seconds, row);
            }
        }
    }
}

impl Sound {
    fn at(self, t: f64, seconds: f64, row: u64) -> f64 {
        let hiss = || noise(row, (t * f64::from(RATE)) as u64);
        let edge = |rise: f64| (t / rise).min((seconds - t) / rise).clamp(0.0, 1.0);
        match self {
            // A deep tone that falls, and the short knock of the beater.
            Sound::Kick => (-18.0 * t).exp() * (TAU * (50.0 * t + (1.0 - (-40.0 * t).exp()) * 1.75)).sin() + 0.2 * (-300.0 * t).exp() * hiss(),
            Sound::Snare => 0.6 * (-25.0 * t).exp() * hiss(),
            Sound::Hat => (-80.0 * t).exp() * hiss(),
            Sound::Bass(hz) => edge(0.015) * ((TAU * hz * t).sin() + 0.3 * (2.0 * TAU * hz * t).sin()),
            Sound::Chord(notes) => edge(0.03) * notes.iter().map(|hz| {
                let turn = TAU * hz * t;
                turn.sin() + 0.4 * (2.0 * turn).sin() + 0.2 * (3.0 * turn).sin()
            }).sum::<f64>(),
            Sound::Syllable(hz, falls, trembles, formants) => {
                let k = falls * 2f64.ln() / 12.0 / seconds;
                let turns = if k > 0.0 { hz * (1.0 - (-k * t).exp()) / k } else {
                    // The tone goes up and down 5.5 times a second.
                    hz * (t + (2f64.powf(trembles / 12.0) - 1.0) * (1.0 - (TAU * 5.5 * t).cos()) / (TAU * 5.5))
                };
                let buzz: f64 = (1..=25).map(|h| (f64::from(h), f64::from(h) * hz)).take_while(|h| h.1 < 3_600.0).map(|(h, f)| {
                    let near = |formant: f64, width: f64| (-((f - formant) / width).powi(2)).exp();
                    (0.15 + near(formants[0], 250.0) + 0.7 * near(formants[1], 350.0)) * (TAU * h * turns).sin()
                }).sum();
                buzz * edge(0.03)
            }
        }
    }
}

/// Which second of a song is heard at which second of a change.
pub struct Map {
    /// Every millisecond.
    places: Vec<f64>,
}

impl Map {
    /// From a second of the song on (it may be before 0: the song then begins later), at the speed of each moment.
    pub fn new(from: f64, seconds: f64, speed: impl Fn(f64) -> f64) -> Map {
        let mut place = from;
        let places = (0..=(seconds * 1000.0) as usize + 1).map(|ms| {
            let here = place;
            place += 0.001 * speed((ms as f64 + 0.5) / 1000.0);
            here
        });
        Map { places: places.collect() }
    }

    pub fn place(&self, time: f64) -> f64 {
        let i = ((time * 1000.0).max(0.0) as usize).min(self.places.len() - 2);
        self.places[i] + (self.places[i + 1] - self.places[i]) * (time * 1000.0 - i as f64)
    }

    /// The other way round.
    pub fn time(&self, place: f64) -> f64 {
        let i = self.places.partition_point(|p| *p <= place).clamp(1, self.places.len() - 1) - 1;
        (i as f64 + (place - self.places[i]) / (self.places[i + 1] - self.places[i])) / 1000.0
    }
}

pub fn take(samples: Vec<f64>) -> Take { Take::new(RATE, 1, samples.into_iter().map(|s| s as f32).collect()).unwrap() }

/// 0 before `from`, 1 after `to`, a straight line between them.
pub fn ramp(x: f64, from: f64, to: f64) -> f64 { ((x - from) / (to - from)).clamp(0.0, 1.0) }

/// A gain by time and class.
pub type Gain = Box<dyn Fn(f64, Class) -> f64>;

/// A change and how it is made.
pub struct Mix {
    pub seconds: f64,
    pub old: Song,
    pub new: Song,
    pub old_map: Map,
    pub new_map: Map,
    pub old_gain: Gain,
    pub new_gain: Gain,
}

impl Mix {
    pub fn render(&self) -> Vec<f64> {
        let mut out = vec![0.0; (self.seconds * f64::from(RATE)) as usize];
        self.old.play(&mut out, &self.old_map, &self.old_gain);
        self.new.play(&mut out, &self.new_map, &self.new_gain);
        out
    }
}
