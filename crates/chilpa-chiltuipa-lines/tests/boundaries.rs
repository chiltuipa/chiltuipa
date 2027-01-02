//! Boundary tests: for each rule, one example just inside and one just outside the limit.

mod common;

use chilpa_chiltuipa_beats::Beat;
use chilpa_chiltuipa_lines::{
    find_lines, find_lines_with, place_line_with, tempo_ratio, LiftedLine, LineOptions,
    MatchOptions, NoFitReason, PhraseScore, PlacementResult, TwoStems, WordTime,
    GRID_CERTAINTY_MIN, TEMPO_FREE, TEMPO_TOLERANCE,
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
fn tempo_tolerance_just_inside_and_outside_5_and_6_percent() {
    assert!(tempo_ratio(100.0, 105.0, TEMPO_TOLERANCE).is_some());
    assert!((TEMPO_TOLERANCE - 0.06).abs() < 1e-12);
    // Same speed, double time and half time, faster and slower.
    for fold in [1.0, 2.0, 0.5] {
        assert!(tempo_ratio(100.0, 105.9 * fold, TEMPO_TOLERANCE).is_some());
        assert!(tempo_ratio(100.0, 106.1 * fold, TEMPO_TOLERANCE).is_none());
        assert!(tempo_ratio(100.0, 94.1 * fold, TEMPO_TOLERANCE).is_some());
        assert!(tempo_ratio(100.0, 93.9 * fold, TEMPO_TOLERANCE).is_none());
    }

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

    // Asking for more than 6 % does not widen the limit.
    let wide = MatchOptions { tempo_tolerance: 0.10, ..Default::default() };
    for fold in [1.0, 2.0, 0.5] {
        for (inside, outside) in [(105.9, 106.1), (94.1, 93.9)] {
            // Just inside the 6 % limit: allowed, cost > 0.
            let beats_ok = steady_beats(8.0, inside * fold, 0.75);
            match place_line_with(&line, &src, &src_beats, &next, &beats_ok, &[], &MatchOptions::default()).unwrap() {
                PlacementResult::Fit(p) => assert!(p.cost > 0.0, "between 5% and 6% should cost > 0: {p:?}"),
                other => panic!("expected Fit at {} BPM, got {other:?}", inside * fold),
            }
            // Just outside: refused, and the reason names the limit.
            let beats_bad = steady_beats(8.0, outside * fold, 0.75);
            for opts in [MatchOptions::default(), wide] {
                match place_line_with(&line, &src, &src_beats, &next, &beats_bad, &[], &opts).unwrap() {
                    PlacementResult::NoFit { reason: NoFitReason::NoTempoMatch, message, .. } => {
                        assert!(message.contains("6%"), "got {message}");
                    }
                    other => panic!("expected NoTempoMatch at {} BPM, got {other:?}", outside * fold),
                }
            }
        }
    }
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
    // Single word spanning the gap pushes both raw spans outward past the word, stopping at
    // the 0.40 s cap in full voice. With require_silent_edges: true neither full-voice cut passes;
    // with require_silent_edges: false the two overlapping spans deduplicate to 1 line.
    let words = [WordTime { from: 1.9, to: 2.5 }];
    let src = TwoStems::new(&vocal, &music, SR);
    assert!(find_lines(&src, &[], &words).unwrap().lines.is_empty());
    let loose = LineOptions { require_silent_edges: false, min_quality: 0.0, ..Default::default() };
    let found = find_lines_with(&src, &[], &words, &loose).unwrap();
    assert_eq!(found.lines.len(), 1, "expected 1 deduplicated line, got {:?}", found.lines);
    assert!(!found.lines[0].tags.contains(&chilpa_chiltuipa_lines::LineReason::SilentEdges));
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
    add_sung(&mut sv_weak, SR, 1.0, 3.0, 440.0, 0.08);
    let mut sv_strong = vec![0.0_f32; sn];
    add_sung(&mut sv_strong, SR, 1.0, 3.0, 440.0, 0.45);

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

#[test]
fn long_span_without_words_skips_syllable_dips_and_ends_at_breath() {
    // 22 s continuous varied melody (1.0..23.0 s) exceeding max_seconds (16.0 s), no word times:
    // - syllable dips of 40-80 ms (18 dB down, amp ratio ~0.126) near the middle (10.5, 11.5, 12.5 s)
    // - one real breath of 220 ms (150-250 ms) further away at 15.00..15.22 s.
    let dur = 24.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    // Wide non-repeating intervals so both split phrases remain lyrical above min_quality.
    let notes = [
        196.00, 880.00, 261.63, 739.99, 329.63, 987.77, 233.08, 659.25,
        392.00, 220.00, 783.99, 293.66, 932.33, 246.94, 622.25, 349.23,
        830.61, 277.18, 698.46, 311.13, 587.33, 440.00,
    ];
    for (k, &f0) in notes.iter().enumerate() {
        let t0 = 1.0 + k as f64;
        add_sung(&mut vocal, SR, t0, t0 + 1.02, f0, 0.5);
    }

    let sr = f64::from(SR);
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for &(dip_start, dip_len) in &[(10.5, 0.06), (11.5, 0.08), (12.5, 0.04)] {
        let a = (dip_start * sr) as usize;
        let b = ((dip_start + dip_len) * sr) as usize;
        for s in &mut vocal[a..b] {
            *s *= dip_atten;
        }
    }
    // One real breath of 220 ms at 15.00..15.22 s.
    let ba = (15.00 * sr) as usize;
    let bb = (15.22 * sr) as usize;
    vocal[ba..bb].fill(0.0);

    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &[]).unwrap();
    assert!(!found.lines.is_empty(), "expected line ending at the 220 ms breath: {found:?}");
    let first = found.lines.iter().min_by(|a, b| a.from.total_cmp(&b.from)).unwrap();
    assert!(
        (first.to - 15.0).abs() <= 0.12,
        "line must end at the real breath (~15.0 s), not a syllable dip: {first:?}"
    );
    for l in &found.lines {
        assert!(
            !((l.to > 10.3 && l.to < 10.8) || (l.to > 11.3 && l.to < 11.8) || (l.to > 12.3 && l.to < 12.8)),
            "line ended inside a 40-80 ms syllable dip: {l:?}"
        );
    }
}

#[test]
fn long_span_with_only_syllable_dips_is_omitted_without_words() {
    // 22 s continuous varied melody with only 40-80 ms (18 dB) syllable dips and no breath or
    // bar-end pause: better to leave the stretch out than to cut a word.
    let dur = 24.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    let notes = [
        261.63, 392.00, 311.13, 466.16, 293.66, 440.00, 349.23, 523.25,
        246.94, 415.30, 329.63, 493.88, 277.18, 466.16, 369.99, 554.37,
        220.00, 392.00, 311.13, 523.25, 293.66, 493.88,
    ];
    for (k, &f0) in notes.iter().enumerate() {
        let t0 = 1.0 + k as f64;
        add_sung(&mut vocal, SR, t0, t0 + 1.02, f0, 0.5);
    }
    let sr = f64::from(SR);
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for &(dip_start, dip_len) in &[(6.0, 0.05), (9.5, 0.06), (11.5, 0.08), (13.0, 0.04), (16.0, 0.06)] {
        let a = (dip_start * sr) as usize;
        let b = ((dip_start + dip_len) * sr) as usize;
        for s in &mut vocal[a..b] {
            *s *= dip_atten;
        }
    }

    let found = find_lines(&TwoStems::new(&vocal, &music, SR), &[], &[]).unwrap();
    assert!(
        found.lines.is_empty(),
        "stretch with only syllable dips and no breath should be left out: {:?}",
        found.lines.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>()
    );
}

#[test]
fn line_without_words_splits_at_bar_end_clear_pause() {
    // 22 s continuous varied melody at 120 BPM (bar = 2.0 s).
    // - 60 ms mid-bar syllable dips near the middle (11.0, 12.6 s)
    // - a 160 ms clear pause right at the bar end 14.0 s (13.92..14.08 s).
    let dur = 24.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    let notes = [
        196.00, 880.00, 261.63, 739.99, 329.63, 987.77, 233.08, 659.25,
        392.00, 220.00, 783.99, 293.66, 932.33, 246.94, 622.25, 349.23,
        830.61, 277.18, 698.46, 311.13, 587.33, 440.00,
    ];
    for (k, &f0) in notes.iter().enumerate() {
        let t0 = 1.0 + k as f64;
        add_sung(&mut vocal, SR, t0, t0 + 1.02, f0, 0.5);
    }
    let sr = f64::from(SR);
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for &(dip_start, dip_len) in &[(11.0, 0.06), (12.6, 0.06)] {
        let a = (dip_start * sr) as usize;
        let b = ((dip_start + dip_len) * sr) as usize;
        for s in &mut vocal[a..b] {
            *s *= dip_atten;
        }
    }
    let pa = (13.92 * sr) as usize;
    let pb = (14.08 * sr) as usize;
    vocal[pa..pb].fill(0.0);

    let beats = steady_beats(dur, 120.0, 0.80);
    let found = find_lines(&TwoStems::new(&vocal, &music, SR), &beats, &[]).unwrap();
    assert!(!found.lines.is_empty(), "expected split at bar-end clear pause: {found:?}");
    let first = found.lines.iter().min_by(|a, b| a.from.total_cmp(&b.from)).unwrap();
    assert!(
        (first.to - 13.92).abs() <= 0.12,
        "line should end at bar-end clear pause (~13.92 s): {first:?}"
    );
}

#[test]
fn early_word_end_keeps_voice_until_20db_fall_or_04s() {
    // 1. Word ends early at 3.00 s, followed by a 50 ms (-18 dB) closure and remaining syllable
    //    to 3.22 s, then silence: voice is kept until it falls 20 dB (~3.22 s).
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let sr = f64::from(SR);
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.00, 3.22, 440.0, 0.5);
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for s in &mut vocal[(3.01 * sr) as usize..(3.06 * sr) as usize] {
        *s *= dip_atten;
    }
    let words = [WordTime { from: 1.00, to: 3.00 }];
    let opts_dip = LineOptions { max_inner_silence: 0.02, ..Default::default() };
    let found = find_lines_with(&TwoStems::new(&vocal, &music, SR), &[], &words, &opts_dip).unwrap();
    assert!(!found.lines.is_empty(), "expected line with early word end: {found:?}");
    let l = &found.lines[0];
    assert!(
        l.to >= 3.20 && l.to <= 3.40,
        "voice after early word end should survive 18 dB dip until 20 dB fall (~3.22 s): {l:?}"
    );

    // 2. Line snaps out to word end 3.00 s (because of an internal dip at 2.85..2.91 s), while
    //    loud voice continues to 4.50 s: walking forward past word.to caps at 0.4 s (<= 3.42 s),
    //    and since it lands in full voice it must not count or be described as silent.
    let mut long_tail = vec![0.0_f32; n];
    add_sung(&mut long_tail, SR, 1.00, 4.50, 440.0, 0.5);
    for s in &mut long_tail[(2.85 * sr) as usize..(2.91 * sr) as usize] {
        *s *= dip_atten;
    }
    let opts_cap_strict = LineOptions { max_inner_silence: 0.02, max_seconds: 2.50, ..Default::default() };
    let found_strict = find_lines_with(&TwoStems::new(&long_tail, &music, SR), &[], &words, &opts_cap_strict).unwrap();
    assert!(
        found_strict.lines.is_empty(),
        "full-voice edge at 0.4 s cap must not pass require_silent_edges: {:?}",
        found_strict.lines
    );
    let opts_cap_loose = LineOptions {
        max_inner_silence: 0.02,
        max_seconds: 2.50,
        require_silent_edges: false,
        ..Default::default()
    };
    let found_cap = find_lines_with(&TwoStems::new(&long_tail, &music, SR), &[], &words, &opts_cap_loose).unwrap();
    let l2 = found_cap
        .lines
        .first()
        .expect("expected capped line ending within 0.4 s of early word end");
    assert!(
        l2.to >= 3.36 && l2.to <= 3.42,
        "voice kept after word end must be capped at 0.4 s: {l2:?}"
    );
    assert_eq!(l2.score.end, 0.0, "full-voice capped end must not score as silent: {l2:?}");
    assert!(
        !l2.tags.contains(&chilpa_chiltuipa_lines::LineReason::SilentEdges),
        "full-voice capped end must not claim SilentEdges: {l2:?}"
    );
    assert!(
        !l2.reason.to_ascii_lowercase().contains("silence"),
        "full-voice capped end must not describe silence: {l2:?}"
    );
}

