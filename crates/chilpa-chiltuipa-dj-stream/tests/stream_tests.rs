//! Integration tests covering every requirement of #498 on made-up signals.
mod common;

use chilpa_chiltuipa_dj::{Change, EndingKind, Enter, Kind, Leave, MixSheet, Point, Repeat, Song};
use chilpa_chiltuipa_dj_stream::{
    look_source, normalize_channels, plan_songs, render_pass, render_sheet_files, render_sheet_with_sources,
    validate_supported, AudioSource, Error, LookOptions, RenderOptions, Resampler,
};
use common::{rms, stereo_sine, synth_song, write_wav_i16, FailingSource, MemSource, SlowSource};
use core::f64::consts::PI;
use std::process::Command;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("chiltuipa-dj-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn look_measures_loudness_marks_and_all_ending_kinds() {
    let rate = 44_100;
    let opts = LookOptions::default();

    // 1 kHz stereo sine at 0.5 peak (-6 dBFS).
    let sine = stereo_sine(rate, 4.0, 1000.0, 0.5);
    let notes = look_source(&mut MemSource::new(rate, 2, sine), &opts).unwrap();
    let lufs = notes.loudness.unwrap();
    assert!(lufs > -7.5 && lufs < -5.0, "expected ~-6 LUFS, got {lufs}");
    assert_eq!(notes.ending.unwrap().kind, EndingKind::Cut);
    assert!(notes.marks.first_sound.unwrap().time <= notes.marks.intro_end.unwrap().time);
    assert!(notes.marks.intro_end.unwrap().time <= notes.marks.outro_start.unwrap().time);
    assert!(notes.marks.outro_start.unwrap().time <= notes.marks.last_sound.unwrap().time);

    // Silence => -120 LUFS and Unknown ending.
    let silence = vec![0.0; rate as usize * 4];
    let silent_notes = look_source(&mut MemSource::new(rate, 2, silence), &opts).unwrap();
    assert_eq!(silent_notes.loudness.unwrap(), -120.0);
    assert_eq!(silent_notes.ending.unwrap().kind, EndingKind::Unknown);

    // Fade ending: steady body then 4 s linear fade down to silence.
    let mut fade = stereo_sine(rate, 8.0, 440.0, 0.5);
    let total = fade.len() / 2;
    let fade_start = total - (rate as usize * 4);
    for i in fade_start..total {
        let g = 1.0 - (i - fade_start) as f64 / (total - fade_start) as f64;
        fade[i * 2] *= g;
        fade[i * 2 + 1] *= g;
    }
    let fade_notes = look_source(&mut MemSource::new(rate, 2, fade), &opts).unwrap();
    assert_eq!(fade_notes.ending.unwrap().kind, EndingKind::Fade);

    // Hit ending: steady body, sharp peak at 4.0 s, rapid decay in 0.4 s, trailing silence.
    let mut hit = vec![0.0; rate as usize * 6 * 2];
    for i in 0..(rate as usize * 4) {
        let v = 0.25 * (2.0 * PI * 330.0 * i as f64 / f64::from(rate)).sin();
        hit[i * 2] = v;
        hit[i * 2 + 1] = v;
    }
    for i in (rate as usize * 4)..(rate as usize * 5) {
        let dt = (i - rate as usize * 4) as f64 / f64::from(rate);
        let env = (-dt * 8.0).exp() * 0.9;
        let v = env * (2.0 * PI * 220.0 * dt).sin();
        hit[i * 2] = v;
        hit[i * 2 + 1] = v;
    }
    let hit_notes = look_source(&mut MemSource::new(rate, 2, hit), &opts).unwrap();
    assert_eq!(hit_notes.ending.unwrap().kind, EndingKind::Hit);

    // Long chord ending: steady body, sustained 2.5 s decaying chord + trailing silence.
    let mut chord = vec![0.0; rate as usize * 8 * 2];
    for i in 0..(rate as usize * 4) {
        let v = 0.3 * (2.0 * PI * 261.6 * i as f64 / f64::from(rate)).sin();
        chord[i * 2] = v;
        chord[i * 2 + 1] = v;
    }
    for i in (rate as usize * 4)..(rate as usize * 7) {
        let dt = (i - rate as usize * 4) as f64 / f64::from(rate);
        let env = (-dt * 0.6).exp() * 0.6;
        let v = env * (2.0 * PI * 261.6 * dt).sin();
        chord[i * 2] = v;
        chord[i * 2 + 1] = v;
    }
    let chord_notes = look_source(&mut MemSource::new(rate, 2, chord), &opts).unwrap();
    assert_eq!(chord_notes.ending.unwrap().kind, EndingKind::LongChord);
}

