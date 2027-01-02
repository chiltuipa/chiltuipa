//! A voice a little higher or lower, with its own colour.
//!
//! A sung or spoken vowel is the same small wave again and again. Set closer together or further apart, the waves
//! themselves unchanged, they give another pitch while throat and mouth stay the size they are. What has no pitch
//! (consonants, breath) stays as it is.
use crate::splice::{sound, unlike};
use crate::{Error, Result, RATES, SEMITONES_MOST};

/// The lowest and the highest voice, in Hz.
const LOWEST: f64 = 70.0;
const HIGHEST: f64 = 900.0;
/// How often the pitch is looked at, in seconds.
const STEP: f64 = 0.005;
/// The sample rate the pitch is looked for at.
const ROUGH: f64 = 11_025.0;
/// How unlike the next wave may be for the voice to have a pitch, and how good a shorter one has to be to be taken
/// before the best.
const PITCHED: f32 = 0.2;
const SHORTER: f32 = 0.06;
/// The distance of the pieces where there is no pitch, in seconds.
const UNPITCHED: f64 = 0.005;

/// Moves a voice up (above 0) or down by semitones; the length stays. It is meant for one voice alone, not for music:
/// one or two channels whose samples take turns.
/// A sample that is no number, or above 1e10, counts as silence.
pub fn shift(samples: &[f32], rate: u32, channels: usize, semitones: f64) -> Result<Vec<f32>> {
    if !RATES.contains(&rate) { return Err(Error::Rate(rate)); }
    if !(1..=2).contains(&channels) { return Err(Error::Channels(channels)); }
    if !(-SEMITONES_MOST..=SEMITONES_MOST).contains(&semitones) { return Err(Error::Semitones(semitones)); }
    let song: Vec<f32> = samples.chunks_exact(channels).flatten().map(|s| sound(*s)).collect();
    if semitones == 0.0 { return Ok(song); }
    let mono: Vec<f32> = song.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
    let waves = waves(&mono, f64::from(rate));
    let pieces = pieces(&waves, mono.len(), f64::from(rate), (semitones / 12.0).exp2());

    let mut out = vec![0.0f32; song.len()];
    for (n, piece) in pieces.iter().enumerate() {
        // Each piece grows from the middle of the last one to its own and fades to that of the next: together always 1.
        let from = n.checked_sub(1).map_or(0, |p| pieces[p].at);
        let to = pieces.get(n + 1).map_or(mono.len(), |p| p.at);
        for at in from..to {
            let Some(source) = (at + piece.source).checked_sub(piece.at).filter(|s| *s < mono.len()) else { continue };
            let place = match at < piece.at {
                true => (at - from) as f32 / (piece.at - from) as f32,
                false if n + 1 == pieces.len() => 1.0,
                false => (to - at) as f32 / (to - piece.at) as f32,
            };
            let gain = if n == 0 && at < piece.at { 1.0 } else { place * place * (3.0 - 2.0 * place) };
            for ch in 0..channels { out[at * channels + ch] += song[source * channels + ch] * gain; }
        }
    }
    Ok(out)
}

/// A piece of the voice: the frame it is taken from and the frame it is put at.
#[derive(Debug, Clone, Copy)]
struct Piece {
    source: usize,
    at: usize,
}

/// One wave of the voice, and how long it is.
#[derive(Debug, Clone, Copy)]
struct Wave {
    at: usize,
    length: f64,
}

/// Sets the waves at their new distance. Between them the voice is taken as it is.
fn pieces(waves: &[Wave], frames: usize, rate: f64, higher: f64) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let (mut at, mut next) = (0.0f64, 0);
    while (at.round() as usize) < frames {
        let here = at.round() as usize;
        while waves.get(next + 1).is_some_and(|w| w.at.abs_diff(here) <= waves[next].at.abs_diff(here)) { next += 1; }
        match waves.get(next).filter(|w| w.at.abs_diff(here) as f64 <= w.length * 0.75) {
            Some(wave) => {
                pieces.push(Piece { source: wave.at, at: here });
                at += wave.length / higher;
            }
            None => {
                pieces.push(Piece { source: here, at: here });
                at += (UNPITCHED * rate).max(1.0);
            }
        }
    }
    pieces
}

