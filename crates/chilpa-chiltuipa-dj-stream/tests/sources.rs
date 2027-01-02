//! Songs that are slow, break off, are shorter than the sheet says or do not know their length.
mod common;

use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Point, Song};
use chilpa_chiltuipa_dj_stream::{render_sheet_files, render_sheet_with_sources, AudioSource, FileSource, RenderOptions};
use common::{
    has_no_long_silence, max_step, stereo_sine, temp_dir, write_wav_i16, CaptureSink, FailingSource, MemSource,
    SlowSource,
};
use std::process::Command;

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
