//! Genre tests on made-up signals: dance, live rock, rap, slow ballad, quiet singer, leakage,
//! and beatless / doubtful-beat fallback.

mod common;

use chilpa_chiltuipa_beats::Beat;
use chilpa_chiltuipa_lines::{
    find_lines, place_line, LineReason, PlacementResult, TwoStems, WordTime,
};
use common::*;

#[test]
fn dance_music_finds_repeating_hook_and_places_before_next_singer() {
    let dur = 12.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let mut music = vec![0.0_f32; n];

    // 120 BPM (0.5 s beat, 2.0 s bar). Hook at 1.0..3.0 s and repeated at 5.0..7.0 s.
    let hook_notes = [(0.0, 0.45, 440.0), (0.5, 0.45, 523.25), (1.0, 0.45, 659.25), (1.5, 0.4, 523.25)];
    add_melody(&mut vocal, SR, 1.0, &hook_notes, 0.55);
    add_melody(&mut vocal, SR, 5.0, &hook_notes, 0.55);
    // Backing chord in A minor plus kicks.
    add_chord(&mut music, SR, 0.0, dur, &[110.0, 261.63, 329.63], 0.35);
    for b in 0..24 {
        add_kick(&mut music, SR, b as f64 * 0.5, 0.45);
    }

    let beats = steady_beats(dur, 120.0, 0.78);
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &beats, &[]).unwrap();
    assert!(found.used_beats);
    assert!(found.steady_beat);
    assert!(!found.lines.is_empty(), "expected dance hook lines: {found:?}");
    let best = &found.lines[0];
    assert!(best.is_hook, "repeating phrase should be marked hook: {best:?}");
    assert!(best.tags.contains(&LineReason::SilentEdges));
    assert!(!best.reason.is_empty());

    // Next song: A minor chord with next singer entering at 6.0 s.
    let next_dur = 10.0;
    let nn = (next_dur * f64::from(SR)) as usize;
    let mut next_v = vec![0.0_f32; nn];
    let mut next_m = vec![0.0_f32; nn];
    add_sung(&mut next_v, SR, 6.0, 9.0, 440.0, 0.5);
    add_chord(&mut next_m, SR, 0.0, next_dur, &[110.0, 261.63, 329.63], 0.30);
    let next_beats = steady_beats(next_dur, 122.0, 0.75);
    let next = TwoStems::new(&next_v, &next_m, SR);

    let placed = place_line(best, &src, &beats, &next, &next_beats, &[]).unwrap();
    match placed {
        PlacementResult::Fit(p) => {
            let gap = p.gap_before_next_singer.expect("next singer is present");
            assert!((0.4..=1.0).contains(&gap), "gap={gap}");
            assert!((-1..=1).contains(&p.key_shift));
            assert!(!p.per_bar.is_empty());
            assert!(p.harmony >= 0.6, "A minor over A minor should harmonize: {p:?}");
        }
        other => panic!("expected Fit, got {other:?}"),
    }
}

#[test]
fn rock_with_live_drummer_drifting_tempo_still_finds_clean_lines() {
    let dur = 10.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let mut music = vec![0.0_f32; n];

    // Live drummer speeds up from ~97 BPM (0.62 s) to ~125 BPM (0.48 s).
    let mut beats = Vec::new();
    let mut t = 0.0;
    let mut i = 0;
    while t < dur {
        let dt = 0.62 - 0.14 * (t / dur);
        beats.push(Beat { time: t, place: (i % 4 + 1) as u8, certainty: 0.65, place_certainty: 0.5 });
        add_kick(&mut music, SR, t, 0.45);
        t += dt;
        i += 1;
    }
    // Loud guitars in mid band.
    add_chord(&mut music, SR, 0.0, dur, &[146.83, 220.0, 293.66, 369.99], 0.40);
    // Two rock vocal lines with clean silent breaks.
    add_melody(&mut vocal, SR, 1.0, &[(0.0, 0.8, 587.33), (0.8, 0.8, 493.88), (1.6, 0.7, 440.0)], 0.5);
    add_melody(&mut vocal, SR, 5.0, &[(0.0, 0.9, 659.25), (0.9, 0.9, 587.33)], 0.5);
    // Cymbal crash in the music stem leaking 14 dB quieter into the vocal stem between lines.
    add_noise(&mut music, SR, 3.8, 4.4, 0.60, 42, true);
    add_noise(&mut vocal, SR, 3.8, 4.4, 0.12, 42, true);

    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &beats, &[]).unwrap();
    assert!(found.used_beats);
    assert!(!found.steady_beat, "drifting live beats should be flagged non-steady");
    assert!(!found.lines.is_empty(), "rock lines should be found: {found:?}");
    assert!(found.lines.iter().all(|l| l.from < 3.6 || l.from > 4.5), "bleed should be ignored: {:?}", found.lines);
}

