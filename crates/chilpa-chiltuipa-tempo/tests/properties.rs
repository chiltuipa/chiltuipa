//! Whatever the samples and the speeds are, nothing panics and no moment is missing.
mod common;
use chilpa_chiltuipa_tempo::{shift, Point, Speeds};
use common::play_in;
use proptest::prelude::*;

/// Bursts at any distance, now and then a sample that is no number or absurdly large.
fn song() -> impl Strategy<Value = Vec<f32>> {
    let burst = (1usize..5000, -1.0f32..1.0, 1u32..400, prop_oneof![8 => Just(None), 1 => Just(Some(f32::NAN)), 1 => Just(Some(f32::INFINITY)), 1 => Just(Some(1e19)), 1 => Just(Some(f32::MIN))]);
    proptest::collection::vec(burst, 0..30).prop_map(|bursts| {
        let mut samples = Vec::new();
        for (length, level, wave, odd) in bursts {
            samples.extend((0..length).map(|i| level * (-(i as f32) / 900.0).exp() * (i as f32 / wave as f32).sin()));
            samples.extend(odd);
        }
        samples.truncate(samples.len() / 2 * 2);
        samples
    })
}

fn speeds() -> impl Strategy<Value = Speeds> {
    proptest::collection::vec((0.001f64..1.0, 0.5f64..=2.0), 0..6).prop_map(|steps| {
        let mut at = 0.0;
        let points: Vec<Point> = steps.into_iter().map(|(step, value)| { at += step; Point { at, value } }).collect();
        Speeds::new(&points).unwrap()
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn any_song_at_any_speed(song in song(), speeds in speeds(), channels in 1usize..=2, give in 1usize..6000, take in 1usize..3000) {
        let heard = play_in(&song, channels, speeds.clone(), give, take);
        let loudest = song.iter().filter(|s| s.abs() <= 1e10).fold(0.0f32, |a, b| a.max(b.abs()));
        prop_assert!(heard.iter().all(|s| s.abs() <= loudest * 1.42));
        prop_assert!(heard == play_in(&song, channels, speeds.clone(), 1 << 20, 1 << 20));
        let (rate, frames) = (f64::from(common::RATE), |s: &[f32]| (s.len() / channels) as f64);
        let off = speeds.song_at(frames(&heard) / rate) - frames(&song) / rate;
        prop_assert!(off.abs() < 0.1, "{off} s of the song are missing or too many");
    }

    #[test]
    fn a_moment_and_its_place_agree(speeds in speeds(), at in 0.0f64..20.0) {
        prop_assert!((speeds.heard_at(speeds.song_at(at)) - at).abs() < 1e-6);
    }

    #[test]
    fn any_voice(song in song(), semitones in -2.0f64..=2.0, channels in 1usize..=2) {
        let heard = shift(&song, 44_100, channels, semitones).unwrap();
        prop_assert_eq!(heard.len(), song.len());
        prop_assert!(heard.iter().all(|s| s.is_finite()));
    }
}
