//! Boundary tests: for each rule, one example just inside and one just outside the limit.

mod common;

use chilpa_chiltuipa_beats::Beat;
use chilpa_chiltuipa_lines::{
    check_voice_gate, find_lines, find_lines_with, place_line_with, tempo_ratio, LiftedLine,
    LineOptions, MatchOptions, NoFitReason, PhraseScore, PlacementResult, TwoStems,
    VoiceGateOptions, VoiceGateReason, WordTime, GRID_CERTAINTY_MIN, TEMPO_FREE, TEMPO_TOLERANCE,
};
use common::*;

fn dummy_line(from: f64, to: f64) -> LiftedLine {
    LiftedLine {
        from,
        to,
        confidence: 0.8,
        is_hook: false,
        hook_score: 0.0,
        score: PhraseScore::default(),
        vocal_surety: 0.9,
        tags: Vec::new(),
        reason: String::new(),
    }
}

fn simple_pair(src_dur: f64, next_dur: f64, next_singer_at: Option<f64>, next_chord: &[f64]) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let sn = (src_dur * f64::from(SR)) as usize;
    let nn = (next_dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; sn];
    let sm = vec![0.0_f32; sn];
    add_sung(&mut sv, SR, 1.0, 2.5, 440.0, 0.5);
    let mut nv = vec![0.0_f32; nn];
    let mut nm = vec![0.0_f32; nn];
    if let Some(ts) = next_singer_at {
        add_sung(&mut nv, SR, ts, (ts + 2.0).min(next_dur), 440.0, 0.5);
    }
    add_chord(&mut nm, SR, 0.0, next_dur, next_chord, 0.25);
    (sv, sm, nv, nm)
}

#[test]
fn gap_before_next_singer_inside_and_outside_04_to_10() {
    // Line is 1.5 s long (1.0..2.5 s).
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(6.0, 120.0, 0.75);

    // Next singer at 1.92 s: max possible line end is 1.52 s -> gap = 0.42 s (just inside 0.4).
    let (sv, sm, nv, nm) = simple_pair(4.0, 6.0, Some(1.92), &[110.0, 261.63, 329.63]);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            let gap = p.gap_before_next_singer.unwrap();
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
        }
        other => panic!("expected Fit at 0.42 s gap, got {other:?}"),
    }

    // Next singer at 1.82 s: earliest start 0.0 ends at 1.50 -> gap = 0.32 s (just outside 0.4).
    let (sv, sm, nv, nm) = simple_pair(4.0, 6.0, Some(1.82), &[110.0, 261.63, 329.63]);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    assert!(matches!(res, PlacementResult::NoFit { reason: NoFitReason::NoRoomBeforeSinger, .. }), "got {res:?}");

    // Next singer at 2.55 s: line fits with gap in [0.4, 1.0].
    let (sv, sm, nv, nm) = simple_pair(4.0, 6.0, Some(2.55), &[110.0, 261.63, 329.63]);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            let gap = p.gap_before_next_singer.unwrap();
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
        }
        other => panic!("expected Fit with ample room, got {other:?}"),
    }
}

#[test]
fn tempo_tolerance_just_inside_and_outside_5_and_10_percent() {
    assert!(tempo_ratio(100.0, 105.0, TEMPO_TOLERANCE).is_some());
    assert!(tempo_ratio(100.0, 109.9, TEMPO_TOLERANCE).is_some());
    assert!(tempo_ratio(100.0, 110.1, TEMPO_TOLERANCE).is_none());

    let line = dummy_line(1.0, 2.5);
    let (sv, sm, nv, nm) = simple_pair(4.0, 8.0, Some(5.0), &[110.0, 261.63, 329.63]);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let src_beats = steady_beats(4.0, 100.0, 0.75);

    // 104.9 BPM (just inside 5 % free zone): cost == 0 when key shift == 0.
    let beats_free = steady_beats(8.0, 104.9, 0.75);
    let fit_free = place_line_with(&line, &src, &src_beats, &next, &beats_free, &[], &MatchOptions::default()).unwrap();
    match fit_free {
        PlacementResult::Fit(p) => assert_eq!(p.cost, 0.0, "inside 5% should be free: {p:?}"),
        other => panic!("expected Fit at 104.9 BPM, got {other:?}"),
    }

    // 109.8 BPM (just inside 10 % limit): allowed, cost > 0.
    let beats_ok = steady_beats(8.0, 109.8, 0.75);
    let fit_ok = place_line_with(&line, &src, &src_beats, &next, &beats_ok, &[], &MatchOptions::default()).unwrap();
    match fit_ok {
        PlacementResult::Fit(p) => assert!(p.cost > 0.0, "between 5% and 10% should cost > 0: {p:?}"),
        other => panic!("expected Fit at 109.8 BPM, got {other:?}"),
    }

    // 110.2 BPM (just outside 10 % limit): refused.
    let beats_bad = steady_beats(8.0, 110.2, 0.75);
    let rejected = place_line_with(&line, &src, &src_beats, &next, &beats_bad, &[], &MatchOptions::default()).unwrap();
    assert!(matches!(rejected, PlacementResult::NoFit { reason: NoFitReason::NoTempoMatch, .. }), "got {rejected:?}");
    assert!((TEMPO_FREE - 0.05).abs() < 1e-12);
}