#[test]
fn rap_respects_words_and_is_not_rejected_for_harmony() {
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let mut music = vec![0.0_f32; n];

    add_chord(&mut music, SR, 0.0, dur, &[82.41, 123.47, 164.81], 0.14);
    for b in 0..16 {
        add_kick(&mut music, SR, b as f64 * 0.5, 0.18);
    }

    // Rhythmic flat-chroma rap line from 1.0 to 3.0 s.
    let words = vec![
        WordTime { from: 1.0, to: 1.35 },
        WordTime { from: 1.40, to: 1.75 },
        WordTime { from: 1.80, to: 2.20 },
        WordTime { from: 2.25, to: 2.90 },
    ];
    for (idx, w) in words.iter().enumerate() {
        add_rap_syllable(&mut vocal, SR, w.from, w.to, 0.70, idx as u64 + 100);
    }

    let beats = steady_beats(dur, 92.0, 0.72);
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &beats, &words).unwrap();
    assert!(!found.lines.is_empty(), "rap line should be found: {found:?}");
    let line = &found.lines[0];
    assert!(line.tags.contains(&LineReason::RespectsWords));
    for w in &words {
        assert!(!(line.from > w.from && line.from < w.to), "cut start inside {w:?}: {line:?}");
        assert!(!(line.to > w.from && line.to < w.to), "cut end inside {w:?}: {line:?}");
    }

    // Place rap over a beat in a different key (Eb minor) -> should still fit as unpitched rap.
    let next_dur = 8.0;
    let nn = (next_dur * f64::from(SR)) as usize;
    let mut next_m = vec![0.0_f32; nn];
    add_chord(&mut next_m, SR, 0.0, next_dur, &[77.78, 155.56, 233.08], 0.25);
    let next_v = vec![0.0_f32; nn];
    let next = TwoStems::new(&next_v, &next_m, SR);
    let next_beats = steady_beats(next_dur, 94.0, 0.7);
    let placed = place_line(line, &src, &beats, &next, &next_beats, &[]).unwrap();
    match placed {
        PlacementResult::Fit(p) => assert!(p.unpitched_rap, "expected unpitched rap flag: {p:?}"),
        other => panic!("expected Fit for rap, got {other:?}"),
    }
}

#[test]
fn slow_ballad_with_reverb_and_no_beats_falls_back_gracefully() {
    let dur = 10.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut vocal = vec![0.0_f32; n];
    let mut music = vec![0.0_f32; n];

    add_chord(&mut music, SR, 0.0, dur, &[130.81, 196.0, 261.63], 0.22);
    // Slow held ballad note with a reverb tail decaying into the next break.
    add_sung(&mut vocal, SR, 1.0, 3.2, 392.0, 0.45);
    add_reverb_tail(&mut vocal, SR, 3.2, 0.8, 392.0, 0.45);
    add_sung(&mut vocal, SR, 5.2, 7.6, 329.63, 0.45);
    add_reverb_tail(&mut vocal, SR, 7.6, 0.8, 329.63, 0.45);

    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &[], &[]).unwrap();
    assert!(!found.used_beats);
    assert!(found.note.is_some());
    assert!(found.lines.len() >= 2, "reverb dip should separate the two ballad lines: {:?}", found.lines);
    assert!(found.lines.iter().all(|l| l.tags.contains(&LineReason::NoSteadyBeat)));
}

#[test]
fn quiet_singer_over_loud_music_respects_weak_voice_floor() {
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut music = vec![0.0_f32; n];
    // Loud broadband backing music (~ -12 dBFS).
    add_chord(&mut music, SR, 0.0, dur, &[110.0, 164.81, 220.0, 277.18], 0.70);
    let beats = steady_beats(dur, 100.0, 0.7);

    // Very weak voice well below the Round 3 gate score (-10.5): refused so leaked
    // separator leftovers are not lifted.
    let mut buried = vec![0.0_f32; n];
    add_melody(&mut buried, SR, 1.5, &[(0.0, 1.0, 523.25), (1.0, 1.0, 659.25)], 0.16);
    assert!(
        find_lines(&TwoStems::new(&buried, &music, SR), &beats, &[]).unwrap().lines.is_empty(),
        "voice far below music should be refused by the voice gate"
    );

    // Clean quiet voice (~ -5 dB below music with low correlation): accepted under Round 3.
    let mut clear = vec![0.0_f32; n];
    add_melody(&mut clear, SR, 1.5, &[(0.0, 1.0, 523.25), (1.0, 1.0, 659.25)], 0.48);
    let found = find_lines(&TwoStems::new(&clear, &music, SR), &beats, &[]).unwrap();
    assert!(!found.lines.is_empty(), "clean quiet singer should be detected: {found:?}");
    assert!(found.lines[0].from >= 1.2 && found.lines[0].to <= 3.9, "{:?}", found.lines[0]);
}

#[test]
fn leaked_music_copy_in_vocal_stem_is_rejected() {
    let dur = 8.0;
    let n = (dur * f64::from(SR)) as usize;
    let mut music = vec![0.0_f32; n];
    add_chord(&mut music, SR, 0.0, dur, &[110.0, 164.81, 220.0, 329.63, 440.0], 0.6);
    // Vocal stem contains only a -14 dB copy of the music stem between 1.5 and 4.5 s.
    let mut vocal = vec![0.0_f32; n];
    let a = (1.5 * f64::from(SR)) as usize;
    let b = (4.5 * f64::from(SR)) as usize;
    for i in a..b {
        vocal[i] = music[i] * 0.20;
    }

    let beats = steady_beats(dur, 120.0, 0.75);
    let src = TwoStems::new(&vocal, &music, SR);
    let found = find_lines(&src, &beats, &[]).unwrap();
    assert!(found.lines.is_empty(), "leaked music copy should not be treated as singing: {:?}", found.lines);
}
