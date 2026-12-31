//! What a second of music costs: `cargo run --release -p chilpa-chiltuipa-mixer --example cost`.
//! The best of several runs, one thread, stereo f32 in blocks of 1024 frames.
use chilpa_chiltuipa_mixer::{Deck, Format, Mixer};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SECONDS: usize = 20;
const BLOCK: usize = 1024;

fn song(seed: u32, samples: usize) -> Vec<f32> {
    let mut x = seed;
    (0..samples)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x as i32 as f32 / 2_147_483_648.0
        })
        .collect()
}

fn time(mixer: &Mixer, a: &[f32], b: &[f32]) -> Duration {
    let mut out = [0.0f32; BLOCK * 2];
    (0..7)
        .map(|_| {
            let mut mixer = mixer.clone();
            let start = Instant::now();
            for (a, b) in a.as_chunks::<{ BLOCK * 2 }>().0.iter().zip(b.as_chunks::<{ BLOCK * 2 }>().0) {
                black_box(mixer.process(black_box(a.as_slice()), black_box(b.as_slice()), &mut out));
                black_box(&out);
            }
            start.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn main() {
    println!("{} {}: processor time for one second of music", std::env::consts::ARCH, std::env::consts::OS);
    for rate in [44_100u32, 48_000, 96_000, 192_000] {
        let format = Format { rate, channels: 2 };
        let samples = rate as usize * 2 * SECONDS;
        let (a, b) = (song(1, samples), song(2, samples));
        let alone = Mixer::new(format).expect("a rate it takes");
        let mut quieter = alone.clone();
        quieter.set_gain(Deck::A, 0.5).expect("a gain it takes");
        let mut fade = alone.clone();
        fade.cue(format, 0.9).expect("the same format");
        fade.crossfade(0, u64::from(rate) * SECONDS as u64).expect("long enough");
        for (what, mixer) in [("one song", &alone), ("one song at a gain", &quieter), ("crossfade", &fade)] {
            let second = time(mixer, &a, &b).as_secs_f64() / SECONDS as f64;
            println!("{rate:>6} Hz  {what:<20} {:>9.1} us  {:.3} % of a core", second * 1e6, second * 100.0);
        }
    }
}