#[test]
fn start_of_line_keeps_quiet_first_consonant_with_and_without_words() {
    // Real breath 0.0..1.0 s, quiet initial consonant (-16 dB) at 1.00..1.09 s,
    // loud vowel at 1.09..4.00 s, real breath 4.00..6.00 s.
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    let cons_amp = 0.5 * 10.0_f32.powf(-16.0 / 20.0);
    add_sung(&mut vocal, SR, 1.00, 1.09, 1200.0, cons_amp);
    add_sung(&mut vocal, SR, 1.09, 4.00, 440.0, 0.5);

    // Without word times: must start at or before 1.02 s (not drop the first consonant to 1.09 s).
    let found_no_words = find_lines(&TwoStems::new(&vocal, &music, SR), &[], &[]).unwrap();
    assert!(!found_no_words.lines.is_empty(), "expected line without words: {found_no_words:?}");
    assert!(
        found_no_words.lines[0].from <= 1.02,
        "start without words dropped the first consonant: {:?}",
        found_no_words.lines[0]
    );

    // With word time starting late at 1.12 s: must walk back and keep the first consonant.
    let words = [WordTime { from: 1.12, to: 4.00 }];
    let found_words = find_lines(&TwoStems::new(&vocal, &music, SR), &[], &words).unwrap();
    assert!(!found_words.lines.is_empty(), "expected line with late word start: {found_words:?}");
    assert!(
        found_words.lines[0].from <= 1.02,
        "start with late word time dropped the first consonant: {:?}",
        found_words.lines[0]
    );
}