#[test]
fn key_shift_allows_plus_or_minus_one_but_clamps_out_two() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(6.0, 120.0, 0.75);

    // Vocal is Bb4 (466.16 Hz) over A root/fifth (110 Hz, 220 Hz, 329.63 Hz):
    // Bb over A is b9 (-1.0) and over E is tritone (-0.6). Shifting -1 semitone gives A unison.
    let sn = (4.0 * f64::from(SR)) as usize;
    let nn = (6.0 * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; sn];
    let sm = vec![0.0_f32; sn];
    add_sung(&mut sv, SR, 1.0, 2.5, 466.16, 0.5);
    let mut nv = vec![0.0_f32; nn];
    let mut nm = vec![0.0_f32; nn];
    add_sung(&mut nv, SR, 5.0, 6.0, 440.0, 0.5);
    add_chord(&mut nm, SR, 0.0, 6.0, &[110.0, 220.0, 329.63], 0.25);

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => assert_eq!(p.key_shift, -1, "expected -1 semitone shift: {p:?}"),
        other => panic!("expected Fit with -1 shift, got {other:?}"),
    }

    // Passing key_range: 2 must still clamp to [-1, 1] per #518.
    let opts = MatchOptions { key_range: 2, ..Default::default() };
    let res2 = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &opts).unwrap();
    if let PlacementResult::Fit(p) = res2 {
        assert!((-1..=1).contains(&p.key_shift));
    }
}

#[test]
fn masking_boundary_just_inside_and_outside() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(6.0, 120.0, 0.75);

    let (mut sv, sm, nv, mut nm) = simple_pair(4.0, 6.0, Some(5.0), &[440.0]);
    sv.fill(0.0);
    add_sung(&mut sv, SR, 1.0, 2.5, 440.0, 0.08);
    nm.fill(0.0);
    add_chord(&mut nm, SR, 0.0, 6.0, &[440.0, 880.0], 0.90);

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let strict = MatchOptions { max_masking: 0.30, ..Default::default() };
    let loose = MatchOptions { max_masking: 1.0, ..Default::default() };
    assert!(matches!(
        place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &strict).unwrap(),
        PlacementResult::NoFit { reason: NoFitReason::TooMasked, .. }
    ));
    assert!(matches!(
        place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &loose).unwrap(),
        PlacementResult::Fit(_)
    ));
}

#[test]
fn beat_certainty_boundary_inside_and_outside() {
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.0, 3.0, 440.0, 0.5);
    let src = TwoStems::new(&vocal, &music, SR);

    let above: Vec<Beat> = steady_beats(dur, 120.0, GRID_CERTAINTY_MIN + 0.02);
    let below: Vec<Beat> = steady_beats(dur, 120.0, GRID_CERTAINTY_MIN - 0.02);
    assert!(find_lines(&src, &above, &[]).unwrap().used_beats);
    assert!(!find_lines(&src, &below, &[]).unwrap().used_beats);
}

#[test]
fn word_boundary_prevents_cutting_inside_a_word() {
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.0, 2.5, 440.0, 0.5);
    let words = [WordTime { from: 0.85, to: 1.40 }, WordTime { from: 2.10, to: 2.65 }];
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &words).unwrap();
    assert!(!found.lines.is_empty());
    let l = &found.lines[0];
    assert!(l.from <= 0.85, "should not start inside first word: {l:?}");
    assert!(l.to >= 2.65, "should not end inside last word: {l:?}");
}

