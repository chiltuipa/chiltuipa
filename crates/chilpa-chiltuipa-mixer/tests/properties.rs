//! Any lengths, positions, gains and block sizes: the same output, in bounds, and never a panic.
mod common;

use common::*;
use proptest::prelude::*;
use chilpa_chiltuipa_mixer::{Deck, Format, Mixer};

const RATE: u32 = 8_000;

/// Songs as a decoder with a fault could hand them over.
fn hostile() -> impl Strategy<Value = Vec<f32>> {
    prop::collection::vec(prop_oneof![4 => -1.0f32..1.0, 1 => any::<f32>()], 0..3000)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn blocks_of_any_size_give_the_same(
        seed in 1u64..1000,
        channels in 1usize..=8,
        start in 0u64..5_000,
        length in 8_000u64..20_000,
        gains in (0.0f64..=1.0, 0.0f64..=1.0),
        blocks in prop::collection::vec(prop_oneof![1usize..5, 1usize..3000], 1..20),
    ) {
        let format = Format { rate: RATE, channels };
        let mut mixer = Mixer::new(format).unwrap();
        mixer.set_gain(Deck::A, gains.0).unwrap();
        mixer.cue(format, gains.1).unwrap();
        mixer.crossfade(start, length).unwrap();
        let frames = (start + length) as usize + 500;
        // The old song ends with the fade, or a little before.
        let a: Vec<f32> = white(seed, frames * channels).iter().map(|x| *x as f32).collect();
        let b: Vec<f32> = white(seed + 1000, frames * channels).iter().map(|x| *x as f32).collect();
        let whole = run(&mut mixer.clone(), &a, &b, frames, &[frames]);
        let cut = run(&mut mixer, &a, &b, frames, &blocks);
        prop_assert!(whole == cut);
        prop_assert!(whole.iter().all(|x| x.abs() <= 1.0));
    }

    #[test]
    fn nothing_a_song_holds_stops_it(
        a in hostile(),
        b in hostile(),
        start in prop_oneof![0u64..100, any::<u64>()],
        length in prop_oneof![8_000u64..9_000, 8_000u64..=u64::MAX],
        gain in 0.0f64..=4.0,
        channels in 1usize..=8,
        blocks in prop::collection::vec(0usize..4000, 1..8),
    ) {
        let format = Format { rate: RATE, channels };
        let mut mixer = Mixer::new(format).unwrap();
        mixer.cue(format, gain).unwrap();
        mixer.crossfade(start, length).unwrap();
        for size in blocks {
            // Slices that are too short, too long, or no whole frames.
            let mut out = vec![0.0f32; size];
            let fading = mixer.fading();
            let took = mixer.process(&a, &b, &mut out);
            prop_assert!(took.a <= size && took.b <= size);
            if fading && mixer.fading() { prop_assert!(out.iter().all(|x| x.is_finite())); }
            mixer.set_gain(Deck::B, gain / 2.0).unwrap();
        }
    }
}