#[test]
fn start_and_end_without_words_do_not_cut_at_short_consonant_dip() {
    // Initial consonant 1.00..1.06 s, 50 ms (-18 dB) closure dip 1.06..1.11 s, vowel 1.11..3.50 s,
    // 50 ms (-18 dB) closure dip 3.50..3.55 s, final consonant 3.55..3.63 s.
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 1.00, 3.63, 440.0, 0.5);
    let sr = f64::from(SR);
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for &(dip_start, dip_len) in &[(1.06, 0.05), (3.50, 0.05)] {
        let a = (dip_start * sr) as usize;
        let b = ((dip_start + dip_len) * sr) as usize;
        for s in &mut vocal[a..b] {
            *s *= dip_atten;
        }
    }
    // Use a small max_inner_silence so collect_active_spans splits at the 50 ms dips too.
    let opts = LineOptions { max_inner_silence: 0.02, ..Default::default() };
    let found = find_lines_with(&TwoStems::new(&vocal, &music, SR), &[], &[], &opts).unwrap();
    assert_eq!(found.lines.len(), 1, "expected 1 whole line keeping both consonants: {:?}", found.lines);
    let l = &found.lines[0];
    assert!(l.from <= 1.02, "first consonant was cut: {l:?}");
    assert!(l.to >= 3.61, "final consonant was cut: {l:?}");
}

