//! Lines over silence and drums, which have no notes, and over music that has them.

mod common;

use chilpa_chiltuipa_lines::{
    place_line, place_line_with, LiftedLine, MatchOptions, NoFitReason, PhraseScore, Placement,
    PlacementResult, TwoStems,
};
use common::*;

const BPM: f64 = 120.0;
/// D and G sharp: bad against A, and against A flat and B flat too.
const CLASHING: [f64; 4] = [146.83, 207.65, 293.66, 415.30];
/// A and E.
const FITTING: [f64; 3] = [110.0, 220.0, 329.63];

fn samples(seconds: f64) -> usize {
    (seconds * f64::from(SR)) as usize
}

fn whole_line(seconds: f64) -> LiftedLine {
    LiftedLine {
        from: 0.0,
        to: seconds,
        confidence: 0.8,
        is_hook: false,
        hook_score: 0.0,
        score: PhraseScore::default(),
        vocal_surety: 0.9,
        tags: Vec::new(),
        reason: String::new(),
    }
}

/// Places `voice`, a line from its first to its last sample, over `music` without a next singer.
fn place(voice: &[f32], music: &[f32], options: Option<&MatchOptions>) -> PlacementResult {
    place_from(voice, music, 0.0, options)
}

/// The same with the first downbeat of `music` at `downbeat` seconds.
fn place_from(voice: &[f32], music: &[f32], downbeat: f64, options: Option<&MatchOptions>) -> PlacementResult {
    let seconds = voice.len() as f64 / f64::from(SR);
    let no_music = vec![0.0_f32; voice.len()];
    let no_voice = vec![0.0_f32; music.len()];
    let line = whole_line(seconds);
    let source = TwoStems::new(voice, &no_music, SR);
    let next = TwoStems::new(&no_voice, music, SR);
    let source_beats = steady_beats(seconds, BPM, 0.8);
    let mut next_beats = steady_beats(next.duration(), BPM, 0.8);
    for b in &mut next_beats {
        b.time += downbeat;
    }
    let result = match options {
        Some(o) => place_line_with(&line, &source, &source_beats, &next, &next_beats, &[], o),
        None => place_line(&line, &source, &source_beats, &next, &next_beats, &[]),
    };
    result.unwrap()
}

/// A drum of noise that falls away with time constant `tau`.
fn add_hit(buf: &mut [f32], at: f64, tau: f64, amp: f32, seed: u64, high_only: bool) {
    let a = samples(at);
    let b = samples(at + 6.0 * tau).min(buf.len());
    let mut hit = vec![0.0_f32; b - a];
    add_noise(&mut hit, SR, 0.0, 6.0 * tau, amp, seed, high_only);
    for (i, (slot, h)) in buf[a..b].iter_mut().zip(hit).enumerate() {
        *slot += h * (-(i as f64) / f64::from(SR) / tau).exp() as f32;
    }
}

/// A kick whose 50 Hz tail rings on as a pure tone.
fn add_long_kick(buf: &mut [f32], at: f64, amp: f32) {
    let sr = f64::from(SR);
    let mut phase = 0.0_f64;
    for (i, slot) in buf[samples(at)..].iter_mut().enumerate() {
        let t = i as f64 / sr;
        phase += core::f64::consts::TAU * (50.0 + 150.0 * (-t / 0.025).exp()) / sr;
        *slot += amp * (-t / 0.10).exp() as f32 * phase.sin() as f32;
    }
}

/// Kick on every beat, snare on the second and fourth, hi-hats on the half beats.
fn add_drums(buf: &mut [f32], from: f64, to: f64) {
    let steps = ((to - from) / 0.25).round() as usize;
    for k in 0..steps {
        let at = from + k as f64 * 0.25;
        if k % 2 == 0 {
            add_kick(buf, SR, at, 0.6);
        }
        if k % 4 == 2 {
            add_hit(buf, at, 0.04, 0.3, k as u64, false);
        }
        add_hit(buf, at, 0.015, 0.15, k as u64 + 100, true);
    }
}

fn held_a(seconds: f64) -> Vec<f32> {
    let mut voice = vec![0.0_f32; samples(seconds)];
    add_sung(&mut voice, SR, 0.0, seconds, 440.0, 0.5);
    voice
}

