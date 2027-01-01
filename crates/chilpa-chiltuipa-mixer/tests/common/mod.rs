//! Made-up songs, and a mixer run from the first to the last frame.
#![allow(dead_code)]
use chilpa_chiltuipa_mixer::{Deck, Format, Mixer, Sample};

pub const RATE: u32 = 48_000;
pub const STEREO: Format = Format { rate: RATE, channels: 2 };
pub const MONO: Format = Format { rate: RATE, channels: 1 };

/// White noise between -1 and 1; another seed is an unrelated song.
pub fn white(seed: u64, len: usize) -> Vec<f64> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
        })
        .collect()
}

/// Noise with as much in every octave, as music has it (Paul Kellet's filter).
pub fn pink(seed: u64, len: usize) -> Vec<f64> {
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    white(seed, len)
        .into_iter()
        .map(|w| {
            a = 0.997_65 * a + w * 0.099_046;
            b = 0.963 * b + w * 0.296_516_4;
            c = 0.57 * c + w * 1.052_691_3;
            (a + b + c + w * 0.1848) * 0.1
        })
        .collect()
}

pub fn sine(hz: f64, level: f64, len: usize) -> Vec<f64> {
    (0..len).map(|n| level * (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin()).collect()
}

pub fn power(x: &[f64]) -> f64 { x.iter().map(|s| s * s).sum::<f64>() / x.len() as f64 }

/// Fills `frames` frames from song `a` on deck A and `b` on deck B, in blocks of the sizes in `blocks`, in turn.
pub fn run<S: Sample>(mixer: &mut Mixer, a: &[S], b: &[S], frames: usize, blocks: &[usize]) -> Vec<S> {
    let ch = mixer.format().channels;
    let mut out = vec![S::from_f64(9.0); frames * ch];
    let (mut at_a, mut at_b, mut at) = (0, 0, 0);
    for size in blocks.iter().cycle() {
        if at == frames { break; }
        let size = (*size).min(frames - at);
        let need = mixer.needed(size);
        let cut = |song: &[S], from: usize, n: usize| -> Vec<S> { song.iter().skip(from * ch).take(n * ch).copied().collect() };
        let took = mixer.process(&cut(a, at_a, need.a), &cut(b, at_b, need.b), &mut out[at * ch..(at + size) * ch]);
        assert!(took.a <= need.a && took.b <= need.b, "took {took:?} of {need:?}");
        at_a += took.a;
        at_b += took.b;
        at += size;
    }
    out
}

/// One fade from deck A to deck B, both songs mono.
pub fn fade(a: &[f64], b: &[f64], start: usize, length: usize, frames: usize) -> Vec<f64> {
    let mut mixer = Mixer::new(MONO).unwrap();
    mixer.cue(MONO, 1.0).unwrap();
    mixer.crossfade(start as u64, length as u64).unwrap();
    let out = run(&mut mixer, a, b, frames, &[1024]);
    if frames >= start + length { assert_eq!((mixer.live(), mixer.fading()), (Deck::B, false)); }
    out
}