#[test]
fn short_dip_with_no_breath_is_rejected_even_when_max_inner_silence_is_small() {
    // Voice starts at t=0 and ends at t=dur with only a 60 ms dip at 2.0 s (no breath anywhere).
    let dur = 4.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let music = vec![0.0_f32; n];
    add_sung(&mut vocal, SR, 0.0, 4.0, 440.0, 0.5);
    let sr = f64::from(SR);
    let a = (2.00 * sr) as usize;
    let b = (2.06 * sr) as usize;
    let dip_atten = 10.0_f32.powf(-18.0 / 20.0);
    for s in &mut vocal[a..b] {
        *s *= dip_atten;
    }
    let opts = LineOptions { max_inner_silence: 0.02, ..Default::default() };
    let found = find_lines_with(&TwoStems::new(&vocal, &music, SR), &[], &[], &opts).unwrap();
    assert!(found.lines.is_empty(), "short dip without real breaths should be rejected: {:?}", found.lines);
}

#[test]
fn pickup_line_keeps_beat_phase_half_and_double_time() {
    // 1. Slow to fast: 70 BPM source -> 140 BPM next.
    //    Half a beat before beat 2 at 70 BPM (pos = 1.5) maps to beat phase 0.0 at 140 BPM.
    let src_dur = 6.0;
    let next_dur = 8.0;
    let bl70 = 60.0 / 70.0;
    let bl140 = 60.0 / 140.0;
    let from70 = 1.5 * bl70;
    let to70 = from70 + 1.5;
    let mut sv = vec![0.0_f32; (src_dur * f64::from(SR)) as usize];
    let sm = vec![0.0_f32; sv.len()];
    add_sung(&mut sv, SR, from70, to70, 440.0, 0.5);
    let nv = vec![0.0_f32; (next_dur * f64::from(SR)) as usize];
    let mut nm = vec![0.0_f32; nv.len()];
    add_chord(&mut nm, SR, 0.0, next_dur, &[110.0, 261.63, 329.63], 0.25);

    let line70 = dummy_line(from70, to70);
    let res_up = place_line_with(
        &line70,
        &TwoStems::new(&sv, &sm, SR),
        &steady_beats(src_dur, 70.0, 0.8),
        &TwoStems::new(&nv, &nm, SR),
        &steady_beats(next_dur, 140.0, 0.8),
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    match res_up {
        PlacementResult::Fit(p) => {
            let phase = (p.at / bl140).rem_euclid(1.0);
            let dist = phase.min(1.0 - phase);
            assert!(dist < 0.02, "70->140 pickup should land on a beat (phase 0.0), got at={} (phase={phase})", p.at);
        }
        other => panic!("expected Fit for 70->140 pickup, got {other:?}"),
    }

    // 2. Fast to slow: 140 BPM source -> 70 BPM next.
    //    Half a beat after beat 2 at 140 BPM (pos = 2.5) maps to 0.25 or 0.75 at 70 BPM.
    let from140 = 2.5 * bl140;
    let to140 = from140 + 1.5;
    let mut sv2 = vec![0.0_f32; (src_dur * f64::from(SR)) as usize];
    add_sung(&mut sv2, SR, from140, to140, 440.0, 0.5);
    let line140 = dummy_line(from140, to140);
    let res_down = place_line_with(
        &line140,
        &TwoStems::new(&sv2, &sm, SR),
        &steady_beats(src_dur, 140.0, 0.8),
        &TwoStems::new(&nv, &nm, SR),
        &steady_beats(next_dur, 70.0, 0.8),
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    match res_down {
        PlacementResult::Fit(p) => {
            let phase = (p.at / bl70).rem_euclid(1.0);
            let d25 = (phase - 0.25).abs();
            let d75 = (phase - 0.75).abs();
            assert!(
                d25 < 0.02 || d75 < 0.02,
                "140->70 pickup should land at phase 0.25 or 0.75, got at={} (phase={phase})",
                p.at
            );
        }
        other => panic!("expected Fit for 140->70 pickup, got {other:?}"),
    }

    // 3. Window holding only the second half-beat: the line is 1.50 s long and the next singer
    //    starts at 2.95 s, so it may start at 0.45..1.05 s. At 70 BPM phase 0.75 lies at 0.643 s
    //    (inside), phase 0.25 at 0.214 s and 1.071 s (both outside).
    let mut nv_win = vec![0.0_f32; nv.len()];
    add_sung(&mut nv_win, SR, 2.95, 4.5, 440.0, 0.5);
    let res_half = place_line_with(
        &line140,
        &TwoStems::new(&sv2, &sm, SR),
        &steady_beats(src_dur, 140.0, 0.8),
        &TwoStems::new(&nv_win, &nm, SR),
        &steady_beats(next_dur, 70.0, 0.8),
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    match res_half {
        PlacementResult::Fit(p) => {
            let phase = (p.at / bl70).rem_euclid(1.0);
            assert!(
                (phase - 0.75).abs() < 0.02,
                "140->70 should accept the second half-beat (0.75), got at={} (phase={phase})",
                p.at
            );
        }
        other => panic!("expected Fit at 0.75 half-beat for 140->70, got {other:?}"),
    }
}

#[test]
fn silent_lead_in_before_bar_is_excluded_from_harmony_min() {
    // 120 BPM (0.5 s beat, 2.0 s bar).
    // Bar 0 (0.0..2.0 s) clashes badly (Bb + Eb tritone against A).
    // Bars 1..4 (2.0..8.0 s) harmonize cleanly (A minor / fifth).
    // Line voice starts at bar 1 beat 1 (2.00 s); its silent lead-in edge `from` is 40 ms earlier (1.96 s).
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; n];
    let sm = vec![0.0_f32; n];
    add_sung(&mut sv, SR, 2.00, 4.00, 440.0, 0.5);

    let mut nv = vec![0.0_f32; n];
    add_sung(&mut nv, SR, 4.70, 6.50, 440.0, 0.5);
    let mut nm = vec![0.0_f32; n];
    add_chord(&mut nm, SR, 0.0, 2.0, &[116.54, 233.08, 311.13], 0.25);
    add_chord(&mut nm, SR, 2.0, dur, &[110.0, 220.0, 329.63], 0.25);

    let line = dummy_line(1.96, 4.00);
    let beats = steady_beats(dur, 120.0, 0.8);
    let res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &beats,
        &TwoStems::new(&nv, &nm, SR),
        &beats,
        &[],
        &MatchOptions { key_range: 0, ..Default::default() },
    )
    .unwrap();
    match res {
        PlacementResult::Fit(p) => {
            assert!((p.at - 1.96).abs() < 0.02, "should place at 1.96 s (voice on bar 1 beat 1), got {p:?}");
            assert!(p.harmony_min >= 0.50, "40 ms lead-in bar must not tank harmony_min: {p:?}");
        }
        other => panic!("expected Fit ignoring 40 ms lead-in bar clash, got {other:?}"),
    }
}

#[test]
fn slow_tempo_with_no_matching_beat_in_window_refuses() {
    // 80 BPM -> beat length = 0.75 s > 0.60 s gap window.
    // Line 1.50 s (phase 0.0), next singer at 2.60 s -> [win_lo, win_hi] = [0.10, 0.70] s.
    // Nearest beats are 0.00 s and 0.75 s: neither lies inside the window.
    let dur = 6.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut sv = vec![0.0_f32; n];
    let sm = vec![0.0_f32; n];
    add_sung(&mut sv, SR, 0.0, 1.5, 440.0, 0.5);
    let mut nv = vec![0.0_f32; n];
    add_sung(&mut nv, SR, 2.60, 4.50, 440.0, 0.5);
    let mut nm = vec![0.0_f32; n];
    add_chord(&mut nm, SR, 0.0, dur, &[110.0, 220.0, 329.63], 0.25);

    let line = dummy_line(0.0, 1.5);
    let beats = steady_beats(dur, 80.0, 0.8);
    let res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &beats,
        &TwoStems::new(&nv, &nm, SR),
        &beats,
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    assert!(
        matches!(res, PlacementResult::NoFit { reason: NoFitReason::NoBeatInWindow, .. }),
        "80 BPM window without matching beat must refuse with NoBeatInWindow, got {res:?}"
    );
}

#[test]
fn slow_tempo_with_no_matching_beat_without_singer_refuses_as_no_beat_in_window() {
    // 60 BPM (1.0 s beat). The line is 1.50 s long and starts on a beat; the next stretch is 2.40 s
    // long, so the line may start at 0.0..0.90 s. Its beats lie at 0.95 and 1.95 s: none fits.
    let src_dur = 4.0;
    let next_dur = 2.40;
    let mut sv = vec![0.0_f32; (src_dur * f64::from(SR)) as usize];
    let sm = vec![0.0_f32; sv.len()];
    add_sung(&mut sv, SR, 0.0, 1.5, 440.0, 0.5);
    let nv = vec![0.0_f32; (next_dur * f64::from(SR)) as usize];
    let mut nm = vec![0.0_f32; nv.len()];
    add_chord(&mut nm, SR, 0.0, next_dur, &[110.0, 220.0, 329.63], 0.25);

    let line = dummy_line(0.0, 1.5);
    let src_beats = steady_beats(src_dur, 60.0, 0.8);
    let next_beats = vec![
        Beat { time: 0.95, place: 1, certainty: 0.8, place_certainty: 0.7, stretch_certainty: 0.0 },
        Beat { time: 1.95, place: 2, certainty: 0.8, place_certainty: 0.7, stretch_certainty: 0.0 },
    ];
    let res = place_line_with(
        &line,
        &TwoStems::new(&sv, &sm, SR),
        &src_beats,
        &TwoStems::new(&nv, &nm, SR),
        &next_beats,
        &[],
        &MatchOptions::default(),
    )
    .unwrap();
    match res {
        PlacementResult::NoFit { reason, message, .. } => {
            assert_eq!(reason, NoFitReason::NoBeatInWindow, "got {reason:?}: {message}");
            assert!(
                !message.to_ascii_lowercase().contains("singer"),
                "message without next singer should not mention a singer: {message}"
            );
        }
        other => panic!("expected NoBeatInWindow when no matching beat fits, got {other:?}"),
    }
}

#[test]
fn touching_words_20s_verse_with_pause_on_each_side() {
    // 20 s verse of touching 0.5 s words (and 0.25 s words) with a 0.4 s pause every 4 s,
    // tested with the pause counted to the word before, to the word after, and split across it,
    // both on the 20 ms grid and shifted off-grid by 3, 7, 10, 13 and 17 ms.
    let dur = 22.0;
    let n = (dur * f64::from(SR)) as usize;
    let music = vec![0.0_f32; n];

    for (word_len, offsets_ms) in [
        (0.50_f64, &[0.0_f64, 3.0, 7.0, 10.0, 13.0, 17.0][..]),
        (0.25_f64, &[0.0_f64, 3.0, 7.0, 10.0, 13.0, 17.0][..]),
    ] {
        for &offset_ms in offsets_ms {
            let base = 0.5 + offset_ms * 0.001;
            let mut words = Vec::new();
            let mut t = base;
            while t < base + 20.0 - 1e-9 {
                words.push(WordTime { from: t, to: t + word_len });
                t += word_len;
            }

            for (label, pause_before, pause_after) in [
                ("before boundary", 0.40, 0.00),
                ("after boundary", 0.00, 0.40),
                ("split across boundary", 0.20, 0.20),
            ] {
                let mut vocal = vec![0.0_f32; n];
                for i in 0..5 {
                    let b_start = base + i as f64 * 4.0;
                    let b_end = b_start + 4.0;
                    let v_start = if i == 0 { b_start } else { b_start + pause_after };
                    let v_end = if i == 4 { b_end } else { b_end - pause_before };
                    add_sung(&mut vocal, SR, v_start, v_end, 440.0 + i as f64 * 40.0, 0.5);
                }
                let found = find_lines(&TwoStems::new(&vocal, &music, SR), &[], &words).unwrap();
                let mut lines = found.lines.clone();
                lines.sort_by(|a, b| a.from.total_cmp(&b.from));
                assert_eq!(
                    lines.len(),
                    5,
                    "word={word_len}s offset={offset_ms}ms {label}: expected 5 lines of ~4 s, got {:?}",
                    lines.iter().map(|l| (l.from, l.to, l.duration())).collect::<Vec<_>>()
                );
                for (i, l) in lines.iter().enumerate() {
                    let b_start = base + i as f64 * 4.0;
                    let v_start = if i == 0 { b_start } else { b_start + pause_after };
                    assert!(
                        l.from >= b_start - 0.06 && l.from <= v_start + 0.06,
                        "word={word_len}s offset={offset_ms}ms {label}: line {i} should start within pause [{b_start:.3}, {v_start:.3}] s, got {l:?}"
                    );
                    assert!(
                        (3.5..=4.2).contains(&l.duration()),
                        "word={word_len}s offset={offset_ms}ms {label}: line {i} duration should be ~4 s, got {l:?}"
                    );
                    assert!(
                        l.score.start == 1.0 && l.score.end == 1.0,
                        "word={word_len}s offset={offset_ms}ms {label}: line {i} edges should genuinely be silent: {l:?}"
                    );
                    for w in &words {
                        assert!(
                            !(l.from > w.from && l.from < w.to),
                            "word={word_len}s offset={offset_ms}ms {label}: cut start inside {w:?}: {l:?}"
                        );
                        assert!(
                            !(l.to > w.from && l.to < w.to),
                            "word={word_len}s offset={offset_ms}ms {label}: cut end inside {w:?}: {l:?}"
                        );
                    }
                }
            }
        }
    }
}
