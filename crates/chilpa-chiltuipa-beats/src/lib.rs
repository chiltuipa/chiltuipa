//! Beats, the first beat of the bar and phrases of a piece of a song, and how sure each of them is.
//!
//! DJ mode changes songs on a beat, so a wrong beat that claims to be right is the worst answer there is. There are
//! two ways. [`Model::look`] lets a small network hear the beats, and asks the second way for its opinion before it
//! is sure. [`look`] finds them with arithmetic alone, for computers without the model file: hits in the sound, the
//! tempo that repeats them, and the best chain of beats through both. Where nothing repeats both return no beat.
//! Where the tempo may be the half or the double, or the signs of the first beat disagree, the certainty is low.
//!
//! The same samples give the same answer: nothing is random, and the answer is bit-for-bit identical for every thread count.
#![forbid(unsafe_code)]

mod archive;
mod bar;
mod beat;
mod error;
mod fft;
mod gemm;
mod maths;
mod mel;
mod model;
mod net;
mod phrase;
mod resample;
mod spectrum;
mod stretch;
mod tempo;

pub use error::{Error, Result};
pub use model::{Model, MODEL_BYTES, MODEL_SHA256, MODEL_URL};

use core::ops::RangeInclusive;

/// The sample rates [`look`] takes, in Hz.
pub const RATES: RangeInclusive<u32> = 8_000..=768_000;
/// Without the model no beat claims more than this: the figures behind that certainty come from made-up signals.
pub const CERTAIN_MOST: f64 = 0.8;
/// With the model a beat claims at most this. In music marked by people, higher claims were not right more often.
pub const CERTAIN_MOST_WITH_MODEL: f64 = 0.9;
/// No stretch claims more than this, with the model or without.
pub const CERTAIN_MOST_STRETCH: f64 = 0.95;
/// What is less certain than this is left out.
pub const CERTAIN_LEAST: f64 = 0.1;
/// Fewer beats than this are not a beat.
pub const BEATS_LEAST: usize = 8;
/// Beats in a stretch: four bars of four, what two songs need to sound together.
pub const STRETCH: usize = 16;

/// The model hears a faint beat in speech and held chords as well: at least [`BEATS_LEAST`] beats have to be this
/// certain, or the piece has none. In made-up pieces without a beat none got beyond 0.32.
const ONE_IS_THERE: f64 = 0.4;

/// The name of every thread this crate starts, so that a program whose panic hook asks where a fault happened knows them.
pub const THREAD: &str = "dj-beats";

/// Starts a thread of the scope under that name. As with `Scope::spawn`, a system that has no thread left is a panic.
pub(crate) fn spawn<'scope, T: Send + 'scope>(scope: &'scope std::thread::Scope<'scope, '_>, work: impl FnOnce() -> T + Send + 'scope) -> std::thread::ScopedJoinHandle<'scope, T> {
    std::thread::Builder::new().name(THREAD.to_string()).spawn_scoped(scope, work).expect("failed to spawn thread")
}

/// One beat. Times are seconds of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub time: f64,
    /// The place in the bar: 1 is the first beat, 0 is unknown.
    pub place: u8,
    /// How sure it is that there is a beat here, from 0 to 1.
    pub certainty: f64,
    /// How sure the place is, from 0 to 1; never above `certainty`.
    pub place_certainty: f64,
    /// How sure it is that this beat and the ones after it, [`STRETCH`] in all, are right without a single mistake, from
    /// 0 to 1. This is the number to ask before two drum tracks are laid over each other: in a stretch of beats that
    /// are each quite sure there is often a wrong one. 0 where fewer beats follow, and where one of them was so
    /// doubtful that it is left out of the answer.
    pub stretch_certainty: f64,
}

/// The beginning of a phrase, always on the first beat of a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phrase {
    pub time: f64,
    /// The length of the phrases around it: 4, 8 or 16 bars.
    pub bars: u8,
    pub certainty: f64,
}

/// How strong each of the 12 notes is from one time to another. C is the first; the strongest is 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Notes {
    pub from: f64,
    pub to: f64,
    pub strength: [f64; 12],
}

/// What was found, in the field names of the shared `SongNotes`. Empty lists are an answer: there is no beat
/// that repeats, or no phrase that shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub beats: Vec<Beat>,
    pub phrases: Vec<Phrase>,
    pub notes: Vec<Notes>,
}

/// Looks at a piece of a song: one channel of samples, and the second of the file where the piece begins. A piece
/// that begins at 0 has silence before it, so a hit on its very first sample is one; any other piece was cut out
/// of the middle, and its edge is no hit. 30 to 45 seconds are a good length. Samples that are not numbers count
/// as silence.
pub fn look(samples: &[f32], rate: u32, begins_at: f64) -> Result<Found> { search(samples, rate, begins_at, None, 1) }