fn melody() -> Vec<f32> {
    let mut voice = vec![0.0_f32; samples(2.0)];
    add_melody(&mut voice, SR, 0.0, &[(0.0, 0.5, 440.0), (0.5, 0.5, 523.25), (1.0, 0.5, 659.25), (1.5, 0.5, 523.25)], 0.5);
    voice
}

fn expect_fit(name: &str, result: PlacementResult) -> Placement {
    match result {
        PlacementResult::Fit(p) => p,
        other => panic!("{name}: expected Fit, got {other:?}"),
    }
}

#[test]
fn sung_line_fits_over_silence_and_drums_in_its_own_key() {
    let silence = vec![0.0_f32; samples(6.0)];
    let mut kicks = silence.clone();
    let mut long_kicks = silence.clone();
    let mut snares = silence.clone();
    let mut hats = silence.clone();
    let mut kit = silence.clone();
    for k in 0..12 {
        add_kick(&mut kicks, SR, k as f64 * 0.5, 0.6);
        add_long_kick(&mut long_kicks, k as f64 * 0.5, 0.6);
        add_hit(&mut snares, k as f64 * 0.5, 0.04, 0.3, k, false);
    }
    // The same sample each time, as from a drum machine.
    for k in 0..48 {
        add_hit(&mut hats, k as f64 * 0.125, 0.015, 0.2, 3, true);
    }
    add_drums(&mut kit, 0.0, 6.0);

    for (name, music) in [
        ("silence", &silence),
        ("kicks", &kicks),
        ("long kicks", &long_kicks),
        ("snares", &snares),
        ("hi-hats", &hats),
        ("kick, snare and hi-hats", &kit),
    ] {
        for (line, voice) in [("held note", held_a(1.5)), ("melody", melody())] {
            let p = expect_fit(&format!("{line} over {name}"), place(&voice, music, None));
            assert_eq!(p.key_shift, 0, "{line} over {name}: {p:?}");
            assert!(!p.unpitched_rap, "{line} over {name}: {p:?}");
            assert!(!p.per_bar.is_empty() && p.per_bar.iter().all(|b| !b.has_notes), "{line} over {name}: {p:?}");
            assert!(p.reason.contains("nly rhythm or silence below"), "{line} over {name}: {}", p.reason);
        }
    }
}

#[test]
fn drums_before_a_chord_neither_hide_a_clash_nor_spoil_a_fit() {
    // Two bars of drums, then two bars of a chord. The line is three bars long, so wherever it
    // starts it reaches at least one bar far into the chord.
    let voice = held_a(6.0);
    let mut clash = vec![0.0_f32; samples(8.0)];
    add_drums(&mut clash, 0.0, 4.0);
    let mut fitting = clash.clone();
    add_chord(&mut clash, SR, 4.0, 8.0, &CLASHING, 0.25);
    add_chord(&mut fitting, SR, 4.0, 8.0, &FITTING, 0.25);

    let refused = place(&voice, &clash, None);
    assert!(
        matches!(refused, PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, .. }),
        "got {refused:?}"
    );

    let p = expect_fit("drums, then a fitting chord", place(&voice, &fitting, None));
    assert_eq!(p.key_shift, 0, "{p:?}");
    assert!(p.harmony > 0.9 && p.harmony_min > 0.9, "drum bars must not count: {p:?}");
    assert!(p.per_bar.iter().any(|b| b.has_notes), "{p:?}");
    assert!(p.reason.contains("otes fit well"), "{}", p.reason);
}