#[test]
fn harmony_clash_boundary_and_two_stem_kick_resistance() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(6.0, 120.0, 0.75);

    // Vocal A4 (440 Hz) against tritone Eb (155.56 Hz, 311.13 Hz) with key_range = 0: harsh clash.
    let (sv, sm, nv, mut nm) = simple_pair(4.0, 6.0, Some(5.0), &[155.56, 311.13]);
    // Add strong kick drums every beat: bass root must still be heard clearly over kicks.
    for b in 0..12 {
        add_kick(&mut nm, SR, b as f64 * 0.5, 0.6);
    }
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let clash = MatchOptions { key_range: 0, min_harmony: 0.05, max_masking: 1.0, ..Default::default() };
    let loose = MatchOptions { key_range: 0, min_harmony: 0.0, max_masking: 1.0, ..Default::default() };
    let r_clash = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &clash).unwrap();
    let r_loose = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &loose).unwrap();
    assert!(matches!(r_clash, PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, .. }), "clash={r_clash:?}");
    assert!(matches!(r_loose, PlacementResult::Fit(_)), "loose={r_loose:?}");
}

#[test]
fn line_duration_bounds_just_inside_and_outside() {
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.0, 2.0, 440.0, 0.5);
    let src = TwoStems::new(&vocal, &music, SR);

    let inside = LineOptions { min_seconds: 0.90, max_seconds: 1.50, ..Default::default() };
    let too_short = LineOptions { min_seconds: 1.40, max_seconds: 2.00, ..Default::default() };
    let too_long = LineOptions { min_seconds: 0.20, max_seconds: 0.80, ..Default::default() };
    assert!(!find_lines_with(&src, &[], &[], &inside).unwrap().lines.is_empty());
    assert!(find_lines_with(&src, &[], &[], &too_short).unwrap().lines.is_empty());
    assert!(find_lines_with(&src, &[], &[], &too_long).unwrap().lines.is_empty());
}

#[test]
fn high_band_cymbal_bleed_only_is_ignored() {
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // Pure high-frequency hiss (>= ~4 kHz) in vocal stem.
    let sr = f64::from(SR);
    let a = (1.0 * sr) as usize;
    let b = (3.0 * sr) as usize;
    for (offset, slot) in vocal[a..b].iter_mut().enumerate() {
        let t = (a + offset) as f64 / sr;
        *slot = 0.25 * (core::f64::consts::TAU * 4800.0 * t).sin() as f32;
    }
    let src = TwoStems::new(&vocal, &music, SR);
    assert!(find_lines(&src, &[], &[]).unwrap().lines.is_empty());
}

#[test]
fn multi_note_melody_is_not_misclassified_as_unpitched_rap() {
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; n];
    let sm = vec![0.0_f32; n];
    // 8 distinct notes spanning a full C major scale (plus chromatic passing tone) over 3.2 s.
    // Summing whole-line chroma spreads energy across all 12 pitch classes, yet each frame is pitched.
    let notes = [
        (0.0, 0.35, 261.63), (0.35, 0.35, 293.66), (0.70, 0.35, 329.63), (1.05, 0.35, 349.23),
        (1.40, 0.35, 392.00), (1.75, 0.35, 440.00), (2.10, 0.35, 493.88), (2.45, 0.35, 466.16),
        (2.80, 0.40, 311.13),
    ];
    add_melody(&mut sv, SR, 1.0, &notes, 0.55);
    let line = dummy_line(1.0, 4.2);
    let src_beats = steady_beats(dur, 120.0, 0.75);
    let next_beats = steady_beats(dur, 120.0, 0.75);
    let nv = vec![0.0_f32; n];
    let mut nm = vec![0.0_f32; n];
    add_chord(&mut nm, SR, 0.0, dur, &[130.81, 196.0, 261.63, 329.63], 0.25);

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => assert!(!p.unpitched_rap, "sung melody should stay pitched: {p:?}"),
        PlacementResult::NoFit { reason, .. } => assert_ne!(reason, NoFitReason::NoVoice),
    }
}

#[test]
fn long_continuous_vocal_splits_at_brief_breaths() {
    let dur = 26.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // 24 s of continuous singing with only 0.16 s breath gaps (< max_inner_silence = 0.30 s).
    let mut t = 1.0_f64;
    let mut k = 0;
    while t < 24.0 {
        let end = (t + 4.0).min(24.8);
        add_sung(&mut vocal, SR, t, end, if k % 2 == 0 { 440.0 } else { 523.25 }, 0.5);
        t = end + 0.16;
        k += 1;
    }
    let words = [WordTime { from: 4.5, to: 5.5 }, WordTime { from: 12.0, to: 13.0 }];
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &words).unwrap();
    assert!(!found.lines.is_empty(), "long vocal with brief breaths should yield split lines");
    for l in &found.lines {
        assert!(l.duration() <= 16.0);
        for w in &words {
            assert!(!(l.from > w.from && l.from < w.to), "cut start inside {w:?}: {l:?}");
            assert!(!(l.to > w.from && l.to < w.to), "cut end inside {w:?}: {l:?}");
        }
    }
}

