//! What is heard from one song to the next: each kind of change, its gains, its bass and the sheets that are refused.
mod common;

use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Point, Repeat, Song};
use chilpa_chiltuipa_dj_stream::{
    render_pass, render_sheet_with_sources, validate_supported, AudioSource, Error, RenderOptions,
};
use common::{max_step, stereo_sine, synth_song, CaptureSink, MemSource};

#[test]
fn joined_and_single_pass_are_bit_for_bit_identical() {
    let rate = 48_000;
    let a = stereo_sine(rate, 2.0, 440.0, 0.4);
    let b = stereo_sine(rate, 2.0, 660.0, 0.3);

    // Single-song pass at gain 1.0 and matching rate is bit-identical.
    let mut out = Vec::new();
    let report = render_pass(Box::new(MemSource::new(rate, 2, a.clone())), None, 1.0, Box::new(CaptureSink(&mut out))).unwrap();
    assert_eq!(report.total_frames, (a.len() / 2) as u64);
    assert_eq!(out, a, "single-song pass must be bit-identical");

    // Two joined album songs at gain 1.0 are concatenated bit-for-bit with zero gap.
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Joined,
            reason: "Same album".to_string(),
            leave: Leave { begin: 2.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut joined = Vec::new();
    let mut opener = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut joined)), &mut opener).unwrap();
    let mut expected = a;
    expected.extend_from_slice(&b);
    assert_eq!(joined, expected, "joined songs must match record sample for sample");
}

#[test]
fn clean_cut_and_last_hit_and_crossfade_no_clipping() {
    let rate = 44_100;
    let a = synth_song(rate, 5.0, 120.0, 220.0, 0.9);
    let b = synth_song(rate, 5.0, 120.0, 330.0, 0.9);

    // Clean cut on bar line (2.0 s).
    let cut_sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(5.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(5.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::CleanCut,
            reason: "First beat of bar".to_string(),
            leave: Leave { begin: 2.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut cut_out = Vec::new();
    let mut opener = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&cut_sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut cut_out)), &mut opener).unwrap();
    let cut_frame = rate as usize * 2 * 2;
    assert_eq!(&cut_out[..cut_frame], &a[..cut_frame]);
    assert_eq!(&cut_out[cut_frame..cut_frame + 100], &b[..100]);

    // Last hit with short 0.5 s overlap and bass handover (< SHORTEST_SECONDS).
    let hit_sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(5.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(5.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::LastHit,
            reason: "Next starts on last hit".to_string(),
            leave: Leave { begin: 4.5, end: 5.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.25),
            repeats: vec![],
        }],
    );
    let mut hit_out = Vec::new();
    let mut opener2 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let hit_rep = render_sheet_with_sources(&hit_sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut hit_out)), &mut opener2).unwrap();
    assert!(hit_rep.peak <= 1.0);
    assert!(!hit_rep.changes[0].used_mixer_crossfade);

    // 2.0 s crossfade routes straight through chilpa-chiltuipa-mixer::Mixer::crossfade.
    let fade_sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(5.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(5.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "Short fade without sure beat".to_string(),
            leave: Leave { begin: 3.0, end: 5.0, gain: vec![Point { at: 2.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(1.0),
            repeats: vec![],
        }],
    );
    let mut fade_out = Vec::new();
    let mut opener3 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let fade_rep = render_sheet_with_sources(&fade_sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut fade_out)), &mut opener3).unwrap();
    assert!(fade_rep.peak <= 1.0);
    assert!(fade_rep.changes[0].used_mixer_crossfade);
}

#[test]
fn unsupported_music_and_speed_hooks_are_refused_clearly() {
    let base = || {
        MixSheet::new(
            vec![Song::new("a"), Song::new("b")],
            vec![Change {
                kind: Kind::CleanCut,
                reason: "test".to_string(),
                leave: Leave { begin: 1.0, end: 1.0, gain: vec![], music: vec![], speed: vec![] },
                enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
                bass: None,
                repeats: vec![],
            }],
        )
    };
    let mut s1 = base();
    s1.changes[0].leave.music = vec![Point { at: 0.0, value: 0.0 }];
    assert!(matches!(validate_supported(&s1), Err(Error::Unsupported { change: 0, field: "leave.music", .. })));

    let mut s2 = base();
    s2.changes[0].enter.speed = vec![Point { at: 0.0, value: 1.04 }];
    assert!(matches!(validate_supported(&s2), Err(Error::Unsupported { change: 0, field: "enter.speed", .. })));
}