/// The waves of all places that have a pitch, one after the other.
fn waves(mono: &[f32], rate: f64) -> Vec<Wave> {
    let rough = ((rate / ROUGH) as usize).max(1);
    let small: Vec<f32> = mono.chunks_exact(rough).map(|c| c.iter().sum::<f32>() / rough as f32).collect();
    let step = ((STEP * rate) as usize / rough).max(1);
    let loudest = small.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    let lengths: Vec<Option<f64>> = (0..small.len() / step).map(|n| wave_length(&small, n * step, rate / rough as f64, loudest).map(|l| l * rough as f64)).collect();
    let length_at = |frame: usize| lengths.get(frame / (step * rough)).copied().flatten();

    let mut waves: Vec<Wave> = Vec::new();
    let mut at = 0;
    while at < mono.len() {
        let Some(length) = length_at(at) else { at += step * rough; continue };
        // The first wave of a voice begins its middle at the highest sample of a wave length.
        let end = (at + length as usize).min(mono.len());
        let first = (at..end).max_by(|a, b| mono[*a].abs().total_cmp(&mono[*b].abs())).unwrap_or(at);
        at = follow(mono, first, length, &length_at, &mut waves).max(at + step * rough);
    }
    waves
}

/// Goes from wave to wave as long as there is a pitch, and says where it ended.
fn follow(mono: &[f32], first: usize, length: f64, length_at: &impl Fn(usize) -> Option<f64>, waves: &mut Vec<Wave>) -> usize {
    let mut wave = Wave { at: first, length };
    loop {
        waves.push(wave);
        let Some(expected) = length_at(wave.at) else { return wave.at };
        let half = (expected / 2.0) as usize;
        let slack = (expected / 12.0) as usize + 1;
        let middle = wave.at + expected.round() as usize;
        if wave.at < half || middle + slack + half >= mono.len() { return middle; }
        let here = &mono[wave.at - half..wave.at + half];
        let like = |at: usize| unlike(here, &mono[at - half..at + half]);
        let best = (middle - slack..=middle + slack).min_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap_or(middle);
        let (before, at, after) = (like(best - 1), like(best), like(best + 1));
        // The true length lies between two samples.
        let bend = before - 2.0 * at + after;
        let part = if bend > 0.0 { f64::from((before - after) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 };
        wave = Wave { at: best, length: (best - wave.at) as f64 + part };
    }
}

/// How long one wave is around a place, in samples, when there is a pitch.
fn wave_length(small: &[f32], at: usize, rate: f64, loudest: f32) -> Option<f64> {
    let (least, most) = ((rate / HIGHEST) as usize, (rate / LOWEST) as usize);
    let window = most * 3 / 2;
    // The window and the one it is compared with lie around the place.
    let compare = |lag: usize| {
        let from = (at as i64 - (window + lag) as i64 / 2).max(0) as usize;
        let piece = small.get(from..from + window + lag)?;
        Some(unlike(&piece[..window], &piece[lag..]))
    };
    let from = at.saturating_sub(window / 2);
    let here = small.get(from..from + window)?;
    let level = (here.iter().map(|s| s * s).sum::<f32>() / window as f32).sqrt();
    if level < 0.01 * loudest || level < 1e-5 { return None; }
    let costs: Vec<f32> = (least - 1..=most + 1).map(compare).collect::<Option<_>>()?;
    let best = costs.iter().copied().fold(f32::MAX, f32::min);
    if best > PITCHED { return None; }
    // Two waves are as alike as one: the first dip that is nearly as good is the pitch.
    let n = (1..costs.len() - 1).find(|i| costs[*i] <= best + SHORTER && costs[*i] <= costs[i - 1] && costs[*i] <= costs[i + 1])?;
    let bend = costs[n - 1] - 2.0 * costs[n] + costs[n + 1];
    let part = if bend > 0.0 { (costs[n - 1] - costs[n + 1]) / (2.0 * bend) } else { 0.0 };
    Some((least - 1 + n) as f64 + f64::from(part.clamp(-0.5, 0.5)))
}
