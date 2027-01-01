//! Made-up songs, and a look at them that shares nothing with the crate.
#![allow(dead_code)]
use chilpa_chiltuipa_tempo::{Speeds, Stretch};
use std::f64::consts::TAU;

pub const RATE: u32 = 44_100;

pub fn seconds(length: f64, mut sample: impl FnMut(f64) -> f64) -> Vec<f32> {
    (0..(length * f64::from(RATE)) as usize).map(|i| sample(i as f64 / f64::from(RATE)) as f32).collect()
}

/// A bass drum or a snare at each time, in turns. Each begins at once.
pub fn drums(length: f64, hits: &[f64]) -> Vec<f32> {
    let mut out = vec![0.0f32; (length * f64::from(RATE)) as usize];
    let mut noise = 1u32;
    for (n, hit) in hits.iter().enumerate() {
        let begin = (hit * f64::from(RATE)).round() as usize;
        for (i, s) in out.iter_mut().skip(begin).take(RATE as usize / 5).enumerate() {
            let t = i as f64 / f64::from(RATE);
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = f64::from(noise >> 8) / f64::from(1 << 23) - 1.0;
            // Down to nothing at the end: a drum that is cut off would click there.
            let ring = 1.0 - t / 0.2;
            *s += (ring * if n % 2 == 0 { 0.7 * (TAU * 58.0 * t + 1.2).sin() * (-t * 22.0).exp() + 0.2 * hiss * (-t * 400.0).exp() } else { 0.4 * hiss * (-t * 35.0).exp() }) as f32;
        }
    }
    out
}

/// A held chord with a bass note.
pub fn chord(length: f64) -> Vec<f32> {
    seconds(length, |t| [(55.0, 0.25), (220.0, 0.1), (277.18, 0.1), (329.63, 0.1), (659.26, 0.04)].iter().map(|(hz, level)| level * (TAU * hz * t).sin()).sum())
}

pub fn add(a: &[f32], b: &[f32]) -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a + b).collect() }

/// Everything that is heard when the song is given in blocks of one size and taken in blocks of another.
pub fn play_in(song: &[f32], channels: usize, speeds: Speeds, give: usize, take: usize) -> Vec<f32> {
    let mut stretch = Stretch::new(RATE, channels, speeds).unwrap();
    let (mut out, mut block) = (Vec::new(), vec![0.0; take * channels]);
    let mut drain = |stretch: &mut Stretch, out: &mut Vec<f32>| loop {
        let got = stretch.pull(&mut block);
        if got == 0 { return; }
        out.extend_from_slice(&block[..got]);
    };
    for piece in song.chunks(give * channels) {
        stretch.push(piece);
        drain(&mut stretch, &mut out);
    }
    stretch.end();
    drain(&mut stretch, &mut out);
    out
}

pub fn play(song: &[f32], speeds: Speeds) -> Vec<f32> { play_in(song, 1, speeds, 4096, 1024) }

/// The times at which the sound jumps up, to the millisecond.
pub fn hits(song: &[f32]) -> Vec<f64> {
    let ms = RATE as usize / 1000;
    let energy: Vec<f64> = song.windows(2).map(|w| f64::from(w[1] - w[0]).powi(2)).collect::<Vec<f64>>().chunks(ms).map(|c| c.iter().sum()).collect();
    let mut found: Vec<f64> = Vec::new();
    // What is there from the first sample on is no hit.
    for i in 8..energy.len() {
        let before = energy[i - 8..i].iter().copied().fold(0.0, f64::max);
        let at = (i * ms) as f64 / f64::from(RATE);
        if energy[i] > 6.0 * before + 0.004 && found.last().is_none_or(|l| at - l > 0.04) { found.push(at); }
    }
    found
}

/// How strong one tone is, as an amplitude.
pub fn tone(song: &[f32], hz: f64) -> f64 {
    let n = song.len() as f64;
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for (i, s) in song.iter().enumerate() {
        let window = 1.0 - (TAU * i as f64 / n).cos();
        let turn = TAU * hz * i as f64 / f64::from(RATE);
        re += f64::from(*s) * window * turn.cos();
        im += f64::from(*s) * window * turn.sin();
        sum += window;
    }
    2.0 * (re * re + im * im).sqrt() / sum
}

pub fn loudness(song: &[f32]) -> f64 { (song.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / song.len().max(1) as f64).sqrt() }

pub fn decibels(a: f64, b: f64) -> f64 { 20.0 * (a / b).log10() }
