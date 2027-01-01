//! Any file and any sound: an answer or an error, never a panic.
use chilpa_chiltuipa_dj_judge::{blind::Listener, judge, wav, Hint, Take};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn any_bytes_are_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..400), cut in 0usize..400) {
        let _ = wav::read(&bytes);
        // Behind a good beginning too, where more of the reader is reached.
        let mut file = wav::write(&Take::new(8_000, 1, vec![0.5; 20]).unwrap());
        for (at, b) in bytes.iter().enumerate().take(cut) { if let Some(f) = file.get_mut(12 + at * 3) { *f = *b; } }
        let _ = wav::read(&file);
        file.truncate(cut);
        let _ = wav::read(&file);
    }

    #[test]
    fn samples_come_back_as_they_were(samples in prop::collection::vec(-1.0f32..1.0, 0..200), stereo: bool) {
        let take = Take::new(44_100, if stereo { 2 } else { 1 }, samples).unwrap();
        prop_assert_eq!(&wav::read(&wav::write(&take)).unwrap(), &take);
        let short = wav::read(&wav::write_16(&take)).unwrap();
        for (a, b) in short.samples().iter().zip(take.samples()) { prop_assert!((a - b).abs() < 1e-4); }
    }

    #[test]
    fn any_text_is_a_sheet_or_a_result_or_none(text in "\\PC{0,200}") {
        let _ = Hint::from_sheet(&text, None);
        let _ = Listener::read(&text);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn any_sound_is_judged_or_refused(
        seed in any::<u32>(), gain in prop::sample::select(vec![0.0f32, 1e-6, 0.3, 1.0, 50.0, f32::MAX]),
        seconds in 1usize..14, silent_from in 0usize..14, channels in 1usize..3, shift in 0usize..3,
    ) {
        const RATE: usize = 8_000;
        let mut x = seed;
        let song: Vec<f32> = (0..seconds * RATE * channels).map(|i| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if i > silent_from * RATE { 0.0 } else { gain * (x as i32 as f32 / 2_147_483_648.0) }
        }).collect();
        let take = |samples: &[f32]| Take::new(RATE as u32, channels, samples.to_vec()).unwrap();
        // The change is the song itself, or a later piece of it.
        let change = take(&song[(shift * RATE * channels).min(song.len())..]);
        if let Ok(verdict) = judge(&change, &take(&song), &take(&song), None) {
            for line in &verdict.lines { prop_assert!(line.figure.is_none_or(f64::is_finite), "{}", verdict); }
        }
    }
}