#[test]
fn bass_crossover_on_change_clock_has_no_click_at_either_end() {
    let rate = 44_100;
    let a = stereo_sine(rate, 4.0, 100.0, 0.5);
    let b = stereo_sine(rate, 4.0, 100.0, 0.5);

    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(4.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::LastHit,
            reason: "bass blend test".to_string(),
            leave: Leave { begin: 2.0, end: 2.5, gain: vec![Point { at: 0.5, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.25),
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    assert!(!rep.changes[0].used_mixer_crossfade);
    // Normal step for 100 Hz at 0.5 amp is ~0.007; without edge blending the end jumped up to ~0.72.
    let start_step = max_step(&out, 2, rate as usize * 2 - 16, rate as usize * 2 + 16);
    let end_frame = rate as usize * 25 / 10;
    let end_step = max_step(&out, 2, end_frame - 16, end_frame + 16);
    assert!(start_step < 0.015, "click at start of bass change: {start_step}");
    assert!(end_step < 0.015, "click at end of bass change: {end_step}");

    // Also test a 1.0 s overlap with bass handover and a slow fade-in/fade-out on the change clock.
    let sheet_long = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(4.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "long bass blend test".to_string(),
            leave: Leave { begin: 1.5, end: 2.5, gain: vec![Point { at: 1.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![Point { at: 0.0, value: 0.0 }, Point { at: 1.0, value: 1.0 }], music: vec![], speed: vec![] },
            bass: Some(0.5),
            repeats: vec![],
        }],
    );
    let mut out_long = Vec::new();
    let mut op_long = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep_long = render_sheet_with_sources(&sheet_long, &RenderOptions::default(), Box::new(CaptureSink(&mut out_long)), &mut op_long).unwrap();
    assert!(!rep_long.changes[0].used_mixer_crossfade);
    let s2 = max_step(&out_long, 2, rate as usize * 15 / 10 - 16, rate as usize * 15 / 10 + 16);
    let e2 = max_step(&out_long, 2, rate as usize * 25 / 10 - 16, rate as usize * 25 / 10 + 16);
    assert!(s2 < 0.015, "click at start of 1 s bass change: {s2}");
    assert!(e2 < 0.015, "click at end of 1 s bass change: {e2}");
}

#[test]
fn mixer_crossfade_respects_song_gain_and_plain_overlap_without_bass_or_gain() {
    let rate = 44_100;
    let a = stereo_sine(rate, 4.0, 220.0, 0.4);
    let b = stereo_sine(rate, 4.0, 330.0, 0.4);

    // 1. Fade from song A at gain 0.5 has no jump at the start of the crossfade.
    let gain_sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 0.5 },
            Song { file: "b".to_string(), duration: Some(4.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "gain continuity".to_string(),
            leave: Leave { begin: 2.0, end: 4.0, gain: vec![Point { at: 2.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(1.0),
            repeats: vec![],
        }],
    );
    let mut out_gain = Vec::new();
    let mut op1 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep_gain = render_sheet_with_sources(&gain_sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out_gain)), &mut op1).unwrap();
    assert!(rep_gain.changes[0].used_mixer_crossfade);
    // Normal step for 220 Hz at 0.2 amp is ~0.0063; jumping to gain 1.0 would create a big step.
    let start_step = max_step(&out_gain, 2, rate as usize * 2 - 4, rate as usize * 2 + 8);
    assert!(start_step < 0.02, "gain jumped at crossfade start: {start_step}");

    // 2. 2 s overlap without gain points and without bass is the exact plain sum of both songs.
    let sum_sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(4.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::LastHit,
            reason: "plain sum".to_string(),
            leave: Leave { begin: 2.0, end: 4.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out_sum = Vec::new();
    let mut op2 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep_sum = render_sheet_with_sources(&sum_sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out_sum)), &mut op2).unwrap();
    assert!(!rep_sum.changes[0].used_mixer_crossfade, "plain overlap must not route to Mixer::crossfade");
    let ov_start = rate as usize * 2 * 2;
    let ov_len = rate as usize * 2 * 2;
    for i in 0..ov_len {
        let want = a[ov_start + i] + b[i];
        assert!((out_sum[ov_start + i] - want).abs() < 1e-12, "sample {i} differs: got {}, want {want}", out_sum[ov_start + i]);
    }
}

#[test]
fn clean_cut_with_bass_at_end_has_no_click() {
    let rate = 44_100;
    // Song A is silent in bass (high tone only) so any step at end comes purely from Song B's
    // bass crossover blend; Song B is a 100 Hz sine at 0.5 peak (normal step ~0.007).
    let a = stereo_sine(rate, 2.0, 1000.0, 0.0);
    let b = stereo_sine(rate, 2.0, 100.0, 0.5);
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::CleanCut,
            reason: "clean_cut with bass at end".to_string(),
            leave: Leave { begin: 1.0, end: 1.5, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.5),
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    let end_frame = rate as usize * 15 / 10;
    let step = max_step(&out, 2, end_frame - 16, end_frame + 16);
    assert!(step < 0.015, "click at end of clean_cut with bass == length: {step}");

    // Also test a clean_cut with bass 20 ms before the end (< 50 ms).
    let sheet_near = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::CleanCut,
            reason: "bass near end".to_string(),
            leave: Leave { begin: 1.0, end: 1.5, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.48),
            repeats: vec![],
        }],
    );
    let mut out_near = Vec::new();
    let mut op2 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&sheet_near, &RenderOptions::default(), Box::new(CaptureSink(&mut out_near)), &mut op2).unwrap();
    let step_near = max_step(&out_near, 2, end_frame - 16, end_frame + 16);
    assert!(step_near < 0.015, "click at end of clean_cut with bass 20 ms from end: {step_near}");
}

