//! Property tests for resampling, loudness metering, and channel normalization.
use chilpa_chiltuipa_dj::{LOUDEST, SILENCE};
use chilpa_chiltuipa_dj_stream::{normalize_channels, Meter, Resampler};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn resampler_produces_finite_bounded_length(
        in_rate in prop_oneof![Just(22_050u32), Just(44_100u32), Just(48_000u32), Just(96_000u32)],
        out_rate in prop_oneof![Just(22_050u32), Just(44_100u32), Just(48_000u32), Just(96_000u32)],
        channels in 1usize..=2,
        frames in 64usize..2048,
        chunk in 16usize..512,
    ) {
        let input: Vec<f64> = (0..frames * channels).map(|i| ((i as f64) * 0.1).sin() * 0.5).collect();
        let mut rs = Resampler::new(in_rate, out_rate, channels);
        let mut out = Vec::new();
        for c in input.chunks(chunk * channels) {
            rs.process(c, &mut out);
        }
        rs.flush(&mut out);
        let expected = ((frames as u128 * u128::from(out_rate)) + u128::from(in_rate) / 2) / u128::from(in_rate);
        let got = (out.len() / channels) as i128;
        prop_assert!((got - expected as i128).abs() <= 1, "in={in_rate} out={out_rate} frames={frames} got={got} expected={expected}");
        prop_assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn loudness_meter_always_in_format_bounds(
        rate in prop_oneof![Just(16_000u32), Just(44_100u32), Just(48_000u32)],
        samples in prop::collection::vec(-1.0f64..=1.0, 0..8000),
    ) {
        let even = samples.len() - samples.len() % 2;
        let mut m = Meter::new(rate, 2);
        m.push_interleaved(&samples[..even]);
        let r = m.finish();
        prop_assert!(r.integrated_lufs.is_finite());
        prop_assert!(r.integrated_lufs >= SILENCE && r.integrated_lufs <= LOUDEST);
        prop_assert!(r.level.iter().all(|v| v.is_finite() && *v >= SILENCE && *v <= LOUDEST));
    }

    #[test]
    fn channel_normalization_never_amplifies_above_unit_peak(
        in_ch in 1usize..=8,
        out_ch in 1usize..=2,
        frame in prop::collection::vec(-1.0f64..=1.0, 8),
    ) {
        let mut out = Vec::new();
        normalize_channels(&frame[..in_ch], in_ch, out_ch, &mut out);
        prop_assert_eq!(out.len(), out_ch);
        prop_assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.000_001));
    }
}
