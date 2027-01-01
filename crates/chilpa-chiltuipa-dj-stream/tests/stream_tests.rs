//! Integration tests covering every requirement of #498 on made-up signals.
mod common;

use chilpa_chiltuipa_dj::{Change, EndingKind, Enter, Kind, Leave, MixSheet, Point, Repeat, Song};
use chilpa_chiltuipa_dj_stream::echo::{RepeatCapture, MAX_REPEATS_PER_CHANGE};
use chilpa_chiltuipa_dj_stream::{
    look_source, normalize_channels, plan_songs, render_pass, render_sheet_files, render_sheet_with_sources,
    sanitize_terminal_text, validate_supported, AudioSource, Error, FileSource, LookOptions, RenderOptions,
    Resampler, SampleOut, WavSink,
};
use common::{rms, stereo_sine, synth_song, write_wav_i16, write_wav_i24, FailingSource, MemSource, SlowSource};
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

fn max_step(samples: &[f64], ch: usize, start_frame: usize, end_frame: usize) -> f64 {
    let lo = start_frame.max(1);
    let hi = end_frame.min(samples.len() / ch);
    let mut best = 0.0_f64;
    for f in lo..hi {
        for c in 0..ch {
            let d = (samples[f * ch + c] - samples[(f - 1) * ch + c]).abs();
            if d > best {
                best = d;
            }
        }
    }
    best
}

// --- Security & General review regression tests ---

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