#[test]
fn format_spec_sentences_with_short_tones() {
    let rate = 44_100;
    let dc_a = vec![0.5_f64; rate as usize * 3 * 2];
    let dc_b = vec![0.5_f64; rate as usize * 3 * 2];

    // 1. `enter.gain` extending past `leave.end` continues the change until `enter.gain`'s last point.
    let s_enter_long = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "enter.gain runs past leave.end".to_string(),
            leave: Leave { begin: 1.0, end: 1.2, gain: vec![Point { at: 0.2, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter {
                after: 0.0,
                from: 0.0,
                gain: vec![Point { at: 0.0, value: 0.0 }, Point { at: 1.0, value: 1.0 }],
                music: vec![],
                speed: vec![],
            },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out1 = Vec::new();
    let mut op1 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { dc_a.clone() } else { dc_b.clone() })))
    };
    render_sheet_with_sources(&s_enter_long, &RenderOptions::default(), Box::new(CaptureSink(&mut out1)), &mut op1).unwrap();
    // At t = 0.5 s (1.5 s into output), old is gone and new must be at 0.5 * 0.5 = 0.25 (NOT jumped to 0.5!).
    let mid_f = (rate as usize * 15 / 10) * 2;
    assert!((out1[mid_f] - 0.25).abs() < 0.01, "expected 0.25 mid-ramp, got {}", out1[mid_f]);
    let at_end_f = (rate as usize * 2) * 2;
    assert!((out1[at_end_f] - 0.5).abs() < 0.01, "expected 0.5 at end of ramp, got {}", out1[at_end_f]);

    // 2. `enter.gain` fast-path with leave.begin == leave.end and enter.after == 0 still ramps.
    let s_cut_ramp = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::CleanCut,
            reason: "cut then ramp in".to_string(),
            leave: Leave { begin: 1.0, end: 1.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter {
                after: 0.0,
                from: 0.0,
                gain: vec![Point { at: 0.0, value: 0.2 }, Point { at: 1.0, value: 1.0 }],
                music: vec![],
                speed: vec![],
            },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out2 = Vec::new();
    let mut op2 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { dc_a.clone() } else { dc_b.clone() })))
    };
    render_sheet_with_sources(&s_cut_ramp, &RenderOptions::default(), Box::new(CaptureSink(&mut out2)), &mut op2).unwrap();
    let start_b = rate as usize * 2;
    let mid_b = (rate as usize * 15 / 10) * 2;
    assert!((out2[start_b] - 0.1).abs() < 0.01, "expected 0.1 at start of ramp, got {}", out2[start_b]);
    assert!((out2[mid_b] - 0.3).abs() < 0.01, "expected 0.3 at mid ramp, got {}", out2[mid_b]);

    // 3. `leave.gain` after a previous change ending at 0.8 starts from 0.8 and multiplies by
    //    `song.gain` only (0.8 * 0.5 = 0.4, NOT 0.8 * 0.8 * 0.5 = 0.32).
    let dc_c = vec![0.5_f64; rate as usize * 3 * 2];
    let s_held = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 0.5 },
            Song { file: "c".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![
            Change {
                kind: Kind::CleanCut,
                reason: "set held gain 0.8".to_string(),
                leave: Leave { begin: 1.0, end: 1.0, gain: vec![], music: vec![], speed: vec![] },
                enter: Enter { after: 0.0, from: 0.0, gain: vec![Point { at: 0.0, value: 0.8 }], music: vec![], speed: vec![] },
                bass: None,
                repeats: vec![],
            },
            Change {
                kind: Kind::Fade,
                reason: "keep 0.8 of song gain 0.5".to_string(),
                leave: Leave {
                    begin: 1.0,
                    end: 2.0,
                    gain: vec![Point { at: 0.5, value: 0.8 }, Point { at: 1.0, value: 0.4 }],
                    music: vec![],
                    speed: vec![],
                },
                enter: Enter { after: 1.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
                bass: None,
                repeats: vec![],
            },
        ],
    );
    let mut out3 = Vec::new();
    let mut op3 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        let data = match idx {
            0 => dc_a.clone(),
            1 => dc_b.clone(),
            _ => dc_c.clone(),
        };
        Ok(Box::new(MemSource::new(rate, 2, data)))
    };
    render_sheet_with_sources(&s_held, &RenderOptions::default(), Box::new(CaptureSink(&mut out3)), &mut op3).unwrap();
    // Song B solo (0.5 * 0.8 * 0.5 = 0.2), at change 1 t=0.5 (0.5 * 0.8 * 0.5 = 0.2, NOT 0.16!),
    // at change 1 t=0.99 (0.5 * 0.4 * 0.5 = 0.1).
    let b_alone = (rate as usize * 15 / 10) * 2;
    let c1_mid = (rate as usize * 25 / 10) * 2;
    let c1_end = (rate as usize * 30 / 10 - 10) * 2;
    assert!((out3[b_alone] - 0.2).abs() < 1e-6, "song B solo expected 0.2, got {}", out3[b_alone]);
    assert!((out3[c1_mid] - 0.2).abs() < 1e-6, "leave.gain 0.8 * song.gain 0.5 expected 0.2, got {}", out3[c1_mid]);
    assert!((out3[c1_end] - 0.1).abs() < 1e-3, "leave.gain 0.4 * song.gain 0.5 expected 0.1, got {}", out3[c1_end]);

    // 4. Whole song whose `leave.end` equals file end with `enter.after` at that same moment
    //    is NOT treated as broken off (no 25 ms early crossfade).
    let a_whole = vec![0.4_f64; rate as usize * 2 * 2];
    let b_whole = vec![-0.4_f64; rate as usize * 2 * 2];
    let s_exact_end = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "exact end == enter.after".to_string(),
            leave: Leave { begin: 1.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 1.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out4 = Vec::new();
    let mut op4 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a_whole.clone() } else { b_whole.clone() })))
    };
    let rep4 = render_sheet_with_sources(&s_exact_end, &RenderOptions::default(), Box::new(CaptureSink(&mut out4)), &mut op4).unwrap();
    assert!(!rep4.changes[0].fallback_early);
    assert_eq!(out4.len(), a_whole.len() + b_whole.len(), "no overlap should occur at exact end");
    let last_a = (rate as usize * 2 - 1) * 2;
    let first_b = (rate as usize * 2) * 2;
    assert!((out4[last_a] - 0.4).abs() < 1e-12, "last sample of A was altered: {}", out4[last_a]);
    assert!((out4[first_b] - (-0.4)).abs() < 1e-12, "first sample of B started early: {}", out4[first_b]);

    // 5. `enter.gain` with first point after `enter.after` holds that first point from `enter.after`.
    let s_delayed_pt = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "first enter point after enter.after".to_string(),
            leave: Leave { begin: 1.0, end: 1.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter {
                after: 0.0,
                from: 0.0,
                gain: vec![Point { at: 0.5, value: 0.6 }, Point { at: 1.0, value: 1.0 }],
                music: vec![],
                speed: vec![],
            },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out5 = Vec::new();
    let mut op5 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { dc_a.clone() } else { dc_b.clone() })))
    };
    render_sheet_with_sources(&s_delayed_pt, &RenderOptions::default(), Box::new(CaptureSink(&mut out5)), &mut op5).unwrap();
    let b_early = (rate as usize * 12 / 10) * 2;
    assert!((out5[b_early] - 0.3).abs() < 1e-6, "expected held first point 0.3, got {}", out5[b_early]);

    // 6. Repeat captured well before `leave.begin` still plays (at effective gain `old_curve * old_song`).
    let a_rep = vec![0.4_f64; rate as usize * 6 * 2];
    let b_rep = vec![0.0_f64; rate as usize * 2 * 2];
    let s_early_rep = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(6.0), gain: 0.5 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::EchoAndDrop,
            reason: "early repeat slice".to_string(),
            leave: Leave { begin: 5.0, end: 5.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.5, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![Repeat {
                from: 0.5,
                to: 1.0,
                at: 0.0,
                every: 0.5,
                times: 2,
                fade: 0.5,
                without_bass: false,
            }],
        }],
    );
    let mut out6 = Vec::new();
    let mut op6 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a_rep.clone() } else { b_rep.clone() })))
    };
    render_sheet_with_sources(&s_early_rep, &RenderOptions::default(), Box::new(CaptureSink(&mut out6)), &mut op6).unwrap();
    // First repeat at t = 5.25 s should have amplitude 0.4 * 0.5 * 0.5 = 0.1.
    let rep1 = (rate as usize * 525 / 100) * 2;
    assert!((out6[rep1] - 0.1).abs() < 0.01, "expected early repeat sample 0.1, got {}", out6[rep1]);
}

