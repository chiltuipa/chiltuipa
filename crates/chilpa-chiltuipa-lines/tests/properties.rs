//! Property tests: any samples, rates, lengths, beats and words never panic, and every
//! returned line and placement respects the hard bounds.

use chilpa_chiltuipa_beats::Beat;
use chilpa_chiltuipa_lines::{
    find_lines, place_line, LineOptions, LiftedLine, PhraseScore, PlacementResult, TwoStems,
    WordTime, GAP_MAX_S, GAP_MIN_S,
};
use proptest::prelude::*;

fn any_sample() -> impl Strategy<Value = f32> {
    prop_oneof![
        (-2.0_f32..2.0_f32),
        Just(0.0_f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(1.0e30_f32),
        Just(-1.0e30_f32),
    ]
}

fn any_beat() -> impl Strategy<Value = Beat> {
    (
        prop_oneof![-10.0_f64..30.0_f64, Just(f64::NAN), Just(f64::INFINITY)],
        0_u8..12_u8,
        prop_oneof![-0.5_f64..1.5_f64, Just(f64::NAN)],
        prop_oneof![-0.5_f64..1.5_f64, Just(f64::NAN)],
    )
        .prop_map(|(time, place, certainty, place_certainty)| Beat {
            time,
            place,
            certainty,
            place_certainty,
            stretch_certainty: 0.0,
        })
}

fn any_word() -> impl Strategy<Value = WordTime> {
    (
        prop_oneof![-2.0_f64..15.0_f64, Just(f64::NAN), Just(f64::NEG_INFINITY)],
        prop_oneof![-2.0_f64..15.0_f64, Just(f64::NAN), Just(f64::INFINITY)],
    )
        .prop_map(|(from, to)| WordTime { from, to })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn find_lines_never_panics_and_keeps_bounds(
        vocal in prop::collection::vec(any_sample(), 0..4000),
        music in prop::collection::vec(any_sample(), 0..4000),
        rate in prop_oneof![8_000_u32..=48_000_u32, Just(88_200_u32), Just(96_000_u32), Just(192_000_u32), Just(768_000_u32)],
        begins_at in 0.0_f64..100.0_f64,
        beats in prop::collection::vec(any_beat(), 0..20),
        words in prop::collection::vec(any_word(), 0..10),
    ) {
        let stems = TwoStems::new(&vocal, &music, rate).with_begins_at(begins_at);
        let dur = stems.duration();
        let found = find_lines(&stems, &beats, &words).unwrap();
        let cleaned_words: Vec<WordTime> = words
            .iter()
            .filter_map(|w| {
                if !w.from.is_finite() || !w.to.is_finite() {
                    return None;
                }
                let f = (w.from - begins_at).clamp(0.0, dur);
                let t = (w.to - begins_at).clamp(0.0, dur);
                (t > f).then_some(WordTime { from: begins_at + f, to: begins_at + t })
            })
            .collect();

        for line in &found.lines {
            prop_assert!(line.from.is_finite() && line.to.is_finite());
            prop_assert!(line.from >= begins_at - 1e-9);
            prop_assert!(line.to >= line.from);
            prop_assert!(line.to <= begins_at + dur + 1e-9);
            prop_assert!(line.duration() <= dur + 1e-9);
            prop_assert!(line.confidence.is_finite() && (0.0..=1.0).contains(&line.confidence));
            for w in &cleaned_words {
                prop_assert!(!(line.from > w.from + 1e-9 && line.from < w.to - 1e-9));
                prop_assert!(!(line.to > w.from + 1e-9 && line.to < w.to - 1e-9));
            }
        }
    }

    #[test]
    fn place_line_never_panics_and_honours_gap_and_key_limits(
        src_v in prop::collection::vec(any_sample(), 0..2000),
        src_m in prop::collection::vec(any_sample(), 0..2000),
        next_v in prop::collection::vec(any_sample(), 0..2000),
        next_m in prop::collection::vec(any_sample(), 0..2000),
        rate in prop_oneof![Just(8_000_u32), Just(16_000_u32), Just(44_100_u32)],
        from_frac in 0.0_f64..1.0_f64,
        len_frac in 0.0_f64..1.0_f64,
        src_beats in prop::collection::vec(any_beat(), 0..12),
        next_beats in prop::collection::vec(any_beat(), 0..12),
        next_words in prop::collection::vec(any_word(), 0..6),
    ) {
        let src = TwoStems::new(&src_v, &src_m, rate);
        let next = TwoStems::new(&next_v, &next_m, rate);
        let from = from_frac * src.duration();
        let to = (from + len_frac * src.duration()).min(src.duration());
        let line = LiftedLine {
            from,
            to,
            confidence: 0.7,
            is_hook: false,
            hook_score: 0.0,
            score: PhraseScore::default(),
            vocal_surety: 0.8,
            tags: Vec::new(),
            reason: String::new(),
        };
        if let PlacementResult::Fit(p) = place_line(&line, &src, &src_beats, &next, &next_beats, &next_words).unwrap() {
            prop_assert!(p.at.is_finite() && p.ends_at.is_finite());
            prop_assert!(p.at >= -1e-9 && p.ends_at >= p.at);
            prop_assert!(p.ends_at <= next.duration() + 1e-6);
            prop_assert!((-1..=1).contains(&p.key_shift));
            if let Some(gap) = p.gap_before_next_singer {
                prop_assert!((GAP_MIN_S - 1e-6..=GAP_MAX_S + 1e-6).contains(&gap));
            }
        }
    }

    #[test]
    fn invalid_rates_and_offsets_return_err(
        rate in prop_oneof![0_u32..8_000_u32, 768_001_u32..1_000_000_u32],
    ) {
        let stems = TwoStems::new(&[0.0; 16], &[0.0; 16], rate);
        prop_assert!(find_lines(&stems, &[], &[]).is_err());
        let bad_off = TwoStems::new(&[0.0; 16], &[0.0; 16], 16_000).with_begins_at(-1.0);
        prop_assert!(find_lines(&bad_off, &[], &[]).is_err());
        let nan_off = TwoStems::new(&[0.0; 16], &[0.0; 16], 16_000).with_begins_at(f64::NAN);
        prop_assert!(find_lines(&nan_off, &[], &[]).is_err());
        let _ = LineOptions::default();
    }
}