#[test]
fn longer_hook_ranks_above_sub_second_fragment() {
    let dur = 18.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // Short repeated fragment (~0.45 s) earlier in the track.
    add_sung(&mut vocal, SR, 1.0, 1.45, 523.25, 0.55);
    add_sung(&mut vocal, SR, 5.0, 5.45, 523.25, 0.55);
    // Full repeated chorus line (~2.4 s) later in the track.
    let hook = [(0.0, 0.6, 440.0), (0.6, 0.6, 523.25), (1.2, 0.6, 659.25), (1.8, 0.6, 523.25)];
    add_melody(&mut vocal, SR, 8.0, &hook, 0.55);
    add_melody(&mut vocal, SR, 12.0, &hook, 0.55);

    let beats = steady_beats(dur, 120.0, 0.75);
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &beats, &[]).unwrap();
    assert!(found.lines.len() >= 2, "{found:?}");
    assert!(found.lines[0].duration() >= 1.8, "full hook should rank above 0.45 s fragment: {:?}", found.lines);
}

#[test]
fn brief_bleed_blip_does_not_block_next_song_intro() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(8.0, 120.0, 0.75);
    let (sv, sm, mut nv, nm) = simple_pair(4.0, 8.0, Some(5.0), &[110.0, 261.63, 329.63]);
    // Add an isolated 80 ms bleed blip at 0.50 s before the real singer starts at 5.0 s.
    add_sung(&mut nv, SR, 0.50, 0.58, 440.0, 0.45);

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            let gap = p.gap_before_next_singer.expect("real singer at 5.0 s should be detected");
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
            assert!(p.ends_at >= 3.9 && p.ends_at <= 4.7, "should place before real singer at 5.0 s: {p:?}");
        }
        other => panic!("expected Fit ignoring 80 ms blip, got {other:?}"),
    }
}

#[test]
fn next_singer_with_short_syllables_and_gaps_is_detected() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(8.0, 120.0, 0.75);
    let (sv, sm, mut nv, nm) = simple_pair(4.0, 8.0, Some(4.0), &[110.0, 261.63, 329.63]);
    // 100 ms syllables with 60 ms gaps starting at 2.8 s (never 8 consecutive active 20 ms steps).
    let mut t = 2.8_f64;
    while t + 0.10 < 3.95 {
        add_sung(&mut nv, SR, t, t + 0.10, 440.0, 0.5);
        t += 0.16;
    }

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            assert!(p.ends_at <= 2.45, "line must end before 100 ms syllables at 2.8 s: {p:?}");
            let gap = p.gap_before_next_singer.expect("syllables should be detected as next singer");
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
        }
        other => panic!("expected Fit before short syllables at 2.8 s, got {other:?}"),
    }
}

#[test]
fn next_singer_single_short_word_before_pause_is_detected() {
    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(8.0, 120.0, 0.75);
    let (sv, sm, mut nv, nm) = simple_pair(4.0, 8.0, None, &[110.0, 261.63, 329.63]);
    // One short 120 ms opening word at 3.2 s followed by silence.
    add_sung(&mut nv, SR, 3.20, 3.32, 440.0, 0.5);

    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            assert!(p.ends_at <= 2.85, "line must end before short word at 3.2 s: {p:?}");
            let gap = p.gap_before_next_singer.expect("short word should be detected as next singer");
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
        }
        other => panic!("expected Fit before short word at 3.2 s, got {other:?}"),
    }
}

#[test]
fn pickup_line_keeps_beat_phase_over_even_chord() {
    // Source at 120 BPM (0.5 s beat); line starts at 1.25 s (half a beat early / phase 0.5).
    let src_dur = 5.0;
    let next_dur = 8.0;
    let sn = (src_dur * f64::from(SR)) as usize;
    let nn = (next_dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; sn];
    let sm = vec![0.0_f32; sn];
    add_sung(&mut sv, SR, 1.25, 2.75, 440.0, 0.5);
    let nv = vec![0.0_f32; nn];
    let mut nm = vec![0.0_f32; nn];
    add_chord(&mut nm, SR, 0.0, next_dur, &[110.0, 261.63, 329.63], 0.25);

    let line = dummy_line(1.25, 2.75);
    let src_beats = steady_beats(src_dur, 120.0, 0.8);
    let next_beats = steady_beats(next_dur, 120.0, 0.8);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let res = place_line_with(&line, &src, &src_beats, &next, &next_beats, &[], &MatchOptions::default()).unwrap();
    match res {
        PlacementResult::Fit(p) => {
            let phase = (p.at / 0.5).rem_euclid(1.0);
            assert!((phase - 0.5).abs() < 0.02, "pickup should preserve 0.5 beat phase, got at={} (phase={phase})", p.at);
        }
        other => panic!("expected Fit over even chord, got {other:?}"),
    }
}