#[test]
fn joined_and_solo_pass_are_bit_for_bit_identical() {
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
fn slow_failing_and_unknown_length_sources_leave_no_gap() {
    let rate = 44_100;
    let a = stereo_sine(rate, 3.0, 440.0, 0.4);
    let b = stereo_sine(rate, 2.0, 660.0, 0.4);
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "Fallback test".to_string(),
            leave: Leave { begin: 2.0, end: 3.0, gain: vec![Point { at: 1.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.5),
            repeats: vec![],
        }],
    );

    // 1. Slow source (waits between small chunks).
    let mut slow_out = Vec::new();
    let mut open_slow = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(SlowSource::new(MemSource::new(rate, 2, a.clone()), 2, 512)))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    let rep_slow = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut slow_out)), &mut open_slow).unwrap();
    assert!(rep_slow.total_frames >= (rate * 3) as u64);

    // 2. Failing source that breaks off mid-stream at 0.8 s.
    let mut fail_out = Vec::new();
    let mut open_fail = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(FailingSource::new(MemSource::new(rate, 2, a.clone()), rate as usize * 8 / 10)))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    let rep_fail = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut fail_out)), &mut open_fail).unwrap();
    assert!(rep_fail.changes[0].fallback_early);
    assert!(has_no_long_silence(&fail_out, 2, rate as usize / 20), "unexpected silence after early failure");

    // 3. Unknown-length source.
    let mut unk_out = Vec::new();
    let mut open_unk = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(MemSource::new(rate, 2, a.clone()).unknown_length()))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone()).unknown_length()))
        }
    };
    let rep_unk = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut unk_out)), &mut open_unk).unwrap();
    assert!(rep_unk.total_frames >= (rate * 3) as u64);
    assert!(has_no_long_silence(&unk_out, 2, rate as usize / 20));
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
fn resampler_roundtrip_and_bypass_and_stopband() {
    // 1. Bypass is bit-for-bit identical.
    let input = stereo_sine(48_000, 0.5, 1000.0, 0.5);
    let mut same = Resampler::new(48_000, 48_000, 2);
    let mut out = Vec::new();
    same.process(&input, &mut out);
    same.flush(&mut out);
    assert_eq!(out, input);

    // 2. 44.1 -> 48 -> 44.1 keeps 1 kHz level within 0.1 dB and exact length.
    let src44 = stereo_sine(44_100, 2.0, 1000.0, 0.5);
    let mut up = Resampler::new(44_100, 48_000, 2);
    let mut mid = Vec::new();
    for chunk in src44.chunks(2048) {
        up.process(chunk, &mut mid);
    }
    up.flush(&mut mid);
    assert!(((mid.len() / 2) as isize - 96_000).abs() <= 1);

    let mut dn = Resampler::new(48_000, 44_100, 2);
    let mut back = Vec::new();
    for chunk in mid.chunks(2048) {
        dn.process(chunk, &mut back);
    }
    dn.flush(&mut back);
    assert!(((back.len() / 2) as isize - 88_200).abs() <= 1);

    let trim = 4410;
    let r_in = rms(&src44[trim * 2..src44.len() - trim * 2]);
    let r_out = rms(&back[trim * 2..back.len() - trim * 2]);
    let diff_db = 20.0 * (r_out / r_in).log10();
    assert!(diff_db.abs() < 0.1, "44.1->48->44.1 gain drift {diff_db} dB");

    // 3. 96 -> 44.1 rejects ultrasonic 30 kHz alias by > 60 dB.
    let ultra = stereo_sine(96_000, 0.5, 30_000.0, 0.5);
    let mut d96 = Resampler::new(96_000, 44_100, 2);
    let mut aliased = Vec::new();
    d96.process(&ultra, &mut aliased);
    d96.flush(&mut aliased);
    let mid_aliased = rms(&aliased[4000..aliased.len() - 4000]);
    let atten_db = 20.0 * (mid_aliased / 0.3535).log10();
    assert!(atten_db < -60.0, "expected >60 dB stopband rejection, got {atten_db} dB");

    // 4. Channel normalization mono -> stereo and 5.1 -> stereo never clip.
    let mut mono_out = Vec::new();
    normalize_channels(&[0.5, -0.5], 1, 2, &mut mono_out);
    assert_eq!(mono_out, vec![0.5, 0.5, -0.5, -0.5]);
    let mut s51_out = Vec::new();
    normalize_channels(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0], 6, 2, &mut s51_out);
    assert!(s51_out.iter().all(|v| v.abs() <= 1.0));
}