#[test]
fn short_files_with_longer_sheet_duration_error_or_end_early() {
    let rate = 22_050;
    let dir = temp_dir("short-dur");
    let f1 = dir.join("a.wav");
    let f2 = dir.join("b.wav");
    write_wav_i16(&f1, rate, 2, &stereo_sine(rate, 1.0, 440.0, 0.4));
    write_wav_i16(&f2, rate, 2, &stereo_sine(rate, 1.0, 660.0, 0.4));

    // File-backed render rejects forged longer duration.
    let bad = MixSheet::new(
        vec![
            Song { file: f1.to_str().unwrap().to_string(), duration: Some(300.0), gain: 1.0 },
            Song { file: f2.to_str().unwrap().to_string(), duration: Some(300.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "too long".to_string(),
            leave: Leave { begin: 0.5, end: 200.0, gain: vec![Point { at: 199.5, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(100.0),
            repeats: vec![],
        }],
    );
    let err = render_sheet_files(&bad, &RenderOptions::default(), Box::new(CaptureSink(&mut Vec::new()))).unwrap_err();
    assert!(err.to_string().contains("longer than the file"), "{err}");

    // Source-backed Mixer::crossfade stops when both decks end instead of emitting silence.
    let a = stereo_sine(rate, 1.0, 440.0, 0.4);
    let b = stereo_sine(rate, 1.0, 660.0, 0.4);
    let mut out_mix = Vec::new();
    let mut op1 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep_mix = render_sheet_with_sources(&bad, &RenderOptions::default(), Box::new(CaptureSink(&mut out_mix)), &mut op1).unwrap();
    assert!(rep_mix.total_frames < u64::from(rate) * 3, "mixer wrote silence: {} frames", rep_mix.total_frames);

    // Source-backed change-clock loop also stops when both decks end instead of emitting silence.
    let bad_clock = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(300.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(300.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::LastHit,
            reason: "too long clock".to_string(),
            leave: Leave { begin: 0.5, end: 200.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out_clk = Vec::new();
    let mut op2 = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep_clk = render_sheet_with_sources(&bad_clock, &RenderOptions::default(), Box::new(CaptureSink(&mut out_clk)), &mut op2).unwrap();
    assert!(rep_clk.total_frames < u64::from(rate) * 3, "change clock wrote silence: {} frames", rep_clk.total_frames);
}

#[test]
fn cli_refuses_output_overwriting_input_or_invalid_args() {
    let dir = temp_dir("overwrite");
    let a = dir.join("a.wav");
    let b = dir.join("b.wav");
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    write_wav_i16(&a, 44_100, 2, &stereo_sine(44_100, 1.0, 440.0, 0.4));
    write_wav_i16(&b, 44_100, 2, &stereo_sine(44_100, 1.0, 660.0, 0.4));
    let bytes_a = std::fs::read(&a).unwrap();
    let bytes_b = std::fs::read(&b).unwrap();

    // Alternate spelling (sub/../a.wav), symlink, and hard link.
    let dotdot_a = sub.join("..").join("a.wav");
    let hard_b = dir.join("hard_b.wav");
    std::fs::hard_link(&b, &hard_b).unwrap();
    #[cfg(unix)]
    let sym_a = {
        let p = dir.join("sym_a.wav");
        std::os::unix::fs::symlink(&a, &p).unwrap();
        p
    };

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let assert_refused = |args: &[&str]| {
        let out = Command::new(bin).args(args).output().unwrap();
        assert!(!out.status.success(), "expected failure for args {args:?}");
        assert_eq!(std::fs::read(&a).unwrap(), bytes_a, "input a was modified by {args:?}");
        assert_eq!(std::fs::read(&b).unwrap(), bytes_b, "input b was modified by {args:?}");
    };

    // pass
    assert_refused(&["pass", a.to_str().unwrap(), a.to_str().unwrap()]);
    assert_refused(&["pass", a.to_str().unwrap(), dotdot_a.to_str().unwrap()]);
    assert_refused(&["pass", b.to_str().unwrap(), hard_b.to_str().unwrap()]);
    #[cfg(unix)]
    assert_refused(&["pass", a.to_str().unwrap(), sym_a.to_str().unwrap()]);

    // plan
    assert_refused(&["plan", a.to_str().unwrap(), b.to_str().unwrap(), "-o", a.to_str().unwrap()]);
    assert_refused(&["plan", a.to_str().unwrap(), b.to_str().unwrap(), "-o", hard_b.to_str().unwrap()]);

    // run
    assert_refused(&["run", a.to_str().unwrap(), b.to_str().unwrap(), "-o", a.to_str().unwrap()]);
    assert_refused(&["run", a.to_str().unwrap(), b.to_str().unwrap(), "-o", hard_b.to_str().unwrap()]);
    assert_refused(&["run", a.to_str().unwrap(), b.to_str().unwrap(), "--sheet", a.to_str().unwrap()]);
    let same_so = dir.join("same.json");
    assert_refused(&["run", a.to_str().unwrap(), b.to_str().unwrap(), "--sheet", same_so.to_str().unwrap(), "-o", same_so.to_str().unwrap()]);

    // play
    let sheet = dir.join("sheet.json");
    let sheet_text = format!(
        r#"{{ "version": 1, "songs": [{{ "file": "{}" }}, {{ "file": "{}" }}], "changes": [{{ "kind": "joined", "reason": "r", "leave": {{ "begin": 1.0, "end": 1.0 }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
        a.file_name().unwrap().to_str().unwrap(),
        b.file_name().unwrap().to_str().unwrap()
    );
    std::fs::write(&sheet, &sheet_text).unwrap();
    let sheet_bytes = std::fs::read(&sheet).unwrap();
    assert_refused(&["play", sheet.to_str().unwrap(), "-o", a.to_str().unwrap()]);
    assert_refused(&["play", sheet.to_str().unwrap(), "-o", hard_b.to_str().unwrap()]);
    assert_refused(&["play", sheet.to_str().unwrap(), "-o", sheet.to_str().unwrap()]);
    assert_eq!(std::fs::read(&sheet).unwrap(), sheet_bytes, "sheet was modified");

    // Invalid --rate / --gain leave existing output untouched.
    let existing = dir.join("existing.wav");
    std::fs::write(&existing, b"keep-me").unwrap();
    assert_refused(&["pass", a.to_str().unwrap(), existing.to_str().unwrap(), "--rate", "100"]);
    assert_refused(&["pass", a.to_str().unwrap(), existing.to_str().unwrap(), "--gain", "-1"]);
    assert_refused(&["pass", a.to_str().unwrap(), existing.to_str().unwrap(), "--gain", "nan"]);
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep-me");

    // WavSink::create validates before creating/truncating or overflowing header math.
    assert!(WavSink::create(&existing, u32::MAX, 2, SampleOut::I16).is_err());
    assert!(WavSink::create(&existing, 44_100, 100_000, SampleOut::I16).is_err());
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep-me");
}

#[test]
fn cli_stderr_strips_control_and_bidi_characters() {
    let sample = "bad\x1b[31mname\r\x07\u{202E}end\u{0085}x";
    let clean = sanitize_terminal_text(sample);
    assert!(!clean.chars().any(|c| c.is_control() || matches!(c, '\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')));

    let dir = temp_dir("ctrl-stderr");
    let sheet = dir.join("bad.json");
    let bad_file = "missing\\u001b[31m\\u0007\\u202E\\r.wav";
    std::fs::write(
        &sheet,
        format!(r#"{{ "version": 1, "songs": [{{ "file": "{bad_file}" }}] }}"#),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let out = Command::new(bin).args(["play", sheet.to_str().unwrap()]).output().unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for ch in stderr.chars() {
        if ch == '\n' {
            continue;
        }
        assert!(
            !ch.is_control() && !matches!(ch, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'),
            "control/bidi char U+{:04X} leaked to stderr: {:?}",
            ch as u32,
            stderr
        );
    }
}

#[test]
fn resampler_extreme_768k_to_8k_never_panics() {
    let mut rs = Resampler::new(768_000, 8_000, 2);
    let mut out = Vec::new();
    let block_small = vec![0.25_f64; 10 * 2];
    for _ in 0..80 {
        rs.process(&block_small, &mut out);
    }
    let block_big = vec![0.25_f64; 2048 * 2];
    for _ in 0..30 {
        rs.process(&block_big, &mut out);
    }
    rs.flush(&mut out);
    assert!(!out.is_empty());
    assert!(out.iter().all(|s| s.is_finite()));
}

#[test]
fn failover_fade_many_waits_and_break_inside_fade_with_enter_after() {
    let rate = 44_100;
    let a = stereo_sine(rate, 4.0, 440.0, 0.5);
    let b = stereo_sine(rate, 3.0, 660.0, 0.5);

    // 1. Failing source before leave.begin runs the 25 ms failover fade with no hard step.
    let sheet_early = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "early fail".to_string(),
            leave: Leave { begin: 3.0, end: 4.0, gain: vec![Point { at: 1.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.5),
            repeats: vec![],
        }],
    );
    let fail_at = rate as usize * 8 / 10;
    let mut out_early = Vec::new();
    let mut op_early = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(FailingSource::new(MemSource::new(rate, 2, a.clone()), fail_at)))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    let rep_early = render_sheet_with_sources(&sheet_early, &RenderOptions::default(), Box::new(CaptureSink(&mut out_early)), &mut op_early).unwrap();
    assert!(rep_early.changes[0].fallback_early);
    // Normal step for 660 Hz at 0.5 amp is ~0.047; a hard cut would jump up to 1.0.
    let step_early = max_step(&out_early, 2, fail_at.saturating_sub(4000), fail_at + 4000);
    assert!(step_early < 0.08, "hard step around early failure: {step_early}");

    // 2. Slow source returning 50 consecutive Waiting polls per chunk loses zero frames.
    let mut out_slow = Vec::new();
    let mut op_slow = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(SlowSource::new(MemSource::new(rate, 2, a.clone()), 50, 2048)))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    let rep_slow = render_sheet_with_sources(&sheet_early, &RenderOptions::default(), Box::new(CaptureSink(&mut out_slow)), &mut op_slow).unwrap();
    assert!(!rep_slow.changes[0].fallback_early, "slow source with 50 waits must not time out");
    assert_eq!(rep_slow.total_frames, (rate * 6) as u64);

    // 3. Source breaking off INSIDE a fade with enter.after > 0 leaves no gap.
    let sheet_after = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "break inside enter.after".to_string(),
            leave: Leave { begin: 1.0, end: 3.0, gain: vec![Point { at: 2.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 1.5, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out_after = Vec::new();
    let mut op_after = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(FailingSource::new(MemSource::new(rate, 2, a.clone()), rate as usize * 14 / 10)))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    render_sheet_with_sources(&sheet_after, &RenderOptions::default(), Box::new(CaptureSink(&mut out_after)), &mut op_after).unwrap();
    assert!(has_no_long_silence(&out_after, 2, rate as usize / 20), "silence gap when old song broke inside enter.after");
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
fn resampler_96k_and_192k_to_44k1_passband_and_stopband() {
    for in_rate in [96_000u32, 192_000u32] {
        // 1. Passband at 18 kHz stays flat.
        let tone18 = stereo_sine(in_rate, 0.5, 18_000.0, 0.5);
        let mut rs_pb = Resampler::new(in_rate, 44_100, 2);
        let mut pb_out = Vec::new();
        rs_pb.process(&tone18, &mut pb_out);
        rs_pb.flush(&mut pb_out);
        let r_in = rms(&tone18[in_rate as usize / 10..tone18.len() - in_rate as usize / 10]);
        let r_out = rms(&pb_out[4000..pb_out.len() - 4000]);
        let pb_db = 20.0 * (r_out / r_in).log10();
        assert!(pb_db.abs() < 0.3, "{in_rate}->44100 18 kHz drift {pb_db:.2} dB");

        // 2. Stopband just above Nyquist (23 kHz and 24.1 kHz).
        for stop_hz in [23_000.0, 24_100.0] {
            let stop_sig = stereo_sine(in_rate, 0.5, stop_hz, 0.5);
            let mut rs_sb = Resampler::new(in_rate, 44_100, 2);
            let mut sb_out = Vec::new();
            rs_sb.process(&stop_sig, &mut sb_out);
            rs_sb.flush(&mut sb_out);
            let r_sb = rms(&sb_out[4000..sb_out.len() - 4000]);
            let sb_db = 20.0 * (r_sb / r_in).log10();
            assert!(sb_db < -60.0, "{in_rate}->44100 {stop_hz} Hz rejection {sb_db:.2} dB");
        }
    }
}

#[test]
fn cli_pass_24bit_wav_is_byte_identical() {
    let dir = temp_dir("pass24");
    let src = dir.join("in24.wav");
    let dst = dir.join("out24.wav");
    let mut samples = Vec::with_capacity(48_000 * 2);
    for i in 0..48_000 {
        let v = ((i as f64 * 0.05).sin() * 6_000_000.0).round() as i32;
        samples.push(v + (i % 7) - 3);
        samples.push(-v + (i % 5) - 2);
    }
    write_wav_i24(&src, 48_000, 2, &samples);
    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let out = Command::new(bin).args(["pass", src.to_str().unwrap(), dst.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "pass 24-bit failed: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(&src).unwrap(), std::fs::read(&dst).unwrap(), "24-bit pass must be byte-identical");
}

#[test]
fn cli_plan_relative_paths_playable_from_another_folder() {
    let dir = temp_dir("relpaths");
    let music = dir.join("music");
    let out_dir = dir.join("out");
    let other_dir = dir.join("other");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::create_dir_all(&other_dir).unwrap();
    write_wav_i16(&music.join("a.wav"), 44_100, 2, &synth_song(44_100, 3.0, 120.0, 220.0, 0.5));
    write_wav_i16(&music.join("b.wav"), 44_100, 2, &synth_song(44_100, 3.0, 120.0, 330.0, 0.5));

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let plan_out = Command::new(bin)
        .current_dir(&dir)
        .args(["plan", "music/a.wav", "music/b.wav", "-o", "out/s.json"])
        .output()
        .unwrap();
    assert!(plan_out.status.success(), "plan failed: {}", String::from_utf8_lossy(&plan_out.stderr));

    let sheet_path = out_dir.join("s.json");
    let out_wav = other_dir.join("mixed.wav");
    let play_out = Command::new(bin)
        .current_dir(&other_dir)
        .args(["play", sheet_path.to_str().unwrap(), "-o", out_wav.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(play_out.status.success(), "play from other dir failed: {}", String::from_utf8_lossy(&play_out.stderr));
    assert!(std::fs::metadata(&out_wav).unwrap().len() > 44);
}

#[test]
fn mp3_gapless_decoding_when_ffmpeg_available() {
    let dir = temp_dir("mp3-gapless");
    let wav = dir.join("tone.wav");
    let mp3 = dir.join("tone.mp3");
    let rate = 44_100;
    let frames = rate as usize * 2;
    write_wav_i16(&wav, rate, 2, &stereo_sine(rate, 2.0, 440.0, 0.4));
    let status = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i", wav.to_str().unwrap(), "-c:a", "libmp3lame", "-b:a", "128k", mp3.to_str().unwrap()])
        .status();
    let Ok(st) = status else {
        eprintln!("skipping mp3 gapless test: ffmpeg not available");
        return;
    };
    if !st.success() {
        eprintln!("skipping mp3 gapless test: ffmpeg failed to encode mp3");
        return;
    }
    let mut src = FileSource::open(&mp3).unwrap();
    let mut buf = vec![0.0_f64; 4096 * 2];
    let mut decoded = 0usize;
    loop {
        match src.read_frames(&mut buf) {
            chilpa_chiltuipa_dj_stream::ReadState::Frames(n) if n > 0 => decoded += n,
            _ => break,
        }
    }
    let diff = (decoded as isize - frames as isize).abs();
    assert!(diff <= 64, "expected gapless MP3 length ~{frames} frames, got {decoded} (diff {diff})");
}

// --- Round 2 review regression tests & format sentence proofs ---

#[test]
fn time_base_millisecond_and_estimated_short_durations_both_play() {
    use chilpa_chiltuipa_dj_stream::{check_song_duration, duration_from_params};
    use symphonia::core::units::TimeBase;

    // MKV/MKA-style millisecond time base: 240000 ticks at 1/1000 s is 240 s, not 5.44 s.
    let dur_ms = duration_from_params(Some(240_000), Some(TimeBase::new(1, 1000)), 44_100).unwrap();
    assert!((dur_ms - 240.0).abs() < 1e-9, "expected 240.0 s, got {dur_ms}");

    // MP4/M4A-style custom track time scale (e.g. 1/90000).
    let dur_mp4 = duration_from_params(Some(180_000), Some(TimeBase::new(1, 90_000)), 48_000).unwrap();
    assert!((dur_mp4 - 2.0).abs() < 1e-9, "expected 2.0 s, got {dur_mp4}");

    // Custom source whose stated length is in milliseconds (exact) and one whose length is estimated (short).
    struct StatedSource {
        inner: MemSource,
        stated_duration: f64,
        exact: bool,
    }
    impl AudioSource for StatedSource {
        fn format(&self) -> chilpa_chiltuipa_dj_stream::AudioFormat { self.inner.format() }
        fn total_frames(&self) -> Option<u64> { Some((self.stated_duration * 1000.0).round() as u64) }
        fn total_duration_seconds(&self) -> Option<f64> { Some(self.stated_duration) }
        fn duration_is_exact(&self) -> bool { self.exact }
        fn read_frames(&mut self, out: &mut [f64]) -> chilpa_chiltuipa_dj_stream::ReadState {
            self.inner.read_frames(out)
        }
    }

    let rate = 44_100;
    let a = stereo_sine(rate, 2.0, 440.0, 0.4);
    let b = stereo_sine(rate, 2.0, 660.0, 0.4);

    // Millisecond-time-base exact source passes duration check and renders completely.
    let ms_src = StatedSource { inner: MemSource::new(rate, 2, a.clone()), stated_duration: 2.0, exact: true };
    assert_eq!(check_song_duration(0, Some(2.0), &ms_src).unwrap(), Some(2.0));

    // Estimated lossy source whose stated duration is 0.5 s short is NOT refused and plays cleanly.
    let est_src = StatedSource { inner: MemSource::new(rate, 2, a.clone()), stated_duration: 1.5, exact: false };
    assert_eq!(check_song_duration(0, Some(2.0), &est_src).unwrap(), Some(2.0));
    assert_eq!(check_song_duration(0, None, &est_src).unwrap(), None);

    let sheet = MixSheet::new(
        vec![
            Song { file: "ms".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "est".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Joined,
            reason: "time base and estimate".to_string(),
            leave: Leave { begin: 2.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(StatedSource { inner: MemSource::new(rate, 2, a.clone()), stated_duration: 2.0, exact: true }))
        } else {
            Ok(Box::new(StatedSource { inner: MemSource::new(rate, 2, b.clone()), stated_duration: 1.5, exact: false }))
        }
    };
    let rep = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    assert_eq!(rep.total_frames, u64::from(rate) * 4);
}

#[cfg(unix)]
#[test]
fn cli_plan_relative_paths_through_symlinked_folder_at_different_depth() {
    let dir = temp_dir("symdepth");
    let deep = dir.join("a").join("b").join("c").join("out");
    let music = dir.join("music");
    let other = dir.join("other");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let link_out = dir.join("link_out");
    std::os::unix::fs::symlink(&deep, &link_out).unwrap();

    write_wav_i16(&music.join("a.wav"), 44_100, 2, &synth_song(44_100, 2.0, 120.0, 220.0, 0.5));
    write_wav_i16(&music.join("b.wav"), 44_100, 2, &synth_song(44_100, 2.0, 120.0, 330.0, 0.5));

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let plan_out = Command::new(bin)
        .current_dir(&dir)
        .args(["plan", "music/a.wav", "music/b.wav", "-o", "link_out/s.json"])
        .output()
        .unwrap();
    assert!(plan_out.status.success(), "plan failed: {}", String::from_utf8_lossy(&plan_out.stderr));

    // Must play both via the symlink path AND via the real canonical path from another cwd.
    // Because the sheet folder is a symlink at a different depth, the sheet stores absolute paths
    // (safe on Windows too, where `..` is removed before following junctions).
    let sheet_text = std::fs::read_to_string(link_out.join("s.json")).unwrap();
    let sheet = MixSheet::from_json(&sheet_text).unwrap();
    for song in &sheet.songs {
        assert!(std::path::Path::new(&song.file).is_absolute(), "expected absolute path for linked sheet folder, got {}", song.file);
    }
    let wav_via_link = other.join("via_link.wav");
    let play_link = Command::new(bin)
        .current_dir(&other)
        .args(["play", link_out.join("s.json").to_str().unwrap(), "-o", wav_via_link.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(play_link.status.success(), "play via link failed: {}", String::from_utf8_lossy(&play_link.stderr));
    assert!(std::fs::metadata(&wav_via_link).unwrap().len() > 44);

    let wav_via_real = other.join("via_real.wav");
    let play_real = Command::new(bin)
        .current_dir(&other)
        .args(["play", deep.join("s.json").to_str().unwrap(), "-o", wav_via_real.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(play_real.status.success(), "play via real path failed: {}", String::from_utf8_lossy(&play_real.stderr));
    assert!(std::fs::metadata(&wav_via_real).unwrap().len() > 44);

    // `run --sheet link_out/r.json` must also work when reading back through the linked sheet folder.
    let run_wav = other.join("run_link.wav");
    let run_out = Command::new(bin)
        .current_dir(&dir)
        .args(["run", "music/a.wav", "music/b.wav", "--sheet", "link_out/r.json", "-o", run_wav.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(run_out.status.success(), "run with linked --sheet failed: {}", String::from_utf8_lossy(&run_out.stderr));
    assert!(std::fs::metadata(&run_wav).unwrap().len() > 44);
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
fn pass_format_choice_for_alac_and_lossless_without_depth() {
    use chilpa_chiltuipa_dj_stream::{alac_bits_from_extra_data, choose_pass_sample_out};

    // 24-byte bare ALACSpecificConfig with bitDepth = 24 at byte 5.
    let mut cfg24 = vec![0u8; 24];
    cfg24[5] = 24;
    assert_eq!(alac_bits_from_extra_data(&cfg24), Some(24));

    // 36-byte full `alac` atom box with bitDepth = 24 at byte 17.
    let mut atom24 = vec![0u8; 36];
    atom24[4..8].copy_from_slice(b"alac");
    atom24[17] = 24;
    assert_eq!(alac_bits_from_extra_data(&atom24), Some(24));

    // Missing or too-short extra_data returns None.
    assert_eq!(alac_bits_from_extra_data(&[]), None);

    // Lossless codec with no stated depth chooses 32-bit float WITH a warning (never silently 16-bit).
    let (fmt, warn) = choose_pass_sample_out(None, false, true, false);
    assert_eq!(fmt, SampleOut::F32);
    assert!(warn.is_some(), "expected warning for lossless codec without stated depth");

    // Known 24-bit lossless chooses I24 with no warning; known 16-bit chooses I16 with no warning.
    assert_eq!(choose_pass_sample_out(Some(24), false, true, false), (SampleOut::I24, None));
    assert_eq!(choose_pass_sample_out(Some(16), false, true, false), (SampleOut::I16, None));
    // Lossy without stated depth stays I16 without warning.
    assert_eq!(choose_pass_sample_out(None, false, false, false), (SampleOut::I16, None));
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
fn cli_protects_model_files_and_keeps_output_when_sheet_refused() {
    let dir = temp_dir("protect-models-and-out");
    let a = dir.join("a.wav");
    let b = dir.join("b.wav");
    let bm = dir.join("beats.bin");
    let vm = dir.join("voices.bin");
    let existing = dir.join("existing.wav");
    write_wav_i16(&a, 44_100, 2, &stereo_sine(44_100, 1.0, 440.0, 0.4));
    write_wav_i16(&b, 44_100, 2, &stereo_sine(44_100, 1.0, 660.0, 0.4));
    std::fs::write(&bm, b"beats-model-bytes").unwrap();
    std::fs::write(&vm, b"voices-model-bytes").unwrap();
    std::fs::write(&existing, b"keep-existing-output").unwrap();

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    // plan and run refuse overwriting --beats-model or --voices-model.
    for args in [
        vec!["plan", a.to_str().unwrap(), b.to_str().unwrap(), "--beats-model", bm.to_str().unwrap(), "-o", bm.to_str().unwrap()],
        vec!["plan", a.to_str().unwrap(), b.to_str().unwrap(), "--voices-model", vm.to_str().unwrap(), "-o", vm.to_str().unwrap()],
        vec!["run", a.to_str().unwrap(), b.to_str().unwrap(), "--beats-model", bm.to_str().unwrap(), "-o", bm.to_str().unwrap()],
        vec!["run", a.to_str().unwrap(), b.to_str().unwrap(), "--voices-model", vm.to_str().unwrap(), "--sheet", vm.to_str().unwrap()],
    ] {
        let out = Command::new(bin).args(&args).output().unwrap();
        assert!(!out.status.success(), "expected refusal for {args:?}");
        assert_eq!(std::fs::read(&bm).unwrap(), b"beats-model-bytes");
        assert_eq!(std::fs::read(&vm).unwrap(), b"voices-model-bytes");
    }

    // play keeps existing -o file intact when the sheet is refused (unsupported music, forged duration).
    let bad_music = dir.join("bad_music.json");
    std::fs::write(
        &bad_music,
        format!(
            r#"{{ "version": 1, "songs": [{{ "file": "{}" }}, {{ "file": "{}" }}], "changes": [{{ "kind": "clean_cut", "reason": "r", "leave": {{ "begin": 0.5, "end": 0.5, "music": [{{ "at": 0.0, "value": 0.0 }}] }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
            a.file_name().unwrap().to_str().unwrap(),
            b.file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    let bad_dur = dir.join("bad_dur.json");
    std::fs::write(
        &bad_dur,
        format!(
            r#"{{ "version": 1, "songs": [{{ "file": "{}", "duration": 300.0 }}, {{ "file": "{}", "duration": 300.0 }}], "changes": [{{ "kind": "clean_cut", "reason": "r", "leave": {{ "begin": 0.5, "end": 0.5 }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
            a.file_name().unwrap().to_str().unwrap(),
            b.file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    for bad in [&bad_music, &bad_dur] {
        let out = Command::new(bin).args(["play", bad.to_str().unwrap(), "-o", existing.to_str().unwrap()]).output().unwrap();
        assert!(!out.status.success(), "expected play refusal for {}", bad.display());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep-existing-output");
    }
}

#[test]
fn slow_source_that_waits_then_fails_preserves_failover_reserve() {
    struct WaitThenFail {
        inner: MemSource,
        waits_left: usize,
        fail_after: usize,
        emitted: usize,
    }
    impl AudioSource for WaitThenFail {
        fn format(&self) -> chilpa_chiltuipa_dj_stream::AudioFormat { self.inner.format() }
        fn total_frames(&self) -> Option<u64> { self.inner.total_frames() }
        fn read_frames(&mut self, out: &mut [f64]) -> chilpa_chiltuipa_dj_stream::ReadState {
            if self.emitted >= self.fail_after {
                return chilpa_chiltuipa_dj_stream::ReadState::Failed("late drop".to_string());
            }
            if self.waits_left > 0 {
                self.waits_left -= 1;
                return chilpa_chiltuipa_dj_stream::ReadState::Waiting;
            }
            let ch = self.inner.format().channels;
            let cap = ((self.fail_after - self.emitted) * ch).min(512 * ch).min(out.len());
            match self.inner.read_frames(&mut out[..cap]) {
                chilpa_chiltuipa_dj_stream::ReadState::Frames(n) => {
                    self.emitted += n;
                    chilpa_chiltuipa_dj_stream::ReadState::Frames(n)
                }
                other => other,
            }
        }
    }

    let rate = 44_100;
    let a = stereo_sine(rate, 4.0, 440.0, 0.5);
    let b = stereo_sine(rate, 2.0, 660.0, 0.5);
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(4.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "wait then fail".to_string(),
            leave: Leave { begin: 3.0, end: 4.0, gain: vec![Point { at: 1.0, value: 0.0 }], music: vec![], speed: vec![] },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: Some(0.5),
            repeats: vec![],
        }],
    );
    let fail_at = rate as usize * 15 / 10;
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        if idx == 0 {
            Ok(Box::new(WaitThenFail { inner: MemSource::new(rate, 2, a.clone()), waits_left: 40, fail_after: fail_at, emitted: 0 }))
        } else {
            Ok(Box::new(MemSource::new(rate, 2, b.clone())))
        }
    };
    let rep = render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    assert!(rep.changes[0].fallback_early);
    let step = max_step(&out, 2, fail_at.saturating_sub(4000), fail_at + 4000);
    assert!(step < 0.08, "hard step after wait-then-fail: {step}");
}

// --- Round 3 review regression tests ---

#[test]
fn duration_exactness_for_mp4_ogg_zero_and_partial_headers() {
    use chilpa_chiltuipa_dj_stream::{check_song_duration, detect_container_kind, is_duration_exact, ContainerKind};

    // Container detection from header bytes (independent of extension).
    assert_eq!(detect_container_kind(b"\x00\x00\x00\x18ftypmp42"), ContainerKind::Mp4);
    assert_eq!(detect_container_kind(b"\x00\x00\x00\x18stypmsdh"), ContainerKind::Mp4);
    assert_eq!(detect_container_kind(b"\x00\x00\x00\x20moov\x00\x00\x00\x00"), ContainerKind::Mp4);
    assert_eq!(detect_container_kind(b"\x00\x00\x00\x20moof\x00\x00\x00\x00"), ContainerKind::Mp4);
    assert_eq!(detect_container_kind(b"\x00\x00\x00\x08free\x00\x00\x00\x00"), ContainerKind::Mp4);
    assert_eq!(detect_container_kind(b"OggS\x00\x02\x00\x00"), ContainerKind::Ogg);
    assert_eq!(detect_container_kind(b"fLaC\x00\x00\x00\x22"), ContainerKind::Other);
    assert_eq!(detect_container_kind(b"RIFFfreeWAVE"), ContainerKind::Other);
    assert_eq!(detect_container_kind(b"ID3\x04ftyp\x00\x00"), ContainerKind::Other);
    assert_eq!(detect_container_kind(b""), ContainerKind::Other);

    // Exactness decision: MP4 (both 0 and partial first-part duration) and Ogg are never exact,
    // even for lossless codecs.
    assert!(!is_duration_exact(true, ContainerKind::Mp4, Some(0), Some(0.0)));
    assert!(!is_duration_exact(true, ContainerKind::Mp4, Some(44_100), Some(1.0)));
    assert!(!is_duration_exact(true, ContainerKind::Ogg, Some(44_100), Some(1.0)));
    assert!(!is_duration_exact(true, ContainerKind::Other, Some(0), Some(0.0)));
    assert!(!is_duration_exact(true, ContainerKind::Other, None, Some(1.0)));
    assert!(!is_duration_exact(true, ContainerKind::Other, Some(44_100), Some(0.0)));
    assert!(!is_duration_exact(false, ContainerKind::Other, Some(44_100), Some(1.0)));
    assert!(is_duration_exact(true, ContainerKind::Other, Some(44_100), Some(1.0)));

    // Verify a source reporting a partial (first-part-only) duration with exact=false is accepted
    // by check_song_duration for both written full duration and omitted duration.
    struct PartialMp4 {
        inner: MemSource,
        partial_sec: f64,
    }
    impl AudioSource for PartialMp4 {
        fn format(&self) -> chilpa_chiltuipa_dj_stream::AudioFormat { self.inner.format() }
        fn total_frames(&self) -> Option<u64> { Some((self.partial_sec * f64::from(self.inner.format().rate)).round() as u64) }
        fn total_duration_seconds(&self) -> Option<f64> { Some(self.partial_sec) }
        fn duration_is_exact(&self) -> bool { false }
        fn read_frames(&mut self, out: &mut [f64]) -> chilpa_chiltuipa_dj_stream::ReadState {
            self.inner.read_frames(out)
        }
    }
    let partial = PartialMp4 { inner: MemSource::new(44_100, 2, stereo_sine(44_100, 2.0, 440.0, 0.3)), partial_sec: 0.5 };
    assert_eq!(check_song_duration(0, Some(2.0), &partial).unwrap(), Some(2.0));
    assert_eq!(check_song_duration(0, None, &partial).unwrap(), None);
}

#[test]
fn fragmented_mp4_lossless_runs_and_plays_when_ffmpeg_available() {
    let dir = temp_dir("frag-mp4-lossless");
    let wav = dir.join("tone.wav");
    let fmp4_empty = dir.join("empty_moov.m4a");
    let fmp4_part = dir.join("first_part.m4a");
    let rate = 44_100;
    write_wav_i16(&wav, rate, 2, &stereo_sine(rate, 3.0, 440.0, 0.35));

    // Fragmented ALAC MP4 with 0 duration in moov (empty_moov).
    let st1 = Command::new("ffmpeg")
        .args([
            "-y", "-loglevel", "error", "-i", wav.to_str().unwrap(),
            "-c:a", "alac", "-frag_duration", "500000",
            "-movflags", "frag_keyframe+empty_moov+default_base_moof",
            fmp4_empty.to_str().unwrap(),
        ])
        .status();
    let Ok(st1) = st1 else {
        eprintln!("skipping fragmented MP4 test: ffmpeg not available");
        return;
    };
    if !st1.success() {
        eprintln!("skipping fragmented MP4 test: ffmpeg failed to encode empty_moov ALAC fMP4");
        return;
    }

    // Also try a fragmented ALAC MP4 with a non-empty moov (first part only in mdhd).
    let st2 = Command::new("ffmpeg")
        .args([
            "-y", "-loglevel", "error", "-i", wav.to_str().unwrap(),
            "-c:a", "alac", "-frag_duration", "500000",
            "-movflags", "frag_keyframe+default_base_moof",
            fmp4_part.to_str().unwrap(),
        ])
        .status();
    let has_part = st2.is_ok_and(|s| s.success());

    let src = FileSource::open(&fmp4_empty).unwrap();
    assert!(!src.duration_is_exact(), "fragmented MP4 duration must never be marked exact");
    let notes = chilpa_chiltuipa_dj_stream::look_file(&fmp4_empty, &chilpa_chiltuipa_dj_stream::LookOptions::default()).unwrap();
    let dur = notes.duration.unwrap_or(0.0);
    assert!(dur > 2.5, "expected full ~3 s decoded from empty_moov fMP4, got {dur:.3} s");

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let second = if has_part { &fmp4_part } else { &wav };
    if has_part {
        let src_part = FileSource::open(&fmp4_part).unwrap();
        assert!(!src_part.duration_is_exact(), "fragmented MP4 (with moov) duration must never be marked exact");
    }

    // `run` must accept the sheet it just planned for fragmented MP4.
    let run_out = dir.join("run_out.wav");
    let run_st = Command::new(bin)
        .args(["run", fmp4_empty.to_str().unwrap(), second.to_str().unwrap(), "-o", run_out.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(run_st.status.success(), "run failed on fragmented MP4: {}", String::from_utf8_lossy(&run_st.stderr));
    assert!(std::fs::metadata(&run_out).unwrap().len() > 44);

    // `play` must accept both a sheet with full duration AND a sheet with duration omitted.
    let sheet_with_dur = dir.join("with_dur.json");
    let sheet_no_dur = dir.join("no_dur.json");
    std::fs::write(
        &sheet_with_dur,
        format!(
            r#"{{ "version": 1, "songs": [{{ "file": "{}", "duration": {:.3} }}, {{ "file": "{}", "duration": 3.0 }}], "changes": [{{ "kind": "clean_cut", "reason": "r", "leave": {{ "begin": 2.0, "end": 2.0 }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
            fmp4_empty.file_name().unwrap().to_str().unwrap(),
            dur,
            second.file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    std::fs::write(
        &sheet_no_dur,
        format!(
            r#"{{ "version": 1, "songs": [{{ "file": "{}" }}, {{ "file": "{}" }}], "changes": [{{ "kind": "clean_cut", "reason": "r", "leave": {{ "begin": 2.0, "end": 2.0 }}, "enter": {{ "after": 0.0, "from": 0.0 }} }}] }}"#,
            fmp4_empty.file_name().unwrap().to_str().unwrap(),
            second.file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    for (idx, sh) in [&sheet_with_dur, &sheet_no_dur].iter().enumerate() {
        let out_wav = dir.join(format!("play_{idx}.wav"));
        let st = Command::new(bin)
            .args(["play", sh.to_str().unwrap(), "-o", out_wav.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(st.status.success(), "play failed for {}: {}", sh.display(), String::from_utf8_lossy(&st.stderr));
        assert!(std::fs::metadata(&out_wav).unwrap().len() > 44);
    }
}

#[test]
fn early_fade_allows_one_frame_rounding_at_other_rate() {
    // 44.1 kHz input rendered at 48 kHz where `old` is 1 frame shorter than `end_frame`
    // (matching rounding differences across rates): must NOT trigger a 25 ms early fade.
    let out_rate = 48_000u32;
    let a_frames = out_rate as usize * 2 - 1; // 1 frame short of 2.0 s
    let mut a = Vec::with_capacity(a_frames * 2);
    for _ in 0..a_frames {
        a.push(0.4_f64);
        a.push(0.4_f64);
    }
    let b = vec![-0.4_f64; out_rate as usize * 2 * 2];
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(2.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(2.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "one-frame rounding slack".to_string(),
            leave: Leave { begin: 1.0, end: 2.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 1.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(out_rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    let rep = render_sheet_with_sources(&sheet, &RenderOptions { rate: Some(out_rate), channels: Some(2), base_dir: None }, Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    assert!(!rep.changes[0].fallback_early);
    // The last sample of song A must remain untouched (no 25 ms crossfade with song B).
    let last_a = (a_frames - 1) * 2;
    assert!((out[last_a] - 0.4).abs() < 1e-12, "expected untouched song A sample 0.4, got {}", out[last_a]);
    // Song B must enter right at 2.0 s (frame 96000), not 25 ms early.
    let first_b = out_rate as usize * 2 * 2;
    assert!((out[first_b] - (-0.4)).abs() < 1e-12, "expected song B sample -0.4 at 2.0 s, got {}", out[first_b]);
}

#[test]
fn early_fade_with_enter_gain_ramp_reaches_resting_level_without_jump() {
    let rate = 44_100u32;
    let a = vec![0.4_f64; (rate as usize * 15 / 10) * 2]; // breaks off at 1.5 s (before leave.end 3.0)
    let b = vec![0.5_f64; rate as usize * 3 * 2];
    let sheet = MixSheet::new(
        vec![
            Song { file: "a".to_string(), duration: Some(3.0), gain: 1.0 },
            Song { file: "b".to_string(), duration: Some(3.0), gain: 1.0 },
        ],
        vec![Change {
            kind: Kind::Fade,
            reason: "early break with enter.gain ramp".to_string(),
            leave: Leave { begin: 1.0, end: 3.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter {
                after: 2.0,
                from: 0.0,
                gain: vec![Point { at: 2.0, value: 0.0 }, Point { at: 3.0, value: 0.8 }],
                music: vec![],
                speed: vec![],
            },
            bass: None,
            repeats: vec![],
        }],
    );
    let mut out = Vec::new();
    let mut op = |idx: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(MemSource::new(rate, 2, if idx == 0 { a.clone() } else { b.clone() })))
    };
    render_sheet_with_sources(&sheet, &RenderOptions::default(), Box::new(CaptureSink(&mut out)), &mut op).unwrap();
    // Right after the 25 ms early fade finishes around 1.5 s, song B must already be at 0.5 * 0.8 = 0.4
    // (no fade to 0.0 followed by a jump to 0.4).
    let after_fade = (rate as usize * 15 / 10 + 100) * 2;
    assert!((out[after_fade] - 0.4).abs() < 0.02, "expected resting gain 0.4 after early fade, got {}", out[after_fade]);
    let step = max_step(&out, 2, rate as usize * 14 / 10, rate as usize * 16 / 10);
    assert!(step < 0.05, "unexpected jump during early fade exit: {step}");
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

#[cfg(unix)]
#[test]
fn cli_non_utf8_argument_returns_error_instead_of_panic() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let bin = env!("CARGO_BIN_EXE_chiltuipa-dj");
    let bad_arg = OsStr::from_bytes(b"bad-\xff-name.wav");
    let out = Command::new(bin).arg("look").arg(bad_arg).output().unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("UTF-8"), "expected plain UTF-8 error, got: {stderr}");
    assert!(!stderr.contains("panicked"), "unexpected panic: {stderr}");
}