#[test]
fn shared_word_does_not_emit_duplicate_lines() {
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.0, 2.0, 440.0, 0.5);
    add_sung(&mut vocal, SR, 2.4, 3.4, 523.25, 0.5);
    // Single word spanning the gap pushes both raw spans to the same merged region.
    let words = [WordTime { from: 1.9, to: 2.5 }];
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &words).unwrap();
    assert_eq!(found.lines.len(), 1, "expected 1 deduplicated line, got {:?}", found.lines);
}

#[test]
fn touching_words_over_long_verse_stay_separate() {
    let dur = 24.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // Continuous 20 s verse with touching word boundaries (w[i].to == w[i+1].from) and silent
    // breath dips at shared word edges (e.g. 9.0..9.2 s and 13.0..13.2 s).
    let mut words = Vec::new();
    let mut t = 1.0_f64;
    while t < 21.0 {
        let end = t + 2.0;
        words.push(WordTime { from: t, to: end });
        let is_gap_edge = (t - 9.0).abs() < 1e-6 || (t - 13.0).abs() < 1e-6;
        let start_tone = if is_gap_edge { t + 0.16 } else { t };
        add_sung(&mut vocal, SR, start_tone, end, 440.0, 0.5);
        t = end;
    }
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &words).unwrap();
    assert!(!found.lines.is_empty(), "touching words must not collapse whole >16 s verse into one word");
    for l in &found.lines {
        assert!(l.duration() <= 16.0);
        for w in &words {
            assert!(!(l.from > w.from && l.from < w.to), "cut start inside {w:?}: {l:?}");
            assert!(!(l.to > w.from && l.to < w.to), "cut end inside {w:?}: {l:?}");
        }
    }
}

#[test]
fn mixed_harmony_and_masking_refusals_do_not_report_no_room() {
    // No next singer at all: first half is quiet and clashing (Eb over A), second half is loud
    // and harmonizing (A). Every position fails for either harmony or masking, never room.
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; (4.0 * f64::from(SR)) as usize];
    let sm = vec![0.0_f32; sv.len()];
    add_sung(&mut sv, SR, 1.0, 2.5, 440.0, 0.10);

    let nv = vec![0.0_f32; n];
    let mut nm = vec![0.0_f32; n];
    add_chord(&mut nm, SR, 0.0, 4.0, &[155.56, 311.13], 0.05);
    add_chord(&mut nm, SR, 4.0, 8.0, &[440.0, 880.0], 0.90);

    let line = dummy_line(1.0, 2.5);
    let src_beats = steady_beats(4.0, 120.0, 0.75);
    let next_beats = steady_beats(8.0, 120.0, 0.75);
    let opts = MatchOptions { key_range: 0, min_harmony: 0.45, max_masking: 0.30, ..Default::default() };
    let res = place_line_with(&line, &TwoStems::new(&sv, &sm, SR), &src_beats, &TwoStems::new(&nv, &nm, SR), &next_beats, &[], &opts).unwrap();
    match res {
        PlacementResult::NoFit { reason, .. } => {
            assert!(
                matches!(reason, NoFitReason::HarmonyClash | NoFitReason::TooMasked),
                "expected HarmonyClash or TooMasked with no next singer, got {reason:?}"
            );
        }
        other => panic!("expected NoFit, got {other:?}"),
    }
}

#[test]
fn non_finite_line_bounds_return_no_voice() {
    let (sv, sm, nv, nm) = simple_pair(4.0, 6.0, None, &[110.0, 261.63, 329.63]);
    let line = dummy_line(f64::NAN, 2.5);
    let res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &[],
        &TwoStems::new(&nv, &nm, SR),
        &[],
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    assert!(matches!(res, PlacementResult::NoFit { reason: NoFitReason::NoVoice, .. }), "got {res:?}");
}