/// Same as [`look`], using up to `threads` OS threads (clamped to `1..=16`).
pub fn look_with_threads(samples: &[f32], rate: u32, begins_at: f64, threads: usize) -> Result<Found> {
    search(samples, rate, begins_at, None, threads.clamp(1, 16))
}

fn search(samples: &[f32], rate: u32, begins_at: f64, model: Option<&Model>, threads: usize) -> Result<Found> {
    if !RATES.contains(&rate) { return Err(Error::Rate(rate)); }
    if !begins_at.is_finite() || begins_at < 0.0 { return Err(Error::Begin(begins_at)); }
    // Avoid allocating a copy when all samples are already finite.
    let cleaned_owned: Vec<f32>;
    let clean_samples: &[f32] = if samples.iter().all(|s| s.is_finite()) {
        samples
    } else {
        cleaned_owned = samples.iter().map(|&s| if s.is_finite() { s } else { 0.0 }).collect();
        &cleaned_owned
    };
    let piece = Piece { samples: clean_samples, rate: f64::from(rate), from_start: begins_at == 0.0 };
    let sound = spectrum::sound(&piece, threads);
    let mut found = Found::default();

    let onsets = spectrum::onsets(&piece, threads);
    let alone = beat::find(&piece, &onsets.hits, &tempo::follow(&onsets.hits));
    // Too short a piece has no answer.
    let answers = match model {
        Some(m) => {
            let a = m.listen(piece.samples, piece.rate, threads)?;
            (!a.is_empty()).then_some(a)
        }
        None => None,
    };
    let beats = match &answers {
        Some(answers) => beat::follow(&piece, &onsets.hits, answers, &alone),
        None => alone,
    };
    let least = if answers.is_some() { ONE_IS_THERE } else { CERTAIN_LEAST };
    if beats.iter().filter(|b| b.certainty >= least).count() >= BEATS_LEAST {
        let bars = match &answers {
            Some(answers) => bar::follow(&beats, answers, &sound, &onsets.bass),
            None => bar::find(&beats, &sound, &onsets.bass),
        };
        let stretches = stretch::find(&beats, answers.is_some());
        let place_certainty = |i: usize| bars.certainty[i] * beats[i].certainty;
        for (i, beat) in beats.iter().enumerate().filter(|(_, b)| b.certainty >= CERTAIN_LEAST) {
            let known = place_certainty(i) >= CERTAIN_LEAST;
            found.beats.push(Beat {
                time: begins_at + beat.time,
                place: if known { bars.places[i] } else { 0 },
                certainty: beat.certainty,
                place_certainty: if known { place_certainty(i) } else { 0.0 },
                stretch_certainty: stretches[i],
            });
        }
        for (i, length, certainty) in phrase::find(&beats, &bars, &sound) {
            // What a phrase is worth was learnt with the bars of the model. The ones found without it are right less often.
            let certainty = if answers.is_some() { certainty } else { certainty * place_certainty(i) };
            if certainty >= CERTAIN_LEAST && place_certainty(i) >= CERTAIN_LEAST {
                found.phrases.push(Phrase { time: begins_at + beats[i].time, bars: length, certainty });
            }
        }
    }
    found.notes = notes(&sound, &found.beats, piece.seconds(), begins_at);
    Ok(found)
}

/// The notes of each bar, or of every 2 s where no bar is known.
fn notes(sound: &spectrum::Sound, beats: &[Beat], seconds: f64, begins_at: f64) -> Vec<Notes> {
    const LONGEST_BAR: f64 = 6.0;
    const PIECE: f64 = 2.0;
    let mut cuts = vec![0.0];
    let firsts = beats.iter().filter(|b| b.place == 1).map(|b| b.time - begins_at);
    for to in firsts.chain([seconds]) {
        let from = cuts.last().copied().unwrap_or(0.0);
        if to - from > LONGEST_BAR {
            let pieces = ((to - from) / PIECE).ceil();
            cuts.extend((1..pieces as usize).map(|i| from + (to - from) * i as f64 / pieces));
        }
        if to > from { cuts.push(to); }
    }
    let bars = cuts.windows(2).map(|w| {
        let mut strength = sound.notes(w[0], w[1]);
        let most = strength.iter().copied().fold(0.0, f64::max);
        if most > 0.0 { strength.iter_mut().for_each(|s| *s /= most); }
        Notes { from: begins_at + w[0], to: begins_at + w[1], strength }
    });
    bars.collect()
}

/// The samples of the piece.
struct Piece<'a> {
    samples: &'a [f32],
    rate: f64,
    /// It begins where the song does, so what is before it is silence and not unknown.
    from_start: bool,
}

impl Piece<'_> {
    fn seconds(&self) -> f64 { self.samples.len() as f64 / self.rate }
}
