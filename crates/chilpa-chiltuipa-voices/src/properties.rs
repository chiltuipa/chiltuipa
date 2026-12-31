//! What has to hold for any answers of the model, any lyrics and any samples.
use crate::curve::{Curve, Found, STEP};
use crate::lyrics::{Line, Word};
use crate::sound::{Sound, RATE};
use proptest::prelude::*;

/// Any number a file could hold, broken ones too, and often one a song could have.
fn number() -> impl Strategy<Value = f64> { prop_oneof![8 => -10.0..40.0, 1 => any::<f64>()] }

fn curve() -> impl Strategy<Value = Curve> {
    // Each level for a while, as in music; a new one every 40 ms makes few lines.
    let level = prop_oneof![8 => -8.0f32..8.0, 1 => any::<f32>()];
    (proptest::collection::vec((level, 1usize..60), 0..25), 0usize..4)
        .prop_map(|(levels, rest)| {
            let answers: Vec<f32> = levels.iter().flat_map(|(v, n)| std::iter::repeat_n(*v, *n)).collect();
            Curve::from_answers(&answers, (answers.len() * 4).saturating_sub(rest))
        })
}

fn lyrics() -> impl Strategy<Value = Vec<Line>> {
    let words = proptest::collection::vec((number(), proptest::option::of(number())).prop_map(|(from, to)| Word { from, to }), 0..4);
    proptest::collection::vec((number(), proptest::option::of(number()), words).prop_map(|(from, to, words)| Line { from, to, words }), 0..12)
}

/// Lines in order, each longer than nothing and inside the song; places in their pauses, the best first.
fn holds(found: &Found, curve: &Curve) -> Result<(), TestCaseError> {
    let end = curve.values().len() as f64 * STEP + 1e-9;
    let mut before = 0.0;
    for v in &found.voices {
        prop_assert!(before <= v.from + 1e-9 && v.from < v.to && v.to <= end, "{:?}", found);
        prop_assert!((0.0..=1.0).contains(&v.certainty));
        before = v.to;
    }
    let mut best = 1.0;
    for p in &found.places {
        prop_assert!(0.0 <= p.from && p.from <= p.time && p.time <= p.to && p.to <= end, "{:?}", p);
        prop_assert!((0.0..=best).contains(&p.certainty), "{:?}", found.places);
        prop_assert!(found.voices.iter().all(|v| p.time <= v.from + 1e-9 || v.to <= p.time + 1e-9), "{:?} lies in a voice: {:?}", p, found.voices);
        best = p.certainty;
    }
    Ok(())
}

proptest! {
    #[test]
    fn any_answers_give_lines_in_order_and_places_beside_them(curve in curve()) {
        let found = curve.look();
        holds(&found, &curve)?;
        // Only lyrics part two lines that touch: from the sound alone there is always a pause between them.
        prop_assert!(found.voices.windows(2).all(|v| v[0].to < v[1].from), "{:?}", found);
    }

    #[test]
    fn any_lyrics_leave_them_so(curve in curve(), lyrics in lyrics()) {
        let (found, shift) = curve.with_lyrics(&lyrics);
        holds(&found, &curve)?;
        if let Some(shift) = shift { prop_assert!(shift.seconds.abs() <= crate::SHIFT_MOST + 1e-9 && (0.0..=1.0).contains(&shift.certainty), "{:?}", shift); }
    }

    #[test]
    fn any_samples_become_numbers(samples in proptest::collection::vec(any::<f32>(), 0..600), channels in 0usize..4, rate in prop_oneof![Just(44_100u32), Just(96_000), (70u32..600).prop_map(|r| r * 100)]) {
        if let Ok(mono) = (Sound { samples: &samples, channels, rate }).mono() {
            prop_assert!(mono.iter().all(|s| s.is_finite()));
            prop_assert!(mono.len() <= samples.len() / channels * RATE / rate as usize + 1);
        }
    }
}