#[test]
fn sung_harmony_requires_clear_fit_and_good_weakest_bar() {
    // 1. Default min_harmony (0.65) rejects a line scoring in the old 0.42..=0.58 band
    //    and accepts a clearly consonant line without calling it "acceptable".
    let dur = 10.0;
    let sn = (dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; sn];
    let sm = vec![0.0_f32; sn];
    add_sung(&mut sv, SR, 0.0, 8.0, 440.0, 0.5);
    let line = dummy_line(0.0, 8.0);
    let src_beats = steady_beats(dur, 120.0, 0.75);
    let next_beats = steady_beats(dur, 120.0, 0.75);
    let nv = vec![0.0_f32; sn];

    // Good backing: pure A minor unison/triad across all 4 bars.
    let mut nm_good = vec![0.0_f32; sn];
    add_chord(&mut nm_good, SR, 0.0, dur, &[110.0, 220.0, 329.63], 0.25);
    let good = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &src_beats,
        &TwoStems::new(&nv, &nm_good, SR),
        &next_beats,
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    match good {
        PlacementResult::Fit(p) => {
            assert!(p.harmony >= 0.65, "expected clear harmony >= 0.65: {p:?}");
            assert!(p.harmony_min >= 0.50, "expected bar harmony >= 0.50: {p:?}");
            assert!(!p.reason.to_ascii_lowercase().contains("acceptable"), "reason={}", p.reason);
        }
        other => panic!("expected Fit on consonant backing, got {other:?}"),
    }

    // 3 consonant bars (A) + 1 clashing bar (Bb + Eb tritone against A) -> mean harmony >= 0.65
    // while bar 4 clashes below 0.50.
    let mut nm_bad_bar = vec![0.0_f32; sn];
    add_chord(&mut nm_bad_bar, SR, 0.0, 6.0, &[110.0, 220.0, 329.63], 0.25);
    add_chord(&mut nm_bad_bar, SR, 6.0, 8.0, &[116.54, 233.08, 311.13], 0.25);
    add_chord(&mut nm_bad_bar, SR, 8.0, dur, &[110.0, 220.0, 329.63], 0.25);
    let strict_bar = MatchOptions { key_range: 0, ..Default::default() };
    let bad_bar_res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &src_beats,
        &TwoStems::new(&nv, &nm_bad_bar, SR),
        &next_beats,
        &[],
        &strict_bar,
    )
    .unwrap();
    assert!(
        matches!(bad_bar_res, PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, .. }),
        "expected HarmonyClash when one bar clashes badly, got {bad_bar_res:?}"
    );
    // Lowering min_harmony_bar only confirms the mean harmony itself was >= 0.65.
    let avg_only = MatchOptions { key_range: 0, min_harmony_bar: 0.0, ..Default::default() };
    assert!(
        matches!(
            place_line_with(
                &line,
                &TwoStems::new(&sv, &sm, SR),
                &src_beats,
                &TwoStems::new(&nv, &nm_bad_bar, SR),
                &next_beats,
                &[],
                &avg_only,
            )
            .unwrap(),
            PlacementResult::Fit(_)
        ),
        "average harmony should pass when min_harmony_bar is disabled"
    );

    // A line scoring in the old 0.42..=0.58 band is refused by default min_harmony (0.65).
    let mut nm_borderline = vec![0.0_f32; sn];
    add_chord(&mut nm_borderline, SR, 0.0, 4.0, &[110.0, 220.0, 329.63], 0.25);
    add_chord(&mut nm_borderline, SR, 4.0, 8.0, &[116.54, 233.08, 311.13], 0.25);
    add_chord(&mut nm_borderline, SR, 8.0, dur, &[116.54, 233.08, 311.13], 0.25);
    let borderline_res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &src_beats,
        &TwoStems::new(&nv, &nm_borderline, SR),
        &next_beats,
        &[],
        &MatchOptions { key_range: 0, ..Default::default() },
    )
    .unwrap();
    match borderline_res {
        PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, diagnostics, .. } => {
            let h = diagnostics.best_harmony.expect("best_harmony reported");
            assert!((0.40..0.65).contains(&h), "expected borderline harmony in 0.40..0.65, got {h}");
        }
        other => panic!("expected HarmonyClash on borderline harmony, got {other:?}"),
    }
}