#[test]
fn bar_cut_by_the_end_of_the_stretch_is_heard_itself() {
    // Two bars of drums, then a chord in a third bar that the stretch does not hold whole.
    for (stretch, line) in [(5.999, 5.5), (5.9, 5.5), (5.6, 5.5), (5.0, 4.95), (4.5, 4.45), (4.25, 4.2)] {
        let voice = held_a(line);
        let mut clash = vec![0.0_f32; samples(stretch)];
        add_drums(&mut clash, 0.0, 4.0);
        let mut fitting = clash.clone();
        add_chord(&mut clash, SR, 4.0, stretch, &CLASHING, 0.25);
        add_chord(&mut fitting, SR, 4.0, stretch, &FITTING, 0.25);

        let refused = place(&voice, &clash, None);
        assert!(
            matches!(refused, PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, .. }),
            "stretch of {stretch} s: got {refused:?}"
        );
        let p = expect_fit(&format!("stretch of {stretch} s"), place(&voice, &fitting, None));
        assert_eq!(p.key_shift, 0, "stretch of {stretch} s: {p:?}");
        assert!(p.per_bar.last().is_some_and(|b| b.has_notes), "stretch of {stretch} s: {p:?}");
        assert!(p.reason.contains("otes fit well"), "stretch of {stretch} s: {}", p.reason);
    }
}

#[test]
fn bar_cut_by_the_start_of_the_stretch_is_heard_itself() {
    // A chord up to the first whole bar line, then two bars of drums. Every start the line can take
    // lies in the chord.
    for (downbeat, chord, line) in
        [(-0.000_01, 2.0, 5.0), (-0.01, 2.0, 5.0), (1.0, 1.0, 4.95), (0.5, 0.5, 4.45)]
    {
        let voice = held_a(line);
        let mut clash = vec![0.0_f32; samples(chord + 4.0)];
        add_drums(&mut clash, chord, chord + 4.0);
        let mut fitting = clash.clone();
        add_chord(&mut clash, SR, 0.0, chord, &CLASHING, 0.25);
        add_chord(&mut fitting, SR, 0.0, chord, &FITTING, 0.25);

        let refused = place_from(&voice, &clash, downbeat, None);
        assert!(
            matches!(refused, PlacementResult::NoFit { reason: NoFitReason::HarmonyClash, .. }),
            "downbeat at {downbeat} s: got {refused:?}"
        );
        let p = expect_fit(&format!("downbeat at {downbeat} s"), place_from(&voice, &fitting, downbeat, None));
        assert_eq!(p.key_shift, 0, "downbeat at {downbeat} s: {p:?}");
        assert!(p.per_bar.first().is_some_and(|b| b.has_notes), "downbeat at {downbeat} s: {p:?}");
        assert!(p.reason.contains("otes fit well"), "downbeat at {downbeat} s: {}", p.reason);
    }
}

#[test]
fn bass_melody_and_quiet_chords_are_heard_as_notes() {
    let silence = vec![0.0_f32; samples(6.0)];
    let mut drums = silence.clone();
    add_drums(&mut drums, 0.0, 6.0);

    let mut held_bass = silence.clone();
    add_sung(&mut held_bass, SR, 0.0, 6.0, 55.0, 0.3);
    let mut short_bass = silence.clone();
    for k in 0..24 {
        let at = k as f64 * 0.25;
        add_sung(&mut short_bass, SR, at, at + 0.2, if k % 8 < 4 { 55.0 } else { 73.42 }, 0.4);
    }
    let mut lead = drums.clone();
    add_sung(&mut lead, SR, 0.0, 6.0, 440.0, 0.15);
    let mut bass_and_drums = drums.clone();
    add_chord(&mut bass_and_drums, SR, 0.0, 6.0, &[55.0], 0.15);
    let mut quiet_chord = drums;
    add_chord(&mut quiet_chord, SR, 0.0, 6.0, &[110.0, 261.63, 329.63], 0.08);

    // No harmony limit: this is about what is heard below, not about whether it fits.
    let any = MatchOptions { min_harmony: 0.0, min_harmony_bar: 0.0, ..Default::default() };
    let voice = held_a(1.5);
    for (name, music) in [
        ("held bass", &held_bass),
        ("short bass notes", &short_bass),
        ("bass under drums", &bass_and_drums),
        ("melody under drums", &lead),
        ("quiet chord under drums", &quiet_chord),
    ] {
        let p = expect_fit(name, place(&voice, music, Some(&any)));
        assert!(!p.per_bar.is_empty() && p.per_bar.iter().all(|b| b.has_notes), "{name}: {p:?}");
        assert!(!p.reason.contains("rhythm or silence"), "{name}: {}", p.reason);
    }
}
