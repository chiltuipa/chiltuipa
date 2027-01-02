//! The program `chiltuipa-dj` as it is called: its commands, and the files it must not write over.
mod common;

use chilpa_chiltuipa_dj::MixSheet;
use chilpa_chiltuipa_dj_stream::{
    plan_songs, render_sheet_files, sanitize_terminal_text, AudioSource, Error, FileSource, RenderOptions, SampleOut,
    WavSink,
};
use common::{stereo_sine, synth_song, temp_dir, write_wav_i16, write_wav_i24, CaptureSink};
use std::process::Command;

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