#[test]
fn uncertain_beat_in_either_song_returns_uncertain_beat() {
    let (sv, sm, nv, nm) = simple_pair(4.0, 6.0, Some(5.0), &[110.0, 220.0, 329.63]);
    let line = dummy_line(1.0, 2.5);
    let src = TwoStems::new(&sv, &sm, SR);
    let next = TwoStems::new(&nv, &nm, SR);
    let sure_src = steady_beats(4.0, 120.0, 0.75);
    let sure_next = steady_beats(6.0, 120.0, 0.75);
    let weak_src = steady_beats(4.0, 120.0, GRID_CERTAINTY_MIN - 0.05);
    let weak_next = steady_beats(6.0, 120.0, GRID_CERTAINTY_MIN - 0.05);

    // Source certain, next uncertain -> UncertainBeat.
    assert!(matches!(
        place_line_with(&line, &src, &sure_src, &next, &weak_next, &[], &MatchOptions::default()).unwrap(),
        PlacementResult::NoFit { reason: NoFitReason::UncertainBeat, .. }
    ));
    // Source uncertain, next certain -> UncertainBeat.
    assert!(matches!(
        place_line_with(&line, &src, &weak_src, &next, &sure_next, &[], &MatchOptions::default()).unwrap(),
        PlacementResult::NoFit { reason: NoFitReason::UncertainBeat, .. }
    ));
    // Both missing -> UncertainBeat.
    assert!(matches!(
        place_line_with(&line, &src, &[], &next, &[], &[], &MatchOptions::default()).unwrap(),
        PlacementResult::NoFit { reason: NoFitReason::UncertainBeat, .. }
    ));
    // Both certain -> Fit with tempo_known == true.
    match place_line_with(&line, &src, &sure_src, &next, &sure_next, &[], &MatchOptions::default()).unwrap() {
        PlacementResult::Fit(p) => assert!(p.tempo_known),
        other => panic!("expected Fit when both beats are certain, got {other:?}"),
    }
}

