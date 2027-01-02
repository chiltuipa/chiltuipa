//! Whatever the samples are, the answer is well formed and nothing panics.
use chilpa_chiltuipa_beats::{look, BEATS_LEAST, CERTAIN_LEAST, CERTAIN_MOST, CERTAIN_MOST_STRETCH};
use proptest::prelude::*;

/// Short bursts at any distance, now and then a sample that is no number or far too loud.
fn piece() -> impl Strategy<Value = Vec<f32>> {
    let burst = (1usize..4000, -1.0f32..1.0, prop_oneof![8 => Just(None), 1 => Just(Some(f32::NAN)), 1 => Just(Some(f32::MAX))]);
    proptest::collection::vec(burst, 0..40).prop_map(|bursts| {
        let mut samples = Vec::new();
        for (length, level, odd) in bursts {
            samples.extend((0..length).map(|i| level * (-(i as f32) / 200.0).exp() * if i % 3 == 0 { 1.0 } else { -0.5 }));
            samples.extend(odd);
        }
        samples
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn any_piece_gives_an_answer_in_order(samples in piece(), rate in 8_000u32..50_000, begins_at in 0.0f64..600.0) {
        let found = look(&samples, rate, begins_at).unwrap();
        let end = begins_at + samples.len() as f64 / f64::from(rate) + 1e-6;
        prop_assert!(found.beats.is_empty() || found.beats.len() >= BEATS_LEAST);
        prop_assert!(found.beats.windows(2).all(|w| w[0].time < w[1].time));
        for beat in &found.beats {
            prop_assert!(beat.time >= begins_at && beat.time <= end, "{beat:?}");
            prop_assert!((CERTAIN_LEAST..=CERTAIN_MOST).contains(&beat.certainty), "{beat:?}");
            prop_assert!(beat.place <= 4 && (beat.place == 0) == (beat.place_certainty == 0.0), "{beat:?}");
            prop_assert!((0.0..=beat.certainty).contains(&beat.place_certainty), "{beat:?}");
            prop_assert!((0.0..=CERTAIN_MOST_STRETCH).contains(&beat.stretch_certainty), "{beat:?}");
        }
        for phrase in &found.phrases {
            prop_assert!(found.beats.iter().any(|b| b.time == phrase.time && b.place == 1), "{phrase:?}");
            prop_assert!([4, 8, 16].contains(&phrase.bars) && phrase.certainty <= CERTAIN_MOST);
        }
        prop_assert!(found.notes.windows(2).all(|w| w[0].to == w[1].from));
        prop_assert!(found.notes.iter().all(|n| n.from < n.to && n.strength.iter().all(|s| (0.0..=1.0).contains(s))));
    }
}
