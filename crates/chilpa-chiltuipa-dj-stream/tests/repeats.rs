//! Pieces of the old song that are heard again, and how many of them a sheet may ask for.
mod common;

use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Repeat, Song};
use chilpa_chiltuipa_dj_stream::echo::{RepeatCapture, MAX_REPEATS_PER_CHANGE};
use chilpa_chiltuipa_dj_stream::{render_sheet_with_sources, validate_supported, AudioSource, RenderOptions};
use common::{goertzel_pair, rms, stereo_sine, CaptureSink, MemSource};
use core::f64::consts::PI;

#[test]
fn echo_and_drop_repeats_decay_by_062_without_bass_and_no_clipping() {
    let rate = 48_000;
    // Song A: mix of 80 Hz bass and 1000 Hz tone at loud amplitude (0.85 peak).
    let frames_a = rate as usize * 3;
    let mut a = Vec::with_capacity(frames_a * 2);
    for i in 0..frames_a {
        let t = i as f64 / f64::from(rate);
        let v = 0.45 * (2.0 * PI * 80.0 * t).sin() + 0.4 * (2.0 * PI * 1000.0 * t).sin();
        a.push(v);
        a.push(v);
    }
    let b = stereo_sine(rate, 4.0, 520.0, 0.85);

    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(4.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::EchoAndDrop,
            reason: "Echo and drop test".to_string(),
            leave: Leave { begin: 2.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 2.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![Repeat {
                from: 1.5,
                to: 2.0,
                at: 0.0,
                every: 0.5,
                times: 8,
                fade: 0.62,
                without_bass: true,
            }],
        }],
    );

    let mut out = Vec::new();
    let mut opener = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let report = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut opener).unwrap();
    assert!(report.peak <= 1.0, "peak {} exceeded full scale", report.peak);

    // Compare repeat 1 (2.0..2.5 s) vs repeat 2 (2.5..3.0 s) vs repeat 3 (3.0..3.5 s).
    let r1 = rms(&out[(rate as usize * 2 * 2 + 2000)..(rate as usize * 25 / 10 * 2 - 2000)]);
    let r2 = rms(&out[(rate as usize * 25 / 10 * 2 + 2000)..(rate as usize * 3 * 2 - 2000)]);
    let r3 = rms(&out[(rate as usize * 3 * 2 + 2000)..(rate as usize * 35 / 10 * 2 - 2000)]);
    assert!(r1 > 0.05, "first repeat should be audible, got {r1}");
    assert!(((r2 / r1) - 0.62).abs() < 0.06, "expected decay ratio ~0.62, got {}", r2 / r1);
    assert!(((r3 / r2) - 0.62).abs() < 0.06, "expected decay ratio ~0.62, got {}", r3 / r2);

    // Verify 80 Hz bass was attenuated strongly relative to 1000 Hz in repeat 1.
    let seg = &out[(rate as usize * 2 * 2 + 4000)..(rate as usize * 24 / 10 * 2)];
    let (bass_pow, tone_pow) = goertzel_pair(seg, 2, f64::from(rate), 80.0, 1000.0);
    assert!(bass_pow < tone_pow * 0.05, "expected bass cut below 190 Hz: bass={bass_pow}, tone={tone_pow}");
}

#[test]
fn overlapping_repeats_and_no_gap_before_enter() {
    let rate = 44_100;
    let a = stereo_sine(rate, 2.0, 440.0, 0.5);
    let b = stereo_sine(rate, 2.0, 880.0, 0.5);
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::EchoAndDrop,
            reason: "Overlapping repeats".to_string(),
            leave: Leave { begin: 1.5, end: 1.5, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.6, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![Repeat {
                from: 1.0,
                to: 1.5,
                at: 0.0,
                every: 0.25, // shorter than slice length (0.5 s) -> overlaps
                times: 4,
                fade: 0.62,
                without_bass: true,
            }],
        }],
    );
    let mut out = Vec::new();
    let mut opener = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let report = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut opener).unwrap();
    assert!(report.peak <= 1.0, "overlapping repeats clipped: {}", report.peak);
    // Check there is no dead gap in the 0.6 s repeat region.
    let mid = rms(&out[(rate as usize * 16 / 10 * 2)..(rate as usize * 20 / 10 * 2)]);
    assert!(mid > 0.05, "unexpected silence during overlapping echo: {mid}");
}

#[test]
fn repeat_cap_refuses_excess_entries_duration_and_span_before_capture() {
    let make_sheet = |repeats: Vec<Repeat>| {
        MixSheet::new(
            vec![
                Song { file: "a".to_string(), duration: Some(30.0), gain: 1.0 },
                Song { file: "b".to_string(), duration: Some(30.0), gain: 1.0 },
            ],
            vec![Change {
                kind: Kind::EchoAndDrop,
                reason: "cap test".to_string(),
                leave: Leave { begin: 10.0, end: 10.0, gain: vec![], music: vec![], speed: vec![] },
                enter: Enter { after: 0.5, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
                bass: None,
                repeats,
            }],
        )
    };

    // 1. Too many repeat entries on one change.
    let too_many: Vec<Repeat> = (0..=MAX_REPEATS_PER_CHANGE)
        .map(|_| Repeat { from: 9.5, to: 10.0, at: 0.0, every: 0.5, times: 1, fade: 0.6, without_bass: false })
        .collect();
    let mut called = false;
    let mut opener = |_: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        called = true;
        Ok(Box::new(MemSource::new(44_100, 2, vec![])))
    };
    let err = render_sheet_with_sources(
        &make_sheet(too_many.clone()),
        &RenderOptions::default(),
        Box::new(CaptureSink(&mut Vec::new())),
        &mut opener,
    )
    .unwrap_err();
    assert!(!called, "must refuse sheet before opening any source or capturing audio");
    assert!(err.to_string().contains("changes[0]"), "error should name change: {err}");

    // 2. Single slice too long (> 10 s).
    let long_slice = vec![Repeat { from: 0.0, to: 12.0, at: 0.0, every: 12.0, times: 1, fade: 0.5, without_bass: false }];
    let err = validate_supported(&make_sheet(long_slice)).unwrap_err();
    assert!(err.to_string().contains("changes[0]"), "{err}");

    // 3. Total captured duration across slices exceeds 20 s.
    let too_total = vec![
        Repeat { from: 0.0, to: 9.0, at: 0.0, every: 9.0, times: 1, fade: 0.5, without_bass: false },
        Repeat { from: 0.0, to: 9.0, at: 0.0, every: 9.0, times: 1, fade: 0.5, without_bass: false },
        Repeat { from: 0.0, to: 5.0, at: 0.0, every: 5.0, times: 1, fade: 0.5, without_bass: false },
    ];
    let err = validate_supported(&make_sheet(too_total)).unwrap_err();
    assert!(err.to_string().contains("changes[0]"), "{err}");

    // 4. Repeat span on change clock exceeds cap (prevents long silent disk bomb).
    let long_span = vec![Repeat { from: 9.0, to: 10.0, at: 0.0, every: 50.0, times: 5, fade: 0.5, without_bass: false }];
    let err = validate_supported(&make_sheet(long_span)).unwrap_err();
    assert!(err.to_string().contains("changes[0]"), "{err}");

    // 5. RepeatCapture::new directly enforces the same cap.
    assert!(RepeatCapture::new(2, &too_many, 44_100, 2).is_err());
}