#[test]
fn weak_voice_against_source_music_is_refused() {
    let dur = 6.0;
    let sn = (dur * f64::from(SR)) as usize;
    let mut sm_loud = vec![0.0_f32; sn];
    add_chord(&mut sm_loud, SR, 0.0, dur, &[110.0, 164.81, 220.0, 277.18], 0.70);
    let mut sv_weak = vec![0.0_f32; sn];
    add_sung(&mut sv_weak, SR, 1.0, 3.0, 440.0, 0.45);
    let mut sv_strong = vec![0.0_f32; sn];
    add_sung(&mut sv_strong, SR, 1.0, 3.0, 440.0, 0.85);

    let beats = steady_beats(dur, 120.0, 0.75);
    assert!(find_lines(&TwoStems::new(&sv_weak, &sm_loud, SR), &beats, &[]).unwrap().lines.is_empty());
    assert!(!find_lines(&TwoStems::new(&sv_strong, &sm_loud, SR), &beats, &[]).unwrap().lines.is_empty());

    let nv = vec![0.0_f32; sn];
    let mut nm = vec![0.0_f32; sn];
    add_chord(&mut nm, SR, 0.0, dur, &[110.0, 220.0, 329.63], 0.25);
    let next = TwoStems::new(&nv, &nm, SR);
    let line = dummy_line(1.0, 3.0);

    let weak_res = place_line_with(
        &line,
        &TwoStems::new(&sv_weak, &sm_loud, SR),
        &beats,
        &next,
        &beats,
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    assert!(
        matches!(weak_res, PlacementResult::NoFit { reason: NoFitReason::WeakVoice, .. }),
        "expected WeakVoice, got {weak_res:?}"
    );
    let strong_res = place_line_with(
        &line,
        &TwoStems::new(&sv_strong, &sm_loud, SR),
        &beats,
        &next,
        &beats,
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    assert!(matches!(strong_res, PlacementResult::Fit(_)), "expected Fit for strong voice, got {strong_res:?}");
}

#[test]
fn voice_gate_boundary_just_inside_and_outside_all_three_limits() {
    let dur = 4.0;
    let sn = (dur * f64::from(SR)) as usize;
    let opts = VoiceGateOptions::default();

    // 1. Active voice-to-music ratio (-1.0 dB): just above (-0.5 dB) passes, just below (-1.3 dB) fails.
    let mut music = vec![0.0_f32; sn];
    add_chord(&mut music, SR, 0.0, dur, &[220.0, 330.0], 0.40);
    let mut v_above = vec![0.0_f32; sn];
    add_sung(&mut v_above, SR, 0.5, 3.5, 440.0, 0.48);
    let mut v_below = vec![0.0_f32; sn];
    add_sung(&mut v_below, SR, 0.5, 3.5, 440.0, 0.44);
    let r_above = check_voice_gate(&TwoStems::new(&v_above, &music, SR), 0.5, 3.5, &opts).unwrap();
    let r_below = check_voice_gate(&TwoStems::new(&v_below, &music, SR), 0.5, 3.5, &opts).unwrap();
    assert!(r_above.passed(), "expected above -1 dB to pass: {r_above:?}");
    assert!(r_above.active_voice_to_music_db > -1.0 && r_above.active_voice_to_music_db < 0.0, "{r_above:?}");
    assert_eq!(r_below.reason, Some(VoiceGateReason::TooQuietAgainstMusic), "{r_below:?}");
    assert!(r_below.active_voice_to_music_db < -1.0 && r_below.active_voice_to_music_db > -2.0, "{r_below:?}");

    // 2. Loudness invariance across -20 dB gain shift.
    let quiet_v: Vec<f32> = v_above.iter().map(|&x| x * 0.1).collect();
    let quiet_m: Vec<f32> = music.iter().map(|&x| x * 0.1).collect();
    let r_scaled = check_voice_gate(&TwoStems::new(&quiet_v, &quiet_m, SR), 0.5, 3.5, &opts).unwrap();
    assert!(r_scaled.passed(), "{r_scaled:?}");
    assert!((r_above.active_voice_to_music_db - r_scaled.active_voice_to_music_db).abs() < 0.02);

    // 3. Sub-bass bleed share (0.10): 70 Hz tone just under vs just over 10 % of vocal energy.
    let mut v_sub_ok = v_above.clone();
    let mut v_sub_bad = v_above.clone();
    add_chord(&mut v_sub_ok, SR, 0.5, 3.5, &[70.0], 0.06);
    add_chord(&mut v_sub_bad, SR, 0.5, 3.5, &[70.0], 0.18);
    let r_sub_ok = check_voice_gate(&TwoStems::new(&v_sub_ok, &music, SR), 0.5, 3.5, &opts).unwrap();
    let r_sub_bad = check_voice_gate(&TwoStems::new(&v_sub_bad, &music, SR), 0.5, 3.5, &opts).unwrap();
    assert!(r_sub_ok.passed(), "expected low sub-bass to pass: {r_sub_ok:?}");
    assert_eq!(r_sub_bad.reason, Some(VoiceGateReason::SubBassBleed), "{r_sub_bad:?}");

    // 4. Time-domain correlation (0.15): uncorrelated passes, 25 % leak copy fails.
    let mut v_corr_bad = v_above.clone();
    for (dst, &m) in v_corr_bad.iter_mut().zip(&music) {
        *dst += 0.25 * m;
    }
    let r_corr_bad = check_voice_gate(&TwoStems::new(&v_corr_bad, &music, SR), 0.5, 3.5, &opts).unwrap();
    assert_eq!(r_corr_bad.reason, Some(VoiceGateReason::MusicCorrelated), "{r_corr_bad:?}");
}

#[test]
fn whole_line_of_4_to_12_seconds_ranks_above_fragment_and_long_span() {
    let dur = 32.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // Distinct non-repeating melodies across wide pitch jumps so lyrical score stays high
    // and duration weighting decides the order:
    // 2.5 s fragment at 1.0..3.5 s.
    add_melody(&mut vocal, SR, 1.0, &[(0.0, 1.25, 220.0), (1.25, 1.25, 880.0)], 0.55);
    // 6.0 s whole line at 5.0..11.0 s.
    add_melody(
        &mut vocal,
        SR,
        5.0,
        &[
            (0.0, 1.0, 261.63), (1.0, 1.0, 659.25), (2.0, 1.0, 349.23),
            (3.0, 1.0, 932.33), (4.0, 1.0, 440.00), (5.0, 1.0, 783.99),
        ],
        0.55,
    );
    // 15.0 s long span at 13.0..28.0 s.
    add_melody(
        &mut vocal,
        SR,
        13.0,
        &[
            (0.0, 1.0, 196.00), (1.0, 1.0, 587.33), (2.0, 1.0, 293.66), (3.0, 1.0, 739.99),
            (4.0, 1.0, 392.00), (5.0, 1.0, 622.25), (6.0, 1.0, 246.94), (7.0, 1.0, 830.61),
            (8.0, 1.0, 329.63), (9.0, 1.0, 554.37), (10.0, 1.0, 233.08), (11.0, 1.0, 698.46),
            (12.0, 1.0, 311.13), (13.0, 1.0, 987.77), (14.0, 1.0, 277.18),
        ],
        0.55,
    );

    let beats = steady_beats(dur, 120.0, 0.75);
    let found = find_lines(&TwoStems::new(&vocal, &music, SR), &beats, &[]).unwrap();
    assert!(
        found.lines.len() >= 3,
        "expected 3 lines, got {:?} (note={:?})",
        found.lines.iter().map(|l| (l.from, l.to, l.duration(), l.confidence)).collect::<Vec<_>>(),
        found.note
    );
    let top_dur = found.lines[0].duration();
    assert!(
        (4.0..=12.0).contains(&top_dur),
        "expected 4..=12 s line to rank first, got {:?}",
        found.lines.iter().map(|l| (l.duration(), l.confidence, l.score.lyrical, l.score.hook)).collect::<Vec<_>>()
    );
}