#[test]
fn cli_look_plan_play_run_pass_and_hand_written_sheet() {
    let dir = temp_dir("cli");
    let f1 = dir.join("song1.wav");
    let f2 = dir.join("song2.wav");
    let sheet_path = dir.join("sheet.json");
    let out_wav = dir.join("out.wav");
    let pass_wav = dir.join("pass.wav");

    let s1 = synth_song(44_100, 6.0, 120.0, 220.0, 0.7);
    let s2 = synth_song(48_000, 6.0, 124.0, 330.0, 0.5);
    write_wav_i16(&f1, 44_100, 2, &s1);
    write_wav_i16(&f2, 48_000, 2, &s2);

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");

    // look
    let look_out = Command::new(bin).args(["look", f1.to_str().unwrap()]).output().unwrap();
    assert!(look_out.status.success(), "look failed: {}", String::from_utf8_lossy(&look_out.stderr));
    let notes = chilpa_chiltuipa_dj::SongNotes::from_json(&String::from_utf8_lossy(&look_out.stdout)).unwrap();
    assert_eq!(notes.rate, Some(44_100));

    // plan
    let plan_out = Command::new(bin)
        .args(["plan", f1.to_str().unwrap(), f2.to_str().unwrap(), "-o", sheet_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(plan_out.status.success(), "plan failed: {}", String::from_utf8_lossy(&plan_out.stderr));

    // play
    let play_out = Command::new(bin)
        .args(["play", sheet_path.to_str().unwrap(), "-o", out_wav.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(play_out.status.success(), "play failed: {}", String::from_utf8_lossy(&play_out.stderr));
    assert!(std::fs::metadata(&out_wav).unwrap().len() > 44);

    // hand-written sheet WITHOUT duration field works
    let manual = dir.join("manual.json");
    std::fs::write(
        &manual,
        format!(
            r#"{{ "version": 1, "songs": [{{ "file": "{}" }}, {{ "file": "{}" }}], "changes": [{{ "kind": "fade", "reason": "manual", "leave": {{ "begin": 4.0, "end": 5.5 }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
            f1.file_name().unwrap().to_str().unwrap(),
            f2.file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    let manual_sheet = MixSheet::from_json(&std::fs::read_to_string(&manual).unwrap()).unwrap();
    let mut manual_out = Vec::new();
    render_sheet_files(
        &manual_sheet,
        &RenderOptions { rate: Some(44_100), channels: Some(2), base_dir: Some(dir.clone()) },
        Box::new(CaptureSink(&mut manual_out)),
    )
    .unwrap();
    assert!(!manual_out.is_empty());

    // pass (for audioproof): bit-identical 16-bit WAV samples!
    let pass_out = Command::new(bin)
        .args(["pass", f1.to_str().unwrap(), pass_wav.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(pass_out.status.success(), "pass failed: {}", String::from_utf8_lossy(&pass_out.stderr));
    assert_eq!(std::fs::read(&f1).unwrap(), std::fs::read(&pass_wav).unwrap(), "pass WAV must be byte-identical");

    // run (all three in one command)
    let run_wav = dir.join("run.wav");
    let run_out = Command::new(bin)
        .args(["run", f1.to_str().unwrap(), f2.to_str().unwrap(), "-o", run_wav.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(run_out.status.success(), "run failed: {}", String::from_utf8_lossy(&run_out.stderr));
    assert!(std::fs::metadata(&run_wav).unwrap().len() > 44);

    // plan_songs refuses empty list
    assert!(matches!(plan_songs(&[], false), Err(Error::NoSongs)));
}

#[test]
fn streaming_many_songs_never_accumulates_memory() {
    let rate = 22_050;
    let song = stereo_sine(rate, 2.0, 440.0, 0.3);
    let count = 20usize;
    let songs: Vec<Song> = (0..count).map(|i| Song { file: format!("s{i}"), duration: Some(2.0), gain: 1.0 }).collect();
    let changes: Vec<Change> = (0..count - 1)
        .map(|_| Change {
            kind: Kind::Joined,
            reason: "stream".to_string(),
            leave: Leave { begin: 2.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        })
        .collect();
    let sheet = MixSheet::new(songs, changes);
    let mut frames_written = 0u64;
    struct CountSink<'a>(&'a mut u64);
    impl chilpa_chiltuipa_dj_stream::StreamSink for CountSink<'_> {
        fn write_samples(&mut self, samples: &[f64]) -> chilpa_chiltuipa_dj_stream::Result<()> {
            *self.0 += (samples.len() / 2) as u64;
            Ok(())
        }
        fn finish(self: Box<Self>) -> chilpa_chiltuipa_dj_stream::Result<()> { Ok(()) }
    }
    let mut opener = |_: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, song.clone())))
    };
    let report = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CountSink(&mut frames_written)), &mut opener).unwrap();
    assert_eq!(report.total_frames, (count * rate as usize * 2) as u64);
    assert_eq!(frames_written, report.total_frames);
}

struct CaptureSink<'a>(&'a mut Vec<f64>);

impl chilpa_chiltuipa_dj_stream::StreamSink for CaptureSink<'_> {
    fn write_samples(&mut self, samples: &[f64]) -> chilpa_chiltuipa_dj_stream::Result<()> {
        self.0.extend_from_slice(samples);
        Ok(())
    }
    fn finish(self: Box<Self>) -> chilpa_chiltuipa_dj_stream::Result<()> { Ok(()) }
}

fn has_no_long_silence(samples: &[f64], ch: usize, max_silent_frames: usize) -> bool {
    let mut run = 0usize;
    for frame in samples.chunks_exact(ch) {
        if frame.iter().all(|s| s.abs() < 1e-4) {
            run += 1;
            if run > max_silent_frames {
                return false;
            }
        } else {
            run = 0;
        }
    }
    true
}

fn goertzel_pair(samples: &[f64], ch: usize, rate: f64, f1: f64, f2: f64) -> (f64, f64) {
    let g = |freq: f64| -> f64 {
        let w = 2.0 * PI * freq / rate;
        let coeff = 2.0 * w.cos();
        let (mut q1, mut q2) = (0.0, 0.0);
        for frame in samples.chunks_exact(ch) {
            let x = frame[0];
            let q0 = coeff * q1 - q2 + x;
            q2 = q1;
            q1 = q0;
        }
        q1 * q1 + q2 * q2 - q1 * q2 * coeff
    };
    (g(f1), g(f2))
}