#[test]
fn peak_guard_releases_smoothly_after_loud_overlap_ends() {
    let rate = 44_100u32;
    // Two loud DC-like blocks overlapping right up to a hard cut at t = 1.5 s:
    // sum during overlap is 0.8 + 0.8 = 1.6, so guard drops to 0.625.
    // When song A stops at t = 1.5 s, song B must NOT jump from 0.5 (0.8 * 0.625) to 0.8 in one sample.
    let a = vec![0.8_f64; (rate as usize * 15 / 10) * 2];
    let b = vec![0.8_f64; rate as usize * 3 * 2];
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(1.5), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "loud overlap ending at hard cut".to_string(),
            leave: Leave { begin: 1.0, end: 1.5, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    let cut = rate as usize * 15 / 10;
    // First solo sample of B right after the cut must stay near 0.5 (held down by carried guard), not jump to 0.8.
    let first_alone = out[cut * 2];
    assert!(first_alone < 0.6, "expected carried peak guard to hold level down at cut, got {first_alone}");
    // Step right across the cut into solo playback must be tiny (linear release over 0.2 s).
    let step_at_cut = (out[cut * 2] - out[(cut + 1) * 2]).abs();
    assert!(step_at_cut < 0.01, "expected smooth guard release across cut boundary, got step {step_at_cut}");
    // After 0.2 s of solo playback, B is back at full level 0.8.
    let settled = out[(cut + rate as usize / 4) * 2];
    assert!((settled - 0.8).abs() < 1e-6, "expected guard to finish releasing to 0.8, got {settled}");
}

#[test]
fn hard_cut_has_no_frame_of_silence_or_of_both_songs() {
    let rate = 44_100u32;
    let frame = |seconds: f64| (seconds * f64::from(rate)).round() as i64;
    let a = vec![0.5_f64; rate as usize * 3 * 2];
    let b = vec![-0.25_f64; rate as usize * 3 * 2];
    // The places of the old song round to one frame less, then to one frame more than `enter.after` does.
    for (begin, end, after, off) in [(1.006, 2.012, 1.006, -1), (1.0, 2.005, 1.005, 1)] {
        assert_eq!(frame(end) - frame(begin) - frame(after), off, "these times prove nothing");
        let sheet = MixSheet::new(
            vec![
                Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
                Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
            ],
            vec![Change {
                kind: Kind::CleanCut,
                reason: "hard cut after a while".to_string(),
                leave: Leave { begin, end, gain: vec![], music: vec![], speed: vec![] },
                enter: Enter { after, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
                bass: None,
                repeats: vec![],
            }],
        );
        let mut out = Vec::new();
        let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
            Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
        };
        render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
        let cut = frame(end) as usize * 2;
        assert_eq!(out.len(), cut + b.len(), "cut at {end} s");
        assert_eq!(out[..cut].iter().position(|s| *s != 0.5), None, "only song A before {end} s");
        assert_eq!(out[cut..].iter().position(|s| *s != -0.25), None, "only song B from {end} s");
    }
}
